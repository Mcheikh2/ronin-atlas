# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

Fixes from the independent review of 2026-12-25 (see VERIFICATION.md).

### Fixed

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
