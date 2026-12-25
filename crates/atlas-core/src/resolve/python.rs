//! Python import resolution.

use std::collections::HashSet;

use super::{Layout, Resolution, dirname, join};
use crate::lang::Lang;
use crate::model::Import;

/// Directories that act as import roots (`""` is the repository root).
#[derive(Debug, Default)]
pub(super) struct PyRoots {
    roots: Vec<String>,
}

impl PyRoots {
    pub(super) fn build(paths: &[String], langs: &[Lang], configs: &[String]) -> PyRoots {
        let py: Vec<&String> = paths.iter().zip(langs).filter(|(_, l)| **l == Lang::Python).map(|(p, _)| p).collect();
        let all: HashSet<&str> = py.iter().map(|p| p.as_str()).collect();
        let mut roots: Vec<String> = vec![String::new()];
        let push = |r: String, roots: &mut Vec<String>| {
            if !roots.contains(&r) {
                roots.push(r);
            }
        };
        for c in configs
            .iter()
            .filter(|c| c.ends_with("pyproject.toml") || c.ends_with("setup.py") || c.ends_with("setup.cfg"))
        {
            let d = dirname(c).to_string();
            let src = if d.is_empty() { "src".to_string() } else { format!("{d}/src") };
            push(d, &mut roots);
            push(src, &mut roots);
        }
        if py.iter().any(|p| p.starts_with("src/")) {
            push("src".into(), &mut roots);
        }
        // The parent of each top-level package (a chain of folders holding __init__.py).
        for p in &py {
            let mut dir = dirname(p);
            let mut top: Option<&str> = None;
            while !dir.is_empty() && all.contains(format!("{dir}/__init__.py").as_str()) {
                top = Some(dir);
                dir = dirname(dir);
            }
            if let Some(t) = top {
                push(dirname(t).to_string(), &mut roots);
            }
        }
        PyRoots { roots }
    }
}

/// `a.b` under `root` as `a/b.py`, `a/b.pyi` or `a/b/__init__.py`.
fn module_file(layout: &Layout, root: &str, dotted: &str) -> Option<u32> {
    let rel = dotted.replace('.', "/");
    let base = if root.is_empty() {
        rel
    } else if rel.is_empty() {
        root.to_string()
    } else {
        format!("{root}/{rel}")
    };
    for candidate in
        [format!("{base}.py"), format!("{base}.pyi"), format!("{base}/__init__.py"), format!("{base}/__init__.pyi")]
    {
        if let Some(id) = layout.file_id(&candidate) {
            return Some(id);
        }
    }
    None
}

fn package_init(layout: &Layout, dir: &str) -> Option<u32> {
    let base = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    layout.file_id(&format!("{base}__init__.py")).or_else(|| layout.file_id(&format!("{base}__init__.pyi")))
}

pub(super) fn resolve(layout: &Layout, from: u32, imp: &Import) -> Resolution {
    let mut files: Vec<u32> = Vec::new();
    let add = |id: u32, files: &mut Vec<u32>| {
        if !files.contains(&id) {
            files.push(id);
        }
    };

    if imp.level > 0 {
        let mut base = dirname(layout.path(from)).to_string();
        for _ in 1..imp.level {
            if base.is_empty() {
                return Resolution::Unresolved("relative import climbs above the repository root".into());
            }
            base = dirname(&base).to_string();
        }
        let module_dir =
            if imp.spec.is_empty() { Some(base.clone()) } else { join(&base, &imp.spec.replace('.', "/")) };
        let module =
            if imp.spec.is_empty() { package_init(layout, &base) } else { module_file(layout, &base, &imp.spec) };
        for b in &imp.bindings {
            let sub = module_dir.as_deref().and_then(|d| module_file(layout, d, &b.imported));
            match (sub, module) {
                (Some(s), _) => add(s, &mut files),
                (None, Some(m)) => add(m, &mut files),
                _ => {}
            }
        }
        // Nested rather than a let chain: written when the declared minimum Rust was 1.85, before let
        // chains (1.88).
        if let Some(m) = module {
            if imp.bindings.is_empty() || files.is_empty() {
                add(m, &mut files);
            }
        }
        return if files.is_empty() {
            Resolution::Unresolved(format!("no module {}{}", ".".repeat(imp.level as usize), imp.spec))
        } else {
            Resolution::Files(files)
        };
    }

    // Absolute: try each import root in order (repository root first).
    for root in &layout.py.roots {
        let Some(module) = module_file(layout, root, &imp.spec) else { continue };
        for b in &imp.bindings {
            let dotted = format!("{}.{}", imp.spec, b.imported);
            match module_file(layout, root, &dotted) {
                Some(sub) => add(sub, &mut files),
                None => add(module, &mut files),
            }
        }
        if files.is_empty() {
            add(module, &mut files);
        }
        return Resolution::Files(files);
    }
    let top = imp.spec.split('.').next().unwrap_or(&imp.spec);
    Resolution::External(top.to_string())
}
