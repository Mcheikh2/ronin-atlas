# Screenshots

Every picture is a capture of the running software, taken on 2026-12-25 with the release build (UI
embedded in the binary). Browser captures use the workspace's `tools/shot-web.mjs` (playwright-core
driving the installed Google Chrome, 1440 × 900, no console errors reported for any of them);
terminal captures use `tools/termshot.mjs`, which runs the real command and renders its output.

The repositories are shallow clones in the git-ignored `bench-repos/` folder: excalidraw at c2afe49b
(1,500 commits) and Django at bb4be85f (500 commits), both dated 2026-12-22.

## Setup

```sh
./target/release/atlas index bench-repos/excalidraw --db target/scratch/exc-rel.db
./target/release/atlas serve bench-repos/excalidraw --db target/scratch/exc-rel.db --port 47120 &
./target/release/atlas index bench-repos/django --db target/scratch/dj.db
./target/release/atlas serve bench-repos/django --db target/scratch/dj.db --port 47121 &
```

Each browser capture is then:

```sh
node "$RONIN_ROOT/tools/shot-web.mjs" --url "http://127.0.0.1:47120/<route>" --out docs/screenshots/<file> \
  --width 1440 --height 900 --wait-for .plate-title --wait-ms 3500
```

## Browser

| File | Route | What it shows |
|---|---|---|
| `map.png` | `:47120/#/map` | Plate I, the architecture map of excalidraw: folders as territories sized by code lines, files as settlements, import routes between territories; the 15 files of the runtime cycle in oxide red inside `packages/element`. Margin: legend, survey facts, territories. |
| `cycles.png` | `:47120/#/cycles` | Plate III: excalidraw's one runtime cycle, 15 files of `packages/element/src` drawn on an ellipse, its shortest loop (`binding.ts` ↔ `collision.ts`) as the heavy line at the right end; members table; 7 further cycles that close only through type or deferred imports listed apart, with what that means in TypeScript and JavaScript. |
| `file.png` | `:47120/#/file/535` | Survey of `packages/excalidraw/data/restore.ts`: 1,476 lines, complexity 282, 100 commits, 18 authors; every symbol with its complexity bar and calls in/out; the type/deferred cycle it belongs to; commits per month, authors and recent commits. |
| `hotspots.png` | `:47120/#/hotspots` | Plate IV: every file by commits (across) and complexity (up), both log scales; the top fifth on both axes hatched; the ten highest products in red, led by `App.tsx`; ranked table in the margin. |
| `impact.png` | `:47120/#/impact/535` | Plate VI for `restore.ts`: 214 files (25%) can be reached, 131 of them tests, up to 5 steps; range rings by step; files per step and the files that change with it without importing it. |
| `impact-landing.png` | `:47120/#/impact` | Plate VI before a file is chosen: the widest reach among the most imported files, and a file picker. |
| `network.png` | `:47120/#/network` | Plate II: the import network of 856 files and 4,399 links in a ForceAtlas2 layout, the runtime cycle in red; most imported files in the margin. |
| `evolution.png` | `:47120/#/evolution` | Plate V: commits per month, lines changed per folder as strata (tall months cut and marked with their total), and today's files by the month of their first change; the dashed line marks where the shallow clone's history stops. It counts 1,499 commits where `atlas index` read 1,500: the clone's oldest commit has no parent, would show every file as added, and is not counted (the margin says so). |
| `dead-code.png` | `:47120/#/dead` | Plate VII: 80 dead-code candidates (none of high confidence) with the reason for each, a confidence filter and a text filter; the margin says how candidates are found and what static reading misses. |
| `django-map.png` | `:47121/#/map` | Plate I for Django (2,941 Python and 45 JavaScript files): `tests/` and `django/` as the two large territories, the import routes from tests into the framework, and the 65 files of runtime cycles in red. |
| `django-cycles.png` | `:47121/#/cycles` | Plate III for Django: the 35-file runtime cycle of `django/db/models` (shortest loop `models/__init__.py` ↔ `models/base.py`, at the right end); 15 more cycles that close only through imports inside functions or under `TYPE_CHECKING`, listed apart. |

## Terminal

| File | Command | What it shows |
|---|---|---|
| `cli-index.png` | `node "$RONIN_ROOT/tools/termshot.mjs" --out docs/screenshots/cli-index.png --cwd . --title "atlas index (cold run on excalidraw)" -- ./target/release/atlas index bench-repos/excalidraw --db target/scratch/term.db` (after deleting `target/scratch/term.db`) | A cold index: counts, imports, cycles, dead code, history and per-phase timings. This run's git phase took 6.67 s on the loaded machine; the median over 5 runs is 3.15 s (BENCHMARKS.md). |
| `cli-reindex.png` | same tool, `--title "atlas index again, nothing changed"`, same `atlas index` command run a second time | The incremental path: 0 files parsed, 856 unchanged, history unchanged, 158 ms in total. |
| `cli-query.png` | same tool, `--title "atlas query hotspots (JSON)"` `-- ./target/release/atlas query --db target/scratch/term.db hotspots --limit 2` | JSON output of a query, for scripts and CI. |

## Review captures

Taken on 2026-12-25 by the independent review (VERIFICATION.md), with the release build of the
reviewed and fixed tree (UI bundle `index-CmkZXWMF.js` embedded), to check interactions the captures
above do not show. All six come from one scripted browser session; the steps (mouse moves and
clicks, key presses, route changes) are in [`review-steps.json`](review-steps.json).

```sh
./target/release/atlas index bench-repos/excalidraw --db target/review/exc.db
./target/release/atlas serve bench-repos/excalidraw --db target/review/exc.db --port 47120 &
node "$RONIN_ROOT/tools/shot-web.mjs" --url "http://127.0.0.1:47120/#/network" \
  --steps docs/screenshots/review-steps.json --width 1440 --height 900 --wait-for .plate-title --wait-ms 1000
```

The tool reported no console errors.

| File | Steps | What it shows |
|---|---|---|
| `review-network-hover.png` | `#/network`, pointer on `packages/common/src/index.ts` (390 importers) | Hover on the biggest hub: its links drawn, other files faded, and a readable set of neighbour labels (`types.ts`, `i18n.ts`) instead of 390 forced labels on top of each other. |
| `review-network-selected.png` | click on the same file, pointer moved away | The selection kept after the pointer leaves; the margin has scrolled to the `Selected file` box (TypeScript, 18 imports, imported by 390, links to its survey, impact and map). |
| `review-map-zoomed.png` | `#/map`, focus on the map, keys `+ + ← ← ↓` | Keyboard zoom and pan of Plate I: `packages/excalidraw` territories on the left, `packages/element` with the runtime cycle in red on the right. |
| `review-evolution-weeks.png` | `#/evolution?bucket=week`, focus on the chart, `End` then `←` three times | The week view and the keyboard reading cursor: the tooltip for the week of 30 Nov 2026 (12 commits by 3 authors, +52,601 −25,761 lines, 498 files, 80 files first changed). |
| `review-file-calls.png` | `#/file/535`, the `Calls` chart scrolled into view | The call graph of `restore.ts`: callers in other files, its own symbols, what it calls; every label shortened to fit its column. |
| `review-map-selected.png` | `#/map?file=535` | A `?file=` link to the map: `restore.ts` selected and its folder `data` zoomed in; the margin has scrolled to the `Selected file` box (1,187 code lines, complexity 282, 9 / 12 imports, 100 commits, type/deferred cycle). |
