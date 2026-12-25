//! Rust module resolution: each crate root (`src/lib.rs`, `src/main.rs`, `src/bin/*`, `tests/*`,
//! `examples/*`, `benches/*`, `build.rs`) starts a module tree that is walked through `mod`
//! declarations. Files no tree reaches get a module path inferred from their location under `src/`.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{Layout, Resolution, basename, dirname};
use crate::lang::Lang;
use crate::model::{FileFacts, Import, ImportKind, SymbolKind};

#[derive(Debug, Default)]
pub(super) struct RustLayout {
    /// Crate name (`-` written as `_`) → module tree of its library (or binary) root.
    crates: HashMap<String, u32>,
    /// File → (module tree, module path).
    file_module: HashMap<u32, (u32, Vec<String>)>,
    /// (module tree, `a::b`) → file. The tree root is stored under the empty path.
    modules: HashMap<(u32, String), u32>,
    roots: HashSet<u32>,
}

/// `[package] name = "..."` from a Cargo.toml.
fn package_name(toml: &str) -> Option<String> {
    let mut in_package = false;
    for line in toml.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_package = l == "[package]";
            continue;
        }
        if in_package {
            if let Some(rest) = l.strip_prefix("name") {
                let v = rest.trim_start().strip_prefix('=')?.trim().trim_matches('"').trim_matches('\'');
                return Some(v.to_string());
            }
        }
    }
    None
}

fn is_root(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    matches!(
        parts.as_slice(),
        ["src", "lib.rs"]
            | ["src", "main.rs"]
            | ["build.rs"]
            | ["src", "bin", _]
            | ["src", "bin", _, "main.rs"]
            | ["tests" | "examples" | "benches", _]
            | ["tests" | "examples" | "benches", _, "main.rs"]
    )
}

/// The folder in which `mod x;` declared by `file` looks for `x.rs` / `x/mod.rs`.
fn module_dir(path: &str, is_root: bool) -> String {
    let dir = dirname(path);
    let base = basename(path);
    if is_root || base == "mod.rs" {
        dir.to_string()
    } else {
        let stem = base.strip_suffix(".rs").unwrap_or(base);
        if dir.is_empty() { stem.to_string() } else { format!("{dir}/{stem}") }
    }
}

fn child_file(layout: &Layout, dir: &str, scope: &[String], name: &str) -> Option<u32> {
    let mut base = dir.to_string();
    for s in scope {
        base = if base.is_empty() { s.clone() } else { format!("{base}/{s}") };
    }
    let prefix = if base.is_empty() { String::new() } else { format!("{base}/") };
    layout.file_id(&format!("{prefix}{name}.rs")).or_else(|| layout.file_id(&format!("{prefix}{name}/mod.rs")))
}

impl RustLayout {
    pub(super) fn build(
        layout: &Layout,
        files: &[(&str, Lang, &FileFacts)],
        configs: &[String],
        read: &dyn Fn(&str) -> Option<String>,
    ) -> RustLayout {
        let mut r = RustLayout::default();
        let cargo: Vec<(String, Option<String>)> = configs
            .iter()
            .filter(|c| c.ends_with("Cargo.toml"))
            .map(|c| (dirname(c).to_string(), read(c).and_then(|t| package_name(&t)).map(|n| n.replace('-', "_"))))
            .collect();
        let crate_of = |path: &str| -> Option<usize> {
            cargo
                .iter()
                .enumerate()
                .filter(|(_, (d, _))| d.is_empty() || path.starts_with(&format!("{d}/")))
                .max_by_key(|(_, (d, _))| d.len())
                .map(|(i, _)| i)
        };
        let rel_in = |path: &str, crate_idx: usize| -> String {
            let d = &cargo[crate_idx].0;
            if d.is_empty() { path.to_string() } else { path[d.len() + 1..].to_string() }
        };

        let rust_files: Vec<u32> =
            files.iter().enumerate().filter(|(_, f)| f.1 == Lang::Rust).map(|(i, _)| i as u32).collect();
        let mut next_tree = 0u32;
        let mut queue: VecDeque<(u32, u32, Vec<String>)> = VecDeque::new();
        let mut lib_trees: HashMap<usize, (u32, bool)> = HashMap::new();
        for &f in &rust_files {
            let path = files[f as usize].0;
            let c = crate_of(path);
            let root = match c {
                Some(ci) => is_root(&rel_in(path, ci)),
                None => true,
            };
            if !root {
                continue;
            }
            let tree = next_tree;
            next_tree += 1;
            r.roots.insert(f);
            r.file_module.insert(f, (tree, Vec::new()));
            r.modules.insert((tree, String::new()), f);
            queue.push_back((f, tree, Vec::new()));
            if let Some(ci) = c {
                let rel = rel_in(path, ci);
                let is_lib = rel == "src/lib.rs";
                if is_lib || (rel == "src/main.rs" && !lib_trees.get(&ci).is_some_and(|(_, lib)| *lib)) {
                    lib_trees.insert(ci, (tree, is_lib));
                }
            }
        }
        for (ci, (tree, _)) in &lib_trees {
            if let Some(name) = &cargo[*ci].1 {
                r.crates.insert(name.clone(), *tree);
            }
        }

        while let Some((f, tree, path)) = queue.pop_front() {
            let (fpath, _, facts) = files[f as usize];
            let dir = module_dir(fpath, r.roots.contains(&f));
            // Inline modules declared in this file.
            for s in &facts.symbols {
                if s.kind == SymbolKind::Module {
                    let mut chain = vec![s.name.clone()];
                    let mut p = s.parent;
                    while let Some(pi) = p {
                        let ps = &facts.symbols[pi as usize];
                        if ps.kind == SymbolKind::Module {
                            chain.push(ps.name.clone());
                        }
                        p = ps.parent;
                    }
                    chain.reverse();
                    let mut full = path.clone();
                    full.extend(chain);
                    r.modules.entry((tree, full.join("::"))).or_insert(f);
                }
            }
            for imp in facts.imports.iter().filter(|i| i.kind == ImportKind::RustMod) {
                let Some(child) = child_file(layout, &dir, &imp.scope, &imp.spec) else { continue };
                if r.file_module.contains_key(&child) {
                    continue;
                }
                let mut child_path = path.clone();
                child_path.extend(imp.scope.iter().cloned());
                child_path.push(imp.spec.clone());
                r.modules.insert((tree, child_path.join("::")), child);
                r.file_module.insert(child, (tree, child_path.clone()));
                queue.push_back((child, tree, child_path));
            }
        }

        // Files no tree reached: infer `crate::a::b` from `src/a/b.rs`.
        for &f in &rust_files {
            if r.file_module.contains_key(&f) {
                continue;
            }
            let path = files[f as usize].0;
            let Some(ci) = crate_of(path) else { continue };
            let Some((tree, _)) = lib_trees.get(&ci) else { continue };
            let rel = rel_in(path, ci);
            let Some(inner) = rel.strip_prefix("src/") else { continue };
            let inner = inner.strip_suffix("/mod.rs").or_else(|| inner.strip_suffix(".rs")).unwrap_or(inner);
            let segs: Vec<String> = inner.split('/').map(str::to_string).collect();
            r.modules.entry((*tree, segs.join("::"))).or_insert(f);
            r.file_module.insert(f, (*tree, segs));
        }
        r
    }
}

/// Walks a `::` path from file `from` (inside inline modules `scope`). Returns the deepest module
/// file reached and whether every segment was a module.
fn walk_path(layout: &Layout, from: u32, scope: &[String], path: &str) -> Result<(u32, bool), Resolution> {
    let r = &layout.rust;
    let segs: Vec<&str> = path.split("::").filter(|s| !s.is_empty()).collect();
    let Some(first) = segs.first() else { return Err(Resolution::Unresolved("empty path".into())) };
    let Some((tree, modpath)) = r.file_module.get(&from) else {
        return Err(Resolution::Unresolved("file is not part of a known module tree".into()));
    };
    let mut tree = *tree;
    let mut cur: Vec<String> = modpath.clone();
    cur.extend(scope.iter().cloned());
    let mut i = 0;
    match *first {
        "crate" | "$crate" => {
            cur.clear();
            i = 1;
        }
        "self" => i = 1,
        "super" => {
            while i < segs.len() && segs[i] == "super" {
                if cur.pop().is_none() {
                    return Err(Resolution::Unresolved("super:: above the crate root".into()));
                }
                i += 1;
            }
        }
        name => {
            let mut child = cur.clone();
            child.push(name.to_string());
            if !r.modules.contains_key(&(tree, child.join("::"))) {
                match r.crates.get(name) {
                    Some(t) => {
                        tree = *t;
                        cur.clear();
                        i = 1;
                    }
                    None => return Err(Resolution::External(name.to_string())),
                }
            }
        }
    }
    while i < segs.len() {
        let mut next = cur.clone();
        next.push(segs[i].to_string());
        if r.modules.contains_key(&(tree, next.join("::"))) {
            cur = next;
            i += 1;
        } else {
            break;
        }
    }
    // Inline modules have no file of their own: fall back to the closest enclosing module file.
    loop {
        if let Some(&f) = r.modules.get(&(tree, cur.join("::"))) {
            return Ok((f, i == segs.len()));
        }
        if cur.pop().is_none() {
            return Err(Resolution::Unresolved(format!("no module file for {path}")));
        }
    }
}

pub(super) fn resolve(layout: &Layout, from: u32, imp: &Import) -> Resolution {
    if imp.kind == ImportKind::RustMod {
        let path = layout.path(from);
        let dir = module_dir(path, layout.rust.roots.contains(&from));
        return match child_file(layout, &dir, &imp.scope, &imp.spec) {
            Some(f) => Resolution::Files(vec![f]),
            None => Resolution::Unresolved(format!("no {}.rs or {}/mod.rs next to {path}", imp.spec, imp.spec)),
        };
    }
    match walk_path(layout, from, &imp.scope, &imp.spec) {
        Ok((f, _)) => Resolution::Files(vec![f]),
        Err(r) => r,
    }
}

pub(super) fn module_file_for_path(layout: &Layout, from: u32, path: &str) -> Option<u32> {
    match walk_path(layout, from, &[], path) {
        Ok((f, true)) => Some(f),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{is_root, module_dir, package_name};

    #[test]
    fn cargo_names_and_roots() {
        assert_eq!(
            package_name("[package]\nname = \"atlas-core\"\nversion = \"0.1\"\n").as_deref(),
            Some("atlas-core")
        );
        assert_eq!(package_name("[workspace]\nmembers = []\n"), None);
        assert!(is_root("src/lib.rs") && is_root("src/bin/tool.rs") && is_root("tests/e2e.rs"));
        assert!(!is_root("src/graph.rs") && !is_root("src/a/mod.rs"));
        assert_eq!(module_dir("src/lib.rs", true), "src");
        assert_eq!(module_dir("src/a/mod.rs", false), "src/a");
        assert_eq!(module_dir("src/a.rs", false), "src/a");
    }
}
