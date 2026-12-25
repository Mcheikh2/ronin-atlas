#!/usr/bin/env node
// Builds the release archive of Ronin Atlas from the committed source:
//
//   node scripts/release.mjs --out <dir> [--test]
//
// 1. Refuses to run if the working tree has uncommitted changes: the archive must match a commit.
// 2. Exports HEAD with `git archive` into target/release-work/src, so nothing ignored or uncommitted
//    comes along, and checks that the declared rust-version is not below any locked dependency's.
// 3. Builds the UI there (`npm ci`, `npm run build`) and checks that THIRD_PARTY_NOTICES.md is current.
// 4. Builds `atlas` with `cargo build --release --locked`, mapping the Cargo home and the source copy
//    to /cargo and /atlas (and trimming the Cargo home from the C code's __FILE__) so that no path of
//    the build machine ends up in the binary, and checks that.
// 5. Writes <dir>/atlas-<version>-<platform>.zip (the binary, LICENSE, THIRD_PARTY_NOTICES.md and a
//    README made from packaging/README.md, all stamped with the commit time), SHA256SUMS.txt and
//    BUILD.txt.
// 6. Extracts the zip with the system's own tool (Expand-Archive on Windows, unzip elsewhere) and
//    compares every file with what was packed.
// 7. With --test, runs the CLI tests (crates/atlas-cli/tests: end to end and the regression tests)
//    and the browser test with the UI embedded, against the extracted binary, and records the
//    results in BUILD.txt.
//
// Only the Windows x64 build has been made with it.

import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const outArg = args.includes("--out") ? args[args.indexOf("--out") + 1] : null;
if (!outArg) {
  console.error("usage: node scripts/release.mjs --out <dir> [--test]");
  process.exit(2);
}
const out = path.resolve(outArg);
const withTests = args.includes("--test");
const win = process.platform === "win32";

function fail(message) {
  console.error(`release: ${message}`);
  process.exit(1);
}
/** Runs a program; output goes to the console unless `capture` is set. Fails on a non-zero exit. */
function run(cmd, cmdArgs, { cwd = root, env = {}, capture = false, binary = false, allowFail = false } = {}) {
  const options = { cwd, env: { ...process.env, ...env }, encoding: binary ? "buffer" : "utf8", maxBuffer: 1 << 30, stdio: capture ? ["ignore", "pipe", "pipe"] : "inherit" };
  // npm is a .cmd script on Windows, which only a shell runs; its arguments here are fixed words.
  const r = win && cmd === "npm" ? spawnSync([cmd, ...cmdArgs].join(" "), { ...options, shell: true }) : spawnSync(cmd, cmdArgs, options);
  if (r.error) fail(`${cmd} could not be started: ${r.error.message}`);
  if (r.status !== 0 && !allowFail) fail(`${cmd} ${cmdArgs.join(" ")} exited with ${r.status}${capture ? `\n${r.stderr}` : ""}`);
  return r;
}
const step = (s) => console.log(`\n== ${s}`);
const sha256 = (data) => crypto.createHash("sha256").update(data).digest("hex");
const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
/** CRC-32 as zip uses it (zlib.crc32 where Node has it, which is 22.2 and later). */
const crc32 =
  zlib.crc32 ??
  ((data) => {
    let c = 0xffffffff;
    for (const b of data) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  });

// ---- 1. the commit -----------------------------------------------------------------------------------
step("checking the working tree");
const dirty = run("git", ["status", "--porcelain"], { capture: true }).stdout.trim();
if (dirty) fail(`the working tree has uncommitted changes; commit them first:\n${dirty}`);
const commit = run("git", ["rev-parse", "HEAD"], { capture: true }).stdout.trim();
const commitDate = run("git", ["log", "-1", "--format=%cI", "HEAD"], { capture: true }).stdout.trim();
const manifest = fs.readFileSync(path.join(root, "Cargo.toml"), "utf8");
const workspacePackage = manifest.split(/^\[workspace\.package\]$/m)[1]?.split(/^\[/m)[0] ?? "";
const version = workspacePackage.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
const rustVersion = workspacePackage.match(/^rust-version\s*=\s*"([^"]+)"/m)?.[1];
if (!version || !rustVersion) fail("version or rust-version not found in [workspace.package] of Cargo.toml");
const platform = `${{ win32: "windows", linux: "linux", darwin: "macos" }[process.platform] ?? process.platform}-${process.arch}`;
const exeName = win ? "atlas.exe" : "atlas";
const zipName = `atlas-${version}-${platform}.zip`;
console.log(`atlas ${version}, commit ${commit} (${commitDate}), ${platform}`);

// ---- 2. a copy of the committed tree -----------------------------------------------------------------
const work = path.join(root, "target", "release-work");
const src = path.join(work, "src");
step(`exporting ${commit.slice(0, 12)} into target/release-work/src`);
fs.rmSync(work, { recursive: true, force: true });
fs.mkdirSync(src, { recursive: true });
const exported = untar(run("git", ["archive", "--format=tar", commit], { capture: true, binary: true }).stdout, src);
console.log(`${exported} files`);

/** Extracts a tar archive as `git archive` writes it (ustar with pax headers); refuses anything else. */
function untar(buf, dest) {
  const base = path.resolve(dest);
  const field = (h, a, b) => h.subarray(a, b).toString("utf8").replace(/\0[\s\S]*$/, "");
  let off = 0;
  let paxPath = null;
  let files = 0;
  while (off + 512 <= buf.length) {
    const h = buf.subarray(off, off + 512);
    if (h.every((b) => b === 0)) break;
    const size = parseInt(field(h, 124, 136).trim() || "0", 8);
    const mode = parseInt(field(h, 100, 108).trim() || "644", 8);
    const type = h[156] === 0 ? "0" : String.fromCharCode(h[156]);
    const prefix = field(h, 257, 263) === "ustar" ? field(h, 345, 500) : "";
    let name = prefix ? `${prefix}/${field(h, 0, 100)}` : field(h, 0, 100);
    const body = buf.subarray(off + 512, off + 512 + size);
    off += 512 + Math.ceil(size / 512) * 512;
    if (type === "g") continue; // the global header carries the commit id
    if (type === "x") {
      for (let i = 0; i < body.length; ) {
        const sp = body.indexOf(0x20, i);
        const len = parseInt(body.subarray(i, sp).toString(), 10);
        const rec = body.subarray(sp + 1, i + len - 1).toString("utf8");
        if (rec.startsWith("path=")) paxPath = rec.slice(5);
        i += len;
      }
      continue;
    }
    if (paxPath) [name, paxPath] = [paxPath, null];
    const target = path.resolve(base, name);
    if (!target.startsWith(base + path.sep)) fail(`unsafe path in the archive: ${name}`);
    if (type === "5") {
      fs.mkdirSync(target, { recursive: true });
    } else if (type === "0") {
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.writeFileSync(target, body, { mode });
      files++;
    } else {
      fail(`entry of type ${type} (${name}) in the archive: links are not expected in this repository`);
    }
  }
  return files;
}

// The declared minimum Rust must not be below what the locked dependencies declare.
const meta = JSON.parse(run("cargo", ["metadata", "--format-version", "1", "--locked"], { cwd: src, capture: true }).stdout);
const vkey = (v) => v.split(".").map(Number).reduce((a, n, i) => a + n * 1000 ** (2 - i), 0);
const inLock = new Set(meta.resolve.nodes.map((n) => n.id));
const ours = new Set(meta.workspace_members);
const newest = meta.packages.filter((p) => inLock.has(p.id) && !ours.has(p.id) && p.rust_version).sort((a, b) => vkey(b.rust_version) - vkey(a.rust_version))[0];
if (newest && vkey(newest.rust_version) > vkey(rustVersion)) {
  fail(`rust-version is ${rustVersion} in Cargo.toml, but ${newest.name} ${newest.version} needs Rust ${newest.rust_version}`);
}
console.log(`rust-version ${rustVersion}; the highest any locked dependency declares is ${newest?.rust_version} (${newest?.name} ${newest?.version})`);

// ---- 3. the UI and the notices -----------------------------------------------------------------------
step("building the UI (npm ci, npm run build)");
const ui = path.join(src, "ui");
run("npm", ["ci", "--no-audit", "--no-fund"], { cwd: ui });
run("npm", ["run", "build"], { cwd: ui });
const npmVersion = run("npm", ["--version"], { cwd: ui, capture: true }).stdout.trim();
step("checking THIRD_PARTY_NOTICES.md");
const notices = run(process.execPath, ["scripts/third-party.mjs", "--check"], { cwd: src, capture: true }).stdout.trim();
console.log(notices);

// ---- 4. the binary -----------------------------------------------------------------------------------
step("building atlas (cargo build --release --locked -p atlas-cli)");
const cargoHome = process.env.CARGO_HOME || path.join(os.homedir(), ".cargo");
const target = path.join(work, "target");
const rustflags = [`--remap-path-prefix=${cargoHome}=/cargo`, `--remap-path-prefix=${src}=/atlas`];
// The C code of the crates (tree-sitter, its grammars, SQLite) is compiled by the `cc` crate, which
// reads CFLAGS. tree-sitter's assert() messages carry __FILE__, a path in the Cargo home: MSVC's
// /d1trimfile: (undocumented, as used for reproducible builds) cuts that prefix off; gcc and clang
// have -ffile-prefix-map.
const trim = win ? `/d1trimfile:${cargoHome}\\` : `-ffile-prefix-map=${cargoHome}=/cargo`;
const cflags = [process.env.CFLAGS, trim].filter(Boolean).join(" ");
const buildEnv = { CARGO_TARGET_DIR: target, CARGO_ENCODED_RUSTFLAGS: rustflags.join("\x1f"), CFLAGS: cflags };
run("cargo", ["build", "--release", "--locked", "-p", "atlas-cli"], { cwd: src, env: buildEnv });
const exe = path.join(target, "release", exeName);
const rustc = run("rustc", ["-vV"], { capture: true }).stdout;
const toolchain = `${rustc.split("\n")[0]}; ${run("cargo", ["-V"], { capture: true }).stdout.trim()}; host ${rustc.match(/^host: (.+)$/m)?.[1]}`;

step("checking the binary");
const reported = run(exe, ["--version"], { capture: true }).stdout.trim();
if (reported !== `atlas ${version}`) fail(`${exeName} --version printed "${reported}", expected "atlas ${version}"`);
console.log(reported);
// Paths of this machine, as UTF-8 and UTF-16 with either separator, ignoring case.
const places = { "home folder": os.homedir(), "Cargo home": cargoHome, repository: root, "source copy": src };
const leaks = (data) => {
  const hay = data.toString("latin1").toLowerCase();
  const counts = {};
  for (const [label, p] of Object.entries(places)) {
    let n = 0;
    for (const variant of new Set([p, p.replaceAll("\\", "/"), p.replaceAll("/", "\\")])) {
      for (const enc of ["utf8", "utf16le"]) {
        const needle = Buffer.from(variant.toLowerCase(), enc).toString("latin1");
        for (let i = hay.indexOf(needle); i >= 0; i = hay.indexOf(needle, i + 1)) n++;
      }
    }
    counts[label] = n;
  }
  return counts;
};
const exeBytes = fs.readFileSync(exe);
const found = leaks(exeBytes);
const leakText = Object.entries(found).map(([k, n]) => `${k} ${n}`).join(", ");
if (Object.values(found).some((n) => n > 0)) fail(`paths of this machine in ${exeName}: ${leakText}`);
console.log(`occurrences of paths of this machine: ${leakText}`);

// ---- 5. the archive ----------------------------------------------------------------------------------
step(`writing ${zipName}`);
const readme = fs
  .readFileSync(path.join(src, "packaging/README.md"), "utf8")
  .replaceAll("{{version}}", version)
  .replaceAll("{{platform}}", platform)
  .replaceAll("{{exe}}", exeName)
  .replaceAll("{{commit}}", commit)
  .replaceAll("{{commit_date}}", commitDate);
const files = [
  [exeName, exeBytes],
  ["README.md", Buffer.from(readme, "utf8")],
  ["LICENSE", fs.readFileSync(path.join(src, "LICENSE"))],
  ["THIRD_PARTY_NOTICES.md", fs.readFileSync(path.join(src, "THIRD_PARTY_NOTICES.md"))],
];
const stamp = new Date(commitDate);
const zip = makeZip(files, stamp);
fs.mkdirSync(out, { recursive: true });
const zipPath = path.join(out, zipName);
fs.writeFileSync(zipPath, zip);
console.log(`${zipPath}: ${zip.length} bytes, sha256 ${sha256(zip)}`);

/** A zip of `files` ([name, bytes]), deflated, every entry stamped with `when` (as UTC). */
function makeZip(entries, when) {
  const time = (when.getUTCHours() << 11) | (when.getUTCMinutes() << 5) | (when.getUTCSeconds() >> 1);
  const date = ((when.getUTCFullYear() - 1980) << 9) | ((when.getUTCMonth() + 1) << 5) | when.getUTCDate();
  const local = [];
  const central = [];
  let offset = 0;
  for (const [entryName, data] of entries) {
    const name = Buffer.from(entryName, "utf8");
    const packed = zlib.deflateRawSync(data, { level: 9 });
    const crc = crc32(data) >>> 0;
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(20, 4); // version needed: 2.0 (deflate)
    head.writeUInt16LE(0, 6); // flags
    head.writeUInt16LE(8, 8); // method: deflate
    head.writeUInt16LE(time, 10);
    head.writeUInt16LE(date, 12);
    head.writeUInt32LE(crc, 14);
    head.writeUInt32LE(packed.length, 18);
    head.writeUInt32LE(data.length, 22);
    head.writeUInt16LE(name.length, 26);
    head.writeUInt16LE(0, 28);
    local.push(head, name, packed);
    const entry = Buffer.alloc(46);
    entry.writeUInt32LE(0x02014b50, 0);
    entry.writeUInt16LE(20, 4); // made by: MS-DOS, 2.0
    entry.writeUInt16LE(20, 6);
    entry.writeUInt16LE(0, 8);
    entry.writeUInt16LE(8, 10);
    entry.writeUInt16LE(time, 12);
    entry.writeUInt16LE(date, 14);
    entry.writeUInt32LE(crc, 16);
    entry.writeUInt32LE(packed.length, 20);
    entry.writeUInt32LE(data.length, 24);
    entry.writeUInt16LE(name.length, 28);
    entry.writeUInt32LE(offset, 42); // extra, comment, disk, attributes: 0
    central.push(entry, name);
    offset += head.length + name.length + packed.length;
  }
  const dir = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(dir.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...local, dir, end]);
}

// ---- 6. the archive, read back -----------------------------------------------------------------------
step("extracting the archive with the system's tool");
const unzipped = path.join(work, "unzipped");
if (win) {
  const q = (p) => `'${p.replaceAll("'", "''")}'`;
  run("powershell", ["-NoProfile", "-NonInteractive", "-Command", `$ProgressPreference = 'SilentlyContinue'; Expand-Archive -LiteralPath ${q(zipPath)} -DestinationPath ${q(unzipped)} -Force`]);
} else {
  run("unzip", ["-q", zipPath, "-d", unzipped]);
}
const extracted = fs.readdirSync(unzipped).sort();
const packedNames = files.map(([n]) => n).sort();
if (extracted.join("|") !== packedNames.join("|")) fail(`the archive holds ${extracted.join(", ")}, expected ${packedNames.join(", ")}`);
for (const [name, data] of files) if (!fs.readFileSync(path.join(unzipped, name)).equals(data)) fail(`${name} differs after extraction`);
const unzippedExe = path.join(unzipped, exeName);
const reportedAgain = run(unzippedExe, ["--version"], { capture: true }).stdout.trim();
console.log(`identical after extraction; ${reportedAgain}`);

// ---- 7. tests against the extracted binary -----------------------------------------------------------
const testLines = [];
if (withTests) {
  step("CLI tests against the extracted binary (cargo test -p atlas-cli --tests)");
  const cli = run("cargo", ["test", "--locked", "-p", "atlas-cli", "--tests", "--no-fail-fast"], { env: { ATLAS_BIN: unzippedExe }, capture: true, allowFail: true });
  const cliOut = `${cli.stdout}\n${cli.stderr}`;
  fs.writeFileSync(path.join(work, "test-cli.txt"), cliOut);
  let passed = 0;
  let failedCount = 0;
  for (const m of cliOut.matchAll(/test result: \w+\. (\d+) passed; (\d+) failed/g)) {
    passed += Number(m[1]);
    failedCount += Number(m[2]);
  }
  const names = [...cliOut.matchAll(/^test (\S+) \.\.\. (ok|FAILED)$/gm)].map((m) => `${m[1]} ${m[2]}`);
  console.log(`${passed} passed, ${failedCount} failed (exit ${cli.status})\n${names.join("\n")}`);
  testLines.push(`  ATLAS_BIN=<extracted ${exeName}> cargo test --locked -p atlas-cli --tests --no-fail-fast`, `      ${passed} passed, ${failedCount} failed (exit status ${cli.status})`, ...names.map((n) => `      ${n}`));

  step("browser test with the embedded UI (ui/e2e/ui.e2e.mjs, ATLAS_E2E_UI=embedded)");
  const browser = run(process.execPath, ["e2e/ui.e2e.mjs"], { cwd: ui, env: { ATLAS_BIN: unzippedExe, ATLAS_E2E_UI: "embedded" }, capture: true, allowFail: true });
  const browserOut = `${browser.stdout}\n${browser.stderr}`;
  fs.writeFileSync(path.join(work, "test-browser.txt"), browserOut);
  const summary = browserOut.match(/(\d+) passed, (\d+) failed/)?.[0] ?? "no result line";
  console.log(`${summary} (exit ${browser.status})`);
  testLines.push(`  ATLAS_BIN=<extracted ${exeName}> ATLAS_E2E_UI=embedded node ui/e2e/ui.e2e.mjs   (in the source copy, headless Chrome)`, `      ${summary} (exit status ${browser.status})`);
  if (cli.status !== 0 || browser.status !== 0) process.exitCode = 1;
}

// ---- BUILD.txt and SHA256SUMS.txt --------------------------------------------------------------------
const zipSum = sha256(zip);
fs.writeFileSync(path.join(out, "SHA256SUMS.txt"), `${zipSum}  ${zipName}\n`);
const build = [
  `Ronin Atlas ${version}, ${platform}`,
  "",
  `archive    ${zipName}, ${zip.length} bytes`,
  `sha256     ${zipSum}`,
  `source     commit ${commit} (${commitDate}), exported with git archive from a clean working tree`,
  `built      ${new Date().toISOString().replace(/\.\d+Z$/, "Z")} on ${os.type()} ${os.release()} ${process.arch}`,
  `command    node scripts/release.mjs ${args.join(" ")}   (in the repository root)`,
  "",
  "What the command ran, in order:",
  `  git archive --format=tar ${commit.slice(0, 12)}, extracted into target/release-work/src`,
  `  cargo metadata --locked: rust-version ${rustVersion}; the highest a locked dependency declares is ${newest?.rust_version} (${newest?.name} ${newest?.version})`,
  `  npm ci --no-audit --no-fund; npm run build   (in ui/; Node ${process.version}, npm ${npmVersion})`,
  `  node scripts/third-party.mjs --check   (${notices})`,
  "  cargo build --release --locked -p atlas-cli",
  "      CARGO_ENCODED_RUSTFLAGS: --remap-path-prefix=<Cargo home>=/cargo --remap-path-prefix=<source copy>=/atlas",
  `      CFLAGS: ${win ? "/d1trimfile:<Cargo home>\\" : "-ffile-prefix-map=<Cargo home>=/cargo"}${process.env.CFLAGS ? " (after the CFLAGS already set)" : ""}`,
  `      ${toolchain}`,
  `  ${win ? "Expand-Archive (PowerShell)" : "unzip"} of the archive into target/release-work/unzipped`,
  "",
  `Files in the archive (each stamped ${stamp.toISOString().replace(/\.\d+Z$/, "Z")}, the commit time):`,
  ...files.map(([n, d]) => `  ${n.padEnd(24)} ${String(d.length).padStart(10)} bytes  sha256 ${sha256(d)}`),
  "",
  "Checks:",
  `  ${exeName} --version printed "${reported}" before packing and "${reportedAgain}" after extraction`,
  `  paths of the build machine found in ${exeName}: ${leakText}`,
  "  every extracted file is byte for byte the file that was packed",
  ...(withTests ? ["", "Tests against the extracted binary:", ...testLines] : ["  tests against the binary: not run by this command (add --test)"]),
  "",
];
fs.writeFileSync(path.join(out, "BUILD.txt"), build.join("\n"));
step("done");
console.log(`${path.join(out, zipName)}\n${path.join(out, "SHA256SUMS.txt")}\n${path.join(out, "BUILD.txt")}`);
