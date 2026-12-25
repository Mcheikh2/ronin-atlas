//! Rust.

use tree_sitter::Node;

use super::{Rules, Walker, child_of_kind, compact};
use crate::model::{Binding, CallKind, Import, ImportKind, SymbolKind, flags};

pub(crate) struct RustRules;

/// Attributes that do not hand a function to a framework or the compiler as an entry point.
const PLAIN_ATTRIBUTES: &[&str] = &[
    "doc", "allow", "deny", "warn", "forbid", "expect", "inline", "must_use", "cfg", "cfg_attr", "deprecated",
    "track_caller", "cold", "derive", "non_exhaustive", "repr", "rustfmt::skip", "clippy",
];
const TEST_ATTRIBUTES: &[&str] = &["test", "bench", "rstest", "quickcheck", "proptest"];
const ENTRY_ATTRIBUTES: &[&str] = &[
    "main", "no_mangle", "export_name", "proc_macro", "proc_macro_derive", "proc_macro_attribute", "wasm_bindgen",
];

impl Rules for RustRules {
    fn enter<'t>(&self, w: &mut Walker<'_>, node: Node<'t>) -> bool {
        match node.kind() {
            "mod_item" => {
                let Some(name) = w.field_text(node, "name") else { return true };
                if node.child_by_field_name("body").is_none() {
                    let mut imp = Import::new(name, ImportKind::RustMod, Walker::line(node));
                    imp.scope = w.scope_path();
                    w.facts.imports.push(imp);
                    return false;
                }
                let exported = child_of_kind(node, "visibility_modifier").is_some();
                let attrs = attributes(w, node);
                let mut f = 0;
                if name == "tests" || attrs.iter().any(|a| a.replace(' ', "") == "cfg(test)") {
                    f |= flags::TEST;
                }
                w.add_symbol(node, name, SymbolKind::Module, exported, f);
                w.push_scope(node, name);
                true
            }
            "use_declaration" => {
                use_declaration(w, node);
                false
            }
            "function_item" => {
                function(w, node);
                true
            }
            "struct_item" | "union_item" => type_item(w, node, SymbolKind::Struct),
            "enum_item" => type_item(w, node, SymbolKind::Enum),
            "trait_item" => type_item(w, node, SymbolKind::Trait),
            "type_item" => type_item(w, node, SymbolKind::TypeAlias),
            "macro_definition" => type_item(w, node, SymbolKind::Macro),
            "const_item" | "static_item" => {
                let module_level = node.parent().is_some_and(|p| {
                    p.kind() == "source_file" || (p.kind() == "declaration_list" && p.parent().is_some_and(|g| g.kind() == "mod_item"))
                });
                if module_level {
                    type_item(w, node, SymbolKind::Variable)
                } else {
                    true
                }
            }
            "impl_item" => {
                let ty = node.child_by_field_name("type").map(|t| base_type_name(w.text(t))).unwrap_or_default();
                let trait_impl = node.child_by_field_name("trait").is_some();
                // `impl Foo` declares methods; it is not a use of `Foo`.
                if let Some(t) = node.child_by_field_name("type") {
                    w.suppress_refs_in(t);
                }
                w.push_impl(node, &ty, trait_impl);
                true
            }
            "call_expression" => {
                if let Some(f) = node.child_by_field_name("function") {
                    call_target(w, node, f);
                }
                true
            }
            "macro_invocation" => {
                if let Some(m) = node.child_by_field_name("macro") {
                    let text = w.text(m);
                    let name = text.rsplit("::").next().unwrap_or(text);
                    w.add_call(node, name, None, CallKind::Macro);
                }
                true
            }
            "scoped_identifier" | "scoped_type_identifier" => {
                let parent_scoped = node.parent().is_some_and(|p| p.kind().starts_with("scoped_"));
                if !parent_scoped {
                    let path = compact(w.text(node));
                    if path.starts_with("crate::") || path.starts_with("super::") || path.starts_with("self::") {
                        let mut imp = Import::new(path, ImportKind::RustPath, Walker::line(node));
                        imp.scope = w.scope_path();
                        w.facts.imports.push(imp);
                    }
                }
                true
            }
            _ => true,
        }
    }

    fn decisions(&self, w: &Walker<'_>, node: Node<'_>) -> u32 {
        match node.kind() {
            "if_expression" | "while_expression" | "loop_expression" | "for_expression" => 1,
            "match_block" => {
                let mut c = node.walk();
                let arms = node.named_children(&mut c).filter(|n| n.kind() == "match_arm").count() as u32;
                arms.saturating_sub(1)
            }
            "binary_expression" => {
                let op = node.child_by_field_name("operator").map(|o| w.text(o)).unwrap_or("");
                u32::from(matches!(op, "&&" | "||"))
            }
            _ => 0,
        }
    }

    fn is_nesting(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "if_expression" => node.parent().is_none_or(|p| p.kind() != "else_clause"),
            "while_expression" | "loop_expression" | "for_expression" | "match_expression" => true,
            _ => false,
        }
    }

    fn is_ref_leaf(&self, kind: &str) -> bool {
        matches!(kind, "identifier" | "type_identifier" | "field_identifier")
    }

    fn is_comment(&self, kind: &str) -> bool {
        matches!(kind, "line_comment" | "block_comment")
    }
}

/// `Foo<T>` → `Foo`, `crate::a::Foo` → `Foo`, `&mut Foo` → `Foo`.
fn base_type_name(text: &str) -> String {
    let t = text.trim_start_matches('&').trim_start_matches("mut ").trim();
    let t = t.split('<').next().unwrap_or(t);
    t.rsplit("::").next().unwrap_or(t).trim().to_string()
}

/// Text inside each `#[...]` attribute directly above `node`.
fn attributes(w: &Walker<'_>, node: Node<'_>) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev = node.prev_sibling();
    while let Some(p) = prev {
        match p.kind() {
            "attribute_item" => {
                if let Some(a) = child_of_kind(p, "attribute") {
                    out.push(w.text(a).to_string());
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        prev = p.prev_sibling();
    }
    out
}

fn attribute_path(attr: &str) -> &str {
    attr.split(['(', '=', ' ']).next().unwrap_or(attr)
}

fn type_item(w: &mut Walker<'_>, node: Node<'_>, kind: SymbolKind) -> bool {
    if let Some(name) = w.field_text(node, "name") {
        let exported = child_of_kind(node, "visibility_modifier").is_some();
        let attrs = attributes(w, node);
        let mut f = 0;
        if attrs.iter().any(|a| attribute_path(a) == "macro_export") {
            f |= flags::ENTRY;
        }
        w.add_symbol(node, name, kind, exported || f & flags::ENTRY != 0, f);
    }
    true
}

fn function(w: &mut Walker<'_>, node: Node<'_>) {
    let Some(name) = w.field_text(node, "name") else { return };
    let in_body_of = node
        .parent()
        .filter(|p| p.kind() == "declaration_list")
        .and_then(|p| p.parent())
        .map(|g| g.kind());
    let kind = match in_body_of {
        Some("impl_item") | Some("trait_item") => SymbolKind::Method,
        _ => SymbolKind::Function,
    };
    let attrs = attributes(w, node);
    let mut f = 0;
    for a in &attrs {
        let path = attribute_path(a);
        let last = path.rsplit("::").next().unwrap_or(path);
        if TEST_ATTRIBUTES.contains(&last) {
            f |= flags::TEST;
        } else if ENTRY_ATTRIBUTES.contains(&last) {
            f |= flags::ENTRY;
        } else if !PLAIN_ATTRIBUTES.iter().any(|p| path == *p || path.starts_with(&format!("{p}::"))) {
            f |= flags::DECORATED;
        }
    }
    if name == "main" && kind == SymbolKind::Function && node.parent().is_some_and(|p| p.kind() == "source_file") {
        f |= flags::ENTRY;
    }
    if in_body_of == Some("trait_item") || w.current_impl().is_some_and(|(_, t)| t) {
        f |= flags::TRAIT_IMPL;
    }
    if w.scope_path().iter().any(|s| s == "tests") {
        f |= flags::TEST;
    }
    let exported = child_of_kind(node, "visibility_modifier").is_some();
    w.add_symbol(node, name, kind, exported, f);
}

fn call_target(w: &mut Walker<'_>, site: Node<'_>, f: Node<'_>) {
    match f.kind() {
        "identifier" => {
            let name = w.text(f);
            w.add_call(site, name, None, CallKind::Call);
        }
        "scoped_identifier" => {
            let Some(name) = w.field_text(f, "name") else { return };
            let q = w.field_text(f, "path");
            w.add_call(site, name, q, CallKind::Call);
        }
        "field_expression" => {
            let Some(name) = w.field_text(f, "field") else { return };
            let q = f.child_by_field_name("value").and_then(|v| match v.kind() {
                "identifier" | "self" | "field_expression" => Some(w.text(v)),
                _ => Some("?"),
            });
            w.add_call(site, name, q, CallKind::Call);
        }
        "generic_function" => {
            if let Some(inner) = f.child_by_field_name("function") {
                call_target(w, site, inner);
            }
        }
        _ => {}
    }
}

/// Expands a use tree into one import per leaf path.
fn use_declaration(w: &mut Walker<'_>, node: Node<'_>) {
    let Some(arg) = node.child_by_field_name("argument") else { return };
    let reexport = child_of_kind(node, "visibility_modifier").is_some();
    let line = Walker::line(node);
    let mut leaves: Vec<(String, Option<String>, bool)> = Vec::new();
    expand(w, arg, "", &mut leaves);
    for (path, alias, wildcard) in leaves {
        let path = path.strip_suffix("::self").map(str::to_string).unwrap_or(path);
        let mut imp = Import::new(path.clone(), ImportKind::RustUse, line);
        imp.scope = w.scope_path();
        imp.reexport = reexport;
        imp.wildcard = wildcard;
        if !wildcard {
            let last = path.rsplit("::").next().unwrap_or(&path).to_string();
            let local = alias.unwrap_or_else(|| last.clone());
            if local != "_" {
                imp.bindings.push(Binding { imported: last, local });
            }
        }
        w.facts.imports.push(imp);
    }
}

fn join(prefix: &str, part: &str) -> String {
    if prefix.is_empty() { part.to_string() } else { format!("{prefix}::{part}") }
}

fn expand(w: &Walker<'_>, node: Node<'_>, prefix: &str, out: &mut Vec<(String, Option<String>, bool)>) {
    match node.kind() {
        "identifier" | "crate" | "self" | "super" | "scoped_identifier" | "metavariable" => {
            out.push((join(prefix, &compact(w.text(node))), None, false));
        }
        "use_as_clause" => {
            if let Some(p) = node.child_by_field_name("path") {
                let alias = w.field_text(node, "alias").map(str::to_string);
                out.push((join(prefix, &compact(w.text(p))), alias, false));
            }
        }
        "use_wildcard" => {
            let mut c = node.walk();
            let base = node.named_children(&mut c).next().map(|p| compact(w.text(p))).unwrap_or_default();
            out.push((join(prefix, &base), None, true));
        }
        "scoped_use_list" => {
            let base = node.child_by_field_name("path").map(|p| join(prefix, &compact(w.text(p))));
            let base = base.unwrap_or_else(|| prefix.to_string());
            if let Some(list) = node.child_by_field_name("list") {
                expand(w, list, &base, out);
            }
        }
        "use_list" => {
            let mut c = node.walk();
            for child in node.named_children(&mut c) {
                expand(w, child, prefix, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::base_type_name;

    #[test]
    fn base_type_names() {
        assert_eq!(base_type_name("Foo<T>"), "Foo");
        assert_eq!(base_type_name("crate::graph::Graph<'a>"), "Graph");
        assert_eq!(base_type_name("&mut Foo"), "Foo");
    }
}
