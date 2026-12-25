//! Index each fixture repository and check the exact graph, cycles, dead-code candidates and import
//! statuses it was written to produce. See tests/fixtures/README.md for what each fixture contains.

mod common;

use std::collections::BTreeSet;

use atlas_core::query::{self, ImpactTarget};
use common::*;

#[test]
fn typescript_fixture() {
    let ix = index_fixture("ts-app");
    let r = &ix.report;
    assert_eq!(r.files, 13);
    assert_eq!(r.parsed, 13);
    let store = ix.store();

    assert_eq!(
        edges(&store),
        set(&[
            edge("src/main.ts", "src/app.tsx"),
            edge("src/main.ts", "src/cycle/a.ts"),
            edge("src/main.ts", "src/types/model.ts"),
            edge("src/app.tsx", "src/ui/index.ts"),
            edge("src/app.tsx", "src/lazy.ts"),
            edge("src/ui/index.ts", "src/ui/button.tsx"),
            edge("src/ui/index.ts", "src/ui/icons.tsx"),
            edge("src/ui/button.tsx", "src/ui/icons.tsx"),
            edge("src/cycle/a.ts", "src/cycle/b.ts"),
            edge("src/cycle/b.ts", "src/cycle/c.ts"),
            edge("src/cycle/c.ts", "src/cycle/a.ts"),
            edge("src/types/model.ts", "src/types/format.ts"),
            type_edge("src/types/format.ts", "src/types/model.ts"),
            // Plain imports whose names are used only as types: TypeScript drops them.
            type_edge("src/types/model.ts", "src/types/schema.ts"),
            type_edge("src/types/schema.ts", "src/types/model.ts"),
        ])
    );
    // The model/format/schema loop exists only through type uses, so it is not a runtime cycle.
    assert_eq!(
        cycles(&store),
        set(&[
            cycle(true, &["src/cycle/a.ts", "src/cycle/b.ts", "src/cycle/c.ts"]),
            cycle(false, &["src/types/format.ts", "src/types/model.ts", "src/types/schema.ts"])
        ])
    );
    let model = query::file_detail(&store, id_of(&store, "src/types/model.ts")).unwrap().unwrap();
    let flags: Vec<(&str, bool, bool)> =
        model.imports.iter().map(|i| (i.spec.as_str(), i.type_only, i.elided)).collect();
    assert_eq!(flags, vec![("./format", false, false), ("./schema", true, true)]);
    // `import("./lazy")` inside App() runs when App is called, not when app.tsx loads: deferred.
    let g = query::file_graph(&store).unwrap();
    let (app, lazy) = (id_of(&store, "src/app.tsx"), id_of(&store, "src/lazy.ts"));
    let e = g.edges.iter().find(|e| e.s == app && e.t == lazy).unwrap();
    assert!(e.deferred && !e.type_only && !e.cycle);
    assert_eq!(g.edges.iter().filter(|e| e.deferred && !e.type_only).count(), 1);
    assert_eq!((r.runtime_cycles, r.cycles_with_type_imports), (1, 1));
    let sample: Vec<String> = query::cycles(&store, false).unwrap()[0].sample.iter().map(|f| f.path.clone()).collect();
    assert_eq!(sample.len(), 3);

    assert_eq!(
        dead(&store),
        set(&[
            d("src/cycle/c.ts", "deadHelper", "high"),
            d("src/ui/icons.tsx", "UnusedIcon", "medium"),
            d("src/orphan.ts", "lonely", "medium")
        ])
    );
    assert_eq!(orphans(&store), set(&["src/orphan.ts".to_string()]));
    assert_eq!(
        statuses(&store),
        set(&[
            st("src/app.tsx", "react", "external"),
            st("src/app.tsx", "./styles.css", "asset"),
            st("src/main.ts", "./missing", "unresolved")
        ])
    );
    let unresolved = query::unresolved(&store, 10).unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].line, 4);
}

#[test]
fn typescript_complexity_and_symbols() {
    let ix = index_fixture("ts-app");
    let store = ix.store();
    let c = query::file_detail(&store, id_of(&store, "src/cycle/c.ts")).unwrap().unwrap();
    let f = c.symbols.iter().find(|s| s.name == "c").unwrap();
    // `depth > 2 ? helper() : a()` is one decision point.
    assert_eq!((f.complexity, f.start_line, f.end_line), (2, 5, 8));
    assert_eq!(c.file.functions, 3);
    assert!(c.cycle.as_ref().is_some_and(|cy| cy.runtime && cy.size == 3));
    assert_eq!(c.imported_by.len(), 1);
    assert_eq!(c.imported_by[0].file.path, "src/cycle/b.ts");
    let dead = c.symbols.iter().find(|s| s.name == "deadHelper").unwrap();
    assert_eq!(dead.dead.as_ref().unwrap().confidence, "high");

    let g = query::symbol_graph(&store, id_of(&store, "src/cycle/c.ts")).unwrap().unwrap();
    let key = |path: &str, name: &str| {
        g.nodes.iter().find(|n| n.path == path && n.name == name).unwrap_or_else(|| panic!("{name}")).key.clone()
    };
    let has = |s: &str, t: &str, conf: &str| g.edges.iter().any(|e| e.s == s && e.t == t && e.confidence == conf);
    assert!(has(&key("src/cycle/c.ts", "c"), &key("src/cycle/c.ts", "helper"), "local"));
    assert!(has(&key("src/cycle/c.ts", "c"), &key("src/cycle/a.ts", "a"), "import"));
    assert!(has(&key("src/cycle/b.ts", "b"), &key("src/cycle/c.ts", "c"), "import"));
}

#[test]
fn typescript_impact() {
    let ix = index_fixture("ts-app");
    let store = ix.store();
    let c = id_of(&store, "src/cycle/c.ts");
    let imp = query::impact(&store, ImpactTarget::File(c), false).unwrap().unwrap();
    let got: Vec<(String, u32)> = imp.affected.iter().map(|a| (a.file.path.clone(), a.distance)).collect();
    assert_eq!(got, vec![("src/cycle/b.ts".into(), 1), ("src/cycle/a.ts".into(), 2), ("src/main.ts".into(), 3)]);
    assert_eq!(imp.by_distance, vec![1, 1, 1]);

    // format.ts only reaches model.ts through `import type`: impact differs with and without types.
    let model = id_of(&store, "src/types/model.ts");
    let runtime: Vec<String> = query::impact(&store, ImpactTarget::File(model), false)
        .unwrap()
        .unwrap()
        .affected
        .into_iter()
        .map(|a| a.file.path)
        .collect();
    let with_types: Vec<String> = query::impact(&store, ImpactTarget::File(model), true)
        .unwrap()
        .unwrap()
        .affected
        .into_iter()
        .map(|a| a.file.path)
        .collect();
    assert_eq!(runtime, vec!["src/main.ts"]);
    assert_eq!(with_types, vec!["src/main.ts", "src/types/format.ts", "src/types/schema.ts"]);

    // A deferred import still runs once its function is called, so impact follows it.
    let lazy = id_of(&store, "src/lazy.ts");
    let reached: Vec<String> = query::impact(&store, ImpactTarget::File(lazy), false)
        .unwrap()
        .unwrap()
        .affected
        .into_iter()
        .map(|a| a.file.path)
        .collect();
    assert_eq!(reached, vec!["src/app.tsx", "src/main.ts"]);

    // Symbol impact follows resolved calls: formatUser <- describe <- start <- main.ts module code.
    let format = id_of(&store, "src/types/format.ts");
    let detail = query::file_detail(&store, format).unwrap().unwrap();
    let ord = detail.symbols.iter().find(|s| s.name == "formatUser").unwrap().ord;
    let imp = query::impact(&store, ImpactTarget::Symbol(format, ord), false).unwrap().unwrap();
    let syms: Vec<(String, u32)> = imp.symbols.iter().map(|s| (s.name.clone(), s.distance)).collect();
    assert!(syms.contains(&("describe".into(), 1)), "{syms:?}");
    assert!(syms.contains(&("start".into(), 2)), "{syms:?}");
    assert_eq!(
        imp.affected.iter().map(|a| a.file.path.as_str()).collect::<Vec<_>>(),
        vec!["src/types/model.ts", "src/main.ts"]
    );

    assert!(query::impact(&store, ImpactTarget::File(9_999), false).unwrap().is_none());
    assert!(query::impact(&store, ImpactTarget::Symbol(format, 9_999), false).unwrap().is_none());
}

#[test]
fn python_fixture() {
    let ix = index_fixture("py-pkg");
    assert_eq!(ix.report.files, 7);
    let store = ix.store();
    assert_eq!(
        edges(&store),
        set(&[
            edge("shop/__init__.py", "shop/cart.py"),
            edge("shop/cart.py", "shop/pricing.py"),
            edge("shop/cart.py", "shop/inventory.py"),
            edge("shop/pricing.py", "shop/discounts.py"),
            edge("shop/discounts.py", "shop/pricing.py"),
            edge("scripts/report.py", "shop/cart.py"),
            edge("tests/test_cart.py", "shop/cart.py"),
            // `from shop.cart import Cart` inside `audit()`: deferred, not type-only.
            edge("shop/inventory.py", "shop/cart.py"),
            // Under `if TYPE_CHECKING:`: never runs.
            ("shop/pricing.py".to_string(), "shop/cart.py".to_string(), true),
        ])
    );
    // Only discounts <-> pricing loops at load time; the deferred and the TYPE_CHECKING imports
    // close a wider loop that never runs as one.
    assert_eq!(
        cycles(&store),
        set(&[
            cycle(true, &["shop/discounts.py", "shop/pricing.py"]),
            cycle(false, &["shop/cart.py", "shop/discounts.py", "shop/inventory.py", "shop/pricing.py"]),
        ])
    );
    let g = query::file_graph(&store).unwrap();
    let (inventory, cart) = (id_of(&store, "shop/inventory.py"), id_of(&store, "shop/cart.py"));
    let back = g.edges.iter().find(|e| e.s == inventory && e.t == cart).unwrap();
    assert!(back.deferred && !back.type_only && !back.cycle && back.cycle_all);
    // A deferred import still runs, so a change to cart.py reaches inventory.py; the type-only
    // import of pricing.py does not count unless type imports are followed.
    let reached = |types: bool| -> BTreeSet<String> {
        query::impact(&store, ImpactTarget::File(cart), types)
            .unwrap()
            .unwrap()
            .affected
            .into_iter()
            .map(|a| a.file.path)
            .collect()
    };
    assert!(reached(false).contains("shop/inventory.py") && !reached(false).contains("shop/pricing.py"));
    assert!(reached(true).contains("shop/pricing.py"));
    assert_eq!(
        dead(&store),
        set(&[
            d("shop/pricing.py", "_unused_rounding", "high"),
            d("shop/discounts.py", "legacy_discount", "medium"),
            d("shop/cart.py", "fetch_prices", "medium"),
            d("shop/inventory.py", "audit", "medium"),
        ])
    );
    assert_eq!(orphans(&store), set(&["scripts/report.py".to_string()]));
    assert_eq!(
        statuses(&store),
        set(&[
            st("shop/cart.py", "requests", "external"),
            st("shop/inventory.py", "logging", "external"),
            st("shop/pricing.py", "typing", "external"),
        ])
    );

    // `inventory.reserve(item)` resolves through the module binding of `from . import inventory`.
    let g = query::symbol_graph(&store, id_of(&store, "shop/inventory.py")).unwrap().unwrap();
    let reserve = g.nodes.iter().find(|n| n.name == "reserve").unwrap().key.clone();
    let add = g.nodes.iter().find(|n| n.name == "add").unwrap().key.clone();
    assert!(g.edges.iter().any(|e| e.s == add && e.t == reserve && e.confidence == "import"));

    let run = query::file_detail(&store, id_of(&store, "shop/cart.py")).unwrap().unwrap();
    let checkout = run.symbols.iter().find(|s| s.name == "checkout").unwrap();
    assert_eq!(
        (checkout.kind.as_str(), checkout.container.as_deref(), checkout.complexity),
        ("method", Some("Cart"), 2)
    );
}

#[test]
fn rust_fixture() {
    let ix = index_fixture("rust-crate");
    assert_eq!(ix.report.files, 5);
    let store = ix.store();
    assert_eq!(
        edges(&store),
        set(&[
            edge("src/lib.rs", "src/graph.rs"),
            edge("src/lib.rs", "src/parse.rs"),
            edge("src/lib.rs", "src/util.rs"),
            edge("src/graph.rs", "src/parse.rs"),
            edge("src/parse.rs", "src/graph.rs"),
            edge("src/parse.rs", "src/util.rs"),
        ])
    );
    assert_eq!(cycles(&store), set(&[cycle(true, &["src/graph.rs", "src/parse.rs"])]));
    // Only the two edges inside the cycle are cycle edges; parse.rs -> util.rs leaves it.
    let g = query::file_graph(&store).unwrap();
    let path = |id: i64| g.nodes.iter().find(|n| n.id == id).unwrap().path.clone();
    let mut in_cycle: Vec<(String, String)> =
        g.edges.iter().filter(|e| e.cycle).map(|e| (path(e.s), path(e.t))).collect();
    in_cycle.sort();
    assert_eq!(
        in_cycle,
        vec![
            ("src/graph.rs".to_string(), "src/parse.rs".to_string()),
            ("src/parse.rs".to_string(), "src/graph.rs".to_string())
        ]
    );
    assert_eq!(g.edges.iter().filter(|e| e.cycle_all).count(), 2);
    // `run` is public API of lib.rs, `default` implements a trait and `parses_nothing` is a test:
    // none of them is a candidate.
    assert_eq!(
        dead(&store),
        set(&[
            d("src/graph.rs", "unused_api", "medium"),
            d("src/graph.rs", "private_dead", "high"),
            d("src/parse.rs", "never_called", "high"),
            d("src/orphan.rs", "not_compiled", "medium"),
        ])
    );
    let reasons: Vec<(String, String)> =
        query::dead_code(&store, 100).unwrap().orphans.into_iter().map(|o| (o.file.path, o.reason)).collect();
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0].0, "src/orphan.rs");
    assert!(reasons[0].1.contains("mod"), "{}", reasons[0].1);
    assert!(statuses(&store).is_empty(), "{:?}", outside_imports(&store));

    // Graph::new is called from parse.rs through `use crate::graph::Graph` and `Graph::new()`.
    let g = query::symbol_graph(&store, id_of(&store, "src/graph.rs")).unwrap().unwrap();
    let new = g.nodes.iter().find(|n| n.name == "new" && n.path == "src/graph.rs").unwrap().key.clone();
    let parse = g.nodes.iter().find(|n| n.name == "parse" && n.path == "src/parse.rs").unwrap().key.clone();
    assert!(g.edges.iter().any(|e| e.s == parse && e.t == new && e.confidence == "import"));
}

#[test]
fn go_fixture() {
    let ix = index_fixture("go-mod");
    assert_eq!(ix.report.files, 4);
    let store = ix.store();
    // main.go imports the whole package, but only store.go is used, so only that edge is drawn.
    assert_eq!(
        edges(&store),
        set(&[
            edge("cmd/app/main.go", "internal/store/store.go"),
            edge("internal/store/store.go", "internal/store/seed.go")
        ])
    );
    assert!(cycles(&store).is_empty());
    assert_eq!(
        dead(&store),
        set(&[d("internal/store/seed.go", "unusedSeed", "high"), d("internal/store/legacy.go", "Legacy", "medium")])
    );
    assert_eq!(statuses(&store), set(&[st("cmd/app/main.go", "fmt", "external")]));
    let store_go = query::file_detail(&store, id_of(&store, "internal/store/store.go")).unwrap().unwrap();
    let count = store_go.symbols.iter().find(|s| s.name == "Count").unwrap();
    assert_eq!((count.kind.as_str(), count.container.as_deref(), count.complexity), ("method", Some("Store"), 2));
}

#[test]
fn overview_hotspots_search() {
    let ix = index_fixture("ts-app");
    let store = ix.store();
    let o = query::overview(&store).unwrap();
    assert_eq!(
        (o.files, o.runtime_cycles, o.files_in_runtime_cycles, o.cycles_with_type_imports, o.orphans),
        (13, 1, 3, 1, 1)
    );
    assert_eq!((o.dead_candidates, o.dead_high), (3, 1));
    assert_eq!((o.imports.unresolved, o.imports.external, o.imports.asset), (1, 1, 1));
    assert!(o.git.is_none());
    assert_eq!(o.repo_name, "ts-app");

    let h = query::hotspots(&store, 5).unwrap();
    assert!(!h.has_history);
    assert_eq!(h.files.len(), 5);
    assert!(h.files.windows(2).all(|w| w[0].score >= w[1].score));

    let s = query::search(&store, "Button", 10).unwrap();
    assert_eq!(s.symbols[0].name, "Button");
    assert_eq!(s.symbols[0].file.path, "src/ui/button.tsx");
    let s = query::search(&store, "cycle/", 10).unwrap();
    assert_eq!(s.files.len(), 3);
    // LIKE wildcards in the query are matched literally.
    assert!(query::search(&store, "%", 10).unwrap().files.is_empty());
    assert!(query::search(&store, "   ", 10).unwrap().symbols.is_empty());
}

#[test]
fn search_text_with_a_nul_matches_nothing() {
    let ix = index_fixture("ts-app");
    let store = ix.store();
    // SQLite's LIKE stops at a NUL, so "\0" searched as "%" (every file and symbol) and "cycle\0zz"
    // as "cycle". No path or name contains a NUL.
    for q in ["\0", " \0 ", "cycle\0zz"] {
        let s = query::search(&store, q, 50).unwrap();
        assert!(
            s.files.is_empty() && s.symbols.is_empty(),
            "{q:?} matched {} files, {} symbols",
            s.files.len(),
            s.symbols.len()
        );
    }
    assert_eq!(query::search(&store, "cycle", 50).unwrap().files.len(), 3, "a plain search still works");
}

/// Declaration files, `declare global` blocks and methods of object literals are reached by the
/// compiler or by whoever receives the object: none of them is a dead-code candidate.
#[test]
fn declarations_and_object_methods_are_not_dead() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("decl");
    let write = |p: &str, body: &str| {
        let f = repo.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, body).unwrap();
    };
    write("src/global.d.ts", "interface Clipboard { extra: number }\ndeclare const VERSION: string;\n");
    write("src/env.ts", "declare global {\n  interface Window { atlas: number }\n}\nexport const env = 1;\n");
    write(
        "src/plugin.ts",
        "export const plugin = {\n  name: \"p\",\n  transform(code: string) {\n    return code;\n  },\n};\n",
    );
    write("src/dead.ts", "function unused(): number {\n  return 1;\n}\nexport const used = 2;\n");
    write(
        "src/main.ts",
        "import { env } from \"./env\";\nimport { plugin } from \"./plugin\";\nimport { used } from \"./dead\";\nconsole.log(env, plugin, used);\n",
    );
    let db = dir.path().join("atlas.db");
    let report = atlas_core::index::index_repository(&repo, &db, &no_git()).unwrap();
    assert_eq!(report.files, 5);
    let store = atlas_core::store::Store::open_read_only(&db).unwrap();
    assert_eq!(dead(&store), set(&[d("src/dead.ts", "unused", "high")]));
}
