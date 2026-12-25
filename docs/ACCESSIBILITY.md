# Accessibility

What was checked, how, and what was not. The automated checks run in the browser end-to-end test
(`cd ui && npm run e2e`, output in `tests/last-run.txt`).

## Checked automatically (ui/e2e/ui.e2e.mjs)

| Check | Result on 2026-12-25 |
|---|---|
| Contrast of each text colour against every paper tone (worst case), WCAG 2.x formula, target 4.5:1 | ink `#1c1a16` 12.16:1 · ink-2 `#474137` 7.07:1 · ink-3 `#625a4c` 4.76:1 · oxide `#a2381f` 4.71:1 |
| Every button, input and link on the map plate has an accessible name | passed |
| Keyboard focus draws a visible outline | passed (2 px solid outline on a focused button) |
| The seven plates are reachable as ordinary links | passed (7 links in the plate bar) |
| `/` moves focus to the search box; Enter opens the first result | passed |
| Dead-code rows lead to file surveys through links (keyboard route) | passed |
| Toggle buttons report their state with `aria-pressed` (evolution months/weeks) | passed |
| An unknown file shows an error message, and the atlas recovers when you go back to the map | passed |

The contrast check found a real failure during development: the faint text colour was `#6f6657`,
3.96:1 on the darkest paper. It was darkened to `#625a4c` (4.76:1).

## Built in, but not verified by a test

- Every drawing has a text equivalent on the same page: the map's territories list, the cycle's
  members table and loop, the hotspot ranking, files per step and reached files on the impact plate,
  the busiest periods on the evolution plate, and the dead-code ledger.
- Canvas and SVG drawings carry `role="img"` and an `aria-label` that says what they show and where the
  same information is listed.
- The evolution chart takes keyboard focus; arrow keys move a reading cursor one period at a time
  (Home, End, Escape). The map pans with the arrow keys and zooms with `+` and `-`. The independent
  review drove both from the keyboard in a scripted capture on 2026-12-25 (`review-evolution-weeks.png`,
  `review-map-zoomed.png` in `docs/screenshots/`); no automated test asserts them.
- Colour is not the only signal: test files are drawn hollow, cycle members are listed under "Runtime
  cycles", hotspots are ranked in a table.
- `prefers-reduced-motion: reduce` turns off the CSS transitions.

## Not checked

- No screen reader was run (NVDA, JAWS, VoiceOver, Narrator).
- No check at 200% zoom or at narrow widths; the layout was only seen at 1440 × 900.
- Windows high-contrast mode and forced colours.
- Touch input.
- The WebGL graphs (network, cycles) expose their nodes only through the lists beside them; a node in
  the drawing cannot be reached with the keyboard.
