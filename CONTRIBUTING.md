# Contributing

Thank you for helping. Bug reports with a reproducible case are the most useful contribution: a small
repository (or a few files) where Atlas draws a wrong edge, misses an import, reports a false cycle or
a false dead-code candidate.

## Set up

You need Rust 1.90 or newer (edition 2024; developed with 1.100.1), Node.js 20.19 or 22.12 or newer
(what Vite 8 requires; developed with 24.21) and git. On Windows the MSVC toolchain compiles the tree-sitter grammars and SQLite; elsewhere a C
compiler (`cc`) is needed.

```sh
cd ui && npm ci && npm run build && cd ..   # the UI bundle the binary embeds
cargo build --release                        # target/release/atlas
cargo test --workspace                       # unit, fixture, history, incremental and CLI/API tests
cd ui && npm run e2e                         # browser test: needs Google Chrome or Chromium installed
```

The browser test uses `playwright-core` with the Chrome already on your machine (set `CHROME_PATH` if
it is not found); it never downloads a browser. While working on the UI, run `atlas serve` (port
47120) and `npm run dev` in `ui/`: Vite serves the UI with hot reload on http://127.0.0.1:47129 and
forwards `/api` to the server. Or run `atlas serve --ui-dir ui/dist` after each `npm run build`.

## Where things go

See ARCHITECTURE.md. In short: analysis in `crates/atlas-core`, HTTP in `crates/atlas-server`,
argument parsing and printing in `crates/atlas-cli`, one module per plate in `ui/src/views`.

- **A new language** is a tree-sitter grammar, a `Rules` implementation in `extract/`, a resolver in
  `resolve/`, a fixture in `tests/fixtures/` and its test in `crates/atlas-core/tests/fixtures.rs`.
- **A change to what extraction records** must bump `store::SCHEMA_VERSION`, or old indexes keep facts
  made by the old rules.
- **A new query** goes in `atlas_core::query` and is exposed by both the CLI and the server.

## Tests

- Fix a wrong result with a fixture first: add the smallest files that show it under
  `tests/fixtures/<lang>/` and an exact assertion (edges, cycles, dead code, statuses).
- Every invalid input must produce an error message, not a panic; the CLI/API test has examples.
- Run `cargo test --workspace` and, for UI changes, `npm run build && npm run e2e` before sending.
- Do not commit benchmark repositories: `bench-repos/` is ignored.
- After changing a dependency, run `node scripts/third-party.mjs` and commit THIRD_PARTY_NOTICES.md;
  `node scripts/third-party.mjs --check` (which the release script runs) fails while it is out of date.

## Releases

`node scripts/release.mjs --out <dir> --test` builds the archive from the current commit and tests
the extracted binary; README.md says what it checks. Bump the version in `Cargo.toml` and
`ui/package.json` and move CHANGELOG's notes under the new version first.

## Style

- `cargo fmt` and `cargo clippy --workspace --all-targets` clean.
- UI: TypeScript strict (`npm run typecheck`), no new runtime dependency without a reason in
  `docs/DECISIONS.md`, colours only from the palette in `ui/src/style.css` and `ui/src/graphkit.ts`,
  every drawing paired with a text equivalent.
- Documentation and UI text in plain sentences; numbers only when they were measured.

## Pull requests

Describe what changed and how you checked it (the pull request template asks). Keep one subject per
pull request. By contributing you agree that your work is licensed under Apache-2.0, like the rest of
the project.

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md).
