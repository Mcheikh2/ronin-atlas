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

## Wave 2 fixes

Done on 2026-12-25 by the wave-2 fix agent (Rust engineer and release engineer). It could edit only
this folder and `../../builds/ronin-atlas/`. It started from `cd39fbc`, the review's last commit, and
worked on the machine described in "Environment". Before every build and test run,
`bash "$RONIN_ROOT/tools/mem-guard.sh" 3` said "go" (25,882 MB available before the final run).

### What changed

| Commit | Change |
|---|---|
| `49c8960` | `atlas index` checks its `--exclude` patterns before it opens the index (`discover::check_options`), so a bad pattern leaves no file at `--db` and creates no `<repo>/.atlas/`. Tests: `checks_exclude_patterns_without_walking`, `a_bad_exclude_pattern_creates_no_index`. |
| `2f08b16` | The writer switches the index to rollback-journal mode (`PRAGMA journal_mode=DELETE`) when it closes, so `index`, `query` and `serve` leave no `-wal` or `-shm` file behind. Test: `readers_leave_no_wal_files_behind`. |
| `59a3c24` | Search text that contains a NUL character matches nothing. SQLite's `LIKE` stops reading its pattern at a NUL, which is why `q=%00` matched everything. Test: `search_text_with_a_nul_matches_nothing`. |
| `e2140e8` | Each SVG label's size is now set as an inline style, which the `.mono` class cannot override, so the hotspots, impact and evolution labels draw at the size the code sets. The browser test reads the palette from `ui/src/style.css` instead of keeping copies, and checks label sizes in the file survey's call graph and on Plates IV and VI (36 checks). The evolution labels are checked by captures only. |
| `59935a2` | `crates/atlas-cli/tests/regressions.rs`: five program-level tests for defects 1 to 4 and for the three fixes above (failed index, journal files, NUL search). With `ATLAS_BIN` set, these tests, `e2e.rs` and the browser test run against any `atlas.exe`, including a packaged one. |
| `de2845f` | `THIRD_PARTY_NOTICES.md` now carries the licence texts. Before, it listed packages and their licences (11,000 bytes) but none of the texts. It now has the MIT notices with every copyright line, Apache-2.0, BSD-3-Clause, ISC, Zlib, BSL-1.0, Unicode-3.0, both OFL font licences, and statements for the Rust standard library and SQLite. `node scripts/third-party.mjs --check` fails when the file is stale. |
| `2d5b711` | `scripts/release.mjs` builds, packages and checks a release from a commit (see "Release" below). `packaging/README.md` is the short README placed in the archive. |
| `01f6d1a` | Version 0.1.1. `rust-version` raised from 1.85 to 1.90, the highest minimum among the locked dependencies (tree-sitter 0.27.3). Clippy's `collapsible_if` is allowed workspace-wide (DECISIONS.md section 18). DECISIONS.md section 10 now links its sources. CHANGELOG, README and CONTRIBUTING updated. |
| `1551b1e` | The release script also trims the Cargo home from the `__FILE__` strings in the C code (tree-sitter's asserts): `CFLAGS=/d1trimfile:` on MSVC, `-ffile-prefix-map` elsewhere. |
| the commit that adds this section | Docs, manifest, STATUS, screenshots and `tests/last-run.txt`. No code. |

### Section 10's issues now

| Issue | Now |
|---|---|
| medium: the 0.1.0 executable in `builds/` still has defects 1 to 6 | **fixed**: removed and replaced by `atlas-0.1.1-windows-x64.zip`, built from `1551b1e`; the tests below show the fixes are in it |
| low: `.mono` overrides the SVG label sizes | **fixed** in `e2140e8` |
| low: `-shm` and an empty `-wal` left after `atlas index` | **fixed** in `2f08b16` |
| low: a failed index leaves an empty index or `<repo>/.atlas/` | **fixed** in `49c8960` |
| low: contrast checks use copied hex values | **fixed** in `e2140e8` |
| low: DECISIONS.md section 10 cites PRs without links | **fixed** in `01f6d1a`. DevGraph PR #58 and IQVO PR #19 were opened and linked, with what they measured. Axignal PR #3 answers 404, so it is no longer used as evidence. microsoft/simplechat PR #2349, a measured cytoscape.js and sigma comparison with and without a GPU, was added |
| low: `/api/search?q=%00` matches everything | **fixed** in `59a3c24` |
| medium: Windows only, CI never run | open |
| low: label collisions | open. Another one was noted: the hotspots cluster near 100 commits |
| low: a re-index with nothing changed rewrites every derived table | open |
| low: `require()` in an IIFE or UMD wrapper counts as deferred | open (a documented limitation, unchanged) |

Wave 2 also found and fixed three problems:

- `rust-version = "1.85"` was lower than the locked dependencies need (`01f6d1a`).
- The 0.1.0 executable contained the build machine's home folder path 377 times: 369 times as UTF-8 in Rust strings and 8 times as UTF-16 in the C asserts. The 0.1.1 binary contains it 0 times (`2d5b711`, `1551b1e`).
- The notices had no licence texts (`de2845f`).

### Commands and results

**The issues reproduced before any fix.** These used the review's build, `target/release/atlas.exe`
(13,059,584 bytes), on a copy of `tests/fixtures/go-mod` in `S=target/w2scratch`.

| Command | Result |
|---|---|
| `atlas index $S/go-mod --db $S/a.db --no-git` | exit 0; `a.db-shm` and `a.db-wal` left beside `a.db` |
| `atlas query --db $S/a.db stats --compact` | exit 0; both files still there |
| `atlas index $S/go-mod --db $S/b.db --no-git --json`, then a read-only query | no extra file after the index; `b.db-shm` and `b.db-wal` appeared after the query |
| `atlas index $S/go-mod --db $S/bad.db --exclude 'a[' --no-git` | exit 1, `invalid exclude pattern "a[": error parsing glob '!a[': unclosed character class; missing ']'`, and `bad.db` (110,592 bytes) left behind |
| `atlas index $S/go-mod --exclude 'a[' --no-git` | exit 1, and `$S/go-mod/.atlas/` created |

**Each fix, with its test failing when the fix is undone.** Each undone fix was restored afterwards.

| Check | Result |
|---|---|
| `cargo test -p atlas-core` after the three core fixes | 55 passed |
| `index.rs` with the `check_options` call removed | `a_bad_exclude_pattern_creates_no_index` failed |
| `store.rs` with the switch to `DELETE` on close disabled | `readers_leave_no_wal_files_behind` failed: the journal mode stayed `wal` |
| `query.rs` with the NUL check removed | `search_text_with_a_nul_matches_nothing` failed: `"\0"` matched 13 files and 16 symbols |
| `cd ui && npm run e2e` with the review's `ui/dist` and build | 34 passed, 2 failed: 18 of 21 Plate IV labels drew at 12.9 px where the code set 11, and 5 of 8 on Plate VI |
| the same after `npm run build` (`index-D8wjWx4O.js`, 258.02 kB, 71.60 kB gzip) | 36 passed, 0 failed |
| `--ink-3` in `style.css` changed to `#a59d8f` | the contrast check failed at 1.88:1 (35 passed, 1 failed); `style.css` restored |

**The regression tests against three binaries.** The command was
`ATLAS_BIN=<exe> cargo test --no-fail-fast -p atlas-cli --test regressions --test e2e`.

| Binary | `e2e.rs` | `regressions.rs` |
|---|---|---|
| `atlas-0.1.0-windows-x64.exe`, the stale build (13,053,440 bytes, SHA-256 `c83410ec913ea278...`) | 1 passed, 1 failed: `serve_and_query_the_api` got a plain-text 400, "Failed to deserialize query string: limit: invalid digit found in string" | **0 passed, 5 failed**. A foreign `app.db` was indexed with exit 0 (expected 1). The unreadable file was reported as `parsed=1` with `failed=[]`. Hosts `192.168.1.20` and `127.0.0.2` got 403. Three bad queries got plain-text 400s. `q=%00` matched 13 files and 16 symbols. A failed index created `out/`. `atlas.db-shm` and `atlas.db-wal` were left behind |
| the review's build (13,059,584 bytes, SHA-256 `4d9132d205863146...`) | 2 passed | 2 passed, 3 failed: the three issues fixed in wave 2 (`out/` created, `-shm` and `-wal` left, `q=%00` matched 13 files and 16 symbols) |
| `atlas.exe` extracted from the 0.1.1 zip | 2 passed | **5 passed** (run by `release.mjs --test`, below) |

Defects 5 and 6 are in the UI, and two checks show their fixes are in the packaged binary:

- The browser test, run against the extracted binary with `ATLAS_E2E_UI=embedded`, passed 37 checks.
  One of them confirms that the binary serves the UI built from the commit.
- The review's six captures were taken again from the extracted binary with `review-steps.json`:
  - `review-network-hover.png`, `review-network-selected.png` and `review-map-selected.png` are byte
    for byte the review's files, so the hover labels and the scroll to the `Selected file` box
    (defect 5) work as they did after the review's fix.
  - `review-file-calls.png` (defect 6) and `review-map-zoomed.png` differ in 3 and 12 pixels, none by
    more than 32 of 255 levels. That is anti-aliasing.
  - `review-evolution-weeks.png` differs in its axis and peak labels, which now draw at 11 units. This
    is the `.mono` fix.

  The comparison was a pixel count in headless Chrome against the committed files.

**Notices, version and toolchain.**

| Command | Result |
|---|---|
| `node scripts/third-party.mjs` | wrote `THIRD_PARTY_NOTICES.md`: 132 crates (117 in the binary), 26 npm packages (6 bundled), 2 font licences, 118 MIT texts (4 worded differently). tree-sitter-typescript 0.23.2 ships no licence file; it is MIT according to its manifest |
| `node scripts/third-party.mjs --check` | exit 0 |
| the `rust-version` check that `release.mjs` makes (`cargo metadata --locked`, highest declared minimum), against `Cargo.toml` at `cd39fbc` | `FAIL: rust-version is 1.85 in Cargo.toml, but tree-sitter 0.27.3 needs Rust 1.90` |
| the same check after the change to 1.90 | ok |
| `cargo update --workspace --offline` | only the three atlas crates changed in `Cargo.lock` (0.1.1) |
| `cargo clippy --workspace --all-targets -- -D warnings` right after the change | 23 `collapsible_if` errors in atlas-core: with a minimum of 1.90, clippy proposes let chains. Clean once the lint was allowed |
| `cargo test --workspace` after the change | 66 passed, 0 failed |
| a byte scan of the 0.1.0 executable for the home folder path | 369 times as UTF-8 and 8 times as UTF-16LE |

**Release.**

| Command | Result |
|---|---|
| `node scripts/release.mjs --out ../../builds/ronin-atlas --test` at `01f6d1a` | **exit 1** at the script's own check, "paths of this machine in atlas.exe: home folder 8, Cargo home 8". These were the UTF-16 `__FILE__` strings in tree-sitter's C asserts. The script stopped before writing the archive, which led to `1551b1e` |
| the same at `1551b1e` | **exit 0**. 156 files exported. Notices up to date. `cargo build --release --locked -p atlas-cli` took 53.58 s and printed `atlas 0.1.1`. Build-machine paths in the binary: 0 (home, Cargo home, repository, source copy). Zip of 4,079,263 bytes, every file identical after `Expand-Archive`. CLI tests: 8 passed, 0 failed. Browser test: 37 passed, 0 failed. `SHA256SUMS.txt` and `BUILD.txt` written |
| `sha256sum -c SHA256SUMS.txt` in `builds/ronin-atlas` | `atlas-0.1.1-windows-x64.zip: OK` |
| `Expand-Archive` into `target/w2scratch/unzip` | 4 files, each with the SHA-256 that `BUILD.txt` gives |

**Run from the extracted folder** (`target/w2scratch/unzip`).

| Command | Result |
|---|---|
| `./atlas.exe index ../../../tests/fixtures/ts-app --db app.db`, between two `sha256sum app.db` (`release-foreign-db.png`) | `atlas 0.1.1` refused the file: "app.db is an SQLite database that Ronin Atlas did not write, so it was left untouched; pass another --db (or delete the file if it is an unfinished index)". Exit 1. SHA-256 `ba306b82c19c82d4...` before and after. No journal file. `app.db` is test data written with Node's `node:sqlite`: tables `files`, `meta` and `invoices`, one row each |
| `./atlas.exe index ../../../bench-repos/excalidraw --db ../idx/atlas.db` (`release-index.png`) | 856 files, 277,266 lines, 6,090 imports (3 unresolved), 4,399 file edges, 13,671 call edges, 1 runtime cycle through 15 files and 7 more cycles, 80 candidates, 28 orphan files, 1,500 commits; git history 2.75 s, 3.27 s in total. `../idx` holds only `atlas.db` |
| `./atlas.exe query --db ../idx/atlas.db --compact search restore.ts` | `packages/excalidraw/data/restore.ts` is file 535; `../idx` still holds only `atlas.db` |
| `./atlas.exe serve ../../../bench-repos/excalidraw --db ../idx/atlas.db --port 47120`, then `shot-web.mjs --steps docs/screenshots/wave2-steps.json` | 4 captures, no console errors: `hotspots.png`, `impact.png`, `evolution.png`, `review-evolution-weeks.png` |
| the same server started again, then `shot-web.mjs --steps docs/screenshots/review-steps.json` | 6 captures, no console errors (compared above). `../idx` still holds only `atlas.db` |

**Full suite** (`tests/last-run.txt`, 2026-12-25 12:32 UTC, code at `1551b1e`).

| Command | Result |
|---|---|
| `cargo fmt --all --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0 |
| `cargo test --workspace --locked` | **66 passed, 0 failed**: atlas-cli 1 + 2 + 5; atlas-core 39 + 9 + 2 + 5; atlas-server 3 |
| `node scripts/third-party.mjs --check` | exit 0 |
| `cargo build --release --locked` | exit 0 |
| `cd ui && npm run build && npm run e2e` | **36 passed, 0 failed** |

The same file holds the release script's two runs against the extracted binary: 8 CLI tests passed
and 37 browser checks passed.

### Release artifacts

`../../builds/ronin-atlas/` holds only these files:

- `atlas-0.1.1-windows-x64.zip`: 4,079,263 bytes, SHA-256
  `b3c838dbec03b4524a370c884ac21e6d6e80363a9d01096a2cd17c053428e384`. It contains `atlas.exe`
  (13,060,096 bytes, SHA-256 `2be02aa02ce350d7fbfeda05a3959200501078917ec6de43fe85ce1aaa220a79`),
  `README.md`, `LICENSE` and `THIRD_PARTY_NOTICES.md`.
- `SHA256SUMS.txt`.
- `BUILD.txt`: the commit, the date, the command, the toolchain, the hash of each file and the test
  results.

The 0.1.0 executable and `grammar-check.log`, a wave-1 log that nothing cited, were removed. After
`1551b1e`, only docs, the manifest, screenshots and the test log changed.

### Processes

- Port 47120: `atlas.exe serve` from the extracted folder, twice.
  - The first instance (PID 72260) was started inside a backgrounded `source ... && cd ... && ... &`
    chain. `kill` of that job stopped only the shell, and the server kept running.
  - I found it with `netstat -ano` and `Get-Process`: its path was the extracted `atlas.exe` in
    `target/w2scratch/unzip`, started at 13:31:06 local time. It took the `wave2-steps.json`
    captures, and I then stopped it with `Stop-Process -Id 72260 -Force`.
  - The second instance (PID 27887) was started directly and stopped with `kill`.
- The test suites started and stopped their own servers on ports 47121, 47122, 47123, 47127 and 47128.
- At the end, `netstat -ano` showed nothing listening on ports 47120 to 47129, and no `atlas` process
  was left.

The scratch folders `target/w2scratch/` and `target/release-work/` were deleted. `target/scratch/`,
`target/review/` and `target/tmp/` are kept because the sections above cite them.

### Still open

| Severity | Issue |
|---|---|
| medium | Built and run on Windows 11 only. Linux and macOS were never built, `.github/workflows/ci.yml` has never run, and `scripts/release.mjs` was run on Windows only. |
| low | Label collisions: the evolution peak label under the keyboard cursor, the hotspots cluster near 100 commits, the map's cycle cluster, and `indexes.py` and `lookups.py` in the Django cycle ring. |
| low | A re-index with nothing changed still rewrites every derived table. |
| low | `require()` inside an IIFE or UMD wrapper counts as deferred (documented in the README). |

Not checked:

- The network and cycle graphs on a machine without a GPU.
- A Rust older than 1.100.1: 1.90 is the minimum the dependencies declare, not a tested minimum.
- Running the unsigned binary as a downloaded copy (it needs `vcruntime140.dll`).
- For the Rust standard library, the notices quote its licence summary (`COPYRIGHT-library.html`)
  and carry the MIT, Apache-2.0 and Unicode-3.0 texts it names; the file itself is not shipped.

## Wave 2 fix verification (independent verifier, 2026-12-25)

An agent that did not write the fixes (roles: software QA engineer, defensive security reviewer,
release engineer) checked the wave-2 fixes on 2026-12-25, 14:00 to 15:30 UTC, at commit `f40d153`
(`git log cd39fbc..f40d153`: the nine fix commits `49c8960` to `1551b1e` listed above, then the
record). Scratch went to the git-ignored `target/verify-w2/` and was deleted afterwards; the check of
the packaged binary is kept in [`docs/verify-w2/`](docs/verify-w2/).

**Verdict: fixed and verified.** Every fix listed above was seen working in the packaged binary,
and the archive is the build of `1551b1e`, the last code commit. Nothing found that the wave-2
record overstates.

### Tests

| Command | Result |
| --- | --- |
| the steps of `tests/last-run.txt`, run again (mem-guard; `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked`; `node scripts/third-party.mjs --check`; `cargo build --release --locked`; `cd ui && npm run build && npm run e2e`), output now in `tests/last-run.txt` (2026-12-25 14:03 UTC) | every step exit 0: fmt and clippy clean; cargo test **66 passed, 0 failed** (1 + 2 + 5 + 39 + 9 + 2 + 5 + 3); notices up to date; UI browser test **36 passed, 0 failed**. **102 passed, 0 failed**, as recorded by the fix agent |

### The release archive (`../../builds/ronin-atlas/`)

| Check | Result |
| --- | --- |
| `sha256sum -c SHA256SUMS.txt` | OK |
| built from the latest code | `BUILD.txt` names `1551b1e` (committed 12:26:48 UTC, built 12:28:29 UTC). `git diff --stat 1551b1e f40d153` touches only docs, screenshots, `tests/last-run.txt`, the manifest and the root README; the README in the archive is `packaging/README.md` of `1551b1e` with its placeholders filled in (version, platform, commit), which matches |
| contents | unzipped into `target/verify-w2/unzip/`: `atlas.exe`, `README.md`, `LICENSE` and `THIRD_PARTY_NOTICES.md`, each with the SHA-256 `BUILD.txt` gives; `LICENSE` and `THIRD_PARTY_NOTICES.md` equal the repository's; `atlas.exe --version` prints `atlas 0.1.1` |
| `ATLAS_BIN=<unzipped atlas.exe> cargo test --locked -p atlas-cli --tests --no-fail-fast` | **8 passed, 0 failed**, including the five program-level regressions (failed index, foreign database, journal files, IP hosts and JSON errors, unreadable file) |
| `ATLAS_BIN=<unzipped atlas.exe> ATLAS_E2E_UI=embedded node ui/e2e/ui.e2e.mjs` | **37 passed, 0 failed**: the UI built into the binary, on port 47123 |

### The fixes, run by hand from a scratch folder

`bash docs/verify-w2/packaged-check.sh` ran the unzipped `atlas.exe` from its own folder against a
copy of `tests/fixtures/ts-app`; full output in
[`docs/verify-w2/packaged-check.txt`](docs/verify-w2/packaged-check.txt).

| Command | Result |
| --- | --- |
| `./atlas.exe index ../scratch/repo --no-git`, then `query --repo ../scratch/repo stats --compact` | exit 0 (13 files, 1 runtime cycle through 3 files, 3 dead-code candidates); `.atlas/` holds only `.gitignore` and `atlas.db` after the index and after the query: no `-wal` or `-shm` |
| `./atlas.exe index ../scratch/repo --db ../scratch/app.db --no-git`, where `app.db` is an SQLite file another program wrote (made with Python's `sqlite3`) | exit 1, "is an SQLite database that Ronin Atlas did not write, so it was left untouched"; its SHA-256 is the same before and after; no journal file beside it |
| `./atlas.exe index ../scratch/repo2 --exclude 'a[' --no-git`, and the same with `--db ../scratch/bad.db` | exit 1, "invalid exclude pattern"; no `repo2/.atlas/` and no `bad.db` created |
| `./atlas.exe serve ../scratch/repo --port 47120`, then `curl` | `/api/health` 200 JSON; `/api/search?q=%00` gives `{"files":[],"symbols":[]}`; `q=button` finds `src/ui/button.tsx` and the `Button` symbol; Host `attacker.example` and `127.0.0.1.nip.io` 403 (JSON); Host `192.168.1.20` and `127.0.0.2` 200; `limit=abc` 400 as JSON; unknown file id 404 as JSON; `POST` 405; `/` carries the CSP, `nosniff`, `no-referrer` and `DENY` headers. The page was captured (`docs/screenshots/verify-w2-packaged-serve.png`). The server was stopped with `taskkill /PID <pid> /F`; even after that forced stop `.atlas/` held no `-wal` or `-shm` file |

### Processes

Started and stopped by this verifier: the `atlas serve` above (port 47120, stopped by its Windows
PID), and the servers and Chrome instances the test suites start and stop themselves (ports 47121 to
47128). Nothing was left listening on 47120 to 47129. No process this verifier did not start was
touched.

### This record

The verifier's own changes (this section, `tests/last-run.txt`, the manifest and the files named
above) are committed in one commit on top of `f40d153`. It changes records only, no product code,
test or asset (a script it adds is one of the verifier's probes, kept beside its output), so the
release files stay those built from `1551b1e`, which this section checked; the zip in `builds/`
holds the program, its README (made from `packaging/README.md`), `LICENSE` and the notices, none of
which this commit touches. No release file was made again: a verifier does not change release files.
