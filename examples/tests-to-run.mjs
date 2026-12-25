#!/usr/bin/env node
// Lists the test files that a change can reach: for every indexed file changed between two git
// revisions, `atlas query impact` gives the files that depend on it; the tests among them (and changed
// test files themselves) are printed, one per line, ready to pass to a test runner.
//
//   node examples/tests-to-run.mjs <repo> [--from HEAD~1] [--to HEAD] [--db <index file>] [--types]
//
// --types also follows type-only imports. ATLAS_BIN=<path> chooses the atlas binary (default:
// target/release/atlas of this checkout, then `atlas` on PATH). The index must be current: run
// `atlas index <repo>` first.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const opt = (name, def) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : def;
};
const repo = args[0];
if (!repo || repo.startsWith("--")) {
  console.error("usage: node examples/tests-to-run.mjs <repo> [--from HEAD~1] [--to HEAD] [--db <file>] [--types]");
  process.exit(2);
}
const here = path.dirname(fileURLToPath(import.meta.url));
const local = path.join(here, "..", "target", "release", process.platform === "win32" ? "atlas.exe" : "atlas");
const atlas = process.env.ATLAS_BIN ?? (fs.existsSync(local) ? local : "atlas");
const dbArgs = opt("db") ? ["--db", opt("db")] : [];

const diff = spawnSync("git", ["-C", repo, "diff", "--name-only", "--no-renames", opt("from", "HEAD~1"), opt("to", "HEAD")], { encoding: "utf8" });
if (diff.status !== 0) {
  console.error(`git diff failed: ${diff.stderr.trim()}`);
  process.exit(2);
}
const changed = diff.stdout.split("\n").map((s) => s.trim()).filter(Boolean);

const tests = new Set();
let indexed = 0;
for (const file of changed) {
  const r = spawnSync(atlas, ["query", "--repo", repo, ...dbArgs, "--compact", "impact", file, ...(args.includes("--types") ? ["--types"] : [])], { encoding: "utf8", maxBuffer: 256 << 20 });
  if (r.status !== 0) continue; // not a code file Atlas indexes (docs, assets, deleted files)
  indexed++;
  const imp = JSON.parse(r.stdout);
  if (/(^|\/)(tests?|__tests__)\/|[._-](test|spec)\.|(^|\/)test_[^/]*\.py$/.test(file)) tests.add(file);
  for (const a of imp.affected) {
    if (!a.test) continue;
    tests.add(a.file.path);
  }
}
console.error(`${changed.length} changed file(s), ${indexed} indexed, ${tests.size} test file(s) reached`);
for (const t of [...tests].sort()) console.log(t);
