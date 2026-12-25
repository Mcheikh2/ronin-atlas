# Verification of Ronin Atlas (S02)

An independent review on 2026-12-25 by the verify agent (wave 1), which did not build the project.
Every result below comes from a command run during the review, on the machine described. Anything
that was not run is marked "not run", and anything not measured is marked "not measured".

## Verdict: verified with issues

- **Reproduced.** The build, the 87 tests (54 Rust tests and 33 browser checks) and the benchmark
  figures all reproduce from a clean export of the reviewed commit `fb32a59`.
- **Screenshots.** The 14 published screenshots are real captures of the build and match their
  captions.
- **Defects.** The review found six defects and fixed all six, each with a test or a capture, in
  commits `7b1ecdf` to `6d1fc93`:
  - a data-loss bug: `atlas index --db` dropped the tables of another program's SQLite file;
  - a server bug: `--host` was unusable with any address other than the loopback defaults;
  - a silent indexing error: an unreadable file was stored as an empty one;
  - three smaller defects.
- **After the fixes.** The tree builds, passes `cargo fmt --check` and clippy with no warnings, and
  passes 57 Rust tests and 33 browser checks. The full run is in section 9.
- **Open issues.** None is critical or high; section 10 lists them. The project stays **alpha**: it
  has been built and run on Windows 11 only, and its CI workflow has never run.

## Environment

| | |
|---|---|
| OS | Windows 11 Pro, version 10.0.26300.10253 |
| CPU and memory | AMD Ryzen 9 7900X (12 cores, 24 threads), 63.2 GB. The machine was shared with other agents' builds, and the benchmark script reported 43 to 79% CPU load from other work |
| Toolchain | rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1, Node.js 24.21.0, npm 11.6.2, git 2.46.2.windows.1 |
| Browser | Google Chrome 159.0.8154.113, driven by playwright-core (the project's browser test and the workspace's `tools/shot-web.mjs`) |
| Repositories | `bench-repos/excalidraw` at c2afe49b (shallow, 1,500 commits) and `bench-repos/django` at bb4be85f (shallow, 500 commits). Both were left clean (`git status --porcelain` empty) after the benchmark edits were restored |
| Memory guard | `bash "$RONIN_ROOT/tools/mem-guard.sh" 3` before every build and test run: 18.5 to 19.5 GB available, "go" every time |
| Ports | 47120 (captures and probes), 47121 and 47122 (Rust end-to-end tests), 47123 (browser test), 47124 (benchmark), 47125 and 47126 (probes). Nothing was left listening at the end |

## 1. Reproduction as a newcomer

I followed the README's Install and Tests sections in a `git archive` export of `fb32a59`
(`target/review/src`, with its own `target/` folder and no cache):

| Command | Result |
|---|---|
| `cd ui && npm ci && npm run build` | ok in 6 s; a 257.49 kB JavaScript bundle |
| `cargo build --release` | ok in 55.6 s; `target/release/atlas.exe` is 13,053,440 bytes, the size the manifest gives |
| `cargo test --workspace` | **54 passed, 0 failed**: atlas-cli 1 + 2 end-to-end; atlas-core 36 unit, 8 fixtures, 2 history, 3 incremental; atlas-server 2. Took 107 s with the compile |
| `cd ui && npm run e2e` | **33 passed, 0 failed** |

The claim of 87 passed and 0 failed holds. The Rust tests write temporary folders in the system
temp folder; DECISIONS.md section 15 says why. The browser test writes under `target/tmp`. Four of
the 33 browser checks compute colour contrast from hex values copied into the test file. Today
these values match `ui/src/style.css`, but the test does not read them from the CSS (section 10).

## 2. Features exercised by hand

I ran each feature with the binary built from the export, against excalidraw, indexed to
`target/review/exc.db`.

- **`atlas index`** matched the README:
  - 856 files;
  - 1 runtime cycle through 15 files, and 7 more cycles that close only through type or deferred
    imports;
  - 80 dead-code candidates (0 of high confidence), 28 orphan files, 3 unresolved imports;
  - 1,500 commits (shallow clone).
- **`atlas query`**:
  - `cycles --check` exits with 3.
  - `impact packages/excalidraw/data/restore.ts` reaches 214 files (25%), 131 of them tests, with
    `by_distance` [12, 138, 42, 19, 3].
  - The symbol impact of `restoreElement` reaches 117 symbols in 53 files.
  - `hotspots`, `dead`, `unresolved` (3, each with a reason), `file`, `search` and `stats` all
    answer; `stats` was re-run on the fixed build: 856 files, 226,885 code lines, 7,618 symbols.
  - `timeline` gives 54 periods and 1,499 commits by month, and 222 periods by week.
- **`atlas serve`**:
  - Serves the embedded UI and the API.
  - `serve --index` indexes before serving (port 47126).
  - The default index path writes `.atlas/.gitignore`.
- **`examples/cycle-gate.mjs`**, on a copy of the TypeScript fixture:
  - It writes a baseline, and the next check passes (exit 0).
  - After I added an import between `button.tsx` and `icons.tsx`, it reported "new runtime cycle
    of 2 files" and exited with 1.
- **`examples/tests-to-run.mjs --from HEAD~3 --to HEAD`** on excalidraw: 25 files changed, 20 of
  them indexed, 146 test files to run. This is exactly what the example's README says.
- **Browser interactions**, all captured in section 6:
  - hover and click on a network node;
  - keyboard zoom and pan of the map;
  - the evolution week view and its keyboard reading cursor;
  - the file survey's call graph;
  - a `?file=` link to the map.

## 3. Invalid inputs and error paths

All of these were run on the binary from the export.

| Input | Result |
|---|---|
| `atlas index` of a folder that does not exist | exit 1, "... is not a directory"; no index file is created |
| `--db` pointing at a text file | exit 1, "file is not a database"; the file is unchanged |
| `--db` pointing at another program's SQLite file | **exit 0, and that file's `files` and `meta` tables were dropped.** Only `invoices` survived, and the rows `contract.pdf`, `photo.jpg` and `owner` were lost (defect 1) |
| `--exclude 'a['` | exit 1, `invalid exclude pattern "a[": ... unclosed character class`. An empty index (13 tables, 0 files) is still left at the `--db` path, because the store is opened before the patterns are checked (section 10) |
| `--jobs 0` | exit 2, "invalid value '0' for '--jobs <JOBS>': 0 is not in 1..=256" |
| `atlas query` without an index | exit 1, "no index at ...; run `atlas index` first"; no file is created |
| `atlas query impact` of an unknown file | exit 1 with a "did you mean" suggestion |
| A source file held open by another program without sharing | **counted as parsed and stored empty, failed=0.** The next run says "unchanged", so its symbols stay missing (defect 4, reproduced in section 8) |

## 4. Server boundaries

I sent raw requests with curl to `atlas serve` on 127.0.0.1:47120, using the binary from the export.

- **Host check.**
  - `Host: evil.example` and `Host: 127.0.0.1.nip.io` get 403.
  - `localhost`, `LOCALHOST` and `[::1]` get 200.
  - With `--host 127.0.0.2`, every request got **403**, though the CLI printed
    `http://127.0.0.2:47125/` (defect 2).
- **Methods.** POST and OPTIONS get 405; HEAD gets 200.
- **Headers.**
  - No CORS headers are sent.
  - The Content-Security-Policy, `nosniff`, `no-referrer` and `X-Frame-Options: DENY` headers are
    present.
- **Path traversal.** `/%2e%2e/Cargo.toml` and `/assets/../../Cargo.toml` get 404.
- **Bad query strings.** `/api/hotspots?limit=abc` and a limit too large for the integer type got
  a 400 **text/plain** body, though the docs promise JSON errors (defect 3).
- **Trivia.** `/api/search?q=%00` matches everything; this is harmless.

After the fixes, on the binary built from the fixed tree:

| Request | Result |
|---|---|
| `serve --host 127.0.0.2`: `/api/health`, `/api/overview`, `/` | 200 |
| `Host: 192.168.1.20` | 200 |
| `Host: evil.example`, `Host: 127.0.0.2.nip.io` | 403 |
| `limit=abc`, `limit=99999999999999999999999`, `/api/dead?limit=-1`, `/api/search?...&limit=zz` | 400 `application/json` with `{"error":"Failed to deserialize query string: limit: ..."}` |
| POST | 405 |

## 5. Performance, re-measured

I ran `node scripts/bench.mjs <repo> --runs 3 --port 47124` with the README's `--edit` files, on
the release build of `fb32a59`. The README's figures are medians of 5 runs; mine are medians of 3,
with the range of the 3 runs in brackets. The raw results are in `target/review/bench-*.json`,
which git ignores.

| | README (builder) | Review re-run |
|---|---|---|
| excalidraw, cold index with git | 3.85 s | 3.10 s (3.02–3.15); git phase 2.48 s |
| excalidraw, cold `--no-git` | 0.99 s | 0.61 s (0.58–0.68); parse 241 ms, 3,555 files/s on 8 threads |
| excalidraw, re-index with nothing changed | 214 ms | 176 ms (173–187) |
| excalidraw, re-index after editing one file / restoring it | 233 ms / 193 ms | 177 ms / 208 ms, 1 file parsed each time |
| excalidraw, peak memory (cold) | 84 MB | 83.5 MB |
| excalidraw, server start / server memory after the requests | 29 ms / 15.5 MB | 30.3 ms / 15.1 MB |
| excalidraw, API medians (10 endpoints) | 2.8–21.9 ms | 3.3–21.5 ms (`/api/files`: 709 KB in 12.6 ms) |
| Django, cold index with git | 2.60 s | 2.32 s (2.24–2.41) |
| Django, cold `--no-git` | 2.27 s | 1.80 s (1.64–2.08); 6,106 files/s |
| Django, re-index with nothing changed / after editing one file | 530 ms / 521 ms | 484 ms / 503 ms |
| Django, peak memory (cold) | 192 MB | 190.4 MB |
| Django, server start / API medians | 30 ms / 4.1–29.8 ms | 27.5 ms / 4.3–31.1 ms |

Every figure the builder gave was matched or beaten, so none is overstated. **Browser rendering
speed was not measured**, by the builder or by me.

**Where the time goes.**

- **Excalidraw cold index.** Reading git history takes 80% of it (2.48 of 3.10 s).
- **Django re-index with nothing changed.** It still costs about 0.4 s of work in the process:
  - about 85 ms of discovery;
  - about 65 ms to load facts;
  - about 45 ms each to resolve and to analyse;
  - 115 to 123 ms to rewrite the graph tables.

  When no file and no commit changed, the derived tables could be kept instead of rewritten. That
  is the obvious next speed-up. It is a recommendation; I did not make the change.

## 6. Screenshots checked

I opened every PNG listed in `docs/screenshots/README.md` and in `ronin.project.json` with an image
viewer. All 14 are real captures of the running build, not placeholders or blank frames, and each
matches its caption:

- `map.png`, `cycles.png`, `file.png`, `hotspots.png`, `impact.png`, `impact-landing.png`,
  `network.png`, `evolution.png` and `dead-code.png`;
- `django-map.png` and `django-cycles.png`;
- `cli-index.png`, `cli-reindex.png` and `cli-query.png`.

Small flaws I saw:

- An "element" label overlaps the evolution strata in `evolution.png`.
- The labels `indexes.py` and `lookups.py` touch at the bottom of the Django cycle ring.

The review fixes do not change what any of the 14 shows:

- `network.png` and `map.png` have no hover or selection.
- The call graph is below the fold in `file.png`.
- The CLI captures contain no failure line.

I added six captures, all from one scripted session against the fixed build. The command and steps
are in `docs/screenshots/README.md` ("Review captures") and `docs/screenshots/review-steps.json`,
and the tool reported no console errors. I opened each one:

| File | Checked |
|---|---|
| `review-network-hover.png` | Hover on `packages/common/src/index.ts` (390 importers): its links are drawn and a readable set of labels is shown. Before the fix the same hover drew a pile of overlapping labels |
| `review-network-selected.png` | After a click, the margin has scrolled to the `Selected file` box (TypeScript, 18 imports, 390 importers). Before the fix the box was below the fold |
| `review-map-zoomed.png` | Keyboard zoom (`+ +`) and pan (`← ← ↓`) of the map work |
| `review-evolution-weeks.png` | Week view and keyboard reading cursor work: the tooltip for the week of 30 Nov 2026 (12 commits, 3 authors, +52,601 −25,761 lines, 498 files) |
| `review-file-calls.png` | Every call-graph label fits its column. Before the fix, labels were cut off at the left (`ib._reconcileElements`) and right (`isProviderQualifiedFontFamily co`) edges, and ran into the next column |
| `review-map-selected.png` | `#/map?file=535` selects `restore.ts`, zooms to its folder and scrolls the margin to its facts |

## 7. Code review

- **Architecture.** The layers are clear:
  - `atlas-core` has no HTTP code: discovery, extraction, resolution, analysis, git and the store.
  - `atlas-server` is one file of 514 lines. It holds the routes, the guard and the static files,
    and opens a read-only connection per request on the blocking pool.
  - `atlas-cli` is one file of 489 lines.
  - The pipeline is timed per phase and is incremental on two levels: size and time first, then
    an xxh3 content hash. ARCHITECTURE.md describes the code as it is.
- **Code quality.**
  - `cargo fmt --check` and `cargo clippy --workspace --all-targets -D warnings` are clean.
  - There is no `unsafe` code. The only match for "unsafe" is the CSP string `'unsafe-inline'`.
  - Outside tests there is no `unwrap()`. The two `expect` calls are invariants of the Tarjan
    stack.
  - Errors are typed with `thiserror`.
  - In the UI, `callGraph` filters edges with a `nodes.find` inside, which is quadratic in a file's
    symbols. That is harmless at today's sizes.
- **Line endings.** Two files, `index.rs` and `store.rs`, use CRLF line endings; the other Rust files
  use LF. I kept CRLF in my edits so the diffs stay readable.
- **Security boundaries.** I tested them as described in section 4. I found and fixed the foreign
  database problem and the plain-text errors. SECURITY.md lacked three things, which I added:
  - that `atlas index` writes `.atlas/.gitignore`;
  - which git commands run;
  - that git reads the repository's own `.git/config`.
- **Dependency licences.**
  - `cargo metadata` lists 132 crates reachable from the workspace. All are permissive: 75
    MIT OR Apache-2.0, 31 MIT, and a few Unlicense/MIT, Zlib (foldhash), BSL-1.0 (xxhash-rust),
    MIT AND BSD-3-Clause (matchit), Apache-2.0 (sync_wrapper) and Unicode-3.0 (unicode-ident).
  - `r-efi` offers LGPL only as one of three choices.
  - The UI's runtime dependencies are MIT (sigma, graphology and its helpers, events) and ISC
    (d3-hierarchy). The fonts are OFL-1.1, with their texts in `ui/src/fonts/`.
  - THIRD_PARTY_NOTICES.md lists all of these, and the project is Apache-2.0.
- **Design bar.**
  - The survey-sheet style is consistent across the seven plates and the file survey, and the
    typography and palette are deliberate. The colour-contrast checks pass at 4.5:1 or better.
  - The interactions the builder had not captured are where the defects were: hub hover, the
    selection box, and the call-graph labels.
  - The remaining flaws are small label collisions (section 10).
- **Open-source files.** All present:
  - LICENSE (Apache-2.0), README, CHANGELOG, CONTRIBUTING, CODE_OF_CONDUCT and SECURITY;
  - THIRD_PARTY_NOTICES, ARCHITECTURE, ROADMAP and STATUS;
  - issue and pull-request templates, and `.github/workflows/ci.yml`, which has never run.
- **Unverified claim.** DECISIONS.md section 10 cites "DevGraph PR #58, Axignal PR #3, IQVO PR #19"
  without links. I did not verify them.

## 8. Defects found and fixed

| # | Defect | Severity | Fix | Evidence |
|---|---|---|---|---|
| 1 | `atlas index --db app.db` on another program's SQLite file exited 0 after dropping its `files` and `meta` tables | important (data loss) | `7b1ecdf`. The index sets `PRAGMA application_id` 0x41544C53, and `Store::open` refuses a non-empty database that has neither that id nor an Atlas `meta` row (`StoreError::Foreign`). Indexes written by 0.1.0 are accepted and marked | Unit test `leaves_other_programs_databases_alone`. By hand, the same `app.db` is now refused with exit 1 and its SHA-256 is unchanged (e5a9f316... before and after), with no `-wal`/`-shm` created. The excalidraw index written by 0.1.0 was re-indexed by the fixed build and got `application_id` 1096043603 |
| 2 | `serve --host 127.0.0.2` refused every request with 403, and `--host 0.0.0.0` refused requests made to the LAN address | medium | `2934e15`. The `Host` check accepts `localhost` and any IPv4 or IPv6 address literal, and refuses every other name. Vite's dev server uses the same rule (`isHostAllowedInternal` in the installed `ui/node_modules/vite`) | Unit test `hosts_allowed`; end-to-end checks of a LAN-address Host (200) and a `.nip.io` name (403); curl against `--host 127.0.0.2` |
| 3 | Query strings that do not parse got a plain-text 400 | low | `2934e15`: `Result<Query<_>, QueryRejection>` mapped to the JSON error | End-to-end checks for `limit=-4` and `limit=abc`; curl |
| 4 | An unreadable file was hashed as empty, stored with its real size and time, and so stayed empty in later runs | medium (silently wrong index) | `a3c61c2`: it is reported as "could not be read", its old facts are kept, and it is retried | Test `unreadable_files_are_reported_and_retried`. By hand on 0.1.0: while the file was held, the run reported `parsed=1 failed=0` and the symbols became empty; the next run reported `parsed=0 unchanged=13`, still empty. On the fixed build the run reports `failed=1`, "could not be read: ... (os error 32)", keeps `lazyThing`, and the next run parses it (`lazyThing,later`) |
| 5 | Network hover on a hub forced hundreds of labels into an unreadable pile, and the `Selected file` box sat below the fold (network and map) | low (design) | `6d1fc93`. Labels are forced for at most 30 neighbours. A selection made on the graph or the map, or by a `?file=` link, scrolls the margin (never the page) to the box | `review-network-hover.png`, `review-network-selected.png`, `review-map-selected.png` |
| 6 | Call-graph labels were cut off at both edges and ran into the next column, because `.mono` (font-size 0.86em) overrode the SVG `font-size` attribute | low (design) | `6d1fc93`. The size is set inline, each label is shortened to its column (file name first), and a shortened label gets a `<title>` | `review-file-calls.png` |

`904963b` updates SECURITY.md, README, CHANGELOG (an Unreleased section), DECISIONS.md (section 17)
and ARCHITECTURE.md to match.

## 9. Final run on the fixed tree

This run used a `git archive` export of `904963b` (`target/review/final`, with its own `target/`):

| Command | Result |
|---|---|
| `cd ui && npm ci` | 26 packages, 3.5 s |
| `npm run build` | ok; `index-CmkZXWMF.js` 257.93 kB (71.55 kB gzip), the bundle of the review captures |
| `cargo fmt --all --check` | ok |
| `cargo build --release` | ok in 1 min 24 s; `atlas.exe` 13,059,584 bytes |
| `cargo clippy --workspace --all-targets -- -D warnings` | no warnings |
| `cargo test --workspace` | **57 passed, 0 failed**: atlas-cli 1 + 2; atlas-core 37 + 8 + 2 + 4; atlas-server 3 |
| `cd ui && npm run e2e` | **33 passed, 0 failed** |

The full output of the same two test commands, run in the project folder, is in
`tests/last-run.txt`. In that run the CLI end-to-end tests took 10.4 s, against 0.3 to 0.5 s in
the other runs; a re-run took 0.32 s. I read the difference as load from other jobs on the machine.

## 10. Open issues

| Severity | Issue |
|---|---|
| medium | Built and run on Windows 11 only. Linux and macOS were never built, and `.github/workflows/ci.yml` has never run. |
| medium | `../../builds/ronin-atlas/atlas-0.1.0-windows-x64.exe` (13,053,440 bytes) is the build from before the review and still has defects 1 to 6. The review could edit only this folder, so the copy was not replaced. Rebuild it from this tree before handing it to anyone. |
| low | The `.mono` CSS class (`font-size: 0.86em`) overrides the `font-size` attribute of every SVG label that uses it, in the hotspots, impact and evolution charts. Their labels draw at about 12.9 units where the code asks for 10.5 to 12.5, and any placement that assumes the attribute size is off. It was fixed only in the call graph, because a global change would resize every chart and invalidate the screenshots. |
| low | Small label collisions remain: the evolution peak label (`29,672`) under the keyboard cursor; labels in the map's cycle cluster; `indexes.py` and `lookups.py` in the Django cycle ring. |
| low | A re-index with nothing changed still rewrites every derived table: about 0.4 s of work on Django, and 115 to 123 ms of it is the graph write (section 5). |
| low | `atlas index` leaves `atlas.db-shm` and an empty `atlas.db-wal` next to the index after it exits. This is harmless, but untidy. |
| low | A failed `atlas index` (seen with a bad `--exclude` pattern) still leaves an empty index at the `--db` path, and with the default path it creates `<repo>/.atlas/`. The options could be checked before the store is opened. |
| low | `require()` inside an IIFE or UMD wrapper counts as deferred, so cycles through such files are listed apart from the runtime cycles. This limitation is now documented in the README. |
| low | Four contrast checks in the browser test use hex values copied from `style.css`, not read from it, so they can drift. |
| low | DECISIONS.md section 10 cites benchmarks of other projects ("DevGraph PR #58, Axignal PR #3, IQVO PR #19") without links; I did not verify them. |
| low | `/api/search?q=%00` matches every file and symbol. |

## 11. Not run or not checked

- Linux, macOS and the CI workflow.
- `serve --host 0.0.0.0`. I did not bind to all interfaces, because it would expose the machine to
  the LAN and could raise a firewall prompt. The Host rule it depends on is tested with LAN-address
  Host headers against a loopback listener.
- The Vite dev server and its `/api` proxy (`npm run dev`).
- Double-click on graph nodes, and mouse pan and zoom of the map.
- These CLI options with a valid value: `--exclude`, `--max-file-kb` and `--max-commits`.
  `--exclude` with a bad pattern and `--jobs 0` were run.
- Screen readers, 200% zoom, narrow windows, forced colours and touch input.
- Browser rendering speed: not measured.
- Fuzzing of the extractors: not done.

## 12. Processes

I started these servers and stopped each one by its process ID:

- port 47120: probes, then captures, twice;
- port 47125: `--host 127.0.0.2`, twice;
- port 47126: `serve --index`.

The test suites stop their own servers. At the end, `netstat -ano` showed nothing listening on ports
47120 to 47129.
