# Ronin Atlas — status

Updated 2026-12-25. Status: **alpha** (version 0.1.0 plus the review fixes listed in CHANGELOG under
Unreleased).

Every required feature exists and was exercised by a test, a script or a capture of a real
repository. An independent review on 2026-12-25 ([VERIFICATION.md](VERIFICATION.md), verdict
**verified with issues**) did three things:

- It reproduced the build, the tests and the benchmarks from a clean export.
- It confirmed that the 14 screenshots are real captures.
- It fixed six defects. The worst was that `atlas index --db` dropped the tables of another
  program's SQLite file.

The project stays alpha for these reasons:

- It was built, tested and measured on Windows 11 only.
- The CI workflow has never run.
- Import and call resolution are heuristic.
- No screen reader was tried.

## What works (and how it was checked)

| Feature | Checked by |
|---|---|
| Indexing TypeScript, TSX, JavaScript, Python, Rust, Go with tree-sitter | 37 unit and extraction tests in atlas-core; four fixture repositories with exact expected edges, cycles, dead code and statuses; excalidraw (856 files) and Django (2,986 files) indexed |
| Import resolution per language, unresolved imports listed with reasons | fixture tests, CLI/API test |
| File graph, call graph with confidence, symbol impact | fixture tests, browser test, `file.png`, `review-file-calls.png` |
| Runtime cycles and cycles through type or deferred imports, shortest loop each, `cycles --check` exit 3 | fixture tests, CLI test, `cycles.png`, `django-cycles.png` |
| Imports that do not run at load time (TS type-only and erased, Python `TYPE_CHECKING` and in-function, JS/TS `require()`/`import()` in functions) | extraction tests, fixture tests, browser test of the deferred tag |
| Dead-code candidates with confidence and reason, orphan files | fixture tests, browser test of the filter, `dead-code.png` |
| Complexity and nesting per function and file; hotspots | fixture tests, `hotspots.png` |
| Git history with renames, shallow boundaries, incremental reads; evolution by month and week | history test on a temporary git repository, `file.png`, `evolution.png`, `review-evolution-weeks.png` |
| Change impact with type toggle and co-change coupling | fixture tests, CLI/API test, browser test, `impact.png` |
| Architecture map, import network, seven plates, search and keyboard routes; hover and click on network nodes, keyboard pan and zoom of the map, `?file=` links | 33-check browser test in headless Chrome, 11 browser captures, 6 review captures |
| Incremental indexing; an unreadable file is reported and retried, not stored empty | incremental tests; measured 233 ms (excalidraw) and 521 ms (Django) after one edit |
| A database that Atlas did not write is refused and left untouched | store unit test; reproduced by hand on 0.1.0 and re-checked on the fixed build |
| Read-only local server: `Host` check (localhost and IP addresses served, other names refused), GET/HEAD only, CSP, JSON errors | CLI/API test, server unit tests; `serve --host 127.0.0.2` and `serve --index` run by hand |
| Accessibility checks (contrast, names, focus, keyboard routes) | browser test, `docs/ACCESSIBILITY.md` |

## Last test run

- `cargo test --workspace`: 57 passed. `npm run e2e`: 33 passed. 0 failed (`tests/last-run.txt`,
  2026-12-25 06:26 UTC, commit 904963b).
- The same results came from a clean export of that commit, where `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings` also pass.

## Measurements

- `docs/BENCHMARKS.md` has the builder's figures: 5 runs each, medians, on a shared machine, with
  the build of commit 9a0af92.
- The review re-ran the benchmark on the build of fb32a59 (3 runs) and matched or beat every
  figure (VERIFICATION.md, section 5).

## Not done or not checked

- Linux and macOS: never built; `.github/workflows/ci.yml` never run.
- `../../builds/ronin-atlas/atlas-0.1.0-windows-x64.exe` is the build from before the review and
  lacks its fixes. Rebuild it from this tree before handing it out.
- Browser rendering speed, and a measured sigma.js against cytoscape.js comparison.
- Double-clicking graph nodes, and mouse pan and zoom of the map.
- `serve --host 0.0.0.0` from another machine, and the Vite dev proxy.
- Screen readers, 200% zoom, narrow windows, forced colours, touch.
- The Windows binary needs `vcruntime140.dll` (dynamic CRT).
- The review's open issues, all medium or low: VERIFICATION.md, section 10.

## Next steps

See `ROADMAP.md`:

- CI on three platforms;
- a self-contained Windows binary;
- watch mode;
- rendering measurements;
- faster cold history and fact storage;
- keyboard access to graph nodes and a screen-reader pass.

From the review: keep the derived tables when nothing changed, and check the options before the
index file is created.
