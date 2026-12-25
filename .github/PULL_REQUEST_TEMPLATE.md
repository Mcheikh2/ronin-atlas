## What this changes

<!-- One subject per pull request. Link the issue if there is one. -->

## How it was checked

- [ ] `cargo test --workspace`
- [ ] `cargo fmt --check` and `cargo clippy --workspace --all-targets`
- [ ] For UI changes: `cd ui && npm run build && npm run e2e`, and a screenshot of the plate
- [ ] For a wrong result: a fixture under `tests/fixtures/` with an exact assertion
- [ ] If extraction now records something different: `store::SCHEMA_VERSION` bumped
- [ ] CHANGELOG.md updated under "Unreleased"

## Numbers

<!-- If this is about speed or memory: before and after, measured with scripts/bench.mjs, with the
repository and machine. -->
