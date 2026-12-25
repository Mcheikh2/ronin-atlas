//! Import resolution: turns the module specifier of each import into indexed files, an external
//! dependency, an asset, or an explicit "unresolved" with a reason. Nothing is dropped silently.
//!
//! Each language has its own rules:
//! * ECMAScript — relative paths with extension and index probing, `tsconfig`/`jsconfig` `paths` and
//!   `baseUrl` (with relative `extends`), workspace packages by `package.json` name.
//! * Python — packages under the repository root, `src/` layouts and project folders; relative levels.
//! * Rust — the module tree walked from each crate root through `mod` declarations; `crate::`, `self::`,
//!   `super::`, child modules and workspace crates by name.
//! * Go — module paths from `go.mod`; an import resolves to the files of the package directory.

mod ecma;
mod go;
pub mod jsonc;
mod python;
mod rust;

use std::collections::HashMap;
use std::path::Path;

use crate::lang::Lang;
use crate::model::{FileFacts, Import, ImportKind};

/// The outcome of resolving one import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// Indexed files (one for most languages; a Go package resolves to all of its files).
    Files(Vec<u32>),
    /// A dependency outside the repository: npm package, Python distribution, crate, Go module, stdlib.
    External(String),
    /// A non-code file such as a stylesheet, an image or JSON.
    Asset,
    /// It looked local but no indexed file matched.
    Unresolved(String),
}

impl Resolution {
    pub fn status(&self) -> &'static str {
        match self {
            Resolution::Files(_) => "file",
            Resolution::External(_) => "external",
            Resolution::Asset => "asset",
            Resolution::Unresolved(_) => "unresolved",
        }
    }
}

/// What the resolvers know about the repository: its files, directories and build configuration.
pub struct Layout {
    paths: Vec<String>,
    langs: Vec<Lang>,
    by_path: HashMap<String, u32>,
    dir_files: HashMap<String, Vec<u32>>,
    ts: ecma::TsConfigs,
    packages: ecma::Packages,
    py: python::PyRoots,
    rust: rust::RustLayout,
    go: go::GoModules,
}

impl Layout {
    /// `files[i]` is file `i` (path, language and facts); `configs` are repo-relative config paths
    /// found by discovery, read from `root`.
    pub fn build(root: &Path, files: &[(&str, Lang, &FileFacts)], configs: &[String]) -> Layout {
        let paths: Vec<String> = files.iter().map(|f| f.0.to_string()).collect();
        let langs: Vec<Lang> = files.iter().map(|f| f.1).collect();
        let by_path: HashMap<String, u32> = paths.iter().enumerate().map(|(i, p)| (p.clone(), i as u32)).collect();
        let mut dir_files: HashMap<String, Vec<u32>> = HashMap::new();
        for (i, p) in paths.iter().enumerate() {
            dir_files.entry(dirname(p).to_string()).or_default().push(i as u32);
        }
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).ok();
        let ts = ecma::TsConfigs::load(configs, &read);
        let packages = ecma::Packages::load(configs, &read);
        let py = python::PyRoots::build(&paths, &langs, configs);
        let go = go::GoModules::load(configs, &read);
        let mut layout = Layout {
            paths,
            langs,
            by_path,
            dir_files,
            ts,
            packages,
            py,
            rust: rust::RustLayout::default(),
            go,
        };
        layout.rust = rust::RustLayout::build(&layout, files, configs, &read);
        layout
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn path(&self, id: u32) -> &str {
        &self.paths[id as usize]
    }

    pub fn lang(&self, id: u32) -> Lang {
        self.langs[id as usize]
    }

    pub fn file_id(&self, path: &str) -> Option<u32> {
        self.by_path.get(path).copied()
    }

    /// Files directly inside a directory (repo-relative, `""` for the root).
    pub fn files_in_dir(&self, dir: &str) -> &[u32] {
        self.dir_files.get(dir).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Resolves one import of file `from`.
    pub fn resolve(&self, from: u32, imp: &Import) -> Resolution {
        match imp.kind {
            ImportKind::Static | ImportKind::Dynamic | ImportKind::Require => ecma::resolve(self, from, &imp.spec),
            ImportKind::Python | ImportKind::PythonFrom => python::resolve(self, from, imp),
            ImportKind::RustUse | ImportKind::RustMod | ImportKind::RustPath => rust::resolve(self, from, imp),
            ImportKind::Go => go::resolve(self, &imp.spec),
        }
    }

    /// Is this import of file `from` gone at runtime? `import type`, and in TypeScript an import
    /// whose bindings are used only as types (or not at all), unless the tsconfig keeps imports.
    pub fn erased(&self, from: u32, imp: &Import) -> bool {
        imp.type_only || (imp.elided && !self.ts.keeps_imports(dirname(self.path(from))))
    }

    /// For a Rust qualifier such as `crate::store` or `super::graph`, the module file it names.
    pub fn rust_module_file(&self, from: u32, path: &str) -> Option<u32> {
        rust::module_file_for_path(self, from, path)
    }

    /// Is `file` the module named `name` itself (`name.rs`, `name/mod.rs`, `name.py`, `name/__init__.py`,
    /// `name.ts`, `name/index.ts`)? Used to tell "import a module" from "import a name from a module".
    pub fn is_module_named(&self, file: u32, name: &str) -> bool {
        let p = self.path(file);
        let base = basename(p);
        let stem = base.split('.').next().unwrap_or(base);
        if stem == name {
            return true;
        }
        matches!(stem, "mod" | "__init__" | "index") && basename(dirname(p)) == name
    }
}

/// `a/b/c.ts` → `a/b`; `c.ts` → `""`.
pub fn dirname(path: &str) -> &str {
    path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

/// `a/b/c.ts` → `c.ts`.
pub fn basename(path: &str) -> &str {
    path.rsplit_once('/').map(|(_, b)| b).unwrap_or(path)
}

/// Joins a relative path onto a directory, folding `.` and `..`. `None` if it climbs above the root.
pub fn join(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::{basename, dirname, join};

    #[test]
    fn path_helpers() {
        assert_eq!(dirname("a/b/c.ts"), "a/b");
        assert_eq!(dirname("c.ts"), "");
        assert_eq!(basename("a/b/c.ts"), "c.ts");
        assert_eq!(join("a/b", "../c/./d").as_deref(), Some("a/c/d"));
        assert_eq!(join("", "x/y").as_deref(), Some("x/y"));
        assert_eq!(join("a", "../../x"), None);
    }
}
