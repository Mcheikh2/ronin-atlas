# Ronin Atlas — status

Updated 2026-12-25. Status: **alpha**, version 0.1.1 (CHANGELOG). The release archive
`../../builds/ronin-atlas/atlas-0.1.1-windows-x64.zip` was built from commit 1551b1e, with
`SHA256SUMS.txt` and `BUILD.txt` beside it.

Every required feature exists and was exercised by a test, a script or a capture of a real
repository. An independent review on 2026-12-25 ([VERIFICATION.md](VERIFICATION.md), verdict
**verified with issues**) did three things:

- It reproduced the build, the tests and the benchmarks from a clean export.
- It confirmed that the 14 screenshots are real captures.
- It fixed six defects. The worst was that `atlas index --db` dropped the tables of another
  program's SQLite file.

The wave-2 fixes that followed (VERIFICATION.md, "Wave 2 fixes"):

- Rebuilt the release from a commit as a zip with the licence texts it needs, and removed the 0.1.0
  executable, which still had the six defects.
- Checked that the binary extracted from the zip has the review's fixes. The program-level
  regression tests (defects 1 to 4 and the wave-2 fixes) all pass against it and all fail against
  0.1.0. The UI fixes (defects 5 and 6) are covered by the browser test run against it and by the
  review's six captures, taken again from it.
- Fixed five of the review's low issues: label sizes in three charts, `-wal`/`-shm` files left
  behind, files left by a failed index, a NUL in search text matching everything, and palette
  copies in the browser test. DECISIONS section 10 now links its sources.
- Corrected `rust-version` from 1.85 to 1.90, the minimum the locked dependencies need.

The project stays alpha for these reasons:

- It was built, tested and measured on Windows 11 only.
- The CI workflow has never run.
- Import and call resolution are heuristic.
- No screen reader was tried.

## What works (and how it was checked)

| Feature | Checked by |
|---|---|
| Indexing TypeScript, TSX, JavaScript, Python, Rust, Go with tree-sitter | 39 unit and extraction tests in atlas-core; four fixture repositories with exact expected edges, cycles, dead code and statuses; excalidraw (856 files) and Django (2,986 files) indexed |
| Import resolution per language, unresolved imports listed with reasons | fixture tests, CLI/API test |
| File graph, call graph with confidence, symbol impact | fixture tests, browser test, `file.png`, `review-file-calls.png` |
| Runtime cycles and cycles through type or deferred imports, shortest loop each, `cycles --check` exit 3 | fixture tests, CLI test, `cycles.png`, `django-cycles.png` |
| Imports that do not run at load time (TS type-only and erased, Python `TYPE_CHECKING` and in-function, JS/TS `require()`/`import()` in functions) | extraction tests, fixture tests, browser test of the deferred tag |
| Dead-code candidates with confidence and reason, orphan files | fixture tests, browser test of the filter, `dead-code.png` |
| Complexity and nesting per function and file; hotspots | fixture tests, `hotspots.png` |
| Git history with renames, shallow boundaries, incremental reads; evolution by month and week | history test on a temporary git repository, `file.png`, `evolution.png`, `review-evolution-weeks.png` |
| Change impact with type toggle and co-change coupling | fixture tests, CLI/API test, browser test, `impact.png` |
| Architecture map, import network, seven plates, search and keyboard routes; hover and click on network nodes, keyboard pan and zoom of the map, `?file=` links; chart labels at the size the code sets | 36-check browser test in headless Chrome, 11 browser captures, 6 review captures |
| Incremental indexing; an unreadable file is reported and retried, not stored empty | incremental tests, a program-level regression test; measured 233 ms (excalidraw) and 521 ms (Django) after one edit |
| A database that Atlas did not write is refused and left untouched | store unit test, a program-level regression test, `release-foreign-db.png` (the packaged binary) |
| No `-wal`/`-shm` files left beside the index; nothing left by a failed index | store unit test, library test, two program-level regression tests, `release-index.png` |
| Read-only local server: `Host` check (localhost and IP addresses served, other names refused), GET/HEAD only, CSP, JSON errors; search text with a NUL matches nothing | CLI/API test, a program-level regression test, server unit tests, fixture test |
| Accessibility checks (contrast read from `style.css`, names, focus, keyboard routes) | browser test, `docs/ACCESSIBILITY.md` |
| Release archive from a commit, with licence texts, no build-machine paths in the binary | `node scripts/release.mjs --out ../../builds/ronin-atlas --test`: 8 CLI tests and 37 browser checks passed against the extracted `atlas.exe` (`BUILD.txt`); index and serve run from the unzipped folder (`release-index.png`, `hotspots.png`) |

## Last test run

- `cargo test --workspace`: 66 passed. `npm run e2e`: 36 passed. 0 failed. `cargo fmt --check`,
  `cargo clippy --workspace --all-targets -- -D warnings` and `node scripts/third-party.mjs --check`
  pass (`tests/last-run.txt`, 2026-12-25 12:32 UTC, commit 1551b1e).
- Against the `atlas.exe` extracted from the zip: 8 CLI tests passed and the browser test with the
  embedded UI passed 37 checks (same file, and `BUILD.txt`).

## Measurements

- `docs/BENCHMARKS.md` has the builder's figures: 5 runs each, medians, on a shared machine, with
  the build of commit 9a0af92.
- The review re-ran the benchmark on the build of fb32a59 (3 runs) and matched or beat every
  figure (VERIFICATION.md, section 5). The wave-2 fixes did not re-run the benchmark; one cold index
  of excalidraw by the packaged binary took 3.27 s (`release-index.png`).

## Not done or not checked

- Linux and macOS: never built; `.github/workflows/ci.yml` never run; `scripts/release.mjs` run on
  Windows only.
- Browser rendering speed, a machine without a GPU, and a measured sigma.js against cytoscape.js
  comparison.
- Double-clicking graph nodes, and mouse pan and zoom of the map.
- `serve --host 0.0.0.0` from another machine, and the Vite dev proxy.
- Screen readers, 200% zoom, narrow windows, forced colours, touch.
- The Windows binary needs `vcruntime140.dll` (dynamic CRT) and is not signed.
- Open issues, medium or low: VERIFICATION.md, "Wave 2 fixes".

## Next steps

See `ROADMAP.md`:

- CI on three platforms;
- a self-contained Windows binary;
- watch mode;
- rendering measurements, with and without a GPU;
- faster cold history and fact storage;
- keyboard access to graph nodes and a screen-reader pass.

From the review: keep the derived tables when nothing changed, and separate the remaining crowded
labels.
