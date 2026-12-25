//! Go.

use tree_sitter::Node;

use super::{Rules, Walker, child_of_kind};
use crate::model::{CallKind, Import, ImportKind, SymbolKind, flags};

pub(crate) struct Go;

fn is_exported_name(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_uppercase())
}

impl Rules for Go {
    fn enter<'t>(&self, w: &mut Walker<'_>, node: Node<'t>) -> bool {
        match node.kind() {
            "package_clause" => {
                if let Some(id) = child_of_kind(node, "package_identifier") {
                    w.facts.package = Some(w.text(id).to_string());
                }
                false
            }
            "import_spec" => {
                import_spec(w, node);
                false
            }
            "function_declaration" => {
                if let Some(name) = w.field_text(node, "name") {
                    let mut f = 0;
                    let main_pkg = w.facts.package.as_deref() == Some("main");
                    if (name == "main" && main_pkg) || name == "init" {
                        f |= flags::ENTRY;
                    }
                    let test_prefix = ["Test", "Benchmark", "Example", "Fuzz"].iter().any(|p| name.starts_with(p));
                    if test_prefix && w.test_file {
                        f |= flags::TEST;
                    }
                    w.add_symbol(node, name, SymbolKind::Function, is_exported_name(name), f);
                }
                true
            }
            "method_declaration" => {
                if let Some(name) = w.field_text(node, "name") {
                    let receiver = node.child_by_field_name("receiver").and_then(|r| receiver_type(w, r));
                    // The receiver declares the method set; it is not a use of the type.
                    if let Some(r) = node.child_by_field_name("receiver") {
                        w.suppress_refs_in(r);
                    }
                    let idx = w.add_symbol(node, name, SymbolKind::Method, is_exported_name(name), 0);
                    w.facts.symbols[idx as usize].container = receiver;
                }
                true
            }
            "type_spec" | "type_alias" => {
                if let Some(name) = w.field_text(node, "name") {
                    let kind = match node.child_by_field_name("type").map(|t| t.kind()) {
                        Some("struct_type") => SymbolKind::Struct,
                        Some("interface_type") => SymbolKind::Interface,
                        _ => SymbolKind::TypeAlias,
                    };
                    w.add_symbol(node, name, kind, is_exported_name(name), 0);
                }
                true
            }
            "call_expression" => {
                if let Some(f) = node.child_by_field_name("function") {
                    match f.kind() {
                        "identifier" => {
                            let name = w.text(f);
                            w.add_call(node, name, None, CallKind::Call);
                        }
                        "selector_expression" => {
                            if let Some(field) = w.field_text(f, "field") {
                                let q = f.child_by_field_name("operand").map(|o| match o.kind() {
                                    "identifier" | "selector_expression" => w.text(o),
                                    _ => "?",
                                });
                                w.add_call(node, field, q, CallKind::Call);
                            }
                        }
                        _ => {}
                    }
                }
                true
            }
            "qualified_type" => {
                if let (Some(pkg), Some(name)) = (w.field_text(node, "package"), w.field_text(node, "name")) {
                    w.add_call(node, name, Some(pkg), CallKind::TypeRef);
                }
                true
            }
            _ => true,
        }
    }

    fn decisions(&self, w: &Walker<'_>, node: Node<'_>) -> u32 {
        match node.kind() {
            "if_statement" | "for_statement" | "expression_case" | "type_case" | "communication_case" => 1,
            "binary_expression" => {
                let op = node.child_by_field_name("operator").map(|o| w.text(o)).unwrap_or("");
                u32::from(matches!(op, "&&" | "||"))
            }
            _ => 0,
        }
    }

    fn is_nesting(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "if_statement" => node.parent().is_none_or(|p| p.kind() != "if_statement"),
            "for_statement" | "expression_switch_statement" | "type_switch_statement" | "select_statement" => true,
            _ => false,
        }
    }

    fn is_ref_leaf(&self, kind: &str) -> bool {
        matches!(kind, "identifier" | "type_identifier" | "field_identifier")
    }

    fn is_comment(&self, kind: &str) -> bool {
        kind == "comment"
    }
}

/// `(s *Server)` → `Server`, `(l List[T])` → `List`.
fn receiver_type(w: &Walker<'_>, params: Node<'_>) -> Option<String> {
    let decl = child_of_kind(params, "parameter_declaration")?;
    let mut t = decl.child_by_field_name("type")?;
    loop {
        match t.kind() {
            "pointer_type" => t = t.named_child(0)?,
            "generic_type" => t = t.child_by_field_name("type")?,
            _ => break,
        }
    }
    Some(w.text(t).to_string())
}

fn import_spec(w: &mut Walker<'_>, node: Node<'_>) {
    let Some(path) = node.child_by_field_name("path") else { return };
    let spec = w.text(path).trim_matches(|c| c == '"' || c == '`');
    let mut imp = Import::new(spec, ImportKind::Go, Walker::line(node));
    match node.child_by_field_name("name") {
        Some(n) if n.kind() == "dot" => imp.wildcard = true,
        Some(n) if n.kind() == "blank_identifier" => {}
        Some(n) => imp.namespace = Some(w.text(n).to_string()),
        None => imp.namespace = Some(spec.rsplit('/').next().unwrap_or(spec).to_string()),
    }
    w.facts.imports.push(imp);
}
