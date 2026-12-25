# Examples

Small Node.js scripts (no dependencies) that use the `atlas` CLI's JSON output. They look for the
binary in `target/release/` of this checkout, then on `PATH`; set `ATLAS_BIN` to choose another.

## cycle-gate.mjs: fail CI on a new import cycle

Records the runtime cycles of a repository once, then fails when a change adds a new one or makes an
existing one larger. Cycles that shrink, split or disappear pass.

```sh
node examples/cycle-gate.mjs . --write-baseline cycles-baseline.json   # once, then commit the file
node examples/cycle-gate.mjs . --baseline cycles-baseline.json         # in CI; exit 1 on a new cycle
```

Tried on 2026-12-25 on a copy of `tests/fixtures/ts-app`: the baseline recorded its one runtime cycle
(`src/cycle/a.ts`, `b.ts`, `c.ts`) and the check passed; after adding
`import { Button } from "./button"` to `src/ui/icons.tsx` (which `button.tsx` already imports) it
printed `new runtime cycle of 2 files: src/ui/button.tsx , src/ui/icons.tsx` and exited 1.

## tests-to-run.mjs: which tests can a change reach?

For every indexed file changed between two revisions, follows the reverse imports
(`atlas query impact`) and prints the test files among the files reached, one per line.

```sh
atlas index .
node examples/tests-to-run.mjs . --from origin/main --to HEAD > tests.txt
```

Tried on 2026-12-25 on the excalidraw clone with `--from HEAD~3 --to HEAD`: 25 changed files, 20 of them
indexed code files, 146 test files reached. It follows imports only: a test that loads a module by a
computed path, or through a test runner's configuration, is not found.

## Plain CLI

```sh
atlas query --compact stats                          # counts for the whole repository
atlas query cycles --runtime-only                    # only cycles that run when the files load
atlas query cycles --check                           # exit status 3 if there is any runtime cycle
atlas query impact src/core/model.ts --symbol parse  # what depends on one function
atlas query hotspots --limit 10
atlas query dead                                     # candidates only: confirm before deleting
atlas query timeline --bucket week
```
