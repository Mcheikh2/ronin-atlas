//! Tree-sitter extraction. One iterative pass over a file's syntax tree collects its symbols, imports,
//! call sites, identifier references, branch counts, nesting depth and code lines.
//!
//! The walk never recurses (deeply nested expressions in generated code would overflow the stack); it
//! keeps an explicit stack of frames, popped when the cursor leaves the node that pushed them.

mod ecma;
mod go;
mod python;
mod rust_lang;

use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Parser};

use crate::lang::Lang;
use crate::model::{Call, CallKind, FileFacts, Symbol, SymbolKind};

/// Why a file could not be extracted.
#[derive(Debug, thiserror::Error)]
pub enum ExtractError {
    #[error("the {0:?} grammar could not be loaded: {1}")]
    Grammar(Lang, String),
    #[error("tree-sitter returned no tree")]
    NoTree,
}

/// Holds one parser per language. Parsers are not shareable between threads: make one per thread.
#[derive(Default)]
pub struct Extractor {
    parsers: HashMap<Lang, Parser>,
}

impl Extractor {
    pub fn new() -> Extractor {
        Extractor::default()
    }

    /// Parses `src` and extracts its facts. `path` is repo-relative and only used for conventions
    /// (test files, `main.rs`, `__init__.py`).
    pub fn extract(&mut self, lang: Lang, path: &str, src: &str) -> Result<FileFacts, ExtractError> {
        let parser = match self.parsers.entry(lang) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                let mut p = Parser::new();
                p.set_language(&lang.grammar()).map_err(|e| ExtractError::Grammar(lang, e.to_string()))?;
                v.insert(p)
            }
        };
        let tree = parser.parse(src, None).ok_or(ExtractError::NoTree)?;
        let mut walker = Walker::new(lang, path, src);
        match lang {
            Lang::TypeScript | Lang::Tsx | Lang::JavaScript => walker.walk(tree.root_node(), &ecma::Ecma),
            Lang::Python => walker.walk(tree.root_node(), &python::Python),
            Lang::Rust => walker.walk(tree.root_node(), &rust_lang::RustRules),
            Lang::Go => walker.walk(tree.root_node(), &go::Go),
        }
        Ok(walker.finish())
    }
}

/// Is this path a test file by the usual conventions of its language?
pub fn is_test_path(path: &str, lang: Lang) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    let in_dir = |d: &str| lower.starts_with(&format!("{d}/")) || lower.contains(&format!("/{d}/"));
    match lang {
        Lang::TypeScript | Lang::Tsx | Lang::JavaScript => {
            file.contains(".test.")
                || file.contains(".spec.")
                || in_dir("__tests__")
                || in_dir("test")
                || in_dir("tests")
        }
        Lang::Python => {
            file.starts_with("test_")
                || file.ends_with("_test.py")
                || file == "conftest.py"
                || in_dir("tests")
                || in_dir("test")
        }
        Lang::Rust => in_dir("tests") || in_dir("benches"),
        Lang::Go => file.ends_with("_test.go"),
    }
}

/// Language-specific behaviour plugged into the shared walk.
pub(crate) trait Rules {
    /// Called for each named node on the way down. Returns whether to visit its children.
    fn enter<'t>(&self, w: &mut Walker<'_>, node: Node<'t>) -> bool;
    /// Decision points this node adds to the enclosing function's complexity.
    fn decisions(&self, w: &Walker<'_>, node: Node<'_>) -> u32;
    /// Whether this node starts a deeper level of control-flow nesting.
    fn is_nesting(&self, node: Node<'_>) -> bool;
    /// Leaf kinds whose text is an identifier reference.
    fn is_ref_leaf(&self, kind: &str) -> bool;
    /// Leaf kinds that use a name as a value when they are not inside a type (TypeScript).
    fn is_value_leaf(&self, _w: &Walker<'_>, _kind: &str) -> bool {
        false
    }
    fn is_comment(&self, kind: &str) -> bool;
    /// Language post-processing after the walk.
    fn finish(&self, _w: &mut Walker<'_>) {}
}

enum FrameKind {
    Symbol(u32),
    Nest,
    /// Rust inline module (`mod a { ... }`).
    Scope(String),
    /// Rust `impl` block: the type and whether it implements a trait.
    Impl {
        ty: String,
        trait_impl: bool,
    },
}

struct Frame {
    node_id: usize,
    kind: FrameKind,
    base_nest: u32,
}

/// Mutable state of one extraction pass, shared by the language rules.
pub(crate) struct Walker<'s> {
    pub src: &'s str,
    pub lang: Lang,
    pub test_file: bool,
    pub facts: FileFacts,
    frames: Vec<Frame>,
    nest: u32,
    top_decisions: u32,
    top_max_nesting: u32,
    code_rows: Vec<bool>,
    ref_set: HashSet<(Option<u32>, String)>,
    /// Leaves whose identifier is part of a declaration header, not a use (`impl Foo`, Go receivers).
    no_ref: HashSet<usize>,
    /// Leaves inside a type (annotations, type arguments, interfaces): uses there are erased.
    type_leaves: HashSet<usize>,
    /// Names used as values somewhere in the file (TypeScript import elision).
    pub value_names: HashSet<String>,
}

impl<'s> Walker<'s> {
    fn new(lang: Lang, path: &'s str, src: &'s str) -> Walker<'s> {
        let rows = src.split('\n').count();
        Walker {
            src,
            lang,
            test_file: is_test_path(path, lang),
            facts: FileFacts::empty(lang),
            frames: Vec::new(),
            nest: 0,
            top_decisions: 0,
            top_max_nesting: 0,
            code_rows: vec![false; rows],
            ref_set: HashSet::new(),
            no_ref: HashSet::new(),
            type_leaves: HashSet::new(),
            value_names: HashSet::new(),
        }
    }

    /// Leaves under `node` are in a type position: they do not keep an import alive at runtime.
    pub fn mark_type_leaves(&mut self, node: Node<'_>) {
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            if n.child_count() == 0 {
                self.type_leaves.insert(n.id());
                continue;
            }
            let mut c = n.walk();
            stack.extend(n.children(&mut c));
        }
    }

    /// Identifiers anywhere under `node` will not count as references.
    pub fn suppress_refs_in(&mut self, node: Node<'_>) {
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            if n.child_count() == 0 {
                self.no_ref.insert(n.id());
            }
            let mut c = n.walk();
            stack.extend(n.children(&mut c));
        }
    }

    fn walk(&mut self, root: Node<'_>, rules: &dyn Rules) {
        let mut cursor = root.walk();
        loop {
            let node = cursor.node();
            let mut descend = true;
            if rules.is_comment(node.kind()) {
                descend = false;
            } else {
                if node.is_error() || node.is_missing() {
                    self.facts.parse_errors += 1;
                }
                if node.is_named() {
                    let d = rules.decisions(self, node);
                    if d > 0 {
                        self.add_decisions(d);
                    }
                    if rules.is_nesting(node) {
                        self.enter_nesting(node);
                    }
                    descend = rules.enter(self, node);
                }
                if node.child_count() == 0 {
                    self.mark_rows(node);
                    if node.is_named() && rules.is_ref_leaf(node.kind()) && !self.no_ref.contains(&node.id()) {
                        let name = self.text(node).to_string();
                        self.add_ref(name);
                    }
                    if node.is_named()
                        && rules.is_value_leaf(self, node.kind())
                        && !self.type_leaves.contains(&node.id())
                    {
                        let name = self.text(node);
                        if !self.value_names.contains(name) {
                            self.value_names.insert(name.to_string());
                        }
                    }
                } else if !descend {
                    self.mark_rows(node);
                }
            }
            if descend && cursor.goto_first_child() {
                continue;
            }
            self.exit(node.id());
            loop {
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    rules.finish(self);
                    return;
                }
                self.exit(cursor.node().id());
            }
        }
    }

    fn exit(&mut self, node_id: usize) {
        while let Some(f) = self.frames.last() {
            if f.node_id != node_id {
                break;
            }
            if matches!(f.kind, FrameKind::Nest) {
                self.nest -= 1;
            }
            self.frames.pop();
        }
    }

    fn finish(mut self) -> FileFacts {
        let mut facts = std::mem::replace(&mut self.facts, FileFacts::empty(self.lang));
        facts.lines = self.src.lines().count() as u32;
        facts.code_lines = self.code_rows.iter().filter(|r| **r).count() as u32;
        let callable_sum: u32 = facts.symbols.iter().filter(|s| s.kind.is_callable()).map(|s| s.complexity).sum();
        facts.complexity = callable_sum + self.top_decisions;
        facts.max_nesting = facts.symbols.iter().map(|s| s.max_nesting).max().unwrap_or(0).max(self.top_max_nesting);
        let mut refs: Vec<(Option<u32>, String)> = self.ref_set.into_iter().collect();
        refs.sort();
        facts.refs = refs;
        facts
    }

    // ---- helpers used by the language rules -------------------------------------------------

    pub fn text(&self, node: Node<'_>) -> &'s str {
        &self.src[node.byte_range()]
    }

    pub fn field_text(&self, node: Node<'_>, field: &str) -> Option<&'s str> {
        node.child_by_field_name(field).map(|n| self.text(n))
    }

    pub fn line(node: Node<'_>) -> u32 {
        node.start_position().row as u32 + 1
    }

    fn mark_rows(&mut self, node: Node<'_>) {
        let (a, b) = (node.start_position().row, node.end_position().row);
        for r in a..=b.min(self.code_rows.len().saturating_sub(1)) {
            self.code_rows[r] = true;
        }
    }

    /// Records a declaration and makes it the enclosing symbol of everything below `node`.
    pub fn add_symbol(&mut self, node: Node<'_>, name: &str, kind: SymbolKind, exported: bool, mut flags: u32) -> u32 {
        if self.test_file {
            flags |= crate::model::flags::TEST;
        }
        let parent = self.current_symbol();
        let container = self.container();
        let idx = self.facts.symbols.len() as u32;
        self.facts.symbols.push(Symbol {
            name: name.to_string(),
            kind,
            container,
            parent,
            exported,
            start_line: node.start_position().row as u32 + 1,
            end_line: node.end_position().row as u32 + 1,
            complexity: if kind.is_callable() { 1 } else { 0 },
            max_nesting: 0,
            flags,
        });
        self.frames.push(Frame { node_id: node.id(), kind: FrameKind::Symbol(idx), base_nest: self.nest });
        idx
    }

    pub fn push_scope(&mut self, node: Node<'_>, name: &str) {
        self.frames.push(Frame { node_id: node.id(), kind: FrameKind::Scope(name.to_string()), base_nest: self.nest });
    }

    pub fn push_impl(&mut self, node: Node<'_>, ty: &str, trait_impl: bool) {
        self.frames.push(Frame {
            node_id: node.id(),
            kind: FrameKind::Impl { ty: ty.to_string(), trait_impl },
            base_nest: self.nest,
        });
    }

    /// Names of the Rust inline modules enclosing the current node, outermost first.
    pub fn scope_path(&self) -> Vec<String> {
        self.frames
            .iter()
            .filter_map(|f| match &f.kind {
                FrameKind::Scope(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }

    /// The innermost Rust `impl` block, if the current node is inside one (directly or nested).
    pub fn current_impl(&self) -> Option<(String, bool)> {
        self.frames.iter().rev().find_map(|f| match &f.kind {
            FrameKind::Impl { ty, trait_impl } => Some((ty.clone(), *trait_impl)),
            _ => None,
        })
    }

    pub fn current_symbol(&self) -> Option<u32> {
        self.frames.iter().rev().find_map(|f| match f.kind {
            FrameKind::Symbol(i) => Some(i),
            _ => None,
        })
    }

    fn current_callable_frame(&self) -> Option<(u32, u32)> {
        self.frames.iter().rev().find_map(|f| match f.kind {
            FrameKind::Symbol(i) if self.facts.symbols[i as usize].kind.is_callable() => Some((i, f.base_nest)),
            _ => None,
        })
    }

    /// The type a new declaration belongs to: the innermost `impl` or class-like symbol.
    fn container(&self) -> Option<String> {
        for f in self.frames.iter().rev() {
            match &f.kind {
                FrameKind::Impl { ty, .. } => return Some(ty.clone()),
                FrameKind::Symbol(i) => {
                    let s = &self.facts.symbols[*i as usize];
                    if s.kind.is_type() {
                        return Some(s.name.clone());
                    }
                    if s.kind.is_callable() {
                        return None;
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn add_decisions(&mut self, n: u32) {
        match self.current_callable_frame() {
            Some((i, _)) => self.facts.symbols[i as usize].complexity += n,
            None => self.top_decisions += n,
        }
    }

    fn enter_nesting(&mut self, node: Node<'_>) {
        self.nest += 1;
        self.frames.push(Frame { node_id: node.id(), kind: FrameKind::Nest, base_nest: self.nest });
        match self.current_callable_frame() {
            Some((i, base)) => {
                let depth = self.nest - base;
                let s = &mut self.facts.symbols[i as usize];
                s.max_nesting = s.max_nesting.max(depth);
            }
            None => self.top_max_nesting = self.top_max_nesting.max(self.nest),
        }
    }

    pub fn add_ref(&mut self, name: String) {
        if name.is_empty() {
            return;
        }
        let caller = self.current_symbol();
        self.ref_set.insert((caller, name));
    }

    pub fn add_call(&mut self, node: Node<'_>, name: &str, qualifier: Option<&str>, kind: CallKind) {
        if name.is_empty() {
            return;
        }
        let qualifier = qualifier.map(compact).filter(|q| !q.is_empty() && q.len() <= 120);
        self.facts.calls.push(Call {
            name: name.to_string(),
            qualifier,
            caller: self.current_symbol(),
            line: Walker::line(node),
            kind,
        });
    }
}

/// Removes whitespace and newlines from a qualifier or path written across lines.
pub(crate) fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Does `node` have a direct child token (named or anonymous) of this kind?
pub(crate) fn has_token(node: Node<'_>, kind: &str) -> bool {
    let mut c = node.walk();
    node.children(&mut c).any(|ch| ch.kind() == kind)
}

/// First direct named child of a given kind.
pub(crate) fn child_of_kind<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut c = node.walk();
    node.named_children(&mut c).find(|ch| ch.kind() == kind)
}

#[cfg(test)]
mod tests;
