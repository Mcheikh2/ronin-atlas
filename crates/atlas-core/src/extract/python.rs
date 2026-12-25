//! Python.

use tree_sitter::Node;

use super::{Rules, Walker, child_of_kind};
use crate::model::{Binding, CallKind, ExportAlias, Import, ImportKind, SymbolKind, flags};

pub(crate) struct Python;

impl Rules for Python {
    fn enter<'t>(&self, w: &mut Walker<'_>, node: Node<'t>) -> bool {
        match node.kind() {
            "import_statement" => {
                import_statement(w, node);
                false
            }
            "import_from_statement" => {
                import_from(w, node);
                false
            }
            "future_import_statement" => false,
            "function_definition" => {
                function(w, node);
                true
            }
            "class_definition" => {
                if let Some(name) = w.field_text(node, "name") {
                    let decorated = node.parent().is_some_and(|p| p.kind() == "decorated_definition");
                    let exported = !name.starts_with('_') && is_module_level(node);
                    let f = if decorated { flags::DECORATED } else { 0 };
                    w.add_symbol(node, name, SymbolKind::Class, exported, f);
                }
                true
            }
            "assignment" => {
                assignment(w, node);
                true
            }
            "call" => {
                if let Some(f) = node.child_by_field_name("function") {
                    match f.kind() {
                        "identifier" => {
                            let name = w.text(f);
                            w.add_call(node, name, None, CallKind::Call);
                        }
                        "attribute" => {
                            if let Some(attr) = f.child_by_field_name("attribute") {
                                let name = w.text(attr);
                                let q = f.child_by_field_name("object").and_then(|o| match o.kind() {
                                    "identifier" | "attribute" => Some(w.text(o)),
                                    _ => Some("?"),
                                });
                                w.add_call(node, name, q, CallKind::Call);
                            }
                        }
                        _ => {}
                    }
                }
                true
            }
            _ => true,
        }
    }

    fn decisions(&self, _w: &Walker<'_>, node: Node<'_>) -> u32 {
        u32::from(matches!(
            node.kind(),
            "if_statement"
                | "elif_clause"
                | "for_statement"
                | "while_statement"
                | "except_clause"
                | "conditional_expression"
                | "boolean_operator"
                | "case_clause"
                | "if_clause"
                | "for_in_clause"
        ))
    }

    fn is_nesting(&self, node: Node<'_>) -> bool {
        matches!(
            node.kind(),
            "if_statement" | "for_statement" | "while_statement" | "try_statement" | "with_statement" | "match_statement"
        )
    }

    fn is_ref_leaf(&self, kind: &str) -> bool {
        kind == "identifier"
    }

    fn is_comment(&self, kind: &str) -> bool {
        kind == "comment"
    }

    fn finish(&self, w: &mut Walker<'_>) {
        if w.facts.has_all {
            let names: Vec<String> = w.facts.exports.iter().map(|e| e.local.clone()).collect();
            for s in w.facts.symbols.iter_mut().filter(|s| s.parent.is_none()) {
                s.exported = names.contains(&s.name);
            }
        }
    }
}

fn is_module_level(node: Node<'_>) -> bool {
    let mut p = node.parent();
    if p.is_some_and(|n| n.kind() == "decorated_definition") {
        p = p.and_then(|n| n.parent());
    }
    p.is_some_and(|n| n.kind() == "module")
}

fn function(w: &mut Walker<'_>, node: Node<'_>) {
    let Some(name) = w.field_text(node, "name") else { return };
    let mut p = node.parent();
    let decorated = p.is_some_and(|n| n.kind() == "decorated_definition");
    if decorated {
        p = p.and_then(|n| n.parent());
    }
    let class = p
        .filter(|n| n.kind() == "block")
        .and_then(|b| b.parent())
        .filter(|n| n.kind() == "class_definition");
    let kind = if class.is_some() { SymbolKind::Method } else { SymbolKind::Function };
    let mut f = 0;
    if decorated {
        f |= flags::DECORATED;
    }
    if name.starts_with("__") && name.ends_with("__") {
        f |= flags::ENTRY;
    }
    let in_test_class = class
        .and_then(|c| c.child_by_field_name("name"))
        .is_some_and(|n| w.text(n).starts_with("Test"));
    if name.starts_with("test") && (w.test_file || in_test_class) {
        f |= flags::TEST;
    }
    let exported = kind == SymbolKind::Function && is_module_level(node) && !name.starts_with('_');
    w.add_symbol(node, name, kind, exported, f);
}

fn assignment(w: &mut Walker<'_>, node: Node<'_>) {
    let module_level = node
        .parent()
        .filter(|p| p.kind() == "expression_statement")
        .and_then(|p| p.parent())
        .is_some_and(|g| g.kind() == "module");
    if !module_level {
        return;
    }
    let Some(left) = node.child_by_field_name("left").filter(|l| l.kind() == "identifier") else { return };
    let name = w.text(left);
    if name == "__all__" {
        w.facts.has_all = true;
        if let Some(right) = node.child_by_field_name("right") {
            let mut c = right.walk();
            for item in right.named_children(&mut c).filter(|n| n.kind() == "string") {
                if let Some(content) = child_of_kind(item, "string_content") {
                    let n = w.text(content).to_string();
                    w.facts.exports.push(ExportAlias { local: n.clone(), exported: n });
                }
            }
        }
        return;
    }
    let exported = !name.starts_with('_');
    w.add_symbol(node, name, SymbolKind::Variable, exported, 0);
}

/// Is the import inside a function body, so that it runs only when the function is called?
fn in_function(node: Node<'_>) -> bool {
    let mut n = node.parent();
    while let Some(p) = n {
        if matches!(p.kind(), "function_definition" | "lambda") {
            return true;
        }
        n = p.parent();
    }
    false
}

/// Is the import guarded by `if TYPE_CHECKING:` (or `typing.TYPE_CHECKING`), so that it never runs?
fn under_type_checking(w: &Walker<'_>, node: Node<'_>) -> bool {
    let mut child = node;
    let mut n = node.parent();
    while let Some(p) = n {
        if p.kind() == "if_statement" && p.child_by_field_name("consequence").is_some_and(|c| c.id() == child.id()) {
            let cond = w.field_text(p, "condition").map(str::trim);
            if matches!(cond, Some("TYPE_CHECKING" | "typing.TYPE_CHECKING")) {
                return true;
            }
        }
        child = p;
        n = p.parent();
    }
    false
}

/// Marks when an import runs: never (type checking only), later (inside a function) or at load.
fn place(w: &Walker<'_>, node: Node<'_>, imp: &mut Import) {
    imp.type_only = under_type_checking(w, node);
    imp.deferred = !imp.type_only && in_function(node);
}

fn import_statement(w: &mut Walker<'_>, node: Node<'_>) {
    let mut c = node.walk();
    let line = Walker::line(node);
    let names: Vec<Node<'_>> = node.children_by_field_name("name", &mut c).collect();
    for n in names {
        match n.kind() {
            "dotted_name" => {
                let spec = w.text(n);
                let mut imp = Import::new(spec, ImportKind::Python, line);
                imp.namespace = Some(spec.to_string());
                place(w, node, &mut imp);
                w.facts.imports.push(imp);
            }
            "aliased_import" => {
                let (Some(name), Some(alias)) = (w.field_text(n, "name"), w.field_text(n, "alias")) else { continue };
                let mut imp = Import::new(name, ImportKind::Python, line);
                imp.namespace = Some(alias.to_string());
                place(w, node, &mut imp);
                w.facts.imports.push(imp);
            }
            _ => {}
        }
    }
}

fn import_from(w: &mut Walker<'_>, node: Node<'_>) {
    let Some(module) = node.child_by_field_name("module_name") else { return };
    let (spec, level) = match module.kind() {
        "relative_import" => {
            let dots = child_of_kind(module, "import_prefix").map(|p| w.text(p).matches('.').count()).unwrap_or(0);
            let name = child_of_kind(module, "dotted_name").map(|d| w.text(d)).unwrap_or("");
            (name, dots as u32)
        }
        _ => (w.text(module), 0),
    };
    let mut imp = Import::new(spec, ImportKind::PythonFrom, Walker::line(node));
    imp.level = level;
    let mut c = node.walk();
    let names: Vec<Node<'_>> = node.children_by_field_name("name", &mut c).collect();
    for n in names {
        match n.kind() {
            "dotted_name" => {
                let t = w.text(n).to_string();
                imp.bindings.push(Binding { imported: t.clone(), local: t });
            }
            "aliased_import" => {
                if let (Some(name), Some(alias)) = (w.field_text(n, "name"), w.field_text(n, "alias")) {
                    imp.bindings.push(Binding { imported: name.into(), local: alias.into() });
                }
            }
            _ => {}
        }
    }
    if child_of_kind(node, "wildcard_import").is_some() {
        imp.wildcard = true;
    }
    place(w, node, &mut imp);
    w.facts.imports.push(imp);
}
