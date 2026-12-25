//! TypeScript, TSX and JavaScript (one module system, near-identical grammars).

use tree_sitter::Node;

use super::{Rules, Walker, child_of_kind, has_token};
use crate::model::{Binding, CallKind, ExportAlias, Import, ImportKind, SymbolKind, flags};

pub(crate) struct Ecma;

/// Methods that frameworks and the runtime call by name.
const RUNTIME_METHODS: &[&str] = &[
    "constructor",
    "render",
    "componentDidMount",
    "componentDidUpdate",
    "componentWillUnmount",
    "shouldComponentUpdate",
    "getSnapshotBeforeUpdate",
    "componentDidCatch",
    "getDerivedStateFromProps",
    "getDerivedStateFromError",
    "toString",
    "toJSON",
    "valueOf",
    "connectedCallback",
    "disconnectedCallback",
    "attributeChangedCallback",
];

const FUNCTION_VALUES: &[&str] = &["arrow_function", "function_expression", "function", "generator_function"];

impl Rules for Ecma {
    fn enter<'t>(&self, w: &mut Walker<'_>, node: Node<'t>) -> bool {
        match node.kind() {
            "import_statement" => {
                import_statement(w, node);
                false
            }
            "export_statement" => export_statement(w, node),
            // Types are erased: names used only here do not keep an import at runtime.
            "type_annotation"
            | "type_arguments"
            | "type_parameters"
            | "implements_clause"
            | "extends_type_clause"
            | "type_predicate_annotation"
            | "asserts_annotation"
            | "ambient_declaration"
            | "opting_type_annotation"
            | "omitting_type_annotation" => {
                if w.lang.is_typescript() {
                    w.mark_type_leaves(node);
                }
                true
            }
            "as_expression" | "satisfies_expression" => {
                if w.lang.is_typescript() {
                    if let Some(t) = node.named_child(1) {
                        w.mark_type_leaves(t);
                    }
                }
                true
            }
            "function_declaration" | "generator_function_declaration" => {
                named(w, node, SymbolKind::Function);
                true
            }
            "class_declaration" | "abstract_class_declaration" => {
                named(w, node, SymbolKind::Class);
                true
            }
            "interface_declaration" => {
                named(w, node, SymbolKind::Interface);
                w.mark_type_leaves(node);
                true
            }
            "type_alias_declaration" => {
                named(w, node, SymbolKind::TypeAlias);
                w.mark_type_leaves(node);
                true
            }
            "enum_declaration" => {
                named(w, node, SymbolKind::Enum);
                true
            }
            "internal_module" | "module" => {
                if node.child_by_field_name("name").is_some_and(|n| n.kind() == "identifier") {
                    named(w, node, SymbolKind::Module);
                }
                true
            }
            "method_definition" => {
                method(w, node);
                true
            }
            "public_field_definition" | "field_definition" => {
                let is_fn = node.child_by_field_name("value").is_some_and(|v| FUNCTION_VALUES.contains(&v.kind()));
                if is_fn {
                    method(w, node);
                }
                true
            }
            "variable_declarator" => {
                declarator(w, node);
                true
            }
            "call_expression" => {
                call(w, node);
                true
            }
            "new_expression" => {
                if let Some(c) = node.child_by_field_name("constructor") {
                    callee(w, node, c, CallKind::New);
                }
                true
            }
            "jsx_opening_element" | "jsx_self_closing_element" => {
                if let Some(name) = node.child_by_field_name("name") {
                    let first_upper = w.text(name).chars().next().is_some_and(|c| c.is_ascii_uppercase());
                    if name.kind() == "member_expression" || (name.kind() == "identifier" && first_upper) {
                        callee(w, node, name, CallKind::Jsx);
                    }
                }
                true
            }
            _ => true,
        }
    }

    fn decisions(&self, w: &Walker<'_>, node: Node<'_>) -> u32 {
        match node.kind() {
            "if_statement" | "for_statement" | "for_in_statement" | "while_statement" | "do_statement"
            | "switch_case" | "catch_clause" | "ternary_expression" => 1,
            "binary_expression" => {
                let op = node.child_by_field_name("operator").map(|o| w.text(o)).unwrap_or("");
                u32::from(matches!(op, "&&" | "||" | "??"))
            }
            _ => 0,
        }
    }

    fn is_nesting(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "if_statement" => node.parent().is_none_or(|p| p.kind() != "else_clause"),
            "for_statement" | "for_in_statement" | "while_statement" | "do_statement" | "switch_statement"
            | "catch_clause" => true,
            _ => false,
        }
    }

    fn is_ref_leaf(&self, kind: &str) -> bool {
        matches!(
            kind,
            "identifier"
                | "type_identifier"
                | "property_identifier"
                | "shorthand_property_identifier"
                | "shorthand_property_identifier_pattern"
        )
    }

    fn is_value_leaf(&self, w: &Walker<'_>, kind: &str) -> bool {
        w.lang.is_typescript() && matches!(kind, "identifier" | "shorthand_property_identifier")
    }

    fn is_comment(&self, kind: &str) -> bool {
        matches!(kind, "comment" | "html_comment")
    }

    fn finish(&self, w: &mut Walker<'_>) {
        // `export { a, b as c }` makes top-level `a` and `b` public.
        let locals: Vec<String> = w.facts.exports.iter().map(|e| e.local.clone()).collect();
        for s in w.facts.symbols.iter_mut() {
            if s.parent.is_none() && locals.contains(&s.name) {
                s.exported = true;
            }
        }
        // TypeScript drops an import whose bindings are never used as values (only as types, or not
        // at all). Such an import is no runtime dependency.
        if w.lang.is_typescript() {
            let values = &w.value_names;
            for imp in w.facts.imports.iter_mut() {
                let plain = imp.kind == ImportKind::Static && !imp.type_only && !imp.reexport;
                let binds = !imp.bindings.is_empty() || imp.namespace.is_some();
                if plain && binds {
                    let used = imp.bindings.iter().any(|b| values.contains(&b.local))
                        || imp.namespace.as_ref().is_some_and(|n| values.contains(n));
                    imp.elided = !used;
                }
            }
        }
    }
}

/// Text of a string literal without its quotes.
fn string_value<'s>(w: &Walker<'s>, node: Node<'_>) -> &'s str {
    w.text(node).trim_matches(|c| c == '"' || c == '\'' || c == '`')
}

fn is_exported(node: Node<'_>) -> (bool, bool) {
    match node.parent() {
        Some(p) if p.kind() == "export_statement" => (true, has_token(p, "default")),
        _ => (false, false),
    }
}

fn named(w: &mut Walker<'_>, node: Node<'_>, kind: SymbolKind) {
    let (exported, default) = is_exported(node);
    let name = match w.field_text(node, "name") {
        Some(n) => n,
        None if default => "default",
        None => return,
    };
    let mut f = if default { flags::DEFAULT_EXPORT } else { 0 };
    if within(node, "ambient_declaration") {
        f |= flags::AMBIENT;
    }
    w.add_symbol(node, name, kind, exported, f);
}

/// Whether an ancestor of `node` is of `kind`.
fn within(node: Node<'_>, kind: &str) -> bool {
    let mut p = node.parent();
    while let Some(n) = p {
        if n.kind() == kind {
            return true;
        }
        p = n.parent();
    }
    false
}

fn method(w: &mut Walker<'_>, node: Node<'_>) {
    let Some(name) = w.field_text(node, "name") else { return };
    let mut f = 0;
    if RUNTIME_METHODS.contains(&name) {
        f |= flags::ENTRY;
    }
    if has_token(node, "decorator") || child_of_kind(node, "decorator").is_some() {
        f |= flags::DECORATED;
    }
    if node.parent().is_some_and(|p| p.kind() == "object") {
        f |= flags::OBJECT_MEMBER;
    }
    if within(node, "ambient_declaration") {
        f |= flags::AMBIENT;
    }
    w.add_symbol(node, name, SymbolKind::Method, false, f);
}

fn declarator(w: &mut Walker<'_>, node: Node<'_>) {
    let Some(name_node) = node.child_by_field_name("name") else { return };
    if name_node.kind() != "identifier" {
        return;
    }
    let name = w.text(name_node);
    let value = node.child_by_field_name("value");
    let decl = node.parent();
    let (exported, _) = decl.map(is_exported).unwrap_or((false, false));
    if let Some(v) = value {
        if FUNCTION_VALUES.contains(&v.kind()) {
            w.add_symbol(node, name, SymbolKind::Function, exported, 0);
            return;
        }
        if v.kind() == "call_expression" && is_module_call(w, v) {
            return;
        }
    }
    let top_level = decl.and_then(|d| d.parent()).is_some_and(|p| {
        p.kind() == "program" || (p.kind() == "export_statement" && p.parent().is_some_and(|g| g.kind() == "program"))
    });
    if top_level {
        w.add_symbol(node, name, SymbolKind::Variable, exported, 0);
    }
}

/// `require("x")` or `import("x")`: an import, not a value worth a symbol.
fn is_module_call(w: &Walker<'_>, call: Node<'_>) -> bool {
    call.child_by_field_name("function")
        .is_some_and(|f| f.kind() == "import" || (f.kind() == "identifier" && w.text(f) == "require"))
}

fn import_statement(w: &mut Walker<'_>, node: Node<'_>) {
    let source = node.child_by_field_name("source").or_else(|| {
        // `import x = require("y")`
        child_of_kind(node, "import_require_clause").and_then(|c| c.child_by_field_name("source"))
    });
    let Some(source) = source else { return };
    let mut imp = Import::new(string_value(w, source), ImportKind::Static, Walker::line(node));
    imp.type_only = has_token(node, "type");
    if let Some(req) = child_of_kind(node, "import_require_clause") {
        if let Some(id) = child_of_kind(req, "identifier") {
            imp.namespace = Some(w.text(id).to_string());
        }
    }
    if let Some(clause) = child_of_kind(node, "import_clause") {
        let mut all_specifiers_typed = true;
        let mut any_value = false;
        let mut c = clause.walk();
        for part in clause.named_children(&mut c) {
            match part.kind() {
                "identifier" => {
                    any_value = true;
                    imp.bindings.push(Binding { imported: "default".into(), local: w.text(part).to_string() });
                }
                "namespace_import" => {
                    any_value = true;
                    if let Some(id) = child_of_kind(part, "identifier") {
                        imp.namespace = Some(w.text(id).to_string());
                    }
                }
                "named_imports" => {
                    let mut c2 = part.walk();
                    for spec in part.named_children(&mut c2).filter(|s| s.kind() == "import_specifier") {
                        let Some(name) = w.field_text(spec, "name") else { continue };
                        let local = w.field_text(spec, "alias").unwrap_or(name);
                        if !has_token(spec, "type") {
                            all_specifiers_typed = false;
                        }
                        any_value = true;
                        imp.bindings.push(Binding { imported: name.to_string(), local: local.to_string() });
                    }
                }
                _ => {}
            }
        }
        let only_named = imp.namespace.is_none() && imp.bindings.iter().all(|b| b.imported != "default");
        if any_value && only_named && all_specifiers_typed && !imp.bindings.is_empty() {
            imp.type_only = true;
        }
    }
    w.facts.imports.push(imp);
}

/// Returns whether to descend (declarations are walked; clauses are consumed here).
fn export_statement(w: &mut Walker<'_>, node: Node<'_>) -> bool {
    if let Some(source) = node.child_by_field_name("source") {
        let mut imp = Import::new(string_value(w, source), ImportKind::Static, Walker::line(node));
        imp.reexport = true;
        imp.type_only = has_token(node, "type");
        if let Some(clause) = child_of_kind(node, "export_clause") {
            let mut c = clause.walk();
            for spec in clause.named_children(&mut c).filter(|s| s.kind() == "export_specifier") {
                let Some(name) = w.field_text(spec, "name") else { continue };
                let exported = w.field_text(spec, "alias").unwrap_or(name);
                imp.bindings.push(Binding { imported: name.to_string(), local: exported.to_string() });
            }
        } else if let Some(ns) = child_of_kind(node, "namespace_export") {
            imp.namespace = child_of_kind(ns, "identifier").map(|i| w.text(i).to_string());
        } else {
            imp.wildcard = true;
        }
        w.facts.imports.push(imp);
        return false;
    }
    if let Some(clause) = child_of_kind(node, "export_clause") {
        let type_export = has_token(node, "type");
        let mut c = clause.walk();
        for spec in clause.named_children(&mut c).filter(|s| s.kind() == "export_specifier") {
            let Some(name) = w.field_text(spec, "name") else { continue };
            let exported = w.field_text(spec, "alias").unwrap_or(name);
            w.facts.exports.push(ExportAlias { local: name.to_string(), exported: exported.to_string() });
            // Exporting an imported name keeps its import alive (unless `export type`).
            if !type_export && !has_token(spec, "type") {
                w.value_names.insert(name.to_string());
            }
        }
        return false;
    }
    if let Some(value) = node.child_by_field_name("value") {
        if value.kind() == "identifier" {
            let local = w.text(value).to_string();
            w.value_names.insert(local.clone());
            w.facts.exports.push(ExportAlias { local: local.clone(), exported: "default".into() });
            // The identifier is a use of the local symbol only through the export; keep it out of refs.
            return false;
        }
    }
    true
}

fn call(w: &mut Walker<'_>, node: Node<'_>) {
    let Some(f) = node.child_by_field_name("function") else { return };
    let first_string_arg = || {
        node.child_by_field_name("arguments")
            .and_then(|a| child_of_kind(a, "string").or_else(|| child_of_kind(a, "template_string")))
    };
    match f.kind() {
        "import" => {
            if let Some(s) = first_string_arg() {
                let mut imp = Import::new(string_value(w, s), ImportKind::Dynamic, Walker::line(node));
                imp.deferred = in_function(node);
                w.facts.imports.push(imp);
            }
        }
        "identifier" if w.text(f) == "require" => {
            if let Some(s) = first_string_arg() {
                let mut imp = Import::new(string_value(w, s), ImportKind::Require, Walker::line(node));
                imp.deferred = in_function(node);
                if let Some(decl) = node.parent().filter(|p| p.kind() == "variable_declarator") {
                    if let Some(name) = decl.child_by_field_name("name") {
                        match name.kind() {
                            "identifier" => imp.namespace = Some(w.text(name).to_string()),
                            "object_pattern" => {
                                let mut c = name.walk();
                                for p in name.named_children(&mut c) {
                                    match p.kind() {
                                        "shorthand_property_identifier_pattern" => {
                                            let n = w.text(p).to_string();
                                            imp.bindings.push(Binding { imported: n.clone(), local: n });
                                        }
                                        "pair_pattern" => {
                                            if let (Some(k), Some(v)) =
                                                (w.field_text(p, "key"), w.field_text(p, "value"))
                                            {
                                                imp.bindings.push(Binding { imported: k.into(), local: v.into() });
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                w.facts.imports.push(imp);
            }
        }
        _ => callee(w, node, f, CallKind::Call),
    }
}

/// Is the node inside a function body? Then a `require()` or `import()` there runs when the function is
/// called, not while the file loads, so it cannot take part in a load-time cycle. A top-level `import()`
/// still counts as a load-time import: conservative, as it starts loading while the file runs.
fn in_function(node: Node<'_>) -> bool {
    let mut n = node.parent();
    while let Some(p) = n {
        if matches!(
            p.kind(),
            "function_declaration"
                | "function_expression"
                | "function"
                | "arrow_function"
                | "method_definition"
                | "generator_function_declaration"
                | "generator_function"
        ) {
            return true;
        }
        n = p.parent();
    }
    false
}

/// Records a call to `target` (an identifier or a member expression).
fn callee(w: &mut Walker<'_>, site: Node<'_>, target: Node<'_>, kind: CallKind) {
    match target.kind() {
        "identifier" => {
            let name = w.text(target);
            w.add_call(site, name, None, kind);
        }
        "member_expression" => {
            let Some(prop) = target.child_by_field_name("property") else { return };
            let name = w.text(prop);
            let qualifier = target.child_by_field_name("object").map(|o| match o.kind() {
                "identifier" | "this" | "super" | "member_expression" => w.text(o),
                _ => "?",
            });
            w.add_call(site, name, qualifier, kind);
        }
        "nested_identifier" => {
            let text = w.text(target);
            if let Some((q, n)) = text.rsplit_once('.') {
                w.add_call(site, n, Some(q), kind);
            }
        }
        _ => {}
    }
}
