# Roadmap

Plans, not promises. Each item says why it matters.

## Next

- **CI on Linux and macOS.** `.github/workflows/ci.yml` is written but has never run; the benchmark
  script's Linux/macOS memory path has not run either.
- **Watch mode.** `atlas serve --watch`: re-index when files change, using the incremental path
  (about 0.2 s on excalidraw, 0.5 s on Django for an unchanged run on the test machine).
- **A baseline for the cycle gate.** `atlas query cycles --check` exits with 3 when there is any
  runtime cycle; failing only on cycles that are *new* since a saved baseline is done by
  `examples/cycle-gate.mjs` today and could move into the CLI.
- **Faster cold history.** On excalidraw `git log --numstat -M` over 1,500 commits is 80% of a cold
  run. Measure an in-process reader (gix) against it.
- **Faster storing of facts** on large Python repositories (the largest phase on Django).
- **A self-contained Windows binary.** The release build links the Visual C++ runtime dynamically
  (`vcruntime140.dll`); building with `+crt-static` would remove that requirement.

## Later

- More languages (Java, C#, Kotlin, PHP, Ruby) once the five current ones are solid.
- Call resolution through class hierarchies and receivers' types where syntax gives enough (for
  example `self.x` in Python methods, `this.x` in TypeScript classes).
- Dynamic imports as their own kind of edge in the UI: `import()` inside a function is already
  deferred, but a top-level `import()` counts as a load-time import, and `importlib.import_module("...")`
  is not followed at all.
- Saved views: share a link to a plate with a selection, inside the same index.
- Export of a plate as SVG or PNG for reports.
- Keyboard access to nodes inside the WebGL graphs, and a screen-reader pass (see
  docs/ACCESSIBILITY.md).

## Not planned

- A hosted service or accounts. Atlas stays a local tool.
- Running or building the analysed code.
