#!/usr/bin/env node
// Writes THIRD_PARTY_NOTICES.md from the package metadata and licence files on disk: every crate in
// the Cargo resolve (`cargo metadata`), every package installed in ui/node_modules, the bundled fonts,
// and the licence texts of everything that ends up in the `atlas` binary.
//
//   node scripts/third-party.mjs           write the file (needs cargo and an `npm ci` in ui/)
//   node scripts/third-party.mjs --check   exit 1 if the file on disk differs from what would be written
//
// "In the binary" means linked into `atlas` for Windows, Linux or macOS: the crates reached from
// atlas-cli through normal dependencies (proc-macro crates included), the npm packages bundled into
// the UI (which the binary embeds), the two fonts, the Rust standard library and SQLite. Each licence
// text is read from the package's own files. Only the short statements about the Rust standard
// library and SQLite are written here, and they name the file they summarise.
//
// The output has no date and no machine-specific path, so the same lock files give the same file.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const check = process.argv.includes("--check");
const TARGETS = { windows: "x86_64-pc-windows-msvc", linux: "x86_64-unknown-linux-gnu", macos: "aarch64-apple-darwin" };

// ---- Rust -------------------------------------------------------------------------------------------
function metadata(target) {
  const args = ["metadata", "--format-version", "1", "--locked", ...(target ? ["--filter-platform", target] : [])];
  const r = spawnSync("cargo", args, { cwd: root, encoding: "utf8", maxBuffer: 64 << 20 });
  if (r.status !== 0) {
    console.error(r.stderr);
    process.exit(1);
  }
  return JSON.parse(r.stdout);
}

/** Package ids reachable from `starts` through dependency edges whose kind passes `follow`. */
function closure(m, starts, follow) {
  const nodes = new Map(m.resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set();
  const stack = [...starts];
  while (stack.length) {
    const id = stack.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const d of nodes.get(id)?.deps ?? []) if (d.dep_kinds.some((k) => follow(k.kind))) stack.push(d.pkg);
  }
  return seen;
}

const m = metadata(null);
const members = new Set(m.workspace_members);
const resolved = new Set(m.resolve.nodes.map((n) => n.id));
const direct = new Set();
for (const p of m.packages.filter((p) => members.has(p.id))) for (const d of p.dependencies) if (!d.path) direct.add(d.name);
const crates = m.packages
  .filter((p) => !members.has(p.id) && resolved.has(p.id))
  .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

const linkedOn = new Map(); // package id -> the platforms on which it is linked into atlas
const built = new Set(); // needed to build the workspace (normal and build edges)
const used = new Set(); // needed to build or test the workspace on one of TARGETS
for (const [os, triple] of Object.entries(TARGETS)) {
  const mt = metadata(triple);
  const cli = mt.packages.find((p) => p.name === "atlas-cli").id;
  for (const id of closure(mt, [cli], (k) => k === null)) linkedOn.set(id, [...(linkedOn.get(id) ?? []), os]);
  for (const id of closure(mt, mt.workspace_members, (k) => k !== "dev")) built.add(id);
  for (const id of closure(mt, mt.workspace_members, () => true)) used.add(id);
}
const use = (p) => {
  const tag = direct.has(p.name) ? ", direct" : "";
  if (linkedOn.has(p.id)) {
    const on = linkedOn.get(p.id);
    return `in the binary${on.length < Object.keys(TARGETS).length ? ` (${on.join(", ")})` : ""}${tag}`;
  }
  if (built.has(p.id)) return `build only${tag}`;
  if (used.has(p.id)) return `tests only${tag}`;
  return "other platforms only";
};

// ---- npm --------------------------------------------------------------------------------------------
const nm = path.join(root, "ui/node_modules");
if (!fs.existsSync(nm)) {
  console.error("ui/node_modules is missing: run `npm ci` in ui/ first");
  process.exit(1);
}
const pkgs = new Map();
const readPkg = (dir) => {
  const file = path.join(dir, "package.json");
  if (!fs.existsSync(file)) return;
  const p = JSON.parse(fs.readFileSync(file, "utf8"));
  const license = typeof p.license === "string" ? p.license : p.license?.type ?? "not stated";
  if (p.name && p.version) pkgs.set(p.name, { name: p.name, version: p.version, dir, license, deps: Object.keys(p.dependencies ?? {}) });
};
for (const entry of fs.readdirSync(nm)) {
  if (entry.startsWith(".")) continue;
  if (entry.startsWith("@")) {
    for (const sub of fs.readdirSync(path.join(nm, entry))) readPkg(path.join(nm, entry, sub));
  } else {
    readPkg(path.join(nm, entry));
  }
}
const ui = JSON.parse(fs.readFileSync(path.join(root, "ui/package.json"), "utf8"));
const bundled = new Set();
const visit = (name) => {
  if (bundled.has(name) || !pkgs.has(name)) return;
  bundled.add(name);
  for (const d of pkgs.get(name).deps) visit(d);
};
for (const d of Object.keys(ui.dependencies ?? {})) visit(d);
const devDirect = new Set(Object.keys(ui.devDependencies ?? {}));
const npmRows = [...pkgs.values()].sort((a, b) => a.name.localeCompare(b.name));

// ---- checks -----------------------------------------------------------------------------------------
const copyleft = (lic) => /(^|[^L])GPL|AGPL/.test(lic) && !/ OR /.test(lic);
const flagged = [...crates.map((c) => [c.name, c.license ?? ""]), ...npmRows.map((p) => [p.name, p.license])].filter(([, l]) => copyleft(l));

// ---- licence texts ----------------------------------------------------------------------------------
// Where a package offers a choice of licences, the first of these that it offers is the one used.
const PREFERENCE = ["MIT", "Apache-2.0", "BSD-3-Clause", "ISC", "Zlib", "BSL-1.0", "Unicode-3.0"];
// How each licence's text is recognised (on text with its whitespace collapsed).
const SIGNATURE = {
  MIT: /permission is hereby granted, free of charge/i,
  "Apache-2.0": /apache license,? version 2\.0.*terms and conditions for use/i,
  "BSD-3-Clause": /redistribution and use in source and binary forms.*neither the name/i,
  ISC: /permission to use, copy, modify, and\/or distribute this software for any purpose/i,
  Zlib: /altered source versions must be plainly marked/i,
  "BSL-1.0": /boost software license/i,
  "Unicode-3.0": /unicode license v3/i,
};
// File names that say which licence they hold (after the leading "LICENSE"), tried before the others.
const NAME_HINT = { MIT: /mit/i, "Apache-2.0": /apache/i, "BSD-3-Clause": /bsd|httprouter/i, "BSL-1.0": /boost|bsl/i, "Unicode-3.0": /unicode/i };
const LICENCE_FILE = /^(licen[cs]e|copying|unlicense|notice|copyright)([-._ ].*)?$/i;
const isNotice = (f) => /^notice/i.test(f) || /third[-_]?party/i.test(f);

/** Splits an SPDX expression on a top-level operator (one outside parentheses). */
function splitTop(expr, op) {
  const out = [];
  let depth = 0;
  let cur = "";
  for (const t of expr.split(/(\s+|\(|\))/).filter((t) => t !== "")) {
    if (t === "(") depth++;
    if (t === ")") depth--;
    if (depth === 0 && t === op) {
      out.push(cur.trim());
      cur = "";
    } else cur += t;
  }
  out.push(cur.trim());
  return out.filter(Boolean);
}
const unwrap = (s) => (s.startsWith("(") && s.endsWith(")") ? s.slice(1, -1).trim() : s);
/** The licences whose terms apply: every AND part, choosing in each OR by PREFERENCE ("A/B" is an old OR). */
const chosenLicences = (expr) =>
  splitTop(expr.replace(/\//g, " OR "), "AND").map((part) => {
    const options = splitTop(unwrap(part), "OR").map(unwrap);
    return PREFERENCE.find((p) => options.includes(p)) ?? options[0];
  });

const readText = (f) => fs.readFileSync(f, "utf8").replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").trim();
const flat = (t) => t.replace(/\s+/g, " ");
const licenceFiles = (dir) => fs.readdirSync(dir).filter((f) => LICENCE_FILE.test(f) && fs.statSync(path.join(dir, f)).isFile()).sort();

/** The file in `dir` that holds the text of licence `id`: a file whose name says so first, then any. */
function findText(dir, id) {
  const sig = SIGNATURE[id];
  if (!sig) return null;
  const files = licenceFiles(dir).filter((f) => !isNotice(f));
  const named = files.filter((f) => NAME_HINT[id]?.test(f.replace(/^licen[cs]e/i, "")));
  for (const f of [...named, ...files]) {
    const text = readText(path.join(dir, f));
    if (sig.test(flat(text))) return { file: f, text };
  }
  return null;
}

const authorsOf = (p) => (p.authors ?? []).map((a) => a.replace(/\s*<[^>]*>/, "").trim()).filter(Boolean);
const components = [];
for (const p of crates.filter((c) => linkedOn.has(c.id))) {
  components.push({ label: `${p.name} ${p.version}`, kind: "crate", expr: p.license ?? "not stated", dir: path.dirname(p.manifest_path), authors: authorsOf(p) });
}
for (const name of [...bundled].sort()) {
  const p = pkgs.get(name);
  components.push({ label: `${p.name} ${p.version} (npm)`, kind: "npm", expr: p.license, dir: p.dir, authors: [] });
}

const missing = [];
const byLicence = new Map(); // licence id -> [{ c, found }]
for (const c of components) {
  for (const id of chosenLicences(c.expr)) {
    const found = findText(c.dir, id);
    if (!found) missing.push(`${c.label} (${id})`);
    byLicence.set(id, [...(byLicence.get(id) ?? []), { c, found }]);
  }
}
const notices = components.flatMap((c) => licenceFiles(c.dir).filter(isNotice).map((file) => ({ c, file, text: readText(path.join(c.dir, file)) })));

// An MIT text is its copyright lines, then "Permission is hereby granted ...", which is compared.
// A line that does not start a new "Copyright" statement continues the one before it.
const mitParts = (text) => {
  const i = text.search(/permission is hereby granted/i);
  const copyright = [];
  for (const line of text.slice(0, i).split("\n").map((l) => l.trim())) {
    if (!line || /^(the )?mit( licen[cs]e)?( \(mit\))?:?$/i.test(line) || /^[=-]+$/.test(line)) continue;
    if (copyright.length && !/^(copyright|\(c\)|©)/i.test(line)) copyright[copyright.length - 1] += ` ${line}`;
    else copyright.push(line);
  }
  return { copyright, body: text.slice(i).trim() };
};
const normal = (s) => flat(s.replace(/[\u201c\u201d]/g, '"').replace(/[\u2018\u2019]/g, "'")).trim().toLowerCase();
const mitAll = (byLicence.get("MIT") ?? []).map((x) => (x.found ? { ...x, ...mitParts(x.found.text) } : x));
const mit = mitAll.filter((x) => x.found);
const bodyCount = new Map();
for (const x of mit) bodyCount.set(normal(x.body), (bodyCount.get(normal(x.body)) ?? 0) + 1);
const commonBody = [...bodyCount.entries()].sort((a, b) => b[1] - a[1])[0]?.[0];
const standard = mit.filter((x) => normal(x.body) === commonBody);
const variants = mit.filter((x) => normal(x.body) !== commonBody);
// Packages whose differently worded texts are the same file are quoted once, together.
const variantGroups = new Map();
for (const x of variants) variantGroups.set(normal(x.found.text), [...(variantGroups.get(normal(x.found.text)) ?? []), x]);
const esc = (s) => String(s ?? "").replace(/\|/g, "\\|");
const block = (t) => "```text\n" + t.replace(/```/g, "'''") + "\n```";
const crateCount = components.filter((c) => c.kind === "crate").length;
const npmCount = components.filter((c) => c.kind === "npm").length;

const ownLicence = readText(path.join(root, "LICENSE"));
const apache = byLicence.get("Apache-2.0") ?? [];
const fontDir = path.join(root, "ui/src/fonts");
const fontLicences = fs.readdirSync(fontDir).filter((f) => /^OFL-.*\.txt$/.test(f)).sort();
const sqliteVersion = (() => {
  const ls = crates.find((c) => c.name === "libsqlite3-sys");
  const c = ls && path.join(path.dirname(ls.manifest_path), "sqlite3/sqlite3.c");
  return c && fs.existsSync(c) ? fs.readFileSync(c, "latin1").match(/#define SQLITE_VERSION\s+"([^"]+)"/)?.[1] : null;
})();

const authors = (x) => `authors in its manifest: ${esc(x.c.authors.join(", ") || "not stated")}`;
const mitRow = (x) => {
  const notice = !x.found
    ? `the package ships no licence file; its manifest says MIT; ${authors(x)}`
    : x.copyright.length
      ? esc(x.copyright.join("; "))
      : `no copyright line in the file; ${authors(x)}`;
  return `| ${esc(x.c.label)} | ${esc(x.c.expr)} | ${notice} |`;
};
let texts = `## Licence texts

These texts cover what is compiled or bundled into the \`atlas\` binary on Windows, Linux or macOS:
${crateCount} Rust crates, ${npmCount} npm packages bundled into the embedded UI, two fonts, the Rust standard library
and SQLite. Each text is read from the package's own licence files.${missing.length ? ` Where a package ships none,
the table says so.` : ""} Where a package offers a choice of licences, it is used under the first of
${PREFERENCE.join(", ")} that it offers.

### MIT License

${mitAll.length} packages, each with the copyright notice its licence file states.${standard.length ? ` The licence text after the
table is the one ${standard.length} of them share word for word (quoted from ${standard[0].c.label}, \`${standard[0].found.file}\`).` : ""}${variants.length ? ` The
${variants.length} whose wording differs are quoted in full after it.` : ""}

| Package | Licence offered | Copyright notice in its licence file |
|---|---|---|
${mitAll.map(mitRow).join("\n")}

${standard.length ? block(standard[0].body) : ""}
`;
for (const group of variantGroups.values()) {
  texts += `\n${group.map((x) => `**${x.c.label}**`).join(", ")} (\`${group[0].found.file}\`)\n\n${block(group[0].found.text)}\n`;
}

texts += `
### Apache License 2.0

Ronin Atlas itself${apache.length ? `, and ${apache.map((x) => `${x.c.label} (offered: ${x.c.expr})`).join(", ")}` : ""}.
${apache.some((x) => licenceFiles(x.c.dir).some((f) => /^notice/i.test(f))) ? "NOTICE files are quoted under \"Further notices\" below." : "None of these packages ships a NOTICE file."} The text is the one in this repository's \`LICENSE\`.

${block(ownLicence)}
`;
for (const id of PREFERENCE.filter((p) => p !== "MIT" && p !== "Apache-2.0")) {
  const list = byLicence.get(id) ?? [];
  if (!list.length) continue;
  texts += `\n### ${id}\n`;
  for (const x of list) {
    texts += x.found ? `\n**${x.c.label}** (offered: ${x.c.expr}; \`${x.found.file}\`)\n\n${block(x.found.text)}\n` : `\n**${x.c.label}**: the package ships no ${id} text.\n`;
  }
}
for (const id of [...byLicence.keys()].filter((id) => !PREFERENCE.includes(id))) {
  texts += `\n### ${id}\n\n${byLicence.get(id).map((x) => `- ${x.c.label}: no text for this licence was found in the package`).join("\n")}\n`;
}
if (notices.length) {
  texts += `\n### Further notices shipped with these packages\n`;
  for (const n of notices) texts += `\n**${n.c.label}**, \`${n.file}\`\n\n${block(n.text)}\n`;
}

texts += `\n### SIL Open Font License 1.1 (the bundled fonts)\n`;
for (const f of fontLicences) texts += `\n**\`ui/src/fonts/${f}\`**\n\n${block(readText(path.join(fontDir, f)))}\n`;

texts += `
### Rust standard library

The Rust standard library is compiled into every Rust program. Its notice ships with each Rust
toolchain as \`share/doc/rust/COPYRIGHT-library.html\` (about 1.5 MB); it is not copied here. That
file says: "The Rust Standard Library is dual-licensed under Apache 2.0 and MIT terms." and
"Copyrights in the Rust Standard Library are retained by their contributors." Its copyright line is
"The Rust Project Developers (see https://thanks.rust-lang.org)". It also lists the files and the
crates the library is built from that carry their own notices or other terms, for example
\`library/core/src/unicode\` under Unicode-3.0 (Copyright 1991-2024 Unicode, Inc; the Unicode-3.0 text
is above). Atlas uses the standard library under its MIT terms (text above).

### SQLite (public domain)

SQLite${sqliteVersion ? ` ${sqliteVersion}` : ""} is compiled into the binary from the C source that \`libsqlite3-sys\` bundles (feature
\`bundled\` of \`rusqlite\`). Its source says: "The author disclaims copyright to this source code."
`;

// ---- write ------------------------------------------------------------------------------------------
const out = `# Third-party notices

Ronin Atlas is licensed under Apache-2.0 (see LICENSE). It is built from the open-source work listed
below. This file is generated by \`node scripts/third-party.mjs\` from the package metadata and licence
files on disk (\`cargo metadata\`, the crates' own folders and \`ui/node_modules\`); the font table and
the statements about the Rust standard library and SQLite are written by hand in that script.

No dependency is licensed under the GPL or AGPL only.${flagged.length ? ` Check: ${flagged.map(([n, l]) => `${n} (${l})`).join(", ")}.` : ""}
Packages offered under a choice of licences (for example \`MIT OR Apache-2.0\`) are used under the
option named in "Licence texts" below, whose texts are all given there.

## Fonts (bundled in the UI and in the \`atlas\` binary)

| Font | Files | Licence | Source |
|---|---|---|---|
| Source Serif 4 (Adobe) | \`ui/src/fonts/source-serif-4-*.woff2\` (400, 400 italic, 600, 600 italic; latin and latin-ext 400) | SIL Open Font License 1.1, full text below and in \`ui/src/fonts/OFL-SourceSerif4.txt\` | npm \`@fontsource/source-serif-4\` 5.3.2 (licence field \`OFL-1.1\`) |
| IBM Plex Mono (IBM) | \`ui/src/fonts/ibm-plex-mono-latin-{400,500}-normal.woff2\` | SIL Open Font License 1.1, full text below and in \`ui/src/fonts/OFL-IBMPlexMono.txt\` | npm \`@fontsource/ibm-plex-mono\` 5.3.2 (licence field \`OFL-1.1\`) |

The fonts are used unmodified. Reserved Font Names in their licences (for example "Source") are not
used for anything derived from them.

## Embedded C code

- **SQLite** is compiled into the binary by \`libsqlite3-sys\` (feature \`bundled\` of \`rusqlite\`).
  SQLite is in the public domain.
- **tree-sitter grammars** (TypeScript/TSX, JavaScript, Python, Rust, Go) are generated C parsers
  compiled into the binary by their crates, all MIT (listed below).

## Rust crates (${crates.length}, every crate in the Cargo resolve, for all targets)

"Use" says whether a crate is linked into the \`atlas\` binary for Windows, Linux and macOS (or only
the platforms named), is only needed to build it, only builds or runs the tests, or is only used on
other platforms (it is in the lock file because Cargo resolves for every platform). "direct" marks a
crate named in one of this workspace's \`Cargo.toml\` files.

| Crate | Version | Licence | Use |
|---|---|---|---|
${crates.map((c) => `| ${esc(c.name)} | ${esc(c.version)} | ${esc(c.license ?? (c.license_file ? `see ${c.license_file}` : "not stated"))} | ${use(c)} |`).join("\n")}

## npm packages (${npmRows.length}, every package installed in \`ui/node_modules\`)

"bundled" packages end up in the UI bundle that is served by \`atlas serve\` and embedded in the binary.
The others only build or test the UI and are not distributed.

| Package | Version | Licence | Use |
|---|---|---|---|
${npmRows.map((p) => `| ${esc(p.name)} | ${esc(p.version)} | ${esc(p.license)} | ${bundled.has(p.name) ? "bundled" : devDirect.has(p.name) ? "build/test (direct)" : "build/test"} |`).join("\n")}

## Test data that is not part of this repository

\`scripts/bench.mjs\` and the screenshots use shallow clones of public repositories in the git-ignored
folder \`bench-repos/\`: excalidraw (MIT, https://github.com/excalidraw/excalidraw) and Django (BSD-3-Clause,
https://github.com/django/django). Nothing from them is copied into this repository; the screenshots in
\`docs/screenshots/\` show file names and commit metadata from those repositories.

${texts.trim()}
`;

const file = path.join(root, "THIRD_PARTY_NOTICES.md");
const summary = `${crates.length} crates (${crateCount} in the binary), ${npmRows.length} npm packages (${npmCount} bundled), ${fontLicences.length} font licences, ${mitAll.length} MIT (${variants.length} worded differently); ${missing.length ? `no licence file in: ${missing.join(", ")}` : "a licence file for every package"}${flagged.length ? `; check ${flagged.length}` : ""}`;
if (check) {
  const current = fs.existsSync(file) ? fs.readFileSync(file, "utf8").replace(/\r\n/g, "\n") : "";
  if (current !== out) {
    console.error(`THIRD_PARTY_NOTICES.md is out of date: run node scripts/third-party.mjs (${summary})`);
    process.exit(1);
  }
  console.log(`THIRD_PARTY_NOTICES.md is up to date: ${summary}`);
} else {
  fs.writeFileSync(file, out);
  console.log(`wrote THIRD_PARTY_NOTICES.md: ${summary}`);
}
