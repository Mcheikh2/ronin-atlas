# Benchmarks

Measured on 2026-12-25 with the release build, by `scripts/bench.mjs`. The raw numbers of every run
are in [bench/excalidraw.json](bench/excalidraw.json) and [bench/django.json](bench/django.json).

The build measured was the code of commit `9a0af92`. The changes made after it for 0.1.0 were not
re-measured: formatting, lint fixes, UI wording, and marking `require()` and `import()` inside
JavaScript and TypeScript functions as deferred. Only the last one touches indexing: it adds a walk up
the syntax tree for each `require()` or `import()` call. Re-indexing both repositories with the final
build gave the same counts of files, lines, symbols and edges as the table below, and the same
cycles and dead-code candidates.

```sh
node scripts/bench.mjs bench-repos/excalidraw --runs 5 --port 47124 --edit packages/element/src/bounds.ts --out docs/bench/excalidraw.json
node scripts/bench.mjs bench-repos/django     --runs 5 --port 47124 --edit django/db/models/query.py   --out docs/bench/django.json
```

## Machine and conditions

- Windows 11 Pro (10.0.26300), AMD Ryzen 9 7900X (12 cores, 24 threads), 63 GB of memory, NVMe disk.
- Release build of `atlas` (Rust 1.100.1, MSVC). Parsing uses 8 threads (the default: number of CPUs,
  at most 8).
- **The machine was shared.** Other build jobs were running; the CPU load read before, between and
  after the two benchmark runs was 65%, 54% and 51%. Expect less noise on an idle machine. Each
  series below is the **median of 5 runs**, with the fastest and slowest run.

## Method

- **Wall time:** a PowerShell stopwatch around `Process.Start` and `WaitForExit` of `atlas index --json`,
  so it includes process start, opening the database and exit (SQLite folds its write-ahead log into
  the database file when the last connection closes).
- **Phase times:** the timings `atlas index --json` reports for itself (an in-process timer per phase).
- **Peak memory:** the process's peak working set (`PeakWorkingSet64`), sampled every 5 to 15 ms until
  it exits. Windows keeps the peak, so a sample only misses growth in the final milliseconds. On Linux
  and macOS the script reads the maximum resident set size from `/usr/bin/time` instead; that path has
  not been run.
- **Cold:** the index file is deleted before each run. **Unchanged:** a second run on the same index.
  **One file edited:** one line of valid code appended to a large source file, index, then the original
  bytes restored and indexed again.
- **Server:** `atlas serve` started 5 times; the time from spawn until `GET /api/health` answers (polled
  every 2 ms over loopback). Then each endpoint is requested 20 times in a row by Node's `fetch`; median
  and 95th percentile of the time to the last byte, and the response size. The server's peak working set
  is read after those requests.

## The repositories

| | excalidraw | Django |
|---|---|---|
| Clone | shallow, `--depth 1500`, HEAD c2afe49b (2026-12-22) | shallow, `--depth 500`, HEAD bb4be85f (2026-12-22) |
| Files indexed | 856 (TypeScript 470, TSX 356, JavaScript 30) | 2,986 (Python 2,941, JavaScript 45) |
| Lines (code lines) | 277,266 (226,885) | 539,851 (445,579) |
| Symbols | 7,618 | 47,168 |
| File edges / call edges | 4,399 / 13,671 | 9,129 / 47,645 |
| Commits read | 1,500 | 500 |
| Folders in the tree | 154 | 3,277 |

## Indexing

| | excalidraw | Django |
|---|---|---|
| Cold, with git history | **3.85 s** (3.41 to 6.58) | **2.60 s** (2.31 to 2.92) |
| Cold, without git history (`--no-git`) | **0.99 s** (0.67 to 1.88) | **2.27 s** (1.99 to 5.78) |
| Re-index, nothing changed | **214 ms** (177 ms to 5.58 s) | **530 ms** (465 ms to 4.26 s) |
| Re-index after editing one file | **233 ms**, 1 file parsed | **521 ms**, 1 file parsed |
| Re-index after restoring it | 193 ms, 1 file parsed | 484 ms, 1 file parsed |
| Parse throughput (cold, no git) | 3,416 files/s, 1.1 million lines/s | 4,918 files/s, 0.89 million lines/s |
| Peak memory, cold | 84 MB (81 MB without git) | 192 MB |
| Peak memory, unchanged re-index | 45 MB | 103 MB |

The one-file rows are single runs (the edit and the restore), not medians.

### Where a run spends its time (medians, ms)

| Phase | excalidraw cold | excalidraw unchanged | Django cold | Django unchanged |
|---|---:|---:|---:|---:|
| discover | 22 | 17 | 94 | 83 |
| hash | 25 | 3 | 132 | 9 |
| parse | 307 | 0 | 533 | 0 |
| store facts | 189 | 0 | 661 | 0 |
| load facts | 26 | 23 | 64 | 70 |
| resolve and link | 23 | 21 | 49 | 52 |
| analyse | 15 | 13 | 48 | 57 |
| write graph | 28 | 30 | 90 | 107 |
| git history | 3,151 | 34 | 624 | 33 |

(Cold columns are the runs with git history.)

Reading the numbers:

- **git dominates a cold run on excalidraw**: `git log --numstat -M` over 1,500 commits with rename
  detection. On Django (500 commits) storing 47,168 symbols' facts is the largest phase.
- **The slow outliers are mostly outside Atlas's own phases.** In the 5.58 s "unchanged" run on
  excalidraw the in-process total was 1.04 s (most of it a slow start of git); the other 4.5 s were
  spent starting or ending the process. Separately,
  `git rev-parse` alone took between 89 ms and 3.3 s on this machine when timed in a loop (five calls:
  89, 1,094, 3,263, 98 and 112 ms), which is why one run's "git history" phase can jump from 30 ms to
  over a second. Both point at the shared, loaded machine.
- **Discovery on several threads.** Before the walker ran in parallel (same day, same machine, 3 runs),
  discovery on Django took 0.78 to 1.56 s and an unchanged re-index 1.8 to 5.7 s. With it: 83 to 94 ms.

## Server

| | excalidraw | Django |
|---|---|---|
| Start until `/api/health` answers | **29 ms** (22 to 35) | **30 ms** (19 to 36) |
| Peak memory after all requests below | 15.5 MB | 15.4 MB |

API latency, 20 requests each (median / 95th percentile, response size):

| Endpoint | excalidraw | Django |
|---|---|---|
| `/api/overview` | 10.8 / 13.0 ms, 1.2 KB | 22.2 / 26.4 ms, 1.1 KB |
| `/api/files` (file graph) | 11.6 / 13.2 ms, 709 KB | 23.7 / 25.9 ms, 1,810 KB |
| `/api/cycles` | 2.8 / 3.7 ms, 22 KB | 4.1 / 4.8 ms, 20 KB |
| `/api/file/{id}` (top hotspot) | 7.4 / 8.7 ms, 92 KB | 6.7 / 9.3 ms, 53 KB |
| `/api/file/{id}/symbols` | 10.0 / 10.9 ms, 227 KB | 29.8 / 47.8 ms, 919 KB |
| `/api/hotspots?limit=400` | 7.1 / 7.9 ms, 71 KB | 13.3 / 15.3 ms, 63 KB |
| `/api/timeline?bucket=month` | 21.9 / 24.4 ms, 9 KB | 16.4 / 23.2 ms, 3 KB |
| `/api/impact?file={id}` | 7.6 / 9.4 ms, 17 KB | 14.2 / 15.7 ms, 215 KB |
| `/api/search?q=index` | 4.0 / 4.6 ms, 4 KB | 10.8 / 11.9 ms, 4 KB |
| `/api/dead?limit=2000` | 3.2 / 3.7 ms, 23 KB | 4.9 / 6.7 ms, 71 KB |

## Sizes

- `atlas.exe` release build with the UI embedded: 12,747 KB (Windows x64) for the build measured;
  13,053,440 bytes for the final 0.1.0 build.
- UI bundle: 257 KB of JavaScript (71 KB gzip), 12.5 KB of CSS (3.5 KB gzip), and the woff2 fonts
  (7 files, 131 KB).

## Not measured

- Linux and macOS (the script has a `/usr/bin/time` path for them that has not been run).
- Repositories larger than Django, and history deeper than 1,500 commits.
- Browser rendering performance (frame times while panning the network of 2,986 files, layout time of
  ForceAtlas2). The plates were only checked to draw without errors.
- A comparison with other tools on the same repositories.
