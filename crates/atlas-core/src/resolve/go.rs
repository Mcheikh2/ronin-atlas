//! Go import resolution: module paths come from `go.mod`; an import names a package directory and
//! resolves to the non-test files in it.

use super::{Layout, Resolution, dirname};

#[derive(Debug, Default)]
pub(super) struct GoModules {
    /// (module path, repo-relative directory of its go.mod)
    mods: Vec<(String, String)>,
}

impl GoModules {
    pub(super) fn load(configs: &[String], read: &dyn Fn(&str) -> Option<String>) -> GoModules {
        let mut mods = Vec::new();
        for rel in configs.iter().filter(|c| c.ends_with("go.mod")) {
            let Some(text) = read(rel) else { continue };
            let module = text
                .lines()
                .find_map(|l| l.trim().strip_prefix("module ").map(|m| m.trim().trim_matches('"').to_string()));
            if let Some(m) = module {
                mods.push((m, dirname(rel).to_string()));
            }
        }
        GoModules { mods }
    }
}

pub(super) fn resolve(layout: &Layout, spec: &str) -> Resolution {
    let best = layout
        .go
        .mods
        .iter()
        .filter(|(m, _)| spec == m || spec.starts_with(&format!("{m}/")))
        .max_by_key(|(m, _)| m.len());
    let Some((module, dir)) = best else {
        return Resolution::External(spec.to_string());
    };
    let rest = spec[module.len()..].trim_start_matches('/');
    let pkg_dir = match (dir.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_string(),
        (false, true) => dir.clone(),
        (false, false) => format!("{dir}/{rest}"),
    };
    let files: Vec<u32> = layout
        .files_in_dir(&pkg_dir)
        .iter()
        .copied()
        .filter(|&f| {
            let p = layout.path(f);
            p.ends_with(".go") && !p.ends_with("_test.go")
        })
        .collect();
    if files.is_empty() {
        Resolution::Unresolved(format!("no Go files indexed in {pkg_dir}"))
    } else {
        Resolution::Files(files)
    }
}
