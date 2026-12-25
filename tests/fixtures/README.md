# Fixture repositories

Four small repositories written for the tests, one per language family. Each was written to produce
a known answer, and `crates/atlas-core/tests/fixtures.rs` asserts that answer exactly: the set of file
edges (with their type-only flag), the cycles, the dead-code candidates with their confidence, the
orphans, and the status of every import that does not lead to a file. The CLI/API test
(`crates/atlas-cli/tests/e2e.rs`) and the browser test (`ui/e2e/ui.e2e.mjs`) index `ts-app`.

Nothing here is meant to run; the files only have to parse.

## ts-app (TypeScript, TSX)

13 files. `tsconfig.json` maps `@/*` to `src/*`.

- **Runtime cycle:** `src/cycle/a.ts → b.ts → c.ts → a.ts`.
- **Type-only loop:** `types/model.ts`, `format.ts` and `schema.ts` import each other, but
  `format.ts → model.ts` is `import type` and `model.ts ↔ schema.ts` are plain imports whose names are
  used only as types, which TypeScript erases. The loop is listed, but not as a runtime cycle.
- **Dead code:** `deadHelper` in `c.ts` (high: not exported, never used), `UnusedIcon` in `icons.tsx`
  and `lonely` in the orphan file (medium: exported, never used).
- **Import statuses:** `react` external, `./styles.css` an asset, `./missing` unresolved (line 4 of
  `main.ts`), so the unresolved list is never empty by accident.
- `src/ui/index.ts` is a barrel file re-exporting `button.tsx` and `icons.tsx`; `lazy.ts` is loaded
  with a dynamic `import()` inside the function `App()`, so that edge is deferred: it still counts for
  change impact (`lazy.ts` reaches `app.tsx` and `main.ts`) but could not close a runtime cycle.

## py-pkg (Python)

7 files: the package `shop/`, `scripts/report.py` and `tests/test_cart.py`, with `pyproject.toml`.

- **Runtime cycle:** `shop/pricing.py ↔ shop/discounts.py` (both import each other at module level).
- **Imports that do not run at load time:** `shop/inventory.py` imports `shop.cart` inside the function
  `audit()` (deferred) and `shop/pricing.py` imports `shop.cart` under `if TYPE_CHECKING:` (type-only).
  Together they close a wider loop of `cart`, `discounts`, `inventory` and `pricing`, which is listed
  apart from the runtime cycle. A change to `cart.py` still reaches `inventory.py` (the deferred import
  runs when `audit()` is called) but reaches `pricing.py` only when type imports are followed.
- **Dead code:** `_unused_rounding` (high), `legacy_discount`, `fetch_prices` and `audit` (medium).
- **Calls through a module binding:** `inventory.reserve(item)` after `from . import inventory`.
- `scripts/report.py` is an orphan; `requests`, `logging` and `typing` are external.

## rust-crate (Rust)

5 files of one crate: `lib.rs` declares `mod graph; mod parse; mod util;`.

- **Runtime cycle:** `graph.rs ↔ parse.rs` (through `use crate::...` paths); `parse.rs → util.rs` is an
  ordinary edge out of the cycle.
- `orphan.rs` is not declared by any `mod` and is reported as an orphan.

## go-mod (Go)

4 files of the module in `go.mod`: `cmd/app/main.go` and the package `internal/store`.

- `main.go` imports the whole package, but only `store.go` is used, so the file edge goes to that file
  alone; `store.go → seed.go` needs no import (same package).
- **Dead code:** `unusedSeed` (high), `Legacy` (medium). `fmt` is external.
- Method `Store.Count` with complexity 2.

## The real repositories

Timings and screenshots use shallow clones of real projects in the git-ignored `bench-repos/` folder,
made with for example:

```sh
git clone --depth 1500 --single-branch --no-tags https://github.com/excalidraw/excalidraw bench-repos/excalidraw
git clone --depth 500 --single-branch --no-tags https://github.com/django/django bench-repos/django
```
