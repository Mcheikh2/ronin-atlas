//! Finds the source files of a repository: respects `.gitignore`, skips dependency and build folders,
//! hidden folders, oversized and minified files, and remembers the build configuration files the
//! import resolvers need (tsconfig, package.json, Cargo.toml, go.mod, pyproject).

use std::path::Path;
use std::time::UNIX_EPOCH;

use ignore::WalkBuilder;
use ignore::overrides::OverrideBuilder;

use crate::lang::Lang;

/// Folders never indexed: dependencies, build output, caches.
pub const EXCLUDED_DIRS: &[&str] = &[
    "node_modules",
    "bower_components",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "__pycache__",
    "venv",
    "site-packages",
    "coverage",
];

/// Configuration files read by the resolvers.
pub const CONFIG_FILES: &[&str] = &[
    "tsconfig.json",
    "jsconfig.json",
    "package.json",
    "Cargo.toml",
    "go.mod",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
];

#[derive(Debug, Clone)]
pub struct DiscoverOptions {
    /// Files larger than this are skipped (generated code, bundles).
    pub max_file_bytes: u64,
    /// Extra gitignore-style patterns to exclude.
    pub exclude: Vec<String>,
}

impl Default for DiscoverOptions {
    fn default() -> Self {
        DiscoverOptions { max_file_bytes: 1024 * 1024, exclude: Vec::new() }
    }
}

/// A code file found on disk, with the stat data used for change detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// Repo-relative path with `/` separators.
    pub path: String,
    pub lang: Lang,
    pub size: u64,
    pub mtime_ns: i64,
}

#[derive(Debug, Default)]
pub struct Discovered {
    pub files: Vec<SourceFile>,
    /// Repo-relative paths of configuration files.
    pub configs: Vec<String>,
    /// Code files skipped because of size or minification.
    pub skipped: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DiscoverError {
    #[error("{0} is not a directory")]
    NotADirectory(String),
    #[error("invalid exclude pattern {0:?}: {1}")]
    BadPattern(String, String),
}

fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let s = rel.to_string_lossy().replace('\\', "/");
    if s.is_empty() { None } else { Some(s) }
}

fn is_minified_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".min.js") || n.ends_with(".min.mjs") || n.ends_with(".bundle.js") || n.ends_with("-min.js")
}

/// Walks `root` and returns its code files sorted by path.
pub fn discover(root: &Path, opts: &DiscoverOptions) -> Result<Discovered, DiscoverError> {
    if !root.is_dir() {
        return Err(DiscoverError::NotADirectory(root.display().to_string()));
    }
    let mut overrides = OverrideBuilder::new(root);
    for pat in &opts.exclude {
        overrides
            .add(&format!("!{pat}"))
            .map_err(|e| DiscoverError::BadPattern(pat.clone(), e.to_string()))?;
    }
    let overrides = overrides.build().map_err(|e| DiscoverError::BadPattern(opts.exclude.join(","), e.to_string()))?;

    let walker = WalkBuilder::new(root)
        .hidden(true)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(false)
        .require_git(false)
        .parents(false)
        .overrides(overrides)
        .filter_entry(|e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            !(is_dir && e.depth() > 0 && EXCLUDED_DIRS.contains(&e.file_name().to_string_lossy().as_ref()))
        })
        .build();

    let mut out = Discovered::default();
    for entry in walker.flatten() {
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let Some(rel) = relative(root, entry.path()) else { continue };
        let name = entry.file_name().to_string_lossy();
        if CONFIG_FILES.contains(&name.as_ref()) {
            out.configs.push(rel.clone());
        }
        let Some(lang) = Lang::from_path(&rel) else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        if meta.len() > opts.max_file_bytes || is_minified_name(&name) {
            out.skipped.push(rel);
            continue;
        }
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);
        out.files.push(SourceFile { path: rel, lang, size: meta.len(), mtime_ns });
    }
    out.files.sort_by(|a, b| a.path.cmp(&b.path));
    out.configs.sort();
    out.skipped.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_and_filters() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |p: &str, s: &str| {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, s).unwrap();
        };
        write("src/a.ts", "export const a = 1;");
        write("src/b.py", "x = 1");
        write("node_modules/dep/index.js", "module.exports = 1");
        write("dist/out.js", "x");
        write("src/lib.min.js", "x");
        write("ignored/c.ts", "x");
        write(".gitignore", "ignored/\n");
        write(".hidden/d.ts", "x");
        write("package.json", "{}");
        write("src/generated.ts", &"x".repeat(2000));
        let opts = DiscoverOptions { max_file_bytes: 1000, exclude: vec!["**/*.py".into()] };
        let d = discover(root, &opts).unwrap();
        let paths: Vec<&str> = d.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["src/a.ts"]);
        assert_eq!(d.configs, vec!["package.json"]);
        assert_eq!(d.skipped, vec!["src/generated.ts", "src/lib.min.js"]);
    }

    #[test]
    fn rejects_missing_directory() {
        let err = discover(Path::new("definitely/not/here"), &DiscoverOptions::default()).unwrap_err();
        assert!(matches!(err, DiscoverError::NotADirectory(_)));
    }
}
