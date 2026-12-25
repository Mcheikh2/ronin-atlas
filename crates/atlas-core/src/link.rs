//! Linking: resolves every import, binds imported names to symbols or modules, then resolves each
//! call site to a symbol. Tree-sitter has no types, so every symbol edge says how it was found:
//!
//! * `local` — a declaration in the same file (or `this`/`self` inside the same class or impl);
//! * `import` — through an import binding, a namespace, a re-export or a module path;
//! * `package` — another file of the same Go package, or a Rust impl of the same type elsewhere;
//! * `inferred` — only by a name that is unique in the repository. Shown, but never trusted for
//!   file-level dependencies.

use std::collections::{HashMap, HashSet};

use rayon::prelude::*;
use serde::Serialize;

use crate::lang::Lang;
use crate::model::{Call, CallKind, FileFacts, ImportKind, SymbolKind, flags};
use crate::resolve::{Layout, Resolution, dirname};

/// A symbol identified by (file index, position in that file's symbol list).
pub type SymRef = (u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Local,
    Import,
    Package,
    Inferred,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::Local => "local",
            Confidence::Import => "import",
            Confidence::Package => "package",
            Confidence::Inferred => "inferred",
        }
    }
}

/// A resolved reference from a symbol (or module-level code when `src_ord` is `None`) to a symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolEdge {
    pub src_file: u32,
    pub src_ord: Option<u32>,
    pub dst: SymRef,
    pub kind: CallKind,
    pub confidence: Confidence,
    pub count: u32,
}

/// A file-level dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdge {
    pub src: u32,
    pub dst: u32,
    /// Import statements behind the edge.
    pub imports: u32,
    /// Every import behind it is `import type` (erased at runtime).
    pub type_only: bool,
    /// No import behind it runs when the file loads: each one is erased or sits inside a function
    /// (Python). Such an edge counts for change impact but cannot close a runtime cycle.
    pub deferred: bool,
    /// Call sites resolved along it (local, import or package confidence).
    pub calls: u32,
}

pub struct Linked {
    /// Per file, per import: how it resolved.
    pub resolutions: Vec<Vec<Resolution>>,
    /// Per file, per import: gone at runtime (see `Layout::erased`).
    pub erased: Vec<Vec<bool>>,
    pub file_edges: Vec<FileEdge>,
    pub symbol_edges: Vec<SymbolEdge>,
    /// Symbols named by an import binding or a re-export somewhere.
    pub imported: HashSet<SymRef>,
}

#[derive(Debug, Clone)]
enum Bound {
    Symbol(SymRef),
    Module(Vec<u32>),
}

#[derive(Default)]
struct FileIndex {
    top: HashMap<String, Vec<u32>>,
    methods: HashMap<(String, String), Vec<u32>>,
}

#[derive(Default)]
struct Scope {
    bindings: HashMap<String, Bound>,
    wildcards: Vec<u32>,
}

/// Method names too common to link by name alone (they are mostly calls on built-in types).
const COMMON_METHODS: &[&str] = &[
    "get",
    "set",
    "has",
    "add",
    "delete",
    "remove",
    "clear",
    "map",
    "filter",
    "reduce",
    "forEach",
    "push",
    "pop",
    "shift",
    "unshift",
    "slice",
    "splice",
    "concat",
    "join",
    "split",
    "replace",
    "trim",
    "then",
    "catch",
    "finally",
    "call",
    "apply",
    "bind",
    "toString",
    "valueOf",
    "keys",
    "values",
    "entries",
    "find",
    "findIndex",
    "includes",
    "indexOf",
    "some",
    "every",
    "sort",
    "reverse",
    "fill",
    "from",
    "of",
    "next",
    "emit",
    "on",
    "off",
    "once",
    "send",
    "write",
    "read",
    "close",
    "open",
    "clone",
    "len",
    "iter",
    "into",
    "unwrap",
    "expect",
    "map_err",
    "ok",
    "err",
    "is_some",
    "is_none",
    "collect",
    "append",
    "extend",
    "update",
    "items",
    "format",
    "print",
    "log",
    "error",
    "warn",
    "info",
    "debug",
    "new",
    "default",
    "create",
    "parse",
    "insert",
    "contains",
    "copy",
    "items",
    "lower",
    "upper",
    "strip",
    "encode",
    "decode",
    "dispose",
    "destroy",
    "render",
    "init",
    "run",
    "start",
    "stop",
    "reset",
];

fn family(lang: Lang) -> u8 {
    match lang {
        Lang::TypeScript | Lang::Tsx | Lang::JavaScript => 0,
        Lang::Python => 1,
        Lang::Rust => 2,
        Lang::Go => 3,
    }
}

struct Linker<'a> {
    layout: &'a Layout,
    facts: &'a [&'a FileFacts],
    res: &'a [Vec<Resolution>],
    index: Vec<FileIndex>,
    global: HashMap<&'a str, Vec<SymRef>>,
    methods_by_container: HashMap<&'a str, Vec<SymRef>>,
}

impl<'a> Linker<'a> {
    fn new(layout: &'a Layout, facts: &'a [&'a FileFacts], res: &'a [Vec<Resolution>]) -> Linker<'a> {
        let mut index = Vec::with_capacity(facts.len());
        let mut global: HashMap<&'a str, Vec<SymRef>> = HashMap::new();
        let mut methods_by_container: HashMap<&'a str, Vec<SymRef>> = HashMap::new();
        for (fi, f) in facts.iter().enumerate() {
            let mut idx = FileIndex::default();
            for (si, s) in f.symbols.iter().enumerate() {
                let parent_is_module = s.parent.is_some_and(|p| f.symbols[p as usize].kind == SymbolKind::Module);
                if s.kind == SymbolKind::Method {
                    if let Some(c) = &s.container {
                        idx.methods.entry((c.clone(), s.name.clone())).or_default().push(si as u32);
                        methods_by_container.entry(c.as_str()).or_default().push((fi as u32, si as u32));
                    }
                } else if s.parent.is_none() || parent_is_module {
                    idx.top.entry(s.name.clone()).or_default().push(si as u32);
                }
                if (s.kind.is_callable() || s.kind.is_type() || s.kind == SymbolKind::Macro) && !s.has(flags::TEST) {
                    global.entry(s.name.as_str()).or_default().push((fi as u32, si as u32));
                }
            }
            index.push(idx);
        }
        Linker { layout, facts, res, index, global, methods_by_container }
    }

    fn top_symbol(&self, file: u32, name: &str) -> Option<SymRef> {
        self.index[file as usize].top.get(name).and_then(|v| v.first()).map(|&o| (file, o))
    }

    fn method(&self, file: u32, container: &str, name: &str) -> Option<SymRef> {
        self.index[file as usize]
            .methods
            .get(&(container.to_string(), name.to_string()))
            .and_then(|v| v.first())
            .map(|&o| (file, o))
    }

    /// A method of `container` declared in another file of the same language (Rust impls, Go methods).
    fn method_anywhere(&self, from: u32, container: &str, name: &str) -> Option<SymRef> {
        let fam = family(self.layout.lang(from));
        let found: Vec<SymRef> = self
            .methods_by_container
            .get(container)
            .into_iter()
            .flatten()
            .copied()
            .filter(|(f, o)| {
                family(self.layout.lang(*f)) == fam && self.facts[*f as usize].symbols[*o as usize].name == name
            })
            .collect();
        (found.len() == 1).then(|| found[0])
    }

    fn is_type(&self, s: SymRef) -> bool {
        self.facts[s.0 as usize].symbols[s.1 as usize].kind.is_type()
    }

    /// What `name` means when imported from `file`: its own declaration, an export alias, or a
    /// re-export followed up to six hops.
    fn export_of(&self, file: u32, name: &str, depth: u32) -> Option<Bound> {
        if depth > 6 {
            return None;
        }
        let f = self.facts[file as usize];
        if name == "default" {
            if let Some(i) = f.symbols.iter().position(|s| s.has(flags::DEFAULT_EXPORT)) {
                return Some(Bound::Symbol((file, i as u32)));
            }
            if let Some(a) = f.exports.iter().find(|e| e.exported == "default") {
                return self.top_symbol(file, &a.local).map(Bound::Symbol);
            }
        } else {
            if let Some(a) = f.exports.iter().find(|e| e.exported == name && e.local != name) {
                if let Some(s) = self.top_symbol(file, &a.local) {
                    return Some(Bound::Symbol(s));
                }
            }
            if let Some(s) = self.top_symbol(file, name) {
                return Some(Bound::Symbol(s));
            }
        }
        let python = f.lang == Lang::Python;
        for (k, imp) in f.imports.iter().enumerate() {
            if !(imp.reexport || (python && imp.kind == ImportKind::PythonFrom)) {
                continue;
            }
            let Resolution::Files(targets) = &self.res[file as usize][k] else { continue };
            if imp.namespace.as_deref() == Some(name) {
                return Some(Bound::Module(targets.clone()));
            }
            for b in imp.bindings.iter().filter(|b| b.local == name) {
                if python {
                    if let Some(&t) = targets.iter().find(|&&t| self.layout.is_module_named(t, &b.imported)) {
                        return Some(Bound::Module(vec![t]));
                    }
                }
                for &t in targets.iter().filter(|&&t| t != file) {
                    if let Some(x) = self.export_of(t, &b.imported, depth + 1) {
                        return Some(x);
                    }
                }
            }
            if imp.wildcard {
                for &t in targets.iter().filter(|&&t| t != file) {
                    if let Some(x) = self.export_of(t, name, depth + 1) {
                        return Some(x);
                    }
                }
            }
        }
        None
    }

    fn scope(&self, file: u32, imported: &mut Vec<SymRef>) -> Scope {
        let f = self.facts[file as usize];
        let mut scope = Scope::default();
        for (k, imp) in f.imports.iter().enumerate() {
            let Resolution::Files(targets) = &self.res[file as usize][k] else { continue };
            match imp.kind {
                ImportKind::Static | ImportKind::Dynamic | ImportKind::Require => {
                    if let Some(ns) = &imp.namespace {
                        if !imp.reexport {
                            scope.bindings.insert(ns.clone(), Bound::Module(targets.clone()));
                        }
                    }
                    for b in &imp.bindings {
                        let bound = targets.iter().find_map(|&t| self.export_of(t, &b.imported, 0));
                        if let Some(Bound::Symbol(s)) = &bound {
                            imported.push(*s);
                        }
                        if !imp.reexport {
                            if let Some(bd) = bound {
                                scope.bindings.insert(b.local.clone(), bd);
                            }
                        }
                    }
                }
                ImportKind::Python => {
                    if let Some(ns) = &imp.namespace {
                        scope.bindings.insert(ns.clone(), Bound::Module(targets.clone()));
                    }
                }
                ImportKind::PythonFrom => {
                    for b in &imp.bindings {
                        let bound = match targets.iter().find(|&&t| self.layout.is_module_named(t, &b.imported)) {
                            Some(&t) => Some(Bound::Module(vec![t])),
                            None => targets.iter().find_map(|&t| self.export_of(t, &b.imported, 0)),
                        };
                        if let Some(Bound::Symbol(s)) = &bound {
                            imported.push(*s);
                        }
                        if let Some(bd) = bound {
                            scope.bindings.insert(b.local.clone(), bd);
                        }
                    }
                    if imp.wildcard {
                        scope.wildcards.extend(targets.iter().copied());
                    }
                }
                ImportKind::RustUse => {
                    if imp.wildcard {
                        scope.wildcards.extend(targets.iter().copied().filter(|&t| t != file));
                        continue;
                    }
                    let Some(&t) = targets.first() else { continue };
                    for b in &imp.bindings {
                        let bound = if self.layout.is_module_named(t, &b.imported) {
                            Some(Bound::Module(vec![t]))
                        } else {
                            self.export_of(t, &b.imported, 0)
                        };
                        if let Some(Bound::Symbol(s)) = &bound {
                            imported.push(*s);
                        }
                        if let Some(bd) = bound {
                            scope.bindings.insert(b.local.clone(), bd);
                        }
                    }
                }
                ImportKind::RustMod => {
                    scope.bindings.insert(imp.spec.clone(), Bound::Module(targets.clone()));
                }
                ImportKind::RustPath => {}
                ImportKind::Go => {
                    if imp.wildcard {
                        scope.wildcards.extend(targets.iter().copied());
                    } else if let Some(ns) = &imp.namespace {
                        scope.bindings.insert(ns.clone(), Bound::Module(targets.clone()));
                    }
                }
            }
        }
        scope
    }

    fn local_symbol(&self, file: u32, name: &str, kind: CallKind) -> Option<SymRef> {
        let f = self.facts[file as usize];
        self.index[file as usize].top.get(name).and_then(|v| {
            v.iter()
                .copied()
                .find(|&o| {
                    let k = f.symbols[o as usize].kind;
                    if kind == CallKind::Macro {
                        k == SymbolKind::Macro
                    } else {
                        k != SymbolKind::Macro && k != SymbolKind::Module
                    }
                })
                .map(|o| (file, o))
        })
    }

    fn in_module(&self, files: &[u32], name: &str) -> Option<SymRef> {
        files.iter().find_map(|&t| match self.export_of(t, name, 0) {
            Some(Bound::Symbol(s)) => Some(s),
            _ => None,
        })
    }

    fn infer(&self, from: u32, name: &str, method_like: bool) -> Option<(SymRef, Confidence)> {
        if name.len() < 3 || (method_like && COMMON_METHODS.contains(&name)) {
            return None;
        }
        let fam = family(self.layout.lang(from));
        let candidates: Vec<SymRef> = self
            .global
            .get(name)
            .into_iter()
            .flatten()
            .copied()
            .filter(|(f, o)| {
                let k = self.facts[*f as usize].symbols[*o as usize].kind;
                *f != from && family(self.layout.lang(*f)) == fam && (k == SymbolKind::Method) == method_like
            })
            .collect();
        (candidates.len() == 1).then(|| (candidates[0], Confidence::Inferred))
    }

    fn resolve_call(&self, file: u32, call: &Call, scope: &Scope) -> Option<(SymRef, Confidence)> {
        let f = self.facts[file as usize];
        let lang = self.layout.lang(file);
        let name = call.name.as_str();
        let Some(q) = call.qualifier.as_deref() else {
            if let Some(s) = self.local_symbol(file, name, call.kind) {
                return Some((s, Confidence::Local));
            }
            if let Some(Bound::Symbol(s)) = scope.bindings.get(name) {
                return Some((*s, Confidence::Import));
            }
            if lang == Lang::Go {
                let dir = dirname(self.layout.path(file));
                for &g in self.layout.files_in_dir(dir) {
                    let same_pkg =
                        g != file && self.layout.lang(g) == Lang::Go && self.facts[g as usize].package == f.package;
                    if same_pkg {
                        if let Some(s) = self.top_symbol(g, name) {
                            return Some((s, Confidence::Package));
                        }
                    }
                }
            }
            for &t in &scope.wildcards {
                if let Some(Bound::Symbol(s)) = self.export_of(t, name, 0) {
                    return Some((s, Confidence::Import));
                }
            }
            return self.infer(file, name, false);
        };

        if matches!(q, "this" | "self" | "Self" | "cls") {
            let container = call.caller.and_then(|c| {
                let s = &f.symbols[c as usize];
                if s.kind.is_type() { Some(s.name.clone()) } else { s.container.clone() }
            });
            if let Some(cont) = container {
                if let Some(s) = self.method(file, &cont, name) {
                    return Some((s, Confidence::Local));
                }
                if let Some(s) = self.method_anywhere(file, &cont, name) {
                    return Some((s, Confidence::Package));
                }
            }
            return self.infer(file, name, true);
        }

        if let Some(b) = scope.bindings.get(q) {
            match b {
                Bound::Module(files) => {
                    if let Some(s) = self.in_module(files, name) {
                        return Some((s, Confidence::Import));
                    }
                }
                Bound::Symbol(t) if self.is_type(*t) => {
                    let tname = self.facts[t.0 as usize].symbols[t.1 as usize].name.clone();
                    if let Some(s) = self.method(t.0, &tname, name).or_else(|| self.method_anywhere(file, &tname, name))
                    {
                        return Some((s, Confidence::Import));
                    }
                }
                Bound::Symbol(_) => {}
            }
        }
        if self.local_symbol(file, q, CallKind::Call).is_some_and(|s| self.is_type(s)) {
            if let Some(s) = self.method(file, q, name) {
                return Some((s, Confidence::Local));
            }
            if let Some(s) = self.method_anywhere(file, q, name) {
                return Some((s, Confidence::Package));
            }
        }
        if lang == Lang::Rust && (q.contains("::") || matches!(q, "crate" | "super")) {
            if let Some(t) = self.layout.rust_module_file(file, q) {
                if let Some(s) = self.top_symbol(t, name) {
                    return Some((s, Confidence::Import));
                }
            }
            // `module::Type::method`
            if let Some((module, ty)) = q.rsplit_once("::") {
                if let Some(t) = self.layout.rust_module_file(file, module) {
                    if let Some(s) = self.method(t, ty, name).or_else(|| self.method_anywhere(file, ty, name)) {
                        return Some((s, Confidence::Import));
                    }
                }
            }
        }
        // `Type::method` / `Type.method` where Type was imported or lives elsewhere in the package.
        if q.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && !q.contains(['.', ':']) {
            if let Some(s) = self.method_anywhere(file, q, name) {
                return Some((s, Confidence::Package));
            }
        }
        self.infer(file, name, true)
    }
}

/// Resolves imports and calls for every file. `facts[i]` belongs to file `i` of `layout`.
pub fn link(layout: &Layout, facts: &[&FileFacts]) -> Linked {
    let resolutions: Vec<Vec<Resolution>> = (0..facts.len())
        .into_par_iter()
        .map(|i| facts[i].imports.iter().map(|imp| layout.resolve(i as u32, imp)).collect())
        .collect();
    let erased: Vec<Vec<bool>> = facts
        .iter()
        .enumerate()
        .map(|(i, f)| f.imports.iter().map(|imp| layout.erased(i as u32, imp)).collect())
        .collect();
    let linker = Linker::new(layout, facts, &resolutions);

    struct PerFile {
        edges: HashMap<(Option<u32>, SymRef, CallKind), (Confidence, u32)>,
        imported: Vec<SymRef>,
    }
    let per_file: Vec<PerFile> = (0..facts.len() as u32)
        .into_par_iter()
        .map(|file| {
            let mut imported = Vec::new();
            let scope = linker.scope(file, &mut imported);
            let mut edges: HashMap<(Option<u32>, SymRef, CallKind), (Confidence, u32)> = HashMap::new();
            for call in &facts[file as usize].calls {
                let Some((dst, conf)) = linker.resolve_call(file, call, &scope) else { continue };
                if dst.0 == file && Some(dst.1) == call.caller {
                    continue; // recursion
                }
                let e = edges.entry((call.caller, dst, call.kind)).or_insert((conf, 0));
                e.0 = e.0.min(conf);
                e.1 += 1;
            }
            PerFile { edges, imported }
        })
        .collect();

    let mut symbol_edges = Vec::new();
    let mut imported: HashSet<SymRef> = HashSet::new();
    let mut calls_between: HashMap<(u32, u32), u32> = HashMap::new();
    for (file, pf) in per_file.into_iter().enumerate() {
        let file = file as u32;
        imported.extend(pf.imported);
        for ((src_ord, dst, kind), (confidence, count)) in pf.edges {
            if dst.0 != file && confidence != Confidence::Inferred {
                *calls_between.entry((file, dst.0)).or_default() += count;
            }
            symbol_edges.push(SymbolEdge { src_file: file, src_ord, dst, kind, confidence, count });
        }
    }
    symbol_edges.sort_by_key(|e| (e.src_file, e.src_ord, e.dst, e.kind as u8));

    // File edges: from resolved imports; Go narrows a package import to the files actually used.
    let mut file_edges: HashMap<(u32, u32), FileEdge> = HashMap::new();
    for (file, f) in facts.iter().enumerate() {
        let file = file as u32;
        for (k, imp) in f.imports.iter().enumerate() {
            let Resolution::Files(targets) = &resolutions[file as usize][k] else { continue };
            let chosen: Vec<u32> = if imp.kind == ImportKind::Go {
                let used: Vec<u32> =
                    targets.iter().copied().filter(|t| calls_between.contains_key(&(file, *t))).collect();
                if used.is_empty() { targets.clone() } else { used }
            } else {
                targets.clone()
            };
            for t in chosen.into_iter().filter(|&t| t != file) {
                let e = file_edges.entry((file, t)).or_insert(FileEdge {
                    src: file,
                    dst: t,
                    imports: 0,
                    type_only: true,
                    deferred: true,
                    calls: 0,
                });
                e.imports += 1;
                e.type_only &= erased[file as usize][k];
                e.deferred &= erased[file as usize][k] || imp.deferred;
            }
        }
    }
    // Go: references between files of one package need no import statement.
    for &(src, dst) in calls_between.keys() {
        let same_package = layout.lang(src) == Lang::Go
            && layout.lang(dst) == Lang::Go
            && dirname(layout.path(dst)) == dirname(layout.path(src));
        if same_package {
            file_edges.entry((src, dst)).or_insert(FileEdge {
                src,
                dst,
                imports: 0,
                type_only: false,
                deferred: false,
                calls: 0,
            });
        }
    }
    for ((src, dst), n) in &calls_between {
        if let Some(e) = file_edges.get_mut(&(*src, *dst)) {
            e.calls = *n;
        }
    }
    let mut file_edges: Vec<FileEdge> = file_edges.into_values().collect();
    file_edges.sort_by_key(|e| (e.src, e.dst));

    Linked { resolutions, erased, file_edges, symbol_edges, imported }
}
