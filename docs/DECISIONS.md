# Decisions

Each entry says what was chosen, what else was considered, and why. Numbers come from runs on this
machine (see [BENCHMARKS.md](BENCHMARKS.md)); anything not measured says so.

## 1. A Rust workspace of three crates

`atlas-core` (discovery, extraction, resolution, analysis, git, the SQLite store and every query),
`atlas-server` (axum, the JSON API and the embedded UI) and `atlas-cli` (the `atlas` binary). The
server and the CLI hold no analysis logic: both call `atlas_core::query`, so `atlas query cycles` and
`GET /api/cycles` cannot disagree. Tests that need an index build one from fixtures through the same
`index()` call the CLI uses.

## 2. tree-sitter for parsing, and what that means for accuracy

tree-sitter 0.27.3 with the TypeScript/TSX 0.23.2, JavaScript 0.25.0, Python 0.25.0, Rust 0.24.2 and
Go 0.25.0 grammars. All five compiled with MSVC on the first try. tree-sitter gives exact syntax:
definitions, imports, call sites, nesting and decision points. It gives no types, so:

- **Call edges are resolved by scope and import bindings**, and every edge carries a confidence:
  `local` (same file), `import` (through an import binding or a module namespace), `package`
  (another file of the same Go package or Rust module tree), `inferred` (a unique name anywhere,
  shown but never used for dead code or file-level call counts).
- **Dead code is offered as candidates**, never as facts (section 9).
- **Complexity** is McCabe's cyclomatic number counted from syntax (`if`, loops, `case`, `catch`,
  `&&`/`||`, conditional expressions, comprehension clauses), per function; a file's complexity is
  the sum over its functions.

Considered: language servers (exact, but one heavyweight process per language and slow cold starts)
and SCIP/LSIF indexers (exact, but one build per language and toolchain). Rejected for a tool that
should index any checkout in seconds without building it.

## 3. One SQLite file per index

rusqlite 0.44 with the bundled SQLite: no system library, one file (`<repo>/.atlas/atlas.db` by
default) that a user can delete, copy or inspect with any SQLite client. Per-file facts are stored
as JSON next to the file's size, mtime and xxh3 content hash; derived tables (file edges, symbol
edges, metrics, cycles, dead symbols, history, co-change) are rewritten by each run inside one
transaction. The server opens the file read-only.

**Schema version policy.** `store::SCHEMA_VERSION` is bumped whenever a table, the meaning of a
column, *or what extraction records* changes, because the facts of unchanged files are reused across
runs. An index with another version is rebuilt from scratch (the server refuses it with a message
saying to run `atlas index`); a database that Atlas did not write is refused instead (see 17). The version went from 3 to 4 when Python deferred imports were added,
and from 4 to 5 when `require()` and `import()` inside JavaScript and TypeScript functions were.

## 4. Incremental indexing: re-parse changed files, recompute the graph

A run stats every file; a file whose size and mtime match is not read; a file whose stat changed is
hashed and parsed only if its content hash changed. Linking, analysis and the derived tables are then
recomputed for the whole repository from the stored facts. Incremental graph maintenance (updating
edges and SCCs in place) was considered and rejected: the full recomputation costs about 90 ms on
excalidraw and 290 ms on Django (load facts + resolve and link + analyse + write graph, medians of
the unchanged runs in BENCHMARKS.md), and it can never drift from a cold run. A one-file edit re-indexes in 233 ms
(excalidraw) and 521 ms (Django) wall time.

## 5. Discovery on several threads

The `ignore` crate (the walker of ripgrep) respects `.gitignore`, skips hidden folders and a fixed
list of dependency and build folders, and does not read ignore files above the repository root
(`parents(false)`), so a checkout inside another repository is indexed the same way. The walk runs on
up to 8 threads: on Windows most of its time is spent opening each folder and probing it for ignore
files, and Django has 3,277 folders. Single-threaded, discovery took 0.8 to 1.5 s on Django; parallel,
about 90 ms.

## 6. Git history from `git log`, not a git library

One `git rev-parse --is-inside-work-tree --is-shallow-repository --git-path shallow HEAD` probe per run
(starting git costs 100 to 250 ms on some Windows machines, and we measured spikes of 1 to 3 s on this
one), then `git log --numstat --no-merges -M` (renames followed back in time). When the stored head is
an ancestor of the new one and no rename appears, only the new commits are read. Shallow clones are
detected: their boundary commits (whose diff is the whole tree) are stored as markers but count for
nothing, and the UI draws a dashed "history not read before this line". Co-change coupling ignores
commits touching more than 30 files, as Code Maat does by default, so bulk formatting does not couple
everything to everything.

Considered: `gix` or `git2` in-process. Rejected for now: `git log --numstat -M` already gives renames
and line counts in one stream, and a git library is a large dependency. On excalidraw (1,500 commits)
the history phase is the slowest part of a cold run (median 3.2 s); reading it in-process might be
faster, but that was not measured.

## 7. Imports that do not run when a file loads

A cycle that only exists through imports that never execute is a different problem from one that
does: it cannot fail at load time. Atlas separates them.

- **TypeScript.** `import type` / `export type` are type-only. A plain `import` whose bindings are all
  used only in type positions is marked *elided*, because the compiler drops it from the output,
  unless `verbatimModuleSyntax` (or the older `preserveValueImports` / `importsNotUsedAsValues`) in the
  nearest `tsconfig.json` keeps it.
- **Python.** Imports under `if TYPE_CHECKING:` (or `typing.TYPE_CHECKING`) are type-only. Imports
  inside a function body are *deferred*: they run when the function is first called, which is the
  usual way to break an import cycle. A deferred import still counts for change impact (the code
  does depend on the module) but cannot close a runtime cycle. On Django this took the runtime cycles
  from 17 through 250 files to 8 through 65 files; the other loops are listed separately.
- **JavaScript and TypeScript.** A `require("x")` or `import("x")` inside a function, arrow function,
  method or generator is deferred by the same rule, which covers lazy routes such as
  `lazy(() => import("./Settings"))`. A top-level `import()` still counts as a load-time import: it
  starts loading while the file runs, and a top-level `await import()` inside a loop can deadlock.
  On excalidraw 37 such imports became deferred (16 file edges); none of them was inside the runtime
  cycle, so its 15 files did not change.

Cycles are the strongly connected components (Tarjan) of the file graph, computed twice: once on the
edges that run at load time ("runtime cycles") and once on every import. A component of the second
graph that has the same files as a runtime cycle is not listed twice. Each cycle carries its shortest
loop (BFS from up to 64 members), so a 245-file tangle still has a two-step loop to read. This answers
the "839 circular dependencies" problem from the research: Atlas counts tangles, not paths.

## 8. Import resolution says what it could not resolve

Every import is stored with a status (`file`, `external`, `asset`, `unresolved`) and, when unresolved,
the reason. Resolvers: relative paths with extension and index-file probing, `tsconfig.json` /
`jsconfig.json` `paths` and `baseUrl` (with relative `extends`), and packages of the repository found
by the `name` in their package.json (entries from `source`, `types`, `module`, `main` and the `"."`
entry of `exports`); Python packages, relative levels and `src/` layouts; the Rust module tree walked
from each crate root through `mod` declarations, and other crates of the workspace; Go module paths
from `go.mod` with package directories. The overview shows the unresolved count, and the dead-code plate lists them, so a missing
alias shows up as "3 unresolved" instead of a silently missing edge.

## 9. Dead-code candidates, with their reasons

A symbol is a candidate when no resolved call, no import and no use of its name anywhere outside its
own body refers to it. Never listed: tests, entry files (`index.*`, `main.*`, `lib.rs`,
`__init__.py`, ...), decorated functions, trait implementations, default exports, methods of object
literals (often called by frameworks through the object), declarations inside `declare global` /
`declare module`, and everything in `.d.ts` files. **High** confidence: not exported and never
referenced. **Medium**: exported but unused in this repository, or a method that dynamic dispatch
could still reach. On excalidraw the exemptions for ambient declarations, object-literal methods and
`.d.ts` files took the list from 102 candidates (4 high) to 80 (0 high); the 4 were interfaces in
`global.d.ts` and `css.d.ts`, all false positives.

## 10. Graph rendering: sigma.js 3 with graphology, not cytoscape.js

| | sigma.js 3.0.3 + graphology 0.26 | cytoscape.js |
|---|---|---|
| Renderer | WebGL (nodes, edges); labels on a 2D canvas with a collision grid | Canvas 2D by default; a WebGL renderer exists but is marked experimental |
| Scale | Measurements published by other projects in 2026 (sources below) report sigma interactive at thousands to tens of thousands of nodes with a GPU, and cytoscape's default renderer repainting in seconds past about 10k nodes. Without a GPU one of them found sigma slower to pan | Same sources; none measured cytoscape's WebGL renderer |
| Layout | graphology-layout-forceatlas2 (Barnes-Hut above 400 nodes) | Many built-in layouts, which is cytoscape's real strength |
| Styling | Node and edge reducers: per-frame colour and size, which is how hover, focus and cycle highlighting are done | CSS-like stylesheets, richer but heavier |
| Bundle | The whole UI is 258 KB of JavaScript (72 KB gzip), sigma and graphology included | not measured |

Chosen: sigma 3 + graphology, because the graphs Atlas draws (a whole repository's file graph: 856
files and 4,399 links on excalidraw, 2,986 and 9,129 on Django) are the size where WebGL matters, and
the styling Atlas needs is simple. **Not measured here:** a side-by-side cytoscape benchmark; the scale
argument rests on the published comparisons. **Why 3.0.3 and not sigma 4.1.4:** sigma 4 replaced the
settings and reducer API with styles and primitives; the reducers documented for v3 do exactly what
the plates need, and v3 is still maintained. Revisit when v4's documentation settles.

Sources, each opened on 2026-12-25 (their figures are theirs, not measured here):

- [DevGraph PR #58](https://github.com/HaydenSchmidtDOC/DevGraph/pull/58) (merged 2026-11-10):
  "Sigma (WebGL) + graphology stay at 70-90 fps pan/zoom up to 57k nodes", where "the Cytoscape
  canvas renderer takes seconds per repaint past 10k nodes".
- [IQVO PR #19](https://github.com/IQVO/iqvo-assets-control/pull/19) (merged 2026-11-29): moved a
  graph of 1,593 nodes and 4,521 relationships from cytoscape to sigma v3, which draws it "in one
  WebGL pass"; its V8 profile of the cytoscape version showed 1.5 s in `cy.elements().boundingBox()`,
  reached from `addEdges` through `fitBelow`.
- Axignal PR #3 (github.com/RafaLopezCode/Axignal/pull/3), cited in the first version of this
  section from search results, could not be opened (HTTP 404), so it is no longer relied on.
- Against: [microsoft/simplechat PR #2349](https://github.com/microsoft/simplechat/pull/2349)
  (merged 2026-12-22 into a feature branch) measured 6,000 nodes with cytoscape 3.35.1 and sigma
  4.1.1. With a GPU, sigma drew first in 0.4 s against 3.8 s and panned at 17 ms per frame against
  23 ms. Without a GPU, sigma still drew first sooner (1.3 s against 3.8 s) but panned at 319 ms per
  frame against 22 ms; the PR notes that "Cytoscape.js needs no WebGL, so it stays usable on virtual
  desktops".
  Atlas's plates have not been timed on a machine without a GPU; README lists this as a limitation.

The architecture map, hotspots, evolution and impact plates are not node-link graphs, so they are
drawn without a graph library: the map is a canvas of `d3-hierarchy` circle packing (folders as
territories sized by code lines, files as settlements, imports between territories as bundled
routes); the charts are plain SVG. No chart library: each chart is about 200 lines and needs exact
control of the survey look.

## 11. Opaque colours in WebGL

Translucent dark colours in sigma's WebGL layer were drawn lighter than the paper behind the canvas
(the canvas is not premultiplied against the page), so faint edges disappeared or turned into a grey
haze. Faint ink and faint oxide are therefore opaque mixes of ink and paper: `#c9c3b6`, `#dcd5c7` and
`#d0a08f`.

## 12. Evolution strata by meaningful folders, weeks by their Monday

Grouping churn by top-level folder put 93% of excalidraw under `packages`. Areas are now chosen by
splitting any folder that holds more than half of the churn into its subfolders, repeatedly (a
folder's own files keep its name), and folding beyond eight areas into "N other folders". Weekly
buckets are labelled by the date of their Monday (`date(ts, 'unixepoch', '-6 days', 'weekday 1')`):
SQLite's `%W` week numbers split the week that spans a new year into two.

## 13. The server is a local, read-only viewer

axum on 127.0.0.1:47120 by default. It answers only GET and HEAD, refuses any `Host` header that names a host
other than `localhost` (DNS rebinding; IP addresses are served, see 17), sends no CORS headers, sets a strict Content-Security-Policy,
`nosniff`, `no-referrer` and `X-Frame-Options: DENY`, opens the database read-only and serves files
only from the UI bundle. The UI is embedded in the binary with rust-embed, so `atlas` is one file;
`--ui-dir` serves a folder instead (used while developing the UI). Details in SECURITY.md.

## 14. A UI without a framework

TypeScript with a small `h()` element helper, hash routes (`#/map`, `#/file/535`, `#/impact/535`,
...) and one module per plate. Seven plates do not need a component framework, and every plate is a
pure function of API data, which keeps the bundle at 257 KB with sigma included. Type checking runs on
every build (`tsc --noEmit && vite build`).

## 15. Scratch files stay inside the project

The benchmark and the browser test write their temporary indexes under `target/tmp/` (ignored by git)
instead of the system temp folder. The Rust tests use `tempfile`'s system temp folder, because some of
them need a folder that is *not* inside a git repository.

## 16. Plain paths on Windows

`canonicalize` returns `\\?\C:\...` on Windows. The repository root is stored and shown in the plain
`C:\...` form, which people read and other tools accept; UNC shares keep their prefix.

## 17. Decisions made during the independent review (2026-12-25)

These were made by the reviewer, not the original builder; VERIFICATION.md has the evidence.

- **An index marks itself with `PRAGMA application_id`** (`0x41544C53`, "ATLS"), and `Store::open`
  refuses a database that is not empty, does not carry that id and has no Atlas `meta` row. The
  schema-version check alone could not tell another program's database from an old index (both can
  have `user_version` 0), and the old answer was to drop and recreate the tables, which destroyed a
  file passed to `--db` by mistake. Refusing is the safe default; indexes written by 0.1.0 still have
  their `meta` row and are upgraded in place.
- **The `Host` check accepts any IP address and `localhost`**, instead of a fixed list plus the bound
  address. DNS rebinding needs a host name; an address cannot be rebound. The fixed list made
  `--host 127.0.0.2` refuse everything and `--host 0.0.0.0` refuse the LAN address the CLI warns
  about, and the server cannot know the machine's LAN addresses in advance. Vite's dev server uses
  the same rule (`isHostAllowedInternal` in the installed `ui/node_modules/vite` accepts every IPv4
  and IPv6 `Host`, and `localhost`).
- **An unreadable file is a failure, not an empty file.** Its old facts are kept and it is retried on
  the next run, because indexing it as empty with its current size and time would have hidden it until
  it changed again.
- **UI fixes stay small.** Network hover forces labels only for up to 30 neighbours, selection scrolls
  the margin (never the page) to the details box, and call-graph labels get a fixed size and a
  per-column character budget. The underlying CSS issue (the `.mono` class overrides the
  `font-size` attribute of every SVG label that uses it) was left alone elsewhere, because changing it
  would resize the labels of every chart and invalidate the published screenshots; it is listed in
  VERIFICATION.md.

## 18. Decisions made in the wave-2 fixes (2026-12-25)

- **The rebuilt archive is 0.1.1.** The fixes since 0.1.0 change what the program does (a foreign
  `--db` is refused, an unreadable file is a failure), so the rebuilt binary does not reuse the
  version of the build that had the defects. The 0.1.0 executable was removed from
  `../../builds/ronin-atlas/` rather than kept beside the fixed one.
- **The index is left in rollback-journal mode.** The writer still works in WAL mode; when it closes
  it runs `PRAGMA journal_mode = DELETE`, without waiting for a lock, and the next writer switches to
  WAL again. In WAL mode every read-only connection (the report at the end of `atlas index`,
  `atlas query`, `atlas serve`) created `-wal` and `-shm` files that it could not remove. If another
  connection has the index open when the writer closes, the switch is skipped and the files stay,
  which is harmless. Opening readers with `immutable=1` was rejected: they would not see a
  concurrent `atlas index`.
- **Options are checked before anything is created.** `index::run` builds the `--exclude` overrides
  (`discover::check_options`, the same code the walk uses) before it opens the store, so a usage
  error leaves no empty index and no `<repo>/.atlas/` behind.
- **Search text containing a NUL matches nothing.** No path or name contains one, and SQLite's `LIKE`
  stops reading its pattern at the NUL, so `%\0%` matched everything. An empty answer keeps the
  behaviour of any other text that matches nothing; a 400 would have been the only refusal the search
  endpoint makes for content.
- **SVG labels get their size inline.** `s()` in `ui/src/dom.ts` copies a `font-size` attribute into
  the element's inline style, which beats class rules such as `.mono`. The hotspots, impact and
  evolution charts now draw their labels at the size their placement code assumes (11 units
  instead of about 12.9 on the hotspots chart), and the screenshots that show them were captured
  again. This replaces the narrower call-graph fix of section 17.
- **The browser test reads the palette from `ui/src/style.css`** instead of copies of its hex values,
  and checks that every SVG label with a `font-size` attribute draws at that size, in the file
  survey's call graph and on the hotspots and impact plates. The evolution labels are checked only
  by captures.
- **A release is built from a commit.** `scripts/release.mjs` refuses a dirty working tree, exports
  HEAD with `git archive`, builds the UI and the binary in that copy, and maps the Cargo home and the
  copy to `/cargo` and `/atlas` with `--remap-path-prefix`. The 0.1.0 executable carried the builder's
  Cargo registry path, user name included, 377 times: 369 UTF-8 strings from the Rust code (source
  file names kept for panic messages) and 8 UTF-16 strings from tree-sitter's C code (`__FILE__` in its
  assert messages; the `cc` crate compiles it without `NDEBUG`). `--remap-path-prefix` removes the
  first kind; MSVC's undocumented `/d1trimfile:` option, passed in `CFLAGS`, cuts the Cargo home off
  the second. Defining `NDEBUG` instead would have changed what the C code does. The script
  then checks `--version`, scans the binary for the home folder, the Cargo home and the repository
  path, writes the zip with every entry stamped with the commit time, extracts it again with the
  system's tool and compares the bytes. The zip is written by the script itself (Node's deflate and
  CRC-32) because PowerShell's `Compress-Archive` stamps the current time.
- **The archive holds a short README**, made from `packaging/README.md`, not the repository README,
  whose images and links point into the repository.
- **Licence texts for what is in the binary.** THIRD_PARTY_NOTICES.md quotes the texts for the crates
  linked into `atlas` on Windows, Linux or macOS (normal dependencies from `atlas-cli`, proc-macro
  crates included, so the notices err on the side of too many), the bundled npm packages, the fonts,
  the Rust standard library (summarised: its 1.5 MB notice ships with every toolchain) and SQLite.
  Where a crate offers a choice, the first of MIT, Apache-2.0, BSD-3-Clause, ISC, Zlib, BSL-1.0 and
  Unicode-3.0 that it offers is used. MIT texts that are the same word for word are given once, with
  each package's own copyright line. `tree-sitter-typescript` 0.23.2 ships no licence file; its
  manifest says MIT, so the MIT text applies with the authors its manifest names.
- **`rust-version` is 1.90.** It said 1.85, but tree-sitter 0.27.3 and tree-sitter-language 0.1.9
  declare 1.90 (rusqlite 0.44 declares 1.89), so 1.85 to 1.89 could never build the locked tree. Only
  Rust 1.100.1 has been used. The release script stops if a locked dependency declares a newer
  minimum than Cargo.toml.
