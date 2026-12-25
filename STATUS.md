# Ronin Atlas — status

Updated 2026-12-25. Status: **alpha** (version 0.1.0).

Every required feature exists and was exercised by a test, a script or a capture of a real
repository. It is alpha, not usable, because it was built, tested and measured on Windows 11 only,
the CI workflow has never run, import and call resolution are heuristic, no screen reader was tried,
and nobody has reviewed it.

## What works (and how it was checked)

| Feature | Checked by |
|---|---|
| Indexing TypeScript, TSX, JavaScript, Python, Rust, Go with tree-sitter | 36 unit and extraction tests; four fixture repositories with exact expected edges, cycles, dead code and statuses; excalidraw (856 files) and Django (2,986 files) indexed |
| Import resolution per language, unresolved imports listed with reasons | fixture tests, CLI/API test |
| File graph, call graph with confidence, symbol impact | fixture tests, browser test, `file.png` |
| Runtime cycles and cycles through type or deferred imports, shortest loop each, `cycles --check` exit 3 | fixture tests, CLI test, `cycles.png`, `django-cycles.png` |
| Imports that do not run at load time (TS type-only and erased, Python `TYPE_CHECKING` and in-function, JS/TS `require()`/`import()` in functions) | extraction tests, fixture tests, browser test of the deferred tag |
| Dead-code candidates with confidence and reason, orphan files | fixture tests, browser test of the filter, `dead-code.png` |
| Complexity and nesting per function and file; hotspots | fixture tests, `hotspots.png` |
| Git history with renames, shallow boundaries, incremental reads; evolution by month and week | history test on a temporary git repository, `file.png`, `evolution.png` |
| Change impact with type toggle and co-change coupling | fixture tests, CLI/API test, browser test, `impact.png` |
| Architecture map, import network, seven plates, search and keyboard routes | 33-check browser test in headless Chrome, 11 browser captures |
| Incremental indexing | incremental test; measured 233 ms (excalidraw) and 521 ms (Django) after one edit |
| Read-only local server with a Host allow-list, GET/HEAD only, CSP | CLI/API test |
| Accessibility checks (contrast, names, focus, keyboard routes) | browser test, `docs/ACCESSIBILITY.md` |

Last test run: `cargo test --workspace` 54 passed, `npm run e2e` 33 passed, 0 failed
(`tests/last-run.txt`, 2026-12-25 05:34 UTC). `cargo fmt --check` and
`cargo clippy --workspace --all-targets -- -D warnings` pass.

Measurements: `docs/BENCHMARKS.md` (5 runs each, medians, on a shared machine; build of commit
9a0af92, re-indexing with the final build gave the same counts).

## Not done or not checked

- Linux and macOS: never built; `.github/workflows/ci.yml` never run.
- Browser rendering speed, and a measured sigma.js against cytoscape.js comparison.
- Clicking and hovering nodes in the WebGL graphs, map panning and zoom, the evolution keyboard
  cursor and the week view in the browser, `serve --index`, `serve --host`, the Vite dev proxy.
- Screen readers, 200% zoom, narrow windows, forced colours, touch.
- The Windows binary needs `vcruntime140.dll` (dynamic CRT).

## Next steps

See `ROADMAP.md`: CI on three platforms, a self-contained Windows binary, watch mode, rendering
measurements, faster cold history and fact storage, keyboard access to graph nodes and a screen-reader
pass.
