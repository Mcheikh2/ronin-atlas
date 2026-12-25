#!/usr/bin/env node
// Fails (exit 1) when a repository has a runtime import cycle that its baseline does not list, or when
// a listed cycle grew. Meant for CI: commit the baseline once, then run the gate on every change.
//
//   node examples/cycle-gate.mjs <repo> --write-baseline cycles-baseline.json   # record today's cycles
//   node examples/cycle-gate.mjs <repo> --baseline cycles-baseline.json         # check against them
//
// Options: --db <index file> (default <repo>/.atlas/atlas.db), --no-index (use the index as it is),
// ATLAS_BIN=<path to atlas> (default: target/release/atlas of this checkout, then `atlas` on PATH).

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const opt = (name) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : undefined;
};
const repo = args[0];
if (!repo || repo.startsWith("--")) {
  console.error("usage: node examples/cycle-gate.mjs <repo> (--baseline <file> | --write-baseline <file>) [--db <file>] [--no-index]");
  process.exit(2);
}
const here = path.dirname(fileURLToPath(import.meta.url));
const local = path.join(here, "..", "target", "release", process.platform === "win32" ? "atlas.exe" : "atlas");
const atlas = process.env.ATLAS_BIN ?? (fs.existsSync(local) ? local : "atlas");
const dbArgs = opt("db") ? ["--db", opt("db")] : [];

function run(argv) {
  const r = spawnSync(atlas, argv, { encoding: "utf8", maxBuffer: 256 << 20 });
  if (r.error) throw new Error(`could not start ${atlas}: ${r.error.message}`);
  if (r.status !== 0) throw new Error(`atlas ${argv[0]} failed: ${r.stderr.trim()}`);
  return r.stdout;
}

if (!args.includes("--no-index")) run(["index", repo, ...dbArgs, "--json"]);
const cycles = JSON.parse(run(["query", "--repo", repo, ...dbArgs, "--compact", "cycles"]));
// A cycle is identified by its members; ids change from run to run.
const runtime = cycles.filter((c) => c.runtime).map((c) => c.files.map((f) => f.path).sort());

const write = opt("write-baseline");
if (write) {
  fs.writeFileSync(write, `${JSON.stringify({ runtime_cycles: runtime }, null, 2)}\n`);
  console.log(`wrote ${write}: ${runtime.length} runtime cycle(s)`);
  process.exit(0);
}
const basePath = opt("baseline");
if (!basePath) {
  console.error("give --baseline <file> or --write-baseline <file>");
  process.exit(2);
}
const baseline = JSON.parse(fs.readFileSync(basePath, "utf8")).runtime_cycles.map((m) => new Set(m));

// Each current cycle must fit inside one baseline cycle (a cycle that shrank or split is fine).
const problems = [];
for (const members of runtime) {
  const home = baseline.find((b) => members.every((m) => b.has(m)));
  if (!home) {
    const overlap = baseline.find((b) => members.some((m) => b.has(m)));
    problems.push(overlap ? `a cycle grew to ${members.length} files: ${members.filter((m) => !overlap.has(m)).join(", ")} joined it` : `new runtime cycle of ${members.length} files: ${members.join(" , ")}`);
  }
}
if (problems.length) {
  console.log(`cycle gate: FAILED\n${problems.map((p) => `  - ${p}`).join("\n")}`);
  process.exit(1);
}
console.log(`cycle gate: ok (${runtime.length} runtime cycle(s), none new or grown)`);
