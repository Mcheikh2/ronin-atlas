# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

Nothing yet.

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
