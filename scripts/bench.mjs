#!/usr/bin/env node
// Benchmarks of the release build on a real repository: cold index (with and without git history),
// re-index with nothing changed, re-index after editing one file, server start-up, API latency and
// peak memory. Prints a summary and writes the raw numbers as JSON.
//
//   node scripts/bench.mjs <repo> [--runs 3] [--port 47124] [--edit <path in repo>] [--out <file.json>]
//
// Method:
// - wall time: from process start to exit, measured by the caller (on Windows a PowerShell
//   stopwatch around Process.Start/WaitForExit; elsewhere /usr/bin/time). `atlas index --json` also
//   reports its own phase timings, which are kept as they are.
// - memory: the peak working set (Windows, PeakWorkingSet64 sampled every ~15 ms until exit; the OS
//   keeps the peak, so sampling only misses growth in the last moments) or the maximum resident set
//   size from /usr/bin/time (Linux, macOS; not tried by the author).
// - the edited file is restored byte for byte afterwards.

import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "..");
const args = process.argv.slice(2);
const opt = (name, def) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] ? args[i + 1] : def;
};
const repo = args.find((a, i) => !a.startsWith("--") && !(i > 0 && args[i - 1].startsWith("--")));
if (!repo) {
  console.error("usage: node scripts/bench.mjs <repo> [--runs 3] [--port 47124] [--edit <path>] [--out <file.json>]");
  process.exit(1);
}
const runs = Number(opt("runs", 3));
const port = Number(opt("port", 47124));
const exe = path.join(root, "target/release", process.platform === "win32" ? "atlas.exe" : "atlas");
if (!fs.existsSync(exe)) {
  console.error(`release binary not found at ${exe}: run cargo build --release first`);
  process.exit(1);
}
const repoAbs = path.resolve(repo);
// Scratch files stay inside the project (target/ is ignored by git).
fs.mkdirSync(path.join(root, "target/tmp"), { recursive: true });
const tmp = fs.mkdtempSync(path.join(root, "target/tmp", "atlas-bench-"));
const db = path.join(tmp, "atlas.db");
const removeDb = () => {
  for (const f of [db, `${db}-wal`, `${db}-shm`]) fs.rmSync(f, { force: true });
};

// ---- one measured process -------------------------------------------------------------------------
// The program and its arguments travel in environment variables: quoting a command line through
// powershell.exe -File is unreliable when paths contain spaces.
const PS = `$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $env:ATLAS_BENCH_EXE
$psi.Arguments = $env:ATLAS_BENCH_ARGS
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$p = [System.Diagnostics.Process]::Start($psi)
$out = $p.StandardOutput.ReadToEndAsync()
$err = $p.StandardError.ReadToEndAsync()
$peak = 0
while (-not $p.HasExited) {
  try { $p.Refresh(); if ($p.PeakWorkingSet64 -gt $peak) { $peak = $p.PeakWorkingSet64 } } catch {}
  Start-Sleep -Milliseconds 5
}
$p.WaitForExit()
$sw.Stop()
[Console]::Out.Write((@{ exit = $p.ExitCode; ms = $sw.Elapsed.TotalMilliseconds; peak = $peak; stdout = $out.Result; stderr = $err.Result } | ConvertTo-Json -Compress -Depth 3))
`;
const psFile = path.join(tmp, "measure.ps1");
fs.writeFileSync(psFile, PS);
const quote = (a) => (/[\s"]/.test(a) ? `"${a.replace(/"/g, '\\"')}"` : a);

function measure(argv) {
  if (process.platform === "win32") {
    const env = { ...process.env, ATLAS_BENCH_EXE: exe, ATLAS_BENCH_ARGS: argv.map(quote).join(" ") };
    const r = spawnSync("powershell.exe", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", psFile], { encoding: "utf8", maxBuffer: 64 << 20, env });
    if (r.status !== 0) throw new Error(`measure failed: ${r.stderr}`);
    const j = JSON.parse(r.stdout);
    return { exit: j.exit, ms: j.ms, peakMB: j.peak / 2 ** 20, stdout: j.stdout, stderr: j.stderr };
  }
  const timeArgs = process.platform === "darwin" ? ["-l"] : ["-v"];
  const t0 = process.hrtime.bigint();
  const r = spawnSync("/usr/bin/time", [...timeArgs, exe, ...argv], { encoding: "utf8", maxBuffer: 64 << 20 });
  const ms = Number(process.hrtime.bigint() - t0) / 1e6;
  const m = /Maximum resident set size \(kbytes\): (\d+)/.exec(r.stderr) ?? /(\d+)\s+maximum resident set size/.exec(r.stderr);
  const peakMB = m ? (process.platform === "darwin" ? Number(m[1]) / 2 ** 20 : Number(m[1]) / 1024) : null;
  return { exit: r.status, ms, peakMB, stdout: r.stdout, stderr: r.stderr };
}

function index(extra) {
  const r = measure(["index", repoAbs, "--db", db, "--json", ...extra]);
  if (r.exit !== 0) throw new Error(`atlas index failed (${r.exit}): ${r.stderr}`);
  const report = JSON.parse(r.stdout);
  const phases = Object.fromEntries(report.timings.map((t) => [t.phase, Math.round(t.ms * 10) / 10]));
  return { wall_ms: round(r.ms), total_ms: round(report.total_ms), peak_mb: r.peakMB == null ? null : round(r.peakMB), parsed: report.parsed, unchanged: report.unchanged, files: report.files, lines: report.lines, git: report.git, phases, report };
}

const round = (x) => Math.round(x * 10) / 10;
const median = (xs) => {
  const v = [...xs].sort((a, b) => a - b);
  return v.length % 2 ? v[(v.length - 1) / 2] : (v[v.length / 2 - 1] + v[v.length / 2]) / 2;
};
const pctl = (xs, p) => [...xs].sort((a, b) => a - b)[Math.min(xs.length - 1, Math.floor(p * xs.length))];

const out = { repo: path.basename(repoAbs), date: new Date().toISOString(), machine: { platform: `${os.platform()} ${os.release()}`, cpu: os.cpus()[0]?.model, cores: os.cpus().length, memory_gb: round(os.totalmem() / 2 ** 30) }, runs };
const say = (s) => console.log(s);

// ---- 1. cold index with git history ---------------------------------------------------------------
say(`Benchmarking ${out.repo} with ${exe}\n`);
const cold = [];
for (let i = 0; i < runs; i++) {
  removeDb();
  cold.push(index([]));
}
out.cold_with_git = cold.map(({ report, ...r }) => r);
const first = cold[0].report;
out.repo_stats = { files: first.files, lines: first.lines, symbols: first.symbols, file_edges: first.file_edges, symbol_edges: first.symbol_edges, by_language: first.by_language, commits: first.git?.commits_total ?? 0, shallow: first.git?.shallow ?? false };
say(`files ${first.files}, lines ${first.lines}, symbols ${first.symbols}, commits ${out.repo_stats.commits}`);
say(`cold index with git:    median ${median(cold.map((c) => c.wall_ms))} ms wall (${cold.map((c) => c.wall_ms).join(", ")}), git ${median(cold.map((c) => c.phases["git history"]))} ms, peak ${median(cold.map((c) => c.peak_mb))} MB`);

// ---- 2. cold index without git ------------------------------------------------------------------------
const coldNoGit = [];
for (let i = 0; i < runs; i++) {
  removeDb();
  coldNoGit.push(index(["--no-git"]));
}
out.cold_without_git = coldNoGit.map(({ report, ...r }) => r);
const parseMs = median(coldNoGit.map((c) => c.phases.parse));
const threads = Math.min(os.cpus().length, 8);
out.parse_threads = threads;
out.parse_throughput = { files_per_s: Math.round(first.files / (parseMs / 1000)), lines_per_s: Math.round(first.lines / (parseMs / 1000)) };
say(`cold index, no git:     median ${median(coldNoGit.map((c) => c.wall_ms))} ms wall, parse ${parseMs} ms (${out.parse_throughput.files_per_s} files/s, ${out.parse_throughput.lines_per_s} lines/s on ${threads} threads), peak ${median(coldNoGit.map((c) => c.peak_mb))} MB`);

// ---- 3. nothing changed --------------------------------------------------------------------------------
removeDb();
index([]);
const warm = [];
for (let i = 0; i < runs; i++) warm.push(index([]));
out.unchanged = warm.map(({ report, ...r }) => r);
say(`re-index, no change:    median ${median(warm.map((c) => c.wall_ms))} ms wall, ${warm[0].parsed} parsed, git ${warm[0].git?.mode}`);

// ---- 4. one file edited ----------------------------------------------------------------------------------
// One new top-level definition, valid in the file's language, so the edit changes the symbol table.
const EDITS = {
  ".ts": "\n// atlas benchmark edit\nexport const __atlasBenchmark = 1;\n",
  ".tsx": "\n// atlas benchmark edit\nexport const __atlasBenchmark = 1;\n",
  ".js": "\n// atlas benchmark edit\nexport const __atlasBenchmark = 1;\n",
  ".py": "\n# atlas benchmark edit\n__atlas_benchmark = 1\n",
  ".rs": "\n// atlas benchmark edit\npub const ATLAS_BENCHMARK: u8 = 1;\n",
  ".go": "\n// atlas benchmark edit\nvar atlasBenchmark = 1\n",
};
const editRel = opt("edit", null) ?? biggestSource(repoAbs);
const editAbs = path.join(repoAbs, editRel);
const original = fs.readFileSync(editAbs);
let edited;
let restored;
try {
  fs.writeFileSync(editAbs, Buffer.concat([original, Buffer.from(EDITS[path.extname(editRel)] ?? EDITS[".ts"])]));
  edited = index([]);
} finally {
  fs.writeFileSync(editAbs, original);
}
restored = index([]);
out.one_file_edit = { file: editRel, edited: strip(edited), restored: strip(restored) };
say(`re-index, 1 file edited (${editRel}): ${edited.wall_ms} ms wall, ${edited.parsed} parsed; restored: ${restored.wall_ms} ms, ${restored.parsed} parsed`);

// ---- 5. server start-up and API latency --------------------------------------------------------------------
const startups = [];
let latency = {};
let serverPeak = null;
for (let i = 0; i < runs; i++) {
  const t0 = performance.now();
  const srv = spawn(exe, ["serve", repoAbs, "--db", db, "--port", String(port)], { stdio: "ignore" });
  try {
    await waitHealthy();
    startups.push(round(performance.now() - t0));
    if (i === runs - 1) {
      latency = await apiLatency();
      serverPeak = peakOf(srv.pid);
    }
  } finally {
    srv.kill();
    await new Promise((r) => srv.once("exit", r));
  }
}
out.server = { startup_ms: startups, startup_median_ms: median(startups), peak_mb_after_requests: serverPeak, api: latency };
say(`server ready:           median ${median(startups)} ms (${startups.join(", ")}), peak ${serverPeak ?? "not measured"} MB after the requests below`);
for (const [k, v] of Object.entries(latency)) say(`  GET ${k.padEnd(34)} median ${String(v.median_ms).padStart(6)} ms, p95 ${String(v.p95_ms).padStart(6)} ms, ${v.kb} KB`);

const binKB = Math.round(fs.statSync(exe).size / 1024);
out.binary_kb = binKB;
say(`release binary:         ${binKB} KB`);

const file = opt("out", null);
if (file) {
  fs.mkdirSync(path.dirname(path.resolve(file)), { recursive: true });
  fs.writeFileSync(file, `${JSON.stringify(out, null, 2)}\n`);
  say(`\nwrote ${file}`);
}
fs.rmSync(tmp, { recursive: true, force: true });

// ---- helpers ---------------------------------------------------------------------------------------------------
function strip(r) {
  const { report, ...rest } = r;
  return rest;
}

function biggestSource(dir) {
  // The largest TypeScript, Python, Rust or Go file that git tracks: a realistic file to edit.
  const r = spawnSync("git", ["-C", dir, "ls-files", "*.ts", "*.tsx", "*.py", "*.rs", "*.go"], { encoding: "utf8", maxBuffer: 64 << 20 });
  const files = (r.stdout || "").split("\n").filter((f) => f && !f.endsWith(".d.ts"));
  let best = files[0];
  let size = -1;
  for (const f of files) {
    const s = fs.statSync(path.join(dir, f)).size;
    if (s > size && s < 512 * 1024) [best, size] = [f, s];
  }
  return best;
}

async function waitHealthy() {
  const t0 = performance.now();
  while (performance.now() - t0 < 20000) {
    try {
      const r = await fetch(`http://127.0.0.1:${port}/api/health`);
      if (r.ok) return;
    } catch {
      // not listening yet
    }
    await new Promise((r) => setTimeout(r, 2));
  }
  throw new Error("server did not answer");
}

async function apiLatency() {
  const base = `http://127.0.0.1:${port}`;
  const hs = await (await fetch(`${base}/api/hotspots?limit=1`)).json();
  const fileId = hs.files[0]?.id ?? 1;
  const endpoints = ["/api/overview", "/api/files", "/api/cycles", `/api/file/${fileId}`, `/api/file/${fileId}/symbols`, "/api/hotspots?limit=400", "/api/timeline?bucket=month", `/api/impact?file=${fileId}`, "/api/search?q=index", "/api/dead?limit=2000"];
  const res = {};
  for (const ep of endpoints) {
    const times = [];
    let bytes = 0;
    for (let i = 0; i < 20; i++) {
      const t0 = performance.now();
      const r = await fetch(base + ep);
      const body = await r.arrayBuffer();
      times.push(performance.now() - t0);
      bytes = body.byteLength;
    }
    res[ep.replace(String(fileId), "{id}")] = { median_ms: round(median(times)), p95_ms: round(pctl(times, 0.95)), kb: round(bytes / 1024) };
  }
  return res;
}

function peakOf(pid) {
  if (process.platform !== "win32") {
    try {
      const s = fs.readFileSync(`/proc/${pid}/status`, "utf8");
      const m = /VmHWM:\s+(\d+) kB/.exec(s);
      return m ? round(Number(m[1]) / 1024) : null;
    } catch {
      return null;
    }
  }
  const r = spawnSync("powershell.exe", ["-NoProfile", "-Command", `(Get-Process -Id ${pid}).PeakWorkingSet64`], { encoding: "utf8" });
  const n = Number(r.stdout.trim());
  return Number.isFinite(n) && n > 0 ? round(n / 2 ** 20) : null;
}
