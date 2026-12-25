# Architecture

Ronin Atlas is one binary, `atlas`, built from a Rust workspace of three crates, plus a TypeScript UI
that is compiled by Vite and embedded in the binary. Everything runs on the user's machine; the only
other process it starts is `git`.

```mermaid
flowchart LR
  subgraph cli["atlas-cli (the atlas binary)"]
    idx["atlas index"]
    srv["atlas serve"]
    qry["atlas query ..."]
  end
  subgraph core["atlas-core"]
    pipeline["index(): discover, hash, parse, store, link, analyse, git"]
    queries["query::* (overview, file_graph, cycles, impact, hotspots, timeline, dead, search, ...)"]
    store[("SQLite index\n.atlas/atlas.db")]
  end
  subgraph server["atlas-server (axum)"]
    api["/api/* JSON, read-only"]
    ui["UI bundle (rust-embed)"]
  end
  repo[["repository on disk"]] --> pipeline
  gitbin(["git"]) --> pipeline
  idx --> pipeline --> store
  qry --> queries
  srv --> api --> queries
  queries --> store
  browser(["browser, 127.0.0.1:47120"]) --> api
  browser --> ui
```

## Crates

| Crate | Role |
|---|---|
| `crates/atlas-core` | Everything that knows about code: discovery, extraction, import resolution, linking, analysis, git history, the store and every query. No I/O besides the repository, `git` and the index file. |
| `crates/atlas-server` | The HTTP layer: routes, parameter checks, the `Host`/method guard, security headers, static files from the embedded UI (or `--ui-dir`). Each request opens the index read-only on a blocking thread. |
| `crates/atlas-cli` | Argument parsing (clap) and printing. `index` prints a report (text or `--json`), `serve` starts the server (optionally indexing first), `query` prints one JSON answer. |

`atlas-core` modules:

| Module | What it does |
|---|---|
| `discover` | Walks the repository (the `ignore` crate, parallel, `.gitignore`-aware, skipping `node_modules`, `target`, `dist`, `vendor`, ... and hidden folders), finds code files and the config files resolvers need. |
| `lang` | Language from the file extension: TypeScript, TSX, JavaScript (incl. JSX, `.mjs`, `.cjs`), Python, Rust, Go. |
| `extract` | One tree-sitter pass per file → `FileFacts`: symbols (kind, container, span, exported, flags such as decorated, entry, ambient), imports (with bindings, type-only, deferred), call sites, references, per-function cyclomatic complexity and nesting, line counts. One `Rules` implementation per language. |
| `resolve` | Turns import specifiers into files: relative paths, `tsconfig`/`jsconfig` paths and `baseUrl`, repository packages by package.json name, Python packages and `src/` layouts, the Rust module tree, Go module paths. Also decides which TypeScript imports are erased at compile time. |
| `link` | Builds file edges (with type-only and deferred flags) and symbol (call) edges with a confidence: local, import, package or inferred. |
| `graph` | A compact directed graph: Tarjan's strongly connected components, BFS shortest cycles, reachability. |
| `analysis` | Runtime cycles and all-import cycles, fan-in/fan-out, dead-code candidates with reasons and confidence, orphan files. |
| `git` | The git probe, `git log --numstat -M`, rename following, incremental history, shallow boundaries, per-file history and co-change coupling. |
| `store` | The SQLite schema, the schema version check, the refusal of databases Atlas did not write (`application_id`), reads and writes of facts and derived tables. |
| `index` | The pipeline below, with a timer per phase. |
| `query` | Read-only answers over the store, shared by the CLI and the server. |

## The indexing pipeline

```mermaid
flowchart TD
  A[discover: walk the tree, stat each code file] --> B{size and mtime\nas stored?}
  B -- yes --> R[reuse stored facts]
  B -- no --> C[hash the content, xxh3]
  C --> D{hash as stored?}
  D -- yes --> R
  D -- no --> E[parse with tree-sitter on a rayon pool\nand extract FileFacts]
  E --> F[store facts, one transaction]
  R --> G[load every file's facts]
  F --> G
  G --> H[resolve imports, link calls]
  H --> I[analyse: SCCs twice, fan-in/out, dead code, orphans]
  I --> J[write derived tables, one transaction]
  J --> K{git work tree?}
  K -- no --> M[report]
  K -- yes --> L[git: probe HEAD; read new commits or all;\nper-file history, co-change]
  L --> M
```

Only parsing is incremental. Linking and analysis are recomputed for the whole repository on every
run from the stored facts: on Django (2,986 files) that costs about 290 ms, and the result can never
drift from a cold run. Removed files are deleted from the store; a changed `SCHEMA_VERSION` rebuilds
everything.

## The index

One SQLite file (WAL mode while indexing; read-only for the server).

| Table | Holds |
|---|---|
| `meta` | schema version, repository root and name, last indexed time, git head, options |
| `files` | path, language, size, mtime, content hash, line and code-line counts, complexity, nesting, test flag, the JSON facts |
| `symbols` | every definition with kind, container, span, complexity, nesting, exported flag |
| `imports` | every import with its kind, flags (type-only, elided, deferred, re-export), status, reason and target files |
| `file_edges` | file → file with the number of imports, type-only and deferred flags, resolved calls |
| `symbol_edges` | caller → callee with kind, confidence and count |
| `file_metrics` | fan-in, fan-out, runtime cycle id, all-imports cycle id, orphan reason |
| `cycles` | each cycle: runtime or not, members, shortest loop, edge count |
| `dead_symbols` | candidates with confidence and reason |
| `commits`, `changes` | the history read from git, with shallow boundary markers |
| `file_history` | per file: commits, churn, authors, first and last change |
| `cochange` | pairs of files changed in the same commits (commits of more than 30 files are ignored) |

## Queries and the API

Every `GET /api/...` route calls one function of `atlas_core::query`; `atlas query <name>` calls the
same function and prints JSON.

| Route | `atlas query` | Answer |
|---|---|---|
| `/api/health` | | `{ok, version}` |
| `/api/overview` | `stats` | counts for the whole repository and its history |
| `/api/files` | | the file graph: nodes with metrics, edges with flags and cycle membership |
| `/api/cycles?types=0` | `cycles` | runtime cycles first, then the ones that need type-only or deferred imports |
| `/api/file/{id}` | `file <path>` | one file: symbols, imports with status, importers, history, authors, co-change, cycle |
| `/api/file/{id}/symbols` | | the call graph around one file's symbols |
| `/api/hotspots?limit=` | `hotspots` | files ranked by complexity × commits |
| `/api/timeline?bucket=month\|week` | `timeline` | commits, authors, churn by area, first-seen files per period |
| `/api/impact?file=&path=&symbol=&types=` | `impact <path> [--symbol] [--types]` | everything that depends on a file or symbol, by distance, with tests and hidden coupling |
| `/api/search?q=` | `search <text>` | files and symbols whose name contains the text |
| `/api/dead?limit=` | `dead` | dead-code candidates and orphan files |
| `/api/unresolved` | `unresolved` | imports that resolved to nothing, with the reason |

Errors are JSON `{error}` with 400 (bad parameter), 404 (no such file or symbol), 405 (not GET/HEAD),
403 (a `Host` naming a host other than `localhost`; IP addresses are served) or 503 (no index, or an index of another schema version).

## The UI

```mermaid
flowchart LR
  main["main.ts: header, search, hash router"] --> api["api.ts: typed fetch of /api/*"]
  main --> v1["views/map.ts: canvas, d3-hierarchy pack"]
  main --> v2["views/network.ts: sigma + ForceAtlas2"]
  main --> v3["views/cycles.ts: sigma"]
  main --> v4["views/hotspots.ts: SVG"]
  main --> v5["views/evolution.ts: SVG"]
  main --> v6["views/impact.ts: SVG"]
  main --> v7["views/dead.ts: tables"]
  main --> v8["views/file.ts: tables, SVG"]
  v2 & v3 --> gk["graphkit.ts: palette, layout, renderer"]
  v1 --> pz["panzoom.ts"]
  main --> ct["contours.ts: paper and contour texture"]
```

Each plate is a function from API data to two elements (the plate and its margin) plus a `dispose`
hook that stops its renderer. Routes are hashes (`#/map?file=<id>`, `#/network?file=<id>`,
`#/cycles/<id>`, `#/hotspots`, `#/evolution?bucket=week`, `#/impact/<id>?symbol=<n>&types=1`, `#/dead`,
`#/file/<id>`), so every view can be linked and the back button works. Fonts (Source Serif 4, IBM Plex Mono) are bundled; the page loads
nothing from the network.

## Testing

| Layer | Where | What |
|---|---|---|
| Extraction | `crates/atlas-core/src/extract/tests.rs` | facts per language from inline sources (symbols, imports, calls, complexity, flags) |
| Units | `#[cfg(test)]` modules | discovery, resolution helpers, graph algorithms, git log parsing, store versioning, timeline areas, path cleaning |
| Fixtures | `crates/atlas-core/tests/fixtures.rs` + `tests/fixtures/*` | four small repositories with exact expected edges, cycles, dead code, statuses and impact |
| History | `crates/atlas-core/tests/history.rs` | a git repository built in a temp folder: renames, incremental reads, weekly and monthly buckets |
| Incremental | `crates/atlas-core/tests/incremental.rs` | edits, removals and unchanged runs parse only what changed |
| CLI and API | `crates/atlas-cli/tests/e2e.rs` | the real binary: `index`, `query`, `serve`, every route, invalid input, refusals |
| Browser | `ui/e2e/ui.e2e.mjs` | the real page in Chrome: every plate, search, keyboard, error recovery, contrast |
