// Plate VI: change impact. The files that depend on a file (or on one of its functions), directly
// or through others, drawn as range rings around it: one ring per step, each file placed near the
// file the change reaches it through.

import { api, type FileDetail, type Impact, type Overview } from "../api";
import { basename, debounce, dirname, factsTable, fileLink, fmt, h, kids, pct, plural, s, shortName, type View, wrapPath } from "../dom";

interface RNode {
  id: number;
  path: string;
  d: number;
  parent: RNode | null;
  test: boolean;
  children: RNode[];
  size: number;
  a: number;
  x: number;
  y: number;
  dot: number;
}

export async function impactView(ov: Overview, fileId: number | null, params: URLSearchParams): Promise<View> {
  if (fileId == null) return landing(ov);
  if (!Number.isFinite(fileId)) throw new Error("No such file.");
  const symRaw = params.get("symbol");
  const symbol = symRaw != null && /^\d+$/.test(symRaw) ? Number(symRaw) : null;
  const types = params.get("types") === "1";
  const [imp, detail] = await Promise.all([api.impact(fileId, symbol, types), api.file(fileId)]);

  const plate = h("section", { class: "plate", "aria-labelledby": "plate-h" });
  const margin = h("aside", { class: "margin", "aria-label": "Impact details" });
  const what = imp.symbol ? h("span", {}, h("span", { class: "mono" }, imp.symbol), " in ", h("span", { class: "mono" }, imp.target.path)) : h("span", { class: "mono" }, imp.target.path);
  const reach = imp.affected.length;
  const maxD = imp.by_distance.length;
  const lede = reach
    ? [
        "Changing ",
        what,
        ` can reach ${plural(reach, "file")} (${pct(imp.affected_share)} of the others)`,
        imp.tests_affected ? `, ${fmt(imp.tests_affected)} of them tests,` : "",
        ` up to ${plural(maxD, "step")} away, following ${imp.symbol ? "calls" : types ? "every import, type-only ones included" : "runtime imports"}.`,
      ]
    : ["Nothing in the repository depends on ", what, imp.symbol ? " through resolved calls." : types ? "." : " at runtime. Type-only imports are not counted; include them in the margin."];
  plate.append(
    h(
      "div",
      { class: "plate-title" },
      h("div", { style: "min-width:0" }, h("h1", { id: "plate-h" }, h("span", { class: "num" }, "PLATE VI"), "Impact"), h("p", { class: "lede" }, ...lede)),
    ),
  );
  const frame = h("div", { class: "neatline impact-frame", role: "img", "aria-label": `Range rings: ${plural(reach, "file")} around ${imp.target.path}, one ring per step. The margin lists them by distance.` });
  const tip = h("div", { class: "tooltip", hidden: true });
  frame.append(tip);
  plate.append(frame);

  const selection = h("section", { hidden: true, "aria-live": "polite" });
  let selected: number | null = null;
  const select = (n: RNode | null) => {
    selected = n?.id ?? null;
    if (!n || !n.parent) {
      selection.hidden = true;
      return;
    }
    const chain: RNode[] = [];
    for (let c: RNode | null = n; c; c = c.parent) chain.push(c);
    selection.replaceChildren(
      h("h2", {}, "Selected"),
      h("p", { class: "mono", style: "margin:0 0 6px" }, wrapPath(n.path)),
      h("p", { style: "margin:0 0 6px" }, `${plural(n.d, "step")} from the change, through:`),
      h(
        "ol",
        { class: "list", style: "margin-bottom:8px" },
        chain
          .slice(1)
          .map((c) => h("li", {}, fileLink({ id: c.id, path: c.path }), h("span", { class: "n" }, c.d ? `${c.d}` : "change"))),
      ),
      h("p", { style: "margin:0;display:flex;gap:14px" }, h("a", { href: `#/file/${n.id}` }, "Survey this file"), h("a", { href: `#/impact/${n.id}${types ? "?types=1" : ""}` }, "Centre on it")),
    );
    selection.hidden = false;
  };

  let redraw = () => {};
  const ro = new ResizeObserver(() => redraw());
  redraw = () => rings(frame, tip, imp, (n) => select(n), () => selected);
  ro.observe(frame);

  margin.append(selection, controls(detail, imp, symbol, types), summary(imp), ...lists(imp));
  return { plate, margin, dispose: () => ro.disconnect() };
}

function controls(detail: FileDetail, imp: Impact, symbol: number | null, types: boolean): HTMLElement {
  const id = detail.file.id;
  const href = (sym: number | null, t: boolean) => {
    const q = new URLSearchParams();
    if (sym != null) q.set("symbol", String(sym));
    if (t) q.set("types", "1");
    const qs = q.toString();
    return `#/impact/${id}${qs ? `?${qs}` : ""}`;
  };
  const callable = detail.symbols.filter((x) => x.kind === "function" || x.kind === "method");
  const sel = h(
    "select",
    { id: "impact-symbol", style: "width:100%;font:12.5px var(--mono);padding:4px;background:var(--paper);border:1px solid var(--rule);color:var(--ink)" },
    h("option", { value: "" }, "The whole file (imports)"),
    callable.map((x) => h("option", { value: String(x.ord), selected: x.ord === symbol }, `${x.container ? `${x.container}.` : ""}${x.name}  \u00b7 ${plural(x.callers, "caller")}`)),
  );
  sel.addEventListener("change", () => (location.hash = href(sel.value === "" ? null : Number(sel.value), types)));
  const box = h("input", { type: "checkbox", checked: types, disabled: symbol != null });
  box.addEventListener("change", () => (location.hash = href(symbol, box.checked)));
  return h(
    "section",
    {},
    h("h2", {}, "The change"),
    h("p", { style: "margin:0 0 8px" }, fileLink(imp.target), h("span", { class: "faint", style: "font-size:12.5px" }, `  ${detail.file.lang}`)),
    h("label", { for: "impact-symbol", style: "display:block;font-size:13px;color:var(--ink-2);margin-bottom:4px" }, "Follow"),
    sel,
    h("label", { class: "toggle", style: "margin-top:10px" }, box, "Count type-only imports"),
    h("p", { class: "faint", style: "font-size:12.5px;margin:6px 0 0" }, symbol != null ? "A function\u2019s impact follows resolved calls; names matched only by spelling are left out." : "Type-only imports vanish when compiled, so a change reaches them only through the type check."),
    h("div", { style: "margin-top:12px" }, picker("Centre on another file")),
  );
}

function summary(imp: Impact): HTMLElement {
  const maxN = Math.max(1, ...imp.by_distance);
  return h(
    "section",
    {},
    h("h2", {}, "Reach"),
    factsTable([
      ["Files reached", imp.affected.length],
      ["Share of the repository", pct(imp.affected_share)],
      ["Tests among them", imp.tests_affected],
      ["Furthest", plural(imp.by_distance.length, "step")],
    ]),
    imp.by_distance.length
      ? h(
          "table",
          { class: "ledger", style: "margin-top:10px" },
          h("caption", {}, "Files per step"),
          h(
            "tbody",
            {},
            imp.by_distance.map((n, i) => h("tr", {}, h("td", { class: "num", style: "text-align:left;width:2.5em" }, i + 1), h("td", {}, h("span", { class: "bar", style: `width:${Math.max(2, (n / maxN) * 150)}px` })), h("td", { class: "num" }, fmt(n)))),
          ),
        )
      : null,
  );
}

function lists(imp: Impact): HTMLElement[] {
  const out: HTMLElement[] = [];
  if (imp.symbol && imp.symbols.length) {
    out.push(
      h(
        "section",
        {},
        h("h2", {}, `Callers reached \u00b7 ${imp.symbols.length}`),
        h(
          "ul",
          { class: "list" },
          imp.symbols.slice(0, 40).map((x) => h("li", {}, h("span", {}, h("span", { class: "mono" }, x.name), " ", h("span", { class: "faint", style: "font-size:12px" }, basename(x.file.path))), h("span", { class: "n" }, `${x.distance}`))),
        ),
        imp.symbols.length > 40 ? h("p", { class: "faint", style: "margin:4px 0 0" }, `and ${imp.symbols.length - 40} more`) : null,
      ),
    );
  }
  out.push(
    h(
      "section",
      {},
      h("h2", {}, "Changes with it, no import"),
      imp.hidden_coupling.length
        ? h(
            "ul",
            { class: "list" },
            imp.hidden_coupling.map((c) => h("li", {}, fileLink(c.file), h("span", { class: "n" }, `${c.shared} commits \u00b7 ${pct(c.degree)}`))),
          )
        : h("p", { class: "muted", style: "margin:0" }, "No file outside its dependencies shares two or more commits with it."),
      imp.hidden_coupling.length ? h("p", { class: "faint", style: "font-size:12.5px;margin:6px 0 0" }, "Files that git shows changing together with this one, though neither depends on the other: coupling the imports do not show.") : null,
    ),
  );
  if (imp.affected.length) {
    const sec = h("section", {}, h("h2", {}, "Reached files"));
    imp.by_distance.forEach((n, i) => {
      const files = imp.affected.filter((a) => a.distance === i + 1);
      sec.append(
        h(
          "details",
          { open: i === 0 && n <= 30 },
          h("summary", { style: "cursor:pointer;font-size:13.5px;padding:3px 0" }, `${plural(i + 1, "step")} \u00b7 ${plural(n, "file")}`),
          h(
            "ul",
            { class: "list" },
            files.slice(0, 200).map((a) => h("li", {}, fileLink(a.file), a.test ? h("span", { class: "tag" }, "test") : null)),
          ),
          files.length > 200 ? h("p", { class: "faint", style: "margin:4px 0 0" }, `and ${files.length - 200} more`) : null,
        ),
      );
    });
    out.push(sec);
  }
  return out;
}

/** A file search that opens the impact of the chosen file. */
function picker(label: string): HTMLElement {
  const id = `pick-${Math.random().toString(36).slice(2, 8)}`;
  const input = h("input", {
    type: "search",
    id,
    placeholder: "File name\u2026",
    autocomplete: "off",
    spellcheck: "false",
    role: "combobox",
    "aria-expanded": "false",
    "aria-controls": `${id}-list`,
    "aria-autocomplete": "list",
    style: "width:100%;font:13px var(--mono);padding:6px 8px;background:var(--paper);border:1px solid var(--rule);color:var(--ink)",
  });
  const list = h("ul", { id: `${id}-list`, role: "listbox", class: "list", hidden: true, style: "margin-top:4px" });
  let items: { el: HTMLElement; id: number }[] = [];
  let active = -1;
  const mark = (i: number) => {
    active = i;
    items.forEach((it, k) => it.el.setAttribute("aria-selected", String(k === i)));
    if (i >= 0) input.setAttribute("aria-activedescendant", items[i].el.id);
    else input.removeAttribute("aria-activedescendant");
  };
  const run = debounce(async (q: string) => {
    if (!q.trim()) {
      list.hidden = true;
      input.setAttribute("aria-expanded", "false");
      return;
    }
    const res = await api.search(q.trim()).catch(() => null);
    if (!res || input.value !== q) return;
    items = res.files.slice(0, 8).map((f, k) => {
      const el = h("li", { role: "option", id: `${id}-o${k}`, "aria-selected": "false", style: "cursor:pointer" }, h("span", { class: "p" }, f.path));
      el.addEventListener("mousedown", (e) => {
        e.preventDefault();
        location.hash = `#/impact/${f.id}`;
      });
      return { el, id: f.id };
    });
    list.replaceChildren(...(items.length ? items.map((i) => i.el) : [h("li", { class: "faint" }, "No file by that name.")]));
    list.hidden = false;
    input.setAttribute("aria-expanded", "true");
    mark(items.length ? 0 : -1);
  }, 120);
  input.addEventListener("input", () => run(input.value));
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" && items.length) mark((active + 1) % items.length);
    else if (e.key === "ArrowUp" && items.length) mark((active - 1 + items.length) % items.length);
    else if (e.key === "Enter" && active >= 0) location.hash = `#/impact/${items[active].id}`;
    else if (e.key === "Escape") list.hidden = true;
    else return;
    e.preventDefault();
  });
  return h("div", {}, h("label", { for: id, style: "display:block;font-size:13px;color:var(--ink-2);margin-bottom:4px" }, label), input, list);
}

/** No file chosen yet: the files whose change reaches furthest, and a picker. */
async function landing(ov: Overview): Promise<View> {
  const g = await api.files();
  const importers = new Map<number, number[]>();
  for (const e of g.edges) {
    if (e.type_only) continue;
    const list = importers.get(e.t);
    if (list) list.push(e.s);
    else importers.set(e.t, [e.s]);
  }
  const reachOf = (start: number) => {
    const seen = new Set([start]);
    const stack = [start];
    while (stack.length) {
      for (const w of importers.get(stack.pop()!) ?? []) {
        if (seen.has(w)) continue;
        seen.add(w);
        stack.push(w);
      }
    }
    return seen.size - 1;
  };
  const ranked = g.nodes
    .filter((n) => !n.test && n.fan_in > 0)
    .sort((a, b) => b.fan_in - a.fan_in)
    .slice(0, 40)
    .map((n) => ({ n, reach: reachOf(n.id) }))
    .sort((a, b) => b.reach - a.reach || b.n.fan_in - a.n.fan_in)
    .slice(0, 24);
  const others = Math.max(1, ov.files - 1);
  const plate = h(
    "section",
    { class: "plate", "aria-labelledby": "plate-h" },
    h(
      "div",
      { class: "plate-title" },
      h(
        "div",
        {},
        h("h1", { id: "plate-h" }, h("span", { class: "num" }, "PLATE VI"), "Impact"),
        h("p", { class: "lede" }, "Choose a file to see everything that depends on it, directly or through other files: what a change to it can break, and which tests should run."),
      ),
    ),
    h(
      "div",
      { class: "survey" },
      h(
        "div",
        { class: "section" },
        ranked.length
          ? h(
              "table",
              { class: "ledger" },
              h("caption", {}, "Widest reach among the most imported files"),
              h("thead", {}, h("tr", {}, h("th", {}, "File"), h("th", { class: "r" }, "Imported by"), h("th", {}, "Reaches"), h("th", { class: "r" }, "Share"))),
              h(
                "tbody",
                {},
                ranked.map(({ n, reach }) =>
                  h(
                    "tr",
                    {},
                    h("td", { class: "mono" }, h("a", { href: `#/impact/${n.id}` }, wrapPath(n.path))),
                    h("td", { class: "num" }, fmt(n.fan_in)),
                    h("td", { style: "white-space:nowrap" }, h("span", { class: "bar", style: `width:${Math.max(2, (reach / others) * 180)}px` }), h("span", { class: "mono", style: "font-size:12px;margin-left:6px" }, fmt(reach))),
                    h("td", { class: "num" }, pct(reach / others)),
                  ),
                ),
              ),
            )
          : h("p", { class: "muted" }, "No file imports another at runtime."),
      ),
      h("div", { class: "section" }, picker("Find a file"), h("p", { class: "faint", style: "font-size:12.5px;margin-top:10px" }, "Reach counts runtime imports, followed transitively. From any file\u2019s survey, \u201cChange impact\u201d opens the same plate, and a function\u2019s calls in / out open the impact of that function.")),
    ),
  );
  return { plate, wide: true };
}

// ---- the rings --------------------------------------------------------------------------------------

function layout(imp: Impact, R: number): { root: RNode; nodes: RNode[]; radii: number[] } {
  const root: RNode = { id: imp.target.id, path: imp.target.path, d: 0, parent: null, test: false, children: [], size: 1, a: 0, x: 0, y: 0, dot: 6 };
  const byId = new Map<number, RNode>([[root.id, root]]);
  for (const a of imp.affected) byId.set(a.file.id, { id: a.file.id, path: a.file.path, d: a.distance, parent: null, test: a.test, children: [], size: 1, a: 0, x: 0, y: 0, dot: 3 });
  for (const a of imp.affected) {
    const n = byId.get(a.file.id)!;
    const p = a.via != null ? byId.get(a.via) : undefined;
    n.parent = p && p.d < n.d ? p : root;
    n.parent.children.push(n);
  }
  const nodes = [...byId.values()].filter((n) => n !== root);
  for (const n of [...nodes].sort((a, b) => b.d - a.d)) n.parent!.size += n.size;
  // Ring radii: half by step, half by the files inside, so a crowded ring gets more room.
  const maxD = Math.max(1, imp.by_distance.length);
  const total = imp.by_distance.reduce((a, b) => a + b, 0) || 1;
  const radii = [0];
  let cum = 0;
  for (let d = 1; d <= maxD; d++) {
    cum += imp.by_distance[d - 1] ?? 0;
    const mix = 0.5 * (d / maxD) + 0.5 * Math.sqrt(cum / total);
    radii.push(maxD === 1 ? R * 0.8 : R * (0.14 + 0.86 * mix));
  }

  // Ring one: grouped by folder, each file given room by the size of what hangs from it.
  const ring1 = root.children.sort((a, b) => dirname(a.path).localeCompare(dirname(b.path)) || a.path.localeCompare(b.path));
  const weight = ring1.reduce((acc, n) => acc + Math.sqrt(n.size), 0) || 1;
  let theta = -Math.PI / 2;
  for (const n of ring1) {
    const span = (2 * Math.PI * Math.sqrt(n.size)) / weight;
    n.a = theta + span / 2;
    theta += span;
  }
  spread(ring1, radii[1]);
  // Further rings: near the file they are reached through, pushed apart so dots do not overlap.
  for (let d = 2; d <= maxD; d++) {
    const ring = nodes.filter((n) => n.d === d);
    for (const n of ring) n.a = n.parent!.a;
    ring.sort((a, b) => a.a - b.a || a.path.localeCompare(b.path));
    spread(ring, radii[d]);
  }
  for (const n of nodes) {
    const r = radii[n.d];
    const count = imp.by_distance[n.d - 1] || 1;
    n.dot = Math.max(1.5, Math.min(4.2, ((2 * Math.PI * r) / count) * 0.34));
    n.x = Math.cos(n.a) * r;
    n.y = Math.sin(n.a) * r;
  }
  return { root, nodes, radii };
}

/** Circular one-dimensional overlap removal that keeps the order and the mean position. */
function spread(ring: RNode[], r: number) {
  const n = ring.length;
  if (n < 2) return;
  const sep = Math.min(9 / Math.max(r, 1), (2 * Math.PI) / n);
  const want = ring.map((x) => x.a);
  const pos = [...want];
  for (let i = 1; i < n; i++) pos[i] = Math.max(pos[i], pos[i - 1] + sep);
  const span = pos[n - 1] - pos[0];
  const room = 2 * Math.PI - sep;
  if (span > room) for (let i = 1; i < n; i++) pos[i] = pos[0] + ((pos[i] - pos[0]) * room) / span;
  const shift = pos.reduce((acc, p, i) => acc + (p - want[i]), 0) / n;
  ring.forEach((x, i) => (x.a = pos[i] - shift));
}

function rings(frame: HTMLElement, tip: HTMLElement, imp: Impact, onSelect: (n: RNode | null) => void, selected: () => number | null) {
  frame.querySelector("svg")?.remove();
  const W = frame.clientWidth;
  const H = frame.clientHeight;
  if (W < 100 || H < 100) return;
  const R = Math.min(W, H) / 2 - 46;
  const cx = W / 2;
  const cy = H / 2 + 6;
  const { root, nodes, radii } = layout(imp, R);
  const svg = s("svg", { class: "fill chart impact", viewBox: `0 0 ${W} ${H}`, "aria-hidden": "true" });
  const g = s("g", { transform: `translate(${cx},${cy})` });
  svg.append(g);

  // Range rings, each named where its files leave the widest gap.
  const ringLabels: SVGElement[] = [];
  radii.slice(1).forEach((r, i) => {
    g.append(s("circle", { r, fill: "none", stroke: "rgba(28,26,22,0.32)", "stroke-width": 0.8, "stroke-dasharray": i % 2 ? "2 4" : null }));
    const angles = nodes.filter((n) => n.d === i + 1).map((n) => ((n.a % (2 * Math.PI)) + 2 * Math.PI) % (2 * Math.PI)).sort((a, b) => a - b);
    let at = -Math.PI / 2;
    if (angles.length) {
      let gap = -1;
      angles.forEach((a, k) => {
        const next = k + 1 < angles.length ? angles[k + 1] : angles[0] + 2 * Math.PI;
        if (next - a > gap) [gap, at] = [next - a, (a + next) / 2];
      });
    }
    const n = imp.by_distance[i] ?? 0;
    ringLabels.push(
      s(
        "text",
        { x: Math.cos(at) * r, y: Math.sin(at) * r + 4, "text-anchor": "middle", "font-size": 11.5, "font-style": "italic", fill: "#474137", stroke: "#f2ecdf", "stroke-width": 4, "paint-order": "stroke" },
        `${i + 1} ${i ? "steps" : "step"} \u00b7 ${plural(n, "file")}`,
      ),
    );
  });
  // Bearing ticks, as on a compass rose.
  for (let k = 0; k < 36; k++) {
    const a = (k * Math.PI) / 18;
    const r0 = R + 8;
    const r1 = R + (k % 9 === 0 ? 18 : 13);
    g.append(s("line", { x1: Math.cos(a) * r0, y1: Math.sin(a) * r0, x2: Math.cos(a) * r1, y2: Math.sin(a) * r1, stroke: "rgba(28,26,22,0.45)", "stroke-width": 0.8 }));
  }

  const edges = s("g", { fill: "none" });
  const dots = s("g", {});
  const labels = s("g", {});
  const edgeOf = new Map<number, SVGPathElement>();
  const dotOf = new Map<number, SVGCircleElement>();
  for (const n of nodes) {
    const p = n.parent!;
    let d: string;
    if (p === root) d = `M0,0 L${n.x.toFixed(1)},${n.y.toFixed(1)}`;
    else {
      const rm = (radii[p.d] + radii[n.d]) / 2;
      d = `M${p.x.toFixed(1)},${p.y.toFixed(1)} C${(Math.cos(p.a) * rm).toFixed(1)},${(Math.sin(p.a) * rm).toFixed(1)} ${(Math.cos(n.a) * rm).toFixed(1)},${(Math.sin(n.a) * rm).toFixed(1)} ${n.x.toFixed(1)},${n.y.toFixed(1)}`;
    }
    const e = s("path", { d, class: "e", stroke: p === root ? "rgba(28,26,22,0.16)" : "rgba(28,26,22,0.3)", "stroke-width": 0.8 });
    edges.append(e);
    edgeOf.set(n.id, e);
  }
  for (const n of [...nodes].sort((a, b) => a.d - b.d)) {
    const c = s("circle", { cx: n.x, cy: n.y, r: n.dot, class: "n", fill: n.test ? "#f2ecdf" : "#1c1a16", stroke: "#1c1a16", "stroke-width": n.test ? 1 : 0.5 });
    dots.append(c);
    dotOf.set(n.id, c);
  }
  // The changed file: a benchmark symbol.
  g.append(edges, dots);
  g.append(s("circle", { r: 9, fill: "#f2ecdf", stroke: "#1c1a16", "stroke-width": 1.4 }), s("circle", { r: 3.2, fill: "#1c1a16" }));
  const centreText = imp.symbol ? `${imp.symbol}()` : basename(imp.target.path);
  g.append(s("text", { x: 0, y: 26, "text-anchor": "middle", "font-size": 12.5, class: "mono", fill: "#1c1a16", stroke: "#f2ecdf", "stroke-width": 4, "paint-order": "stroke" }, centreText));

  // Labels: every file when few, otherwise the ones most of the reach passes through.
  const boxes: [number, number, number, number][] = [[-centreText.length * 4, 14, centreText.length * 8, 16]];
  const want = nodes.length <= 40 ? nodes : [...nodes].sort((a, b) => b.size - a.size || a.d - b.d).slice(0, 18);
  for (const n of want) {
    const text = shortName(n.path);
    const tw = text.length * 6.4;
    const right = Math.cos(n.a) >= 0;
    const lx = n.x + Math.cos(n.a) * (n.dot + 5);
    const ly = n.y + Math.sin(n.a) * (n.dot + 5) + 4;
    const bx = right ? lx : lx - tw;
    if (boxes.some((b) => bx < b[0] + b[2] && bx + tw > b[0] && ly - 10 < b[1] + b[3] && ly + 2 > b[1])) continue;
    boxes.push([bx, ly - 10, tw, 13]);
    labels.append(s("text", { x: lx, y: ly, "text-anchor": right ? "start" : "end", "font-size": 11, class: "mono", fill: "#1c1a16", stroke: "#f2ecdf", "stroke-width": 3.2, "paint-order": "stroke" }, text));
  }
  g.append(labels, ...ringLabels);
  frame.prepend(svg);

  const chainOf = (n: RNode) => {
    const ids = new Set<number>();
    for (let c: RNode | null = n; c && c !== root; c = c.parent) ids.add(c.id);
    return ids;
  };
  const light = (n: RNode | null) => {
    svg.classList.toggle("focus", !!n);
    const ids = n ? chainOf(n) : new Set<number>();
    for (const [id, e] of edgeOf) e.classList.toggle("on", ids.has(id));
    for (const [id, c] of dotOf) c.classList.toggle("on", ids.has(id));
  };
  const byDot = new Map<SVGCircleElement, RNode>();
  for (const n of nodes) byDot.set(dotOf.get(n.id)!, n);
  dots.addEventListener("pointerover", (e) => {
    const n = byDot.get(e.target as SVGCircleElement);
    if (!n) return;
    light(n);
    tip.replaceChildren(
      ...kids(
      h("div", { class: "path" }, n.path),
      h("div", { class: "facts" }, `${plural(n.d, "step")} away${n.parent && n.parent !== root ? `, through ${basename(n.parent.path)}` : ", imports it directly"}${n.test ? " \u00b7 test" : ""}`),
      n.size > 1 ? h("div", { class: "facts" }, `${plural(n.size - 1, "file")} reached through it`) : null,
      ),
    );
    tip.hidden = false;
    const px = cx + n.x;
    tip.style.left = `${px + 330 > W ? Math.max(6, px - 340) : px + 14}px`;
    tip.style.top = `${Math.min(H - 80, cy + n.y + 12)}px`;
  });
  dots.addEventListener("pointerout", () => {
    tip.hidden = true;
    const cur = selected();
    light(cur != null ? (nodes.find((x) => x.id === cur) ?? null) : null);
  });
  dots.addEventListener("click", (e) => {
    const n = byDot.get(e.target as SVGCircleElement);
    if (!n) return;
    onSelect(n);
    light(n);
  });
  svg.addEventListener("click", (e) => {
    if (!(e.target instanceof SVGCircleElement)) {
      onSelect(null);
      light(null);
    }
  });
  const cur = selected();
  if (cur != null) light(nodes.find((x) => x.id === cur) ?? null);
}
