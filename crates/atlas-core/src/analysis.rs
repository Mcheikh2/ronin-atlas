//! Whole-repository analyses over the linked graphs: dependency cycles, dead-code candidates,
//! orphan files and fan-in/fan-out.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::extract::is_test_path;
use crate::graph::{DiGraph, Sccs};
use crate::lang::Lang;
use crate::link::{Linked, SymRef};
use crate::model::{FileFacts, SymbolKind, flags};
use crate::resolve::{Layout, basename};

/// A strongly connected component of the file graph with more than one file.
#[derive(Debug, Clone, Serialize)]
pub struct Cycle {
    pub id: u32,
    /// Computed without `import type` edges (`true`) or with them (`false`).
    pub runtime: bool,
    pub files: Vec<u32>,
    /// One shortest loop through the component, in import order; the last file imports the first.
    pub sample: Vec<u32>,
    /// Edges inside the component.
    pub edges: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeadConfidence {
    /// Not exported and not referenced anywhere: nothing outside the file can reach it.
    High,
    /// Exported (or a method) yet unreferenced in this repository: callers may live elsewhere.
    Medium,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeadSymbol {
    pub file: u32,
    pub ord: u32,
    pub confidence: DeadConfidence,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrphanFile {
    pub file: u32,
    pub reason: &'static str,
}

pub struct Analysis {
    pub cycles: Vec<Cycle>,
    /// Per file: id of its runtime cycle, if any.
    pub cycle_runtime: Vec<Option<u32>>,
    /// Per file: id of its cycle when type-only and deferred imports count, if any.
    pub cycle_all: Vec<Option<u32>>,
    pub fan_in: Vec<u32>,
    pub fan_out: Vec<u32>,
    pub dead: Vec<DeadSymbol>,
    pub orphans: Vec<OrphanFile>,
}

/// The import graph. `all_imports: false` keeps only the edges that run when a file loads (no
/// type-only imports, no imports inside Python functions): the graph of runtime cycles.
fn file_graph(n: usize, linked: &Linked, all_imports: bool) -> DiGraph {
    let mut g = DiGraph::new(n);
    for e in &linked.file_edges {
        if all_imports || !e.deferred {
            g.add_edge(e.src, e.dst);
        }
    }
    g.finish();
    g
}

/// One `Cycle` per strongly connected component of more than one file. A component already listed
/// in `known` (the same files as a runtime cycle) is not listed twice: its files point at that id.
fn cycles_of(
    g: &DiGraph,
    sccs: &Sccs,
    runtime: bool,
    next_id: &mut u32,
    per_file: &mut [Option<u32>],
    known: &HashMap<Vec<u32>, u32>,
) -> Vec<Cycle> {
    let mut out = Vec::new();
    for (_, members) in sccs.cycles() {
        let mut key = members.clone();
        key.sort_unstable();
        if let Some(&id) = known.get(&key) {
            for &m in members {
                per_file[m as usize] = Some(id);
            }
            continue;
        }
        let id = *next_id;
        *next_id += 1;
        let set: HashSet<u32> = members.iter().copied().collect();
        let edges = members.iter().map(|&m| g.successors(m).iter().filter(|s| set.contains(s)).count()).sum();
        // The shortest loop among (up to) the first 64 members.
        let mut best: Option<Vec<u32>> = None;
        for &m in members.iter().take(64) {
            if let Some(c) = g.shortest_cycle(m, sccs) {
                if best.as_ref().is_none_or(|b| c.len() < b.len()) {
                    best = Some(c);
                }
                if best.as_ref().is_some_and(|b| b.len() == 2) {
                    break;
                }
            }
        }
        for &m in members {
            per_file[m as usize] = Some(id);
        }
        out.push(Cycle { id, runtime, files: members.clone(), sample: best.unwrap_or_default(), edges });
    }
    out.sort_by(|a, b| b.files.len().cmp(&a.files.len()).then(a.files.cmp(&b.files)));
    out
}

/// Is this file an entry point by convention, so that nothing importing it is expected?
fn is_entry_file(path: &str) -> bool {
    let base = basename(path);
    let stem = base.split('.').next().unwrap_or(base);
    matches!(
        stem,
        "main"
            | "index"
            | "app"
            | "App"
            | "cli"
            | "server"
            | "setup"
            | "manage"
            | "wsgi"
            | "asgi"
            | "__main__"
            | "__init__"
            | "conftest"
            | "build"
            | "lib"
            | "mod"
            | "worker"
            | "sw"
            | "serviceWorker"
    ) || base.contains("config")
        || base.ends_with(".d.ts")
        || base.contains(".stories.")
}

pub fn analyse(layout: &Layout, facts: &[&FileFacts], linked: &Linked) -> Analysis {
    let n = facts.len();
    let runtime = file_graph(n, linked, false);
    let all = file_graph(n, linked, true);
    let mut next_id = 0;
    let mut cycle_runtime = vec![None; n];
    let mut cycle_all = vec![None; n];
    let mut cycles =
        cycles_of(&runtime, &runtime.tarjan_scc(), true, &mut next_id, &mut cycle_runtime, &HashMap::new());
    // With type-only and deferred imports counted, list only the tangles that differ from a runtime cycle.
    let known: HashMap<Vec<u32>, u32> = cycles
        .iter()
        .map(|c| {
            let mut k = c.files.clone();
            k.sort_unstable();
            (k, c.id)
        })
        .collect();
    cycles.extend(cycles_of(&all, &all.tarjan_scc(), false, &mut next_id, &mut cycle_all, &known));

    let mut fan_in = vec![0u32; n];
    let mut fan_out = vec![0u32; n];
    for e in &linked.file_edges {
        fan_in[e.dst as usize] += 1;
        fan_out[e.src as usize] += 1;
    }

    let dead = dead_symbols(layout, facts, linked);
    let mut orphans = Vec::new();
    for (i, f) in facts.iter().enumerate() {
        let path = layout.path(i as u32);
        if fan_in[i] > 0 || is_test_path(path, f.lang) {
            continue;
        }
        match f.lang {
            Lang::Rust => {
                if !is_rust_root(path) {
                    orphans.push(OrphanFile {
                        file: i as u32,
                        reason: "no mod declaration reaches it: it is not compiled",
                    });
                }
            }
            Lang::TypeScript | Lang::Tsx | Lang::JavaScript | Lang::Python => {
                if !is_entry_file(path) {
                    orphans.push(OrphanFile {
                        file: i as u32,
                        reason: "no file imports it and it is not a conventional entry point",
                    });
                }
            }
            Lang::Go => {}
        }
    }
    Analysis { cycles, cycle_runtime, cycle_all, fan_in, fan_out, dead, orphans }
}

fn is_rust_root(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let k = parts.len();
    let tail = |n: usize| parts[k.saturating_sub(n)..].join("/");
    tail(2) == "src/lib.rs"
        || tail(2) == "src/main.rs"
        || parts.last() == Some(&"build.rs")
        || (k >= 3 && parts[k - 3] == "src" && parts[k - 2] == "bin")
        || (k >= 4 && parts[k - 4] == "src" && parts[k - 3] == "bin" && parts[k - 1] == "main.rs")
        || (k >= 2 && matches!(parts[k - 2], "tests" | "examples" | "benches"))
}

/// Symbols with no resolved reference, no import binding and no use of their name anywhere outside
/// their own body. Tests, entry points, decorated functions, trait implementations, default exports,
/// methods of object literals, ambient declarations (`declare global`, `.d.ts` files) and the public
/// API of entry files (`lib.rs`, `index.ts`, `__init__.py`) are exempt.
fn dead_symbols(layout: &Layout, facts: &[&FileFacts], linked: &Linked) -> Vec<DeadSymbol> {
    let mut referenced: HashSet<SymRef> = linked.imported.clone();
    for e in &linked.symbol_edges {
        let self_edge = e.dst.0 == e.src_file && e.src_ord == Some(e.dst.1);
        if !self_edge {
            referenced.insert(e.dst);
        }
    }
    let mut users: HashMap<&str, Vec<(u32, Option<u32>)>> = HashMap::new();
    for (fi, f) in facts.iter().enumerate() {
        for (caller, name) in &f.refs {
            users.entry(name.as_str()).or_default().push((fi as u32, *caller));
        }
    }
    let exempt = flags::TEST
        | flags::ENTRY
        | flags::DECORATED
        | flags::TRAIT_IMPL
        | flags::DEFAULT_EXPORT
        | flags::AMBIENT
        | flags::OBJECT_MEMBER;
    let mut out = Vec::new();
    for (fi, f) in facts.iter().enumerate() {
        let fi = fi as u32;
        let path = layout.path(fi);
        // Declaration files describe code that lives elsewhere; nothing in them runs.
        if [".d.ts", ".d.mts", ".d.cts"].iter().any(|ext| path.ends_with(ext)) {
            continue;
        }
        let api_file = match f.lang {
            Lang::Rust => is_rust_root(path),
            Lang::Go => false,
            _ => is_entry_file(path),
        };
        for (si, s) in f.symbols.iter().enumerate() {
            let si = si as u32;
            if s.kind == SymbolKind::Module || s.flags & exempt != 0 || referenced.contains(&(fi, si)) {
                continue;
            }
            if api_file && s.exported && s.parent.is_none() {
                continue;
            }
            if s.name == "default" || s.name.starts_with("__") {
                continue;
            }
            let inside_itself = |caller: Option<u32>| {
                let mut c = caller;
                while let Some(ci) = c {
                    if ci == si {
                        return true;
                    }
                    c = f.symbols[ci as usize].parent;
                }
                false
            };
            let used_by_name = users
                .get(s.name.as_str())
                .is_some_and(|list| list.iter().any(|&(g, caller)| g != fi || !inside_itself(caller)));
            if used_by_name {
                continue;
            }
            let static_dispatch = matches!(f.lang, Lang::Rust | Lang::Go);
            let (confidence, reason) = if s.kind == SymbolKind::Method && !(static_dispatch && !s.exported) {
                (DeadConfidence::Medium, "method never referenced by name; dynamic dispatch cannot be ruled out")
            } else if s.exported {
                (DeadConfidence::Medium, "exported but never referenced in this repository")
            } else {
                (DeadConfidence::High, "not exported and never referenced")
            };
            out.push(DeadSymbol { file: fi, ord: si, confidence, reason });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{is_entry_file, is_rust_root};

    #[test]
    fn conventions() {
        assert!(is_entry_file("src/index.ts") && is_entry_file("vite.config.ts") && is_entry_file("pkg/__main__.py"));
        assert!(!is_entry_file("src/utils/strings.ts"));
        assert!(is_rust_root("crates/a/src/lib.rs") && is_rust_root("src/bin/tool.rs") && is_rust_root("tests/e2e.rs"));
        assert!(!is_rust_root("src/graph.rs"));
    }
}
