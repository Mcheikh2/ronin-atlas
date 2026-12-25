//! Finds the source files of a repository: respects `.gitignore`, skips dependency and build folders,
//! hidden folders, oversized and minified files, and remembers the build configuration files the
//! import resolvers need (tsconfig, package.json, Cargo.toml, go.mod, pyproject).

use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use ignore::overrides::{Override, OverrideBuilder};
use ignore::{DirEntry, WalkBuilder, WalkState};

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

/// The folder check and the exclude patterns, compiled.
fn overrides(root: &Path, opts: &DiscoverOptions) -> Result<Override, DiscoverError> {
    if !root.is_dir() {
        return Err(DiscoverError::NotADirectory(root.display().to_string()));
    }
    let mut overrides = OverrideBuilder::new(root);
    for pat in &opts.exclude {
        overrides.add(&format!("!{pat}")).map_err(|e| DiscoverError::BadPattern(pat.clone(), e.to_string()))?;
    }
    overrides.build().map_err(|e| DiscoverError::BadPattern(opts.exclude.join(","), e.to_string()))
}

/// Checks the options without walking: `root` must be a folder and every exclude pattern must
/// compile. The indexer calls this before it creates the index file, so a typo in `--exclude`
/// leaves nothing behind.
pub fn check_options(root: &Path, opts: &DiscoverOptions) -> Result<(), DiscoverError> {
    overrides(root, opts).map(|_| ())
}

/// Walks `root` and returns its code files sorted by path. The walk runs on several threads: on
/// Windows most of its time goes to opening each folder and probing it for ignore files, and a
/// repository such as Django has over 3,000 folders.
pub fn discover(root: &Path, opts: &DiscoverOptions) -> Result<Discovered, DiscoverError> {
    let overrides = overrides(root, opts)?;

    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let walker = WalkBuilder::new(root)
        .hidden(true)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(false)
        .require_git(false)
        .parents(false)
        .overrides(overrides)
        .threads(threads)
        .filter_entry(|e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            !(is_dir && e.depth() > 0 && EXCLUDED_DIRS.contains(&e.file_name().to_string_lossy().as_ref()))
        })
        .build_parallel();

    let found = Mutex::new(Discovered::default());
    walker.run(|| {
        let found = &found;
        Box::new(move |entry| {
            if let Ok(entry) = entry {
                classify(root, &entry, opts.max_file_bytes, found);
            }
            WalkState::Continue
        })
    });
    let mut out = found.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
    out.files.sort_by(|a, b| a.path.cmp(&b.path));
    out.configs.sort();
    out.skipped.sort();
    Ok(out)
}

/// Sorts one walked entry into code file, configuration file, skipped file or nothing.
fn classify(root: &Path, entry: &DirEntry, max_file_bytes: u64, found: &Mutex<Discovered>) {
    if !entry.file_type().is_some_and(|t| t.is_file()) {
        return;
    }
    let Some(rel) = relative(root, entry.path()) else { return };
    let name = entry.file_name().to_string_lossy();
    let is_config = CONFIG_FILES.contains(&name.as_ref());
    let lang = Lang::from_path(&rel);
    if !is_config && lang.is_none() {
        return;
    }
    let meta = match lang {
        Some(_) => entry.metadata().ok(),
        None => None,
    };
    let mut out = found.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if is_config {
        out.configs.push(rel.clone());
    }
    let (Some(lang), Some(meta)) = (lang, meta) else { return };
    if meta.len() > max_file_bytes || is_minified_name(&name) {
        out.skipped.push(rel);
        return;
    }
    let mtime_ns =
        meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as i64).unwrap_or(0);
    out.files.push(SourceFile { path: rel, lang, size: meta.len(), mtime_ns });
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
        let err = check_options(Path::new("definitely/not/here"), &DiscoverOptions::default()).unwrap_err();
        assert!(matches!(err, DiscoverError::NotADirectory(_)));
    }

    #[test]
    fn checks_exclude_patterns_without_walking() {
        let dir = tempfile::tempdir().unwrap();
        let ok = DiscoverOptions { exclude: vec!["**/*.py".into(), "docs/".into()], ..DiscoverOptions::default() };
        assert!(check_options(dir.path(), &ok).is_ok());
        let bad = DiscoverOptions { exclude: vec!["a[".into()], ..DiscoverOptions::default() };
        let err = check_options(dir.path(), &bad).unwrap_err();
        assert!(matches!(&err, DiscoverError::BadPattern(p, _) if p == "a["), "{err}");
    }
}
