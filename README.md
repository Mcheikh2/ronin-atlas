# Ronin Atlas

Index a repository and read its architecture as a surveyed map.

![Plate I, the architecture map of excalidraw: folders drawn as territories sized by code lines, files as settlements, import routes between territories, and the 15 files of its one runtime import cycle in red.](docs/screenshots/map.png)

Ronin Atlas reads a repository with tree-sitter (TypeScript and TSX, JavaScript, Python, Rust and
Go), resolves its imports and calls, reads its git history, and keeps everything in one SQLite file.
`atlas serve` then draws it in the browser as seven plates: the architecture map, the import network,
import cycles, hotspots, the repository's evolution, change impact and dead-code candidates, plus a
survey of every file. `atlas query` gives the same answers as JSON for scripts and CI.

It is one local binary. It reads your files and runs `git log`; it does not send anything anywhere,
and the server listens on 127.0.0.1 unless you tell it otherwise.

**Status: alpha, version 0.1.1.** Built, tested and measured on Windows 11 only. Not published to any
package registry. See [Limitations](#limitations).

## Why

The questions are old: what depends on what, where the import cycles are, which files are both
complicated and always changing, and what a change will reach. The tools that answer them are split
by language and by question (see [Related tools](#related-tools)): one for the JavaScript module
graph, another for git hotspots, a third to draw metrics you import into it.

What Atlas does differently:

- **Structure and history in one index.** Complexity, imports and calls come from the same pass as
  churn, authors and co-change from `git log --numstat`, so hotspots (complexity × commits) need no
  second tool.
- **Tangles, not path counts.** A cycle is a strongly connected component, listed once, with one
  shortest loop to read. Barrel files that multiply the paths through a loop do not multiply cycles.
- **Imports that do not run at load time are kept apart.** `import type`, imports whose names are
  used only as types (which TypeScript erases), Python imports under `if TYPE_CHECKING:`, and imports
  inside a function (`import x` in a Python function, `require()` or `import()` in a JavaScript
  function) cannot close a runtime cycle. Those loops are listed separately.
- **No silent gaps.** Every import that does not lead to a file is stored with its status (external
  package, asset, or unresolved with the reason) and shown, so a missing path alias is visible instead
  of turning into a false "no cycles".
- **Impact with hidden coupling.** The impact of a file or a function is everything that depends on
  it, directly or through other files; Atlas also lists the files that changed together with it in
  history without importing it.
- **Incremental.** Files are compared by size, time and content hash; only changed content is parsed
  again. Re-indexing excalidraw (856 files) after editing one file took 233 ms; Django (2,986 files)
  521 ms ([measured](docs/BENCHMARKS.md)).

It is for developers and reviewers who need to understand, refactor or review a mid-size to large
repository on their own machine, and for CI jobs that should fail when an import cycle appears.

## The plates

All captures below are of the running release build on shallow clones of
[excalidraw](https://github.com/excalidraw/excalidraw) (TypeScript) and
[Django](https://github.com/django/django) (Python); how each was made is in
[docs/screenshots/README.md](docs/screenshots/README.md).

**Import cycles.** The runtime cycle of excalidraw: 15 files of `packages/element`, with the shortest
loop (`binding.ts` ↔ `collision.ts`) drawn heavy, the members table below, and seven more cycles that
close only through type or deferred imports listed apart.

![Plate III, import cycles of excalidraw: 15 files on an ellipse with the shortest loop drawn heavy, and the list of cycles in the margin.](docs/screenshots/cycles.png)

**A file's survey.** Lines, complexity per function, imports with their status, importers, the cycle
the file belongs to, commits per month, authors and recent commits.

![The survey of packages/excalidraw/data/restore.ts: metrics strip, symbols with complexity bars, its cycle, and its history.](docs/screenshots/file.png)

**Hotspots.** Every file by commits (across) and complexity (up), on log scales; the top fifth on
both axes is hatched and the ten highest products are red.

![Plate IV, hotspots of excalidraw: a scatter of files by commits and complexity, App.tsx at the top right.](docs/screenshots/hotspots.png)

**Change impact.** What a change to `restore.ts` can reach: 214 files (25%), 131 of them tests, up to
five steps away, in range rings; the margin lists the files per step and the files that change with it
without importing it.

![Plate VI, impact of restore.ts: reached files in rings by distance, and the reach figures in the margin.](docs/screenshots/impact.png)

More captures: [import network](docs/screenshots/network.png),
[evolution](docs/screenshots/evolution.png), [dead code](docs/screenshots/dead-code.png),
[impact before a file is chosen](docs/screenshots/impact-landing.png),
[Django's map](docs/screenshots/django-map.png) and [Django's cycles](docs/screenshots/django-cycles.png).

**The command line.** A cold index of excalidraw, with the time of each phase:

![atlas index on excalidraw: counts of files, imports, cycles, dead code, history and timings.](docs/screenshots/cli-index.png)

## Install

Nothing is published. A Windows x64 archive, `atlas-0.1.1-windows-x64.zip` (`atlas.exe`, `LICENSE`,
`THIRD_PARTY_NOTICES.md` and a short README), is made from a commit with:

```sh
node scripts/release.mjs --out <dir> --test
```

It refuses a working tree with uncommitted changes, exports the commit with `git archive`, builds the
UI and the binary in that copy (with the build machine's paths mapped out of the binary), checks
them, writes the zip with `SHA256SUMS.txt` and `BUILD.txt`, extracts it again to compare every file,
and with `--test` runs the CLI tests and the browser test against the extracted `atlas.exe`. It has
only been run on Windows.

Or build from source:

```sh
cd ui && npm ci && npm run build && cd ..   # the map UI, embedded into the binary
cargo build --release                        # target/release/atlas (atlas.exe on Windows)
```

Copy `target/release/atlas` to a folder on your `PATH` if you like. If `ui/dist` does not exist when
you build, the binary still builds and the API works, but the browser shows a page that explains how
to build the UI.

### Requirements

| To | You need |
|---|---|
| run `atlas` | `git` on `PATH` for history (or use `--no-git`). On Windows the binary also needs the Visual C++ runtime (`vcruntime140.dll`, from the Microsoft Visual C++ Redistributable), which most Windows machines already have |
| build it | Rust 1.90 or newer (the highest minimum among the locked dependencies, tree-sitter 0.27.3; only 1.100.1 has been used) and a C compiler for the tree-sitter grammars and SQLite (MSVC Build Tools on Windows, `cc` elsewhere) |
| build the UI | Node.js 20.19 or 22.12 or newer (what Vite 8 needs; developed with 24.21) |
| run the browser test | Google Chrome or Chromium installed (set `CHROME_PATH` if it is not found); no browser is downloaded |

### Platforms

| Platform | State |
|---|---|
| Windows 11 x64 | built, tested and measured (everything in this README) |
| Linux, macOS | not built or run yet. `.github/workflows/ci.yml` is written for Ubuntu, Windows and macOS but has never run |

## Use

```sh
atlas index path/to/repo      # writes path/to/repo/.atlas/atlas.db, with a .gitignore so git ignores it
atlas serve path/to/repo      # then open http://127.0.0.1:47120
```

Run `atlas index` again after changes: only changed files are parsed, and only new commits are read.
`atlas serve --index` indexes before serving.

In the browser, `/` focuses the search box and Enter opens the first result. Each plate has its own
address in the URL hash (`#/map`, `#/network`, `#/cycles`, `#/hotspots`, `#/evolution`, `#/impact`,
`#/dead`, `#/file/<id>`).

From scripts:

```sh
atlas query --repo path/to/repo cycles --runtime-only        # runtime cycles, as JSON
atlas query --repo path/to/repo cycles --check               # exit status 3 if any runtime cycle exists
atlas query --repo path/to/repo impact src/app.ts            # what depends on a file
atlas query --repo path/to/repo impact src/app.ts --symbol App
atlas query --repo path/to/repo hotspots --limit 10
atlas query --repo path/to/repo dead                         # dead-code candidates and orphan files
atlas query --repo path/to/repo unresolved                   # imports that lead nowhere, with the reason
```

`examples/` has two small Node scripts built on these: `cycle-gate.mjs` fails a CI job only on
runtime cycles that are new since a saved baseline, and `tests-to-run.mjs` lists the test files a git
range can reach. Both were run; see [examples/README.md](examples/README.md).

## Configuration

Everything is a command-line option; there is no configuration file and no environment variable.

`atlas index <REPO>`

| Option | Default | Meaning |
|---|---|---|
| `--db <FILE>` | `<repo>/.atlas/atlas.db` | where the index is written |
| `-j, --jobs <N>` | number of CPUs, at most 8 | parser threads |
| `--no-git` | off | do not read git history |
| `--max-commits <N>` | 20000 | read at most this many commits |
| `--full` | off | parse every file again, even unchanged ones |
| `--exclude <PATTERN>` | none | leave out paths matching a gitignore-style pattern (repeatable) |
| `--max-file-kb <N>` | 1024 | skip source files larger than this |
| `--json` | off | print the report as JSON, with a time per phase |

`atlas serve [REPO]`

| Option | Default | Meaning |
|---|---|---|
| `--db <FILE>` | `<repo>/.atlas/atlas.db` | the index to serve |
| `--host <ADDR>` | 127.0.0.1 | address to listen on. Anything but loopback exposes your code's structure to the network. Requests are answered at any IP address and at `localhost`; other host names get 403 (DNS rebinding) |
| `--port <N>` | 47120 | port |
| `--ui-dir <DIR>` | the UI in the binary | serve the UI from a folder instead (for UI work) |
| `--index` | off | index incrementally before serving |

`atlas query [--repo <REPO>] [--db <FILE>] [--compact] <COMMAND>`: `stats`, `cycles`
(`--runtime-only`, `--check`), `impact <FILE>` (`--symbol`, `--types`), `hotspots`, `dead`,
`unresolved`, `file <PATH>`, `search <TEXT>`, `timeline` (`--bucket month|week`). `--compact` prints
one line of JSON.

What is indexed: files with the extensions `.ts .mts .cts .tsx .js .mjs .cjs .jsx .py .pyi .rs .go`,
following `.gitignore`. Hidden folders and `node_modules`, `bower_components`, `target`, `dist`,
`build`, `out`, `vendor`, `__pycache__`, `venv`, `site-packages` and `coverage` are skipped, and so are
minified files and files over `--max-file-kb`.

Exit status: 0 success, 1 an error (the message is on stderr), 2 a usage error, 3 `query cycles
--check` found a runtime cycle.

The JSON API behind the UI (`/api/overview`, `/api/files`, `/api/cycles`, `/api/file/{id}`,
`/api/impact`, `/api/hotspots`, `/api/timeline`, `/api/search`, `/api/dead`, `/api/unresolved`, ...)
is listed in [ARCHITECTURE.md](ARCHITECTURE.md). It answers GET and HEAD only, rejects foreign `Host`
headers and opens the index read-only; see [SECURITY.md](SECURITY.md).

## Measured

On Windows 11 with a Ryzen 9 7900X, on a machine shared with other build jobs; medians of 5 runs. Full
method, ranges and every endpoint's latency: [docs/BENCHMARKS.md](docs/BENCHMARKS.md).

| | excalidraw | Django |
|---|---|---|
| Files (lines) | 856 (277,266) | 2,986 (539,851) |
| Cold index, with git history | 3.85 s (1,500 commits) | 2.60 s (500 commits) |
| Cold index, `--no-git` | 0.99 s | 2.27 s |
| Re-index, nothing changed | 214 ms | 530 ms |
| Re-index after editing one file | 233 ms | 521 ms |
| Peak memory, cold index | 84 MB | 192 MB |
| Server start until it answers | 29 ms | 30 ms |

What Atlas reported on those clones (excalidraw c2afe49b, Django bb4be85f): excalidraw has 1 runtime
cycle through 15 files and 7 more through type or deferred imports, 80 dead-code candidates (none of
high confidence), 28 orphan files and 3 unresolved imports; Django has 8 runtime cycles through 65
files and 15 more, 184 candidates (1 of high confidence), 196 orphan files and 3 unresolved imports.
These are the tool's output, not verified findings. An independent re-run on the same machine (3 runs,
2026-12-25) came out at or below every figure in the table; see [VERIFICATION.md](VERIFICATION.md).

## Tests

```sh
cargo test --workspace     # 66 tests: unit, fixture repositories with exact answers, git history,
                           # incremental indexing, CLI and HTTP end to end, and regression tests
                           # for the defects fixed since 0.1.0 that a command can show
cd ui && npm run e2e       # 36 checks in headless Chrome: every plate, keyboard search, error
                           # recovery, labelled controls, focus outline, colour contrast, label sizes
```

The program-level tests (`crates/atlas-cli/tests/`) and the browser test take `ATLAS_BIN=<path>` to
test another build of `atlas`, such as an extracted release; `ATLAS_E2E_UI=embedded` makes the
browser test use the UI built into the binary. `scripts/release.mjs --test` runs both that way.

Both passed on 2026-12-25; the full output is in [tests/last-run.txt](tests/last-run.txt). The
fixture repositories under `tests/fixtures/` (TypeScript, Python, Rust, Go) were written to produce
known answers; [tests/fixtures/README.md](tests/fixtures/README.md) says what each contains.
Accessibility checks, and what was not checked, are in [docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md).

## Limitations

- **Syntax, not types.** tree-sitter gives exact symbols, imports and call sites, but no types. Calls
  are resolved through scopes, imports and names, and each call edge says how (`local`, `import`,
  `package` or `inferred`). A method called on a value whose type is unknown is matched by name or
  missed.
- **Dead code is a list of candidates.** Static reading cannot see names built at run time
  (reflection, `getattr`, string keys), code loaded by a framework from configuration or file names,
  public API used by other repositories, or generated code. Confirm each one before deleting it.
- **Import resolution is heuristic** for JavaScript and TypeScript: relative paths with extension and
  index probing, `tsconfig.json`/`jsconfig.json` `paths` and `baseUrl` (with `extends` followed only
  for relative paths), and workspace packages by their `package.json`. Bundler aliases (webpack, Vite,
  Babel) are not read. Python resolves packages from the repository root, the folders of
  `pyproject.toml`, `setup.py` or `setup.cfg` and their `src/`, and the folders above top-level
  packages. Whatever does not resolve is listed as unresolved, with the reason.
- **Dynamic imports.** `import()` and `require()` inside a function are deferred, and that includes a
  `require()` inside an immediately invoked function or a UMD wrapper, so a file wrapped that way has
  only deferred imports and its cycles are listed apart from runtime cycles; a top-level
  `import()` counts as a load-time import; `importlib.import_module("...")`, `__import__` and computed
  specifiers are not followed.
- **History** comes from `git log --no-merges -M`, so merge commits are not counted. A shallow clone
  shows only its depth, and the commits at its boundary are not counted. Co-change coupling ignores
  commits touching more than 30 files.
- **Size.** The largest repository tried has 2,986 files and 540,000 lines. The browser draws every
  file; rendering speed (frame times, layout time) was not measured.
- **WebGL.** The import network and cycle graphs are drawn with WebGL (sigma.js). Without a GPU (some
  virtual desktops and remote sessions) the browser renders WebGL in software; one public measurement
  at 6,000 nodes found sigma panning at 319 ms per frame that way (see
  [docs/DECISIONS.md](docs/DECISIONS.md), section 10). Atlas has not been tried without a GPU.
- **Accessibility.** No screen reader has been tried. Nodes inside the WebGL graphs cannot be reached
  with the keyboard; the lists beside them can.
- **Platforms.** Windows 11 only; see [Platforms](#platforms).
- **The server has no authentication.** It relies on listening on loopback.

## Related tools

Found while researching this project (December 2026); each does part of the job well.

| Tool | What it does | Licence |
|---|---|---|
| [dependency-cruiser](https://github.com/sverweij/dependency-cruiser) | JavaScript and TypeScript dependency rules for CI, cycles, reports | MIT |
| [madge](https://github.com/pahen/madge) | JavaScript and TypeScript module graph and circular dependencies | MIT |
| [Code Maat](https://github.com/adamtornhill/code-maat) | Mines version-control logs: hotspots, change coupling, authors, churn | not confirmed |
| [CodeCharta](https://github.com/MaibornWolff/codecharta) | 3D "code city" of metrics imported from other tools | BSD-3-Clause |
| [Emerge](https://github.com/glato/emerge) | Browser dependency graph with metrics for many languages | MIT |
| [Sourcetrail](https://github.com/CoatiSoftware/Sourcetrail) | Interactive symbol explorer for C, C++, Java, Python; archived in 2021 | GPL-3.0 |
| GitNexus | tree-sitter knowledge graph for coding agents, with a web explorer | PolyForm Noncommercial (per its README) |

Atlas differs by putting structure and git history in one local index, separating imports that do not
run at load time, listing every import it could not resolve, and drawing the result for a person to
read rather than for an agent to query.

## Contributing

Bug reports with a small reproducing repository are the most useful contribution: a wrong edge, a
missed import, a false cycle or a false dead-code candidate. See [CONTRIBUTING.md](CONTRIBUTING.md)
for the set-up, where things go and the tests to run, and [ROADMAP.md](ROADMAP.md) for what is
planned. This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md). Security problems:
[SECURITY.md](SECURITY.md).

Design and engineering decisions, including sigma.js against cytoscape.js for the graphs, are recorded
in [docs/DECISIONS.md](docs/DECISIONS.md); how the parts fit is in [ARCHITECTURE.md](ARCHITECTURE.md).

## Licence

Apache-2.0, see [LICENSE](LICENSE). Third-party components (Rust crates, npm packages, the
tree-sitter grammars, SQLite, and the fonts Source Serif 4 and IBM Plex Mono under the SIL Open Font
Licence) are listed with their licences in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
