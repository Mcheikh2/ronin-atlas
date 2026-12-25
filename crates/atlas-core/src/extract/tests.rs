use super::Extractor;
use crate::lang::Lang;
use crate::model::{CallKind, FileFacts, ImportKind, SymbolKind, flags};

fn facts(lang: Lang, path: &str, src: &str) -> FileFacts {
    Extractor::new().extract(lang, path, src).expect("extract")
}

fn sym<'a>(f: &'a FileFacts, name: &str) -> &'a crate::model::Symbol {
    f.symbols.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no symbol {name}: {:?}", f.symbols))
}

const TSX: &str = r#"import React, { useState as useS, type FC } from "react";
import type { Props } from "./types";
import * as utils from "../utils";
export { helper, other as renamed } from "./helper";
export * from "./all";
// a comment line
export default function App({ x }: Props) {
  const [v] = useS(0);
  if (x && v || !x) { return <Panel a={1}><Item /></Panel>; }
  return x ? utils.format(v) : null;
}
export const arrow = async (a: number): Promise<number> => a ?? 1;
class Store extends Base implements I {
  handle = () => { this.save(); };
  save(): void { for (const k of []) { while (true) { switch (k) { case 1: break; default: } } } }
}
const lazy = import("./lazy");
const { a, b: bee } = require("./req");
new Store();
interface I { m(): void }
type T = { a: Props };
enum E { A }
export { Store };
"#;

#[test]
fn typescript_symbols_and_exports() {
    let f = facts(Lang::Tsx, "src/App.tsx", TSX);
    let app = sym(&f, "App");
    assert_eq!(app.kind, SymbolKind::Function);
    assert!(app.exported && app.has(flags::DEFAULT_EXPORT));
    // 1 + if + && + || + ternary
    assert_eq!(app.complexity, 5);
    assert_eq!(app.max_nesting, 1);
    let arrow = sym(&f, "arrow");
    assert_eq!((arrow.kind, arrow.exported, arrow.complexity), (SymbolKind::Function, true, 2));
    let store = sym(&f, "Store");
    assert_eq!(store.kind, SymbolKind::Class);
    assert!(store.exported, "exported through `export {{ Store }}`");
    let save = sym(&f, "save");
    assert_eq!((save.kind, save.container.as_deref()), (SymbolKind::Method, Some("Store")));
    // for + while + one case (default is not a decision)
    assert_eq!(save.complexity, 4);
    assert_eq!(save.max_nesting, 3);
    assert_eq!(sym(&f, "handle").kind, SymbolKind::Method);
    assert_eq!(sym(&f, "I").kind, SymbolKind::Interface);
    assert_eq!(sym(&f, "T").kind, SymbolKind::TypeAlias);
    assert_eq!(sym(&f, "E").kind, SymbolKind::Enum);
    assert!(f.symbols.iter().all(|s| s.name != "lazy"), "import() results are not symbols");
    assert_eq!(f.lines, 23);
    assert_eq!(f.code_lines, 22, "the comment line is not code");
}

#[test]
fn typescript_imports() {
    let f = facts(Lang::Tsx, "src/App.tsx", TSX);
    let by_spec = |s: &str| f.imports.iter().find(|i| i.spec == s).unwrap_or_else(|| panic!("no import {s}"));
    let react = by_spec("react");
    assert_eq!(react.bindings.len(), 3);
    assert_eq!(react.bindings[0].imported, "default");
    assert_eq!((react.bindings[1].imported.as_str(), react.bindings[1].local.as_str()), ("useState", "useS"));
    assert!(!react.type_only);
    assert!(by_spec("./types").type_only);
    assert_eq!(by_spec("../utils").namespace.as_deref(), Some("utils"));
    let helper = by_spec("./helper");
    assert!(helper.reexport);
    assert_eq!(helper.bindings[1].local, "renamed");
    assert!(by_spec("./all").wildcard);
    assert_eq!(by_spec("./lazy").kind, ImportKind::Dynamic);
    let req = by_spec("./req");
    assert_eq!(req.kind, ImportKind::Require);
    assert_eq!(req.bindings[1].local, "bee");
}

#[test]
fn typescript_calls() {
    let f = facts(Lang::Tsx, "src/App.tsx", TSX);
    let app = f.symbols.iter().position(|s| s.name == "App").map(|i| i as u32);
    let names: Vec<(&str, Option<&str>, CallKind)> =
        f.calls.iter().filter(|c| c.caller == app).map(|c| (c.name.as_str(), c.qualifier.as_deref(), c.kind)).collect();
    assert!(names.contains(&("useS", None, CallKind::Call)));
    assert!(names.contains(&("Panel", None, CallKind::Jsx)));
    assert!(names.contains(&("Item", None, CallKind::Jsx)));
    assert!(names.contains(&("format", Some("utils"), CallKind::Call)));
    assert!(f.calls.iter().any(|c| c.name == "Store" && c.kind == CallKind::New && c.caller.is_none()));
    assert!(f.calls.iter().any(|c| c.name == "save" && c.qualifier.as_deref() == Some("this")));
    // references: `Props` is used inside App's signature
    assert!(f.refs.iter().any(|(c, n)| *c == app && n == "Props"));
}

const PY: &str = r#"import os, sys as system
import pkg.sub.mod
from . import sibling
from ..parent import thing as t, other
from .m import *
__all__ = ["run", "Foo"]

@decorator
def run(a, b=1):
    """Docstring."""
    if a and b or not a:
        for i in range(3):
            pass
    elif b:
        return [x for x in a if x]
    return helper(a) if a else obj.method()

class Foo(Base):
    def __init__(self):
        self.run()

def _private():
    return pkg.sub.mod.call()
"#;

#[test]
fn python_facts() {
    let f = facts(Lang::Python, "pkg/core.py", PY);
    assert_eq!(f.imports.len(), 6);
    let sys = f.imports.iter().find(|i| i.spec == "sys").unwrap();
    assert_eq!(sys.namespace.as_deref(), Some("system"));
    let parent = f.imports.iter().find(|i| i.spec == "parent").unwrap();
    assert_eq!((parent.kind, parent.level), (ImportKind::PythonFrom, 2));
    assert_eq!(parent.bindings[0].local, "t");
    let sibling = f.imports.iter().find(|i| i.level == 1 && i.spec.is_empty()).unwrap();
    assert_eq!(sibling.bindings[0].imported, "sibling");
    assert!(f.imports.iter().any(|i| i.spec == "m" && i.wildcard));

    let run = sym(&f, "run");
    assert!(run.has(flags::DECORATED));
    // 1 + if + and + or + for + elif + comprehension for + comprehension if + conditional expression
    assert_eq!(run.complexity, 9);
    assert_eq!(run.max_nesting, 2);
    assert!(run.exported, "listed in __all__");
    let init = sym(&f, "__init__");
    assert_eq!((init.kind, init.container.as_deref()), (SymbolKind::Method, Some("Foo")));
    assert!(init.has(flags::ENTRY));
    assert!(!sym(&f, "_private").exported);
    assert!(f.calls.iter().any(|c| c.name == "call" && c.qualifier.as_deref() == Some("pkg.sub.mod")));
    assert!(f.calls.iter().any(|c| c.name == "run" && c.qualifier.as_deref() == Some("self")));
}

const RS: &str = r#"mod inner;
pub mod outer { pub mod deep; pub fn f() {} }
use crate::graph::{tarjan, Scc as S};
use super::model::*;
pub use std::collections::HashMap;
/// A thing.
pub struct Foo { a: u32 }
impl Foo {
    pub fn new() -> Self { Self::helper(); crate::store::open(); Foo { a: 1 } }
    fn helper() {}
}
impl Display for Foo { fn fmt(&self) {} }
pub trait T { fn m(&self); fn d(&self) {} }
#[test]
fn test_x() { let v = x.y().unwrap_or(1); match v { 1 => {}, 2 => {}, _ => {} } if a && b {} println!("{}", v); }
#[get("/")]
fn handler() {}
macro_rules! mac { () => {} }
fn main() {}
"#;

#[test]
fn rust_facts() {
    let f = facts(Lang::Rust, "src/lib.rs", RS);
    let mods: Vec<(&str, &[String])> = f
        .imports
        .iter()
        .filter(|i| i.kind == ImportKind::RustMod)
        .map(|i| (i.spec.as_str(), i.scope.as_slice()))
        .collect();
    assert_eq!(mods.len(), 2);
    assert_eq!(mods[0].0, "inner");
    assert_eq!((mods[1].0, mods[1].1.to_vec()), ("deep", vec!["outer".to_string()]));
    let uses: Vec<&str> = f.imports.iter().filter(|i| i.kind == ImportKind::RustUse).map(|i| i.spec.as_str()).collect();
    assert_eq!(uses, vec!["crate::graph::tarjan", "crate::graph::Scc", "super::model", "std::collections::HashMap"]);
    let scc = f.imports.iter().find(|i| i.spec == "crate::graph::Scc").unwrap();
    assert_eq!(scc.bindings[0].local, "S");
    assert!(f.imports.iter().find(|i| i.spec == "super::model").unwrap().wildcard);
    assert!(f.imports.iter().find(|i| i.spec.ends_with("HashMap")).unwrap().reexport);
    assert!(f.imports.iter().any(|i| i.kind == ImportKind::RustPath && i.spec == "crate::store::open"));

    let new = sym(&f, "new");
    assert_eq!((new.kind, new.container.as_deref(), new.exported), (SymbolKind::Method, Some("Foo"), true));
    assert!(sym(&f, "fmt").has(flags::TRAIT_IMPL));
    assert!(sym(&f, "d").has(flags::TRAIT_IMPL));
    let t = sym(&f, "test_x");
    assert!(t.has(flags::TEST));
    // 1 + match (3 arms → 2) + if + &&
    assert_eq!(t.complexity, 5);
    assert!(sym(&f, "handler").has(flags::DECORATED));
    assert!(sym(&f, "main").has(flags::ENTRY));
    assert_eq!(sym(&f, "mac").kind, SymbolKind::Macro);
    assert_eq!(sym(&f, "outer").kind, SymbolKind::Module);
    assert!(f.calls.iter().any(|c| c.name == "helper" && c.qualifier.as_deref() == Some("Self")));
    assert!(f.calls.iter().any(|c| c.name == "println" && c.kind == CallKind::Macro));
}

const GO: &str = r#"package main

import (
	"fmt"
	alias "example.com/m/internal/util"
	. "strings"
)

type Server struct{ x int }
type Handler interface{ Serve() }

func (s *Server) Run(a int) error {
	if a > 0 && s.x < 1 {
		for i := 0; i < a; i++ {
			switch i {
			case 1:
			default:
			}
		}
	}
	alias.Do(fmt.Sprintf("%d", a))
	var h util.Thing
	return nil
}

func main() { s := &Server{}; s.Run(1); helper() }
"#;

#[test]
fn go_facts() {
    let f = facts(Lang::Go, "cmd/server/main.go", GO);
    assert_eq!(f.package.as_deref(), Some("main"));
    assert_eq!(f.imports.len(), 3);
    assert_eq!(f.imports[0].namespace.as_deref(), Some("fmt"));
    assert_eq!(f.imports[1].namespace.as_deref(), Some("alias"));
    assert!(f.imports[2].wildcard);
    let run = sym(&f, "Run");
    assert_eq!((run.kind, run.container.as_deref(), run.exported), (SymbolKind::Method, Some("Server"), true));
    // 1 + if + && + for + case
    assert_eq!(run.complexity, 5);
    assert_eq!(run.max_nesting, 3);
    assert!(sym(&f, "main").has(flags::ENTRY));
    assert_eq!(sym(&f, "Server").kind, SymbolKind::Struct);
    assert_eq!(sym(&f, "Handler").kind, SymbolKind::Interface);
    assert!(f.calls.iter().any(|c| c.name == "Do" && c.qualifier.as_deref() == Some("alias")));
    assert!(f.calls.iter().any(|c| c.name == "Thing" && c.kind == CallKind::TypeRef));
}

#[test]
fn broken_source_is_counted_not_fatal() {
    let f = facts(Lang::TypeScript, "src/broken.ts", "export function ok() { return 1 }\nfunction (( {\n");
    assert!(f.parse_errors > 0);
    assert_eq!(sym(&f, "ok").kind, SymbolKind::Function);
}

#[test]
fn deep_nesting_does_not_overflow() {
    // 20k chained additions build a very deep left-recursive tree; the walk is iterative.
    let src = format!("const x = {};\n", vec!["1"; 20_000].join(" + "));
    let f = facts(Lang::JavaScript, "gen.js", &src);
    assert_eq!(f.lines, 1);
}

#[test]
fn test_files_are_flagged() {
    let f = facts(Lang::TypeScript, "src/__tests__/a.test.ts", "export function helper() {}");
    assert!(sym(&f, "helper").has(flags::TEST));
    let g = facts(Lang::Go, "pkg/a_test.go", "package pkg\nfunc TestA(t *testing.T) {}\n");
    assert!(sym(&g, "TestA").has(flags::TEST));
}

#[test]
fn typescript_import_elision() {
    let src = r#"import { A } from "./a";
import { B } from "./b";
import C from "./c";
import { D } from "./d";
import * as E from "./e";
import { F } from "./f";
import { G } from "./g";
import { H } from "./h";
import { I } from "./i";
import { J } from "./j";
import type { K } from "./k";
import { L } from "./l";
import { M } from "./m";
import "./side-effect";
export { G };
export class X extends J implements I {
  run(b: B): void { A(); const d = make<D>(); const e: E.T = d as H; const o = { M }; }
}
type Q = typeof L;
export const el = <C />;
"#;
    let f = facts(Lang::Tsx, "x.tsx", src);
    let elided: Vec<&str> = f.imports.iter().filter(|i| i.elided).map(|i| i.spec.as_str()).collect();
    assert_eq!(elided, vec!["./b", "./d", "./e", "./f", "./h", "./i", "./l"]);
    let k = f.imports.iter().find(|i| i.spec == "./k").unwrap();
    assert!(k.type_only && !k.elided);
    // Plain JavaScript has no import elision.
    let js = facts(Lang::JavaScript, "x.js", "import { F } from \"./f\";\nexport const y = 1;\n");
    assert!(!js.imports[0].elided);
}

#[test]
fn ambient_and_object_members_are_flagged() {
    let src = r#"declare global {
  interface Window { atlas: number }
}
declare module "csstype" {
  interface Properties { gap?: string }
}
export default defineConfig({
  build() { return 1; },
});
class Panel {
  draw() {}
}
interface Local { a: number }
"#;
    let f = facts(Lang::TypeScript, "src/env.ts", src);
    assert!(sym(&f, "Window").has(flags::AMBIENT));
    assert!(sym(&f, "Properties").has(flags::AMBIENT));
    let build = sym(&f, "build");
    assert!(build.has(flags::OBJECT_MEMBER) && !build.has(flags::AMBIENT));
    let draw = sym(&f, "draw");
    assert!(!draw.has(flags::OBJECT_MEMBER) && !draw.has(flags::AMBIENT));
    assert!(!sym(&f, "Local").has(flags::AMBIENT));
}

#[test]
fn ecmascript_imports_inside_functions_are_deferred() {
    let src = r#"const a = require("./a");
void import("./b");
function f() { return require("./c"); }
const g = () => import("./d");
const h = function () { return import("./e"); };
class K { m() { return import("./f"); } static s = require("./g"); get p() { return require("./h"); } }
function* gen() { yield import("./i"); }
export const routes = [{ path: "/", load: () => import("./j") }];
"#;
    for lang in [Lang::TypeScript, Lang::JavaScript] {
        let f = facts(lang, "src/deferred.ts", src);
        let flags: Vec<(&str, bool)> = f.imports.iter().map(|i| (i.spec.as_str(), i.deferred)).collect();
        assert_eq!(
            flags,
            vec![
                ("./a", false),
                ("./b", false),
                ("./c", true),
                ("./d", true),
                ("./e", true),
                ("./f", true),
                ("./g", false),
                ("./h", true),
                ("./i", true),
                ("./j", true),
            ],
            "{lang:?}"
        );
    }
}

#[test]
fn python_imports_that_do_not_run_at_load() {
    let src = "from typing import TYPE_CHECKING\nimport typing\n\nif TYPE_CHECKING:\n    from shop.cart import Cart\nelse:\n    import json\n\nif typing.TYPE_CHECKING:\n    import decimal\n\ntry:\n    import ujson\nexcept ImportError:\n    ujson = None\n\n\ndef total(cart):\n    from shop.discounts import apply\n    return apply(cart)\n\n\nclass Report:\n    import csv\n\n    def render(self):\n        import io\n        return io\n";
    let f = facts(Lang::Python, "shop/pricing.py", src);
    let flags: Vec<(&str, bool, bool)> = f.imports.iter().map(|i| (i.spec.as_str(), i.type_only, i.deferred)).collect();
    assert_eq!(
        flags,
        vec![
            ("typing", false, false),
            ("typing", false, false),
            ("shop.cart", true, false),
            ("json", false, false),
            ("decimal", true, false),
            ("ujson", false, false),
            ("shop.discounts", false, true),
            ("csv", false, false),
            ("io", false, true),
        ]
    );
}
