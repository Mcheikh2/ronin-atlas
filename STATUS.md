# Ronin Atlas — status

Updated 2026-12-25. Status: **incomplete** (work just started).

## Plan

1. Research competitors and open-source implementations (at most 8 searches) → `../../research/ronin-atlas.md`.
2. Rust workspace:
   - `crates/atlas-core` — language detection, tree-sitter extraction (TS/TSX, JS, Python, Rust, Go),
     import resolution per language, file and symbol graphs, Tarjan SCC, dead-code candidates,
     complexity, git history (`git log --numstat`), SQLite store with content hashes (incremental).
   - `crates/atlas-server` — axum JSON API + the built UI.
   - `crates/atlas-cli` — the `atlas` binary: `index`, `serve`, `query`.
3. Fixture repositories under `tests/fixtures` with known cycles, dead code and imports; exact assertions.
4. Vite + TypeScript UI (sigma.js + graphology for graphs, SVG for charts): architecture map, file graph
   with cycles, file detail, hotspots, evolution timeline, impact explorer.
5. A real public repository cloned into a gitignored folder for timings and screenshots.
6. Open-source package, screenshots, honest manifest.

## Next steps

- Research, then the workspace skeleton and a compile check of every tree-sitter grammar with MSVC.
