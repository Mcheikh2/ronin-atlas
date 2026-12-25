# Ronin Atlas {{version}} ({{platform}})

Index a repository and read its architecture as a surveyed map. `atlas` reads a repository with
tree-sitter (TypeScript and TSX, JavaScript, Python, Rust and Go), resolves its imports and calls,
reads its git history, and keeps everything in one SQLite file. `atlas serve` draws it in the
browser as seven plates (architecture map, import network, cycles, hotspots, evolution, change
impact, dead-code candidates); `atlas query` gives the same answers as JSON.

It is one program. It reads your files and runs `git log`; it sends nothing anywhere, and the server
listens on 127.0.0.1 unless you tell it otherwise.

**Alpha.** Built and tested on Windows 11 x64 only. The program is not signed, so Windows may warn
before the first run of a downloaded copy.

## In this archive

| File | What it is |
|---|---|
| `{{exe}}` | the program; the map UI is built into it |
| `README.md` | this file |
| `LICENSE` | Apache-2.0, the licence of Ronin Atlas |
| `THIRD_PARTY_NOTICES.md` | the Rust crates, npm packages, fonts and SQLite built into `{{exe}}`, with their licence texts |

## Start

In a terminal opened in this folder (or with the folder on your `PATH`):

```text
{{exe}} index C:\path\to\repo      writes C:\path\to\repo\.atlas\atlas.db, which git ignores
{{exe}} serve C:\path\to\repo      then open http://127.0.0.1:47120 (Ctrl+C stops it)
{{exe}} query --repo C:\path\to\repo hotspots --limit 10
{{exe}} --help
```

Run `index` again after changes: only changed files are parsed and only new commits are read.
`--db <file>` keeps the index somewhere else. Atlas refuses to write into an SQLite file that it did
not create.

## Needs

- `git` on `PATH` for the history (or `--no-git`).
- On Windows, the Visual C++ runtime (`vcruntime140.dll`), which most machines already have. If it
  is missing, install the Microsoft Visual C++ Redistributable for x64.
- A browser. The import network and the cycle graphs need WebGL; without a GPU they may be slow.

## Check the download

`SHA256SUMS.txt` beside the archive holds its SHA-256. In PowerShell:

```text
Get-FileHash .\atlas-{{version}}-{{platform}}.zip -Algorithm SHA256
```

## Where it comes from

Built from commit `{{commit}}` ({{commit_date}}) of the Ronin Atlas repository with
`node scripts/release.mjs`; `BUILD.txt` beside the archive says how and what was checked. The
repository's README has the full documentation, the measured figures and the known limitations.
