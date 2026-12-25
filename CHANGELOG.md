# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and the project uses [Semantic Versioning](https://semver.org/).

## [0.1.1] - 2026-12-25

Fixes from the independent review of 2026-12-25 and from the wave-2 fixes that followed it (see
VERIFICATION.md), and the first release archive.

### Added

- `scripts/release.mjs` builds `atlas-<version>-windows-x64.zip` (the binary, LICENSE,
  THIRD_PARTY_NOTICES.md and a short README from `packaging/README.md`) from a commit: it exports
  the commit, builds the UI and the binary with the build machine's paths mapped out of it, checks
  them, writes `SHA256SUMS.txt` and `BUILD.txt`, and with `--test` runs the CLI and browser tests
  against the extracted binary.
- Program-level regression tests (`crates/atlas-cli/tests/regressions.rs`) for the defects fixed since
  0.1.0 that show outside the browser: the foreign database, unreadable files, the `Host` check and
  JSON errors, failed indexes, journal files and NUL search text. The two UI fixes are covered by the
  browser test and by captures. The regression and end-to-end tests take `ATLAS_BIN=<path>` to test
  any build of `atlas`; the browser test also takes `ATLAS_E2E_UI=embedded` to test the UI built
  into the binary.
- THIRD_PARTY_NOTICES.md quotes the licence texts of everything built into the binary (MIT,
  Apache-2.0, BSD-3-Clause, ISC, Zlib, BSL-1.0, Unicode-3.0, the two OFL font licences) and says
  which crates are linked into it; `node scripts/third-party.mjs --check` says whether it is current.

### Changed

- `rust-version` is 1.90, not 1.85: tree-sitter 0.27.3 declares 1.90, so older compilers could never
  build the locked dependencies.
- The browser test reads the palette from `ui/src/style.css` instead of copies of its hex values, and
  checks the drawn size of every SVG label in the call graph and on the hotspots and impact plates
  (36 checks).

### Fixed

- `atlas index`, `atlas query` and `atlas serve` no longer leave `atlas.db-wal` and `atlas.db-shm`
  next to the index: the writer leaves the index in rollback-journal mode when it closes.
- A failed `atlas index`, such as one with a bad `--exclude` pattern, no longer leaves an empty index
  at the `--db` path or creates `<repo>/.atlas/`: the options are checked first.
- Search text containing a NUL character (`/api/search?q=%00`) matched every file and symbol; it now
  matches nothing.
- Hotspots, impact and evolution charts: labels drew at about 12.9 units where their placement
  assumed 10.5 to 12.5, because the `.mono` class overrode the SVG `font-size` attribute. Every SVG
  label now gets its size as an inline style.
- `atlas index --db <file>` no longer drops the tables of an SQLite database that another program
  wrote. Before, a mistyped `--db` pointing at, say, an app's `app.db` lost that app's `files` and
  `meta` tables while the command exited 0. The index now carries an `application_id`, and a
  database that is neither empty nor an Atlas index is refused and left untouched. Indexes written by
  0.1.0 are recognised and keep working.
- A source file that cannot be read (locked by another program, no permission) is reported as a
  failure and keeps its previous facts. Before, it was indexed as an empty file and, because its size
  and time were recorded, stayed empty in later runs until it changed again.
- `atlas serve --host 127.0.0.2` answered every request with 403, and `--host 0.0.0.0` refused every
  request made to the machine's LAN address. The `Host` check now accepts any IP address and
  `localhost`, and still refuses other host names (DNS rebinding).
- A query string that does not parse (`/api/hotspots?limit=abc`) gets a JSON `{"error": ...}` body
  like every other bad request, instead of plain text.
- Network plate: hovering a file imported by hundreds of others forced all their labels on top of
  each other; past 30 neighbours the renderer's label grid now picks which to show. Selecting a file
  on the network graph or the map scrolls the margin to the `Selected file` box, which was below the
  fold.
- File survey: call-graph labels were cut off at both edges of the chart and ran into the next
  column, because the `.mono` class overrode their font size; the size is now set inline and each
  label is shortened to its column (file name first), with the full name in a tooltip.

## [0.1.0] - 2026-12-25

First version. Not published anywhere; built and tested locally on Windows 11.

### Added

- `atlas index <repo>`: tree-sitter extraction of symbols, imports, calls, complexity and nesting for
  TypeScript, TSX, JavaScript, Python, Rust and Go; import resolution per language with every
  unresolved import recorded with its reason; file and call graphs; runtime and all-import cycles
  (Tarjan) with a shortest loop each; dead-code candidates with confidence and reason; orphan files;
  git history (`git log --numstat -M`) with renames, shallow-clone boundaries, per-file churn and
  authors, co-change coupling. Incremental: unchanged files are not read, files with unchanged content
  are not parsed, new commits are read on their own. `--json` report with a timing per phase.
- `atlas serve`: the map UI and a read-only JSON API on 127.0.0.1:47120, with a `Host` allow-list,
  GET/HEAD only, a strict Content-Security-Policy and the UI embedded in the binary.
- `atlas query`: `stats`, `cycles`, `impact`, `hotspots`, `dead`, `unresolved`, `file`, `search`,
  `timeline`, as JSON. `query cycles --check` exits with 3 when there is a runtime cycle, for CI.
- The UI, seven plates and a file survey in a survey-cartography style: architecture map, import
  network, cycles, hotspots, evolution, change impact (with hidden coupling from co-change) and dead
  code.
- TypeScript imports used only as types are recognised as erased by the compiler (unless
  `verbatimModuleSyntax` keeps them). Python imports under `if TYPE_CHECKING:` are type-only and
  imports inside functions are deferred: neither can close a runtime cycle. The same holds for
  `require()` and `import()` inside JavaScript and TypeScript functions.
- Fixture repositories with exact expected results, CLI/API end-to-end tests, a browser end-to-end
  test in the installed Chrome, `scripts/bench.mjs` and measured results on excalidraw and Django.
