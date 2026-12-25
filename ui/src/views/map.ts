// Plate I: the architecture map. Folders are nested territories (circle packing, area ~ code
// lines), files are settlements, and the lines between territories are their imports.

import { hierarchy, pack, type HierarchyCircularNode } from "d3-hierarchy";
import { api, type FileEdge, type FileNode, type Overview } from "../api";
import { date, factsTable, fmt, fontsReady, h, kids, LANG_NAMES, plural, s, SOFT_CYCLE, type View, wrapPath } from "../dom";
import { fitCanvas, PanZoom } from "../panzoom";

interface TNode {
  name: string;
  path: string;
  children: TNode[];
  file?: FileNode;
}
type C = HierarchyCircularNode<TNode>;

const INK = "28, 26, 22";
const OXIDE = "#a2381f";
const PAPER = "#f2ecdf";
const S = 1000;

function buildTree(files: FileNode[]): TNode {
  const root: TNode = { name: "", path: "", children: [] };
  const dirs = new Map<string, TNode>([["", root]]);
  for (const f of files) {
    const parts = f.path.split("/");
    let cur = root;
    let p = "";
    for (let i = 0; i < parts.length - 1; i++) {
      p = p ? `${p}/${parts[i]}` : parts[i];
      let d = dirs.get(p);
      if (!d) {
        d = { name: parts[i], path: p, children: [] };
        dirs.set(p, d);
        cur.children.push(d);
      }
      cur = d;
    }
    cur.children.push({ name: parts[parts.length - 1], path: f.path, children: [], file: f });
  }
  // A folder that only holds one folder is drawn as one territory: `packages/core`.
  const collapse = (n: TNode): TNode => {
    let x = n;
    while (!x.file && x !== root && x.children.length === 1 && !x.children[0].file) {
      const only = x.children[0];
      x = { name: `${x.name}/${only.name}`, path: only.path, children: only.children };
    }
    x.children = x.children.map(collapse);
    return x;
  };
  collapse(root);
  return root;
}

/** Territories for the import routes: top folders, splitting the largest until there are enough. */
function territories(root: C): C[] {
  let list = (root.children ?? []).filter((c) => c.children);
  for (let guard = 0; guard < 40 && list.length < 9; guard++) {
    const splittable = list.filter((c) => (c.children ?? []).some((g) => g.children)).sort((a, b) => (b.value ?? 0) - (a.value ?? 0));
    const big = splittable[0];
    if (!big) break;
    const folders = (big.children ?? []).filter((g) => g.children);
    list = list.filter((c) => c !== big).concat(folders);
  }
  return list;
}

export async function mapView(ov: Overview, params: URLSearchParams): Promise<View> {
  const [graph] = await Promise.all([api.files(), fontsReady()]);
  const files = graph.nodes;
  const plate = h("section", { class: "plate", "aria-labelledby": "plate-h" });
  const margin = h("aside", { class: "margin", "aria-label": "Legend and details" });

  plate.append(
    h(
      "div",
      { class: "plate-title" },
      h(
        "div",
        {},
        h("h1", { id: "plate-h" }, h("span", { class: "num" }, "PLATE I"), "Architecture"),
        h(
          "p",
          { class: "lede" },
          "Folders are territories sized by code; files are the settlements inside them. Lines between territories are imports, heavier where there are more. Red marks files caught in an import cycle.",
        ),
      ),
    ),
  );

  if (files.length === 0) {
    plate.append(h("p", { class: "empty" }, "This index has no source files."));
    return { plate, margin };
  }

  const tree = buildTree(files);
  const root = pack<TNode>()
    .size([S, S])
    .padding((n) => (n.depth === 0 ? 16 : n.height > 1 ? 8 : 2.5))(
    hierarchy<TNode>(tree, (n) => (n.children.length ? n.children : null))
      .sum((n) => (n.file ? Math.max(8, n.file.code_lines) : 0))
      .sort((a, b) => (b.value ?? 0) - (a.value ?? 0)),
  );
  const nodes = root.descendants();
  const folders = nodes.filter((n) => n.children);
  const leaves = nodes.filter((n) => n.data.file) as C[];
  const leafById = new Map<number, C>(leaves.map((l) => [l.data.file!.id, l]));
  const terr = territories(root);
  const terrOf = new Map<C, C>();
  for (const t of terr) for (const d of t.descendants()) terrOf.set(d, t);

  // Routes between territories, from runtime imports only.
  const routes = new Map<string, { a: C; b: C; n: number }>();
  const outEdges = new Map<number, FileEdge[]>();
  const inEdges = new Map<number, FileEdge[]>();
  for (const e of graph.edges) {
    (outEdges.get(e.s) ?? outEdges.set(e.s, []).get(e.s)!).push(e);
    (inEdges.get(e.t) ?? inEdges.set(e.t, []).get(e.t)!).push(e);
    if (e.type_only) continue;
    const ls = leafById.get(e.s);
    const lt = leafById.get(e.t);
    if (!ls || !lt) continue;
    const a = terrOf.get(ls);
    const b = terrOf.get(lt);
    if (!a || !b || a === b) continue;
    const key = `${a.data.path}\u0000${b.data.path}`;
    const r = routes.get(key) ?? routes.set(key, { a, b, n: 0 }).get(key)!;
    r.n += 1;
  }
  const routeList = [...routes.values()].sort((x, y) => x.n - y.n);
  const maxRoute = Math.max(1, ...routeList.map((r) => r.n));
  const cycleEdges = graph.edges.filter((e) => e.cycle);

  const frame = h("div", {
    class: "neatline",
    tabindex: "0",
    role: "application",
    "aria-roledescription": "map",
    "aria-label": `Architecture map of ${ov.repo_name}: ${files.length} files in ${folders.length} folders. Arrow keys pan, plus and minus zoom, 0 resets, Enter opens the selected file.`,
  });
  const canvas = h("canvas", {});
  const tip = h("div", { class: "tooltip", hidden: true });
  const note = h("div", { class: "map-note" });
  const controls = h(
    "div",
    { class: "map-controls" },
    h("button", { type: "button", "aria-label": "Zoom in", title: "Zoom in (+)", onclick: () => zoomBy(1.6) }, "+"),
    h("button", { type: "button", "aria-label": "Zoom out", title: "Zoom out (-)", onclick: () => zoomBy(1 / 1.6) }, "\u2212"),
    h("button", { type: "button", "aria-label": "Show the whole map", title: "Whole map (0)", onclick: () => reset(true) }, "\u25cb"),
  );
  frame.append(canvas, tip, note, controls);
  plate.append(frame);

  const resize = fitCanvas(canvas);
  let hover: C | null = null;
  let selected: C | null = null;
  let raf = 0;
  const pz = new PanZoom(frame, () => schedule());

  function schedule() {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(draw);
  }

  function reset(animate = false) {
    const t = pz.frame({ x0: 0, y0: 0, x1: S, y1: S }, canvas.clientWidth, canvas.clientHeight, 18);
    if (animate) pz.animateTo(t);
    else pz.set(t);
  }

  function zoomBy(f: number) {
    pz.zoomAt(canvas.clientWidth / 2, canvas.clientHeight / 2, f);
  }

  function zoomTo(n: C) {
    const pad = n.r * 0.12;
    pz.animateTo(pz.frame({ x0: n.x - n.r - pad, y0: n.y - n.r - pad, x1: n.x + n.r + pad, y1: n.y + n.r + pad }, canvas.clientWidth, canvas.clientHeight, 16));
  }

  function draw() {
    const { w, h: hh, ctx } = resize();
    ctx.clearRect(0, 0, w, hh);
    const k = pz.k;
    const sx = (x: number) => x * k + pz.x;
    const sy = (y: number) => y * k + pz.y;
    const visible = (n: C, m = 0) => sx(n.x) + n.r * k > -m && sx(n.x) - n.r * k < w + m && sy(n.y) + n.r * k > -m && sy(n.y) - n.r * k < hh + m;

    // Territories: nested rings, the paper darkening slightly with each level like hypsometric tints.
    for (const n of folders) {
      if (!visible(n)) continue;
      const r = n.r * k;
      if (r < 1.5) continue;
      ctx.beginPath();
      ctx.arc(sx(n.x), sy(n.y), r, 0, Math.PI * 2);
      ctx.fillStyle = `rgba(${INK}, ${n.depth === 0 ? 0.012 : 0.026})`;
      ctx.fill();
      const a = n.depth === 0 ? 0.75 : n.depth === 1 ? 0.6 : n.depth === 2 ? 0.4 : 0.26;
      ctx.strokeStyle = n === hover ? `rgba(${INK}, 0.95)` : `rgba(${INK}, ${a})`;
      ctx.lineWidth = n.depth <= 1 ? 1.25 : n.depth === 2 ? 1 : 0.8;
      ctx.stroke();
      if (n.depth === 0) {
        // The coastline gets a second, fainter ring.
        ctx.beginPath();
        ctx.arc(sx(n.x), sy(n.y), r + 5, 0, Math.PI * 2);
        ctx.strokeStyle = `rgba(${INK}, 0.22)`;
        ctx.lineWidth = 0.8;
        ctx.stroke();
      }
    }

    // Import routes between territories.
    const focusT = hover && !hover.data.file ? terrOf.get(hover) ?? null : null;
    for (const r of routeList) {
      const x1 = sx(r.a.x);
      const y1 = sy(r.a.y);
      const x2 = sx(r.b.x);
      const y2 = sy(r.b.y);
      const dx = x2 - x1;
      const dy = y2 - y1;
      const len = Math.hypot(dx, dy);
      if (len < 4) continue;
      const bow = 0.16;
      const cx = (x1 + x2) / 2 - dy * bow;
      const cy = (y1 + y2) / 2 + dx * bow;
      const lit = focusT && (r.a === focusT || r.b === focusT);
      const weight = 0.5 + 3.2 * Math.sqrt(r.n / maxRoute);
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.quadraticCurveTo(cx, cy, x2, y2);
      ctx.strokeStyle = `rgba(${INK}, ${lit ? 0.62 : focusT ? 0.06 : 0.2})`;
      ctx.lineWidth = weight;
      ctx.stroke();
      // A small arrowhead two thirds along the route shows its direction.
      const t = 0.66;
      const px = (1 - t) * (1 - t) * x1 + 2 * (1 - t) * t * cx + t * t * x2;
      const py = (1 - t) * (1 - t) * y1 + 2 * (1 - t) * t * cy + t * t * y2;
      const tx = 2 * (1 - t) * (cx - x1) + 2 * t * (x2 - cx);
      const ty = 2 * (1 - t) * (cy - y1) + 2 * t * (y2 - cy);
      const tl = Math.hypot(tx, ty) || 1;
      const ux = tx / tl;
      const uy = ty / tl;
      const s = 3 + weight;
      ctx.beginPath();
      ctx.moveTo(px + ux * s, py + uy * s);
      ctx.lineTo(px - ux * s - uy * s * 0.7, py - uy * s + ux * s * 0.7);
      ctx.lineTo(px - ux * s + uy * s * 0.7, py - uy * s - ux * s * 0.7);
      ctx.closePath();
      ctx.fillStyle = `rgba(${INK}, ${lit ? 0.7 : focusT ? 0.08 : 0.32})`;
      ctx.fill();
    }

    // Import cycles at file level, always in oxide.
    ctx.strokeStyle = OXIDE;
    ctx.lineWidth = 1.2;
    ctx.globalAlpha = 0.85;
    ctx.beginPath();
    for (const e of cycleEdges) {
      const a = leafById.get(e.s);
      const b = leafById.get(e.t);
      if (!a || !b) continue;
      ctx.moveTo(sx(a.x), sy(a.y));
      ctx.lineTo(sx(b.x), sy(b.y));
    }
    ctx.stroke();
    ctx.globalAlpha = 1;

    // The selected file's own imports (solid) and importers (dashed).
    if (selected?.data.file) {
      const id = selected.data.file.id;
      const sxs = sx(selected.x);
      const sys = sy(selected.y);
      ctx.lineWidth = 1.1;
      for (const [list, dashed] of [
        [outEdges.get(id) ?? [], false],
        [inEdges.get(id) ?? [], true],
      ] as const) {
        ctx.setLineDash(dashed ? [4, 3] : []);
        ctx.strokeStyle = `rgba(${INK}, 0.85)`;
        ctx.beginPath();
        for (const e of list) {
          const o = leafById.get(dashed ? e.s : e.t);
          if (!o) continue;
          ctx.moveTo(sxs, sys);
          ctx.lineTo(sx(o.x), sy(o.y));
        }
        ctx.stroke();
      }
      ctx.setLineDash([]);
    }

    // Settlements.
    for (const n of leaves) {
      if (!visible(n, 4)) continue;
      const f = n.data.file!;
      const r = Math.max(1.3, n.r * k * 0.62);
      ctx.beginPath();
      ctx.arc(sx(n.x), sy(n.y), r, 0, Math.PI * 2);
      if (f.cycle != null) {
        ctx.fillStyle = OXIDE;
        ctx.fill();
      } else if (f.test) {
        ctx.fillStyle = PAPER;
        ctx.fill();
        ctx.strokeStyle = `rgba(${INK}, 0.8)`;
        ctx.lineWidth = 0.9;
        ctx.stroke();
      } else {
        ctx.fillStyle = `rgba(${INK}, 0.8)`;
        ctx.fill();
      }
      if (n === hover || n === selected) {
        ctx.beginPath();
        ctx.arc(sx(n.x), sy(n.y), r + 3.5, 0, Math.PI * 2);
        ctx.strokeStyle = `rgba(${INK}, 1)`;
        ctx.lineWidth = n === selected ? 2 : 1.2;
        ctx.stroke();
      }
    }

    // Labels last, with a paper halo as on printed maps.
    const placed: [number, number, number, number][] = [];
    const free = (x: number, y: number, ww: number, hh2: number) => {
      for (const p of placed) if (x < p[0] + p[2] && x + ww > p[0] && y < p[1] + p[3] && y + hh2 > p[1]) return false;
      placed.push([x, y, ww, hh2]);
      return true;
    };
    ctx.lineJoin = "round";
    const halo = (text: string, x: number, y: number, fill: string) => {
      ctx.strokeStyle = PAPER;
      ctx.lineWidth = 4;
      ctx.strokeText(text, x, y);
      ctx.fillStyle = fill;
      ctx.fillText(text, x, y);
    };
    ctx.textBaseline = "middle";
    const labelled = folders
      .filter((n) => n.depth > 0 && visible(n))
      .sort((a, b) => a.depth - b.depth || b.r - a.r);
    ctx.textAlign = "left";
    const SERIF = '"Source Serif 4", Georgia, serif';
    for (const n of labelled) {
      const r = n.r * k;
      const major = n.depth === 1 || terr.includes(n);
      if (r < (major ? 20 : 44)) continue;
      const text = major ? n.data.name.toUpperCase() : n.data.name;
      // The full style first, then a tighter one; a long name may sit on the rim, above the circle.
      const styles: [string, number, boolean][] = major
        ? [
            [`600 ${r > 140 ? 13 : 11.5}px ${SERIF}`, 2.5, true],
            [`600 10.5px ${SERIF}`, 1, true],
            [`600 10.5px ${SERIF}`, 1, false],
          ]
        : [
            [`italic ${r > 120 ? 14 : 12.5}px ${SERIF}`, 0, true],
            [`italic 11.5px ${SERIF}`, 0, true],
          ];
      for (const [font, spacing, inside] of styles) {
        ctx.font = font;
        ctx.letterSpacing = `${spacing}px`;
        const tw = ctx.measureText(text).width;
        if (inside && tw > r * 1.8) continue;
        const x = sx(n.x) - tw / 2;
        const y = inside ? sy(n.y) - r + (major ? 15 : 13) : sy(n.y) - r - 9;
        if (!free(x - 2, y - 8, tw + 4, 16)) continue;
        halo(text, x, y, major ? `rgba(${INK}, 0.95)` : `rgba(${INK}, 0.78)`);
        break;
      }
      ctx.letterSpacing = "0px";
    }
    ctx.font = '10.5px "IBM Plex Mono", Consolas, monospace';
    for (const n of leaves) {
      const r = n.r * k * 0.62;
      if (r < 6.5 || !visible(n)) continue;
      const text = n.data.name;
      const tw = ctx.measureText(text).width;
      const x = sx(n.x) + r + 4;
      const y = sy(n.y);
      if (!free(x - 1, y - 7, tw + 2, 14)) continue;
      halo(text, x, y, n.data.file!.cycle != null ? OXIDE : `rgba(${INK}, 0.85)`);
    }
    note.textContent = `${plural(files.length, "file")} \u00b7 ${plural(routeList.length, "route")} between ${terr.length} territories`;

    // Size key: the circle of a file with a round number of code lines, at the current zoom.
    const unit = leaves.length ? leaves[0].r / Math.sqrt(leaves[0].value || 1) : 0;
    const key = [100, 250, 500, 1000, 2500, 5000, 10000, 25000, 50000].find((v) => Math.sqrt(v) * unit * k * 0.62 >= 9) ?? 50000;
    const kr = Math.sqrt(key) * unit * k * 0.62;
    if (kr >= 3 && kr <= 60) {
      const kx = w - 22 - kr;
      const ky = hh - 20 - kr;
      ctx.beginPath();
      ctx.arc(kx, ky, kr, 0, Math.PI * 2);
      ctx.strokeStyle = `rgba(${INK}, 0.85)`;
      ctx.lineWidth = 1;
      ctx.stroke();
      ctx.font = `italic 12px ${SERIF}`;
      ctx.textAlign = "right";
      halo(`a file of ${fmt(key)} code lines`, kx - kr - 8, ky + 1, `rgba(${INK}, 0.85)`);
      ctx.textAlign = "left";
    }
  }

  function pick(mx: number, my: number): C | null {
    const [wx, wy] = pz.toWorld(mx, my);
    let best: C | null = null;
    for (const n of leaves) {
      const r = Math.max(n.r * 0.62, 3 / pz.k);
      const d = Math.hypot(wx - n.x, wy - n.y);
      if (d <= r + 2 / pz.k) {
        if (!best || n.r < best.r) best = n;
      }
    }
    if (best) return best;
    for (const n of folders) {
      if (n.depth === 0) continue;
      if (Math.hypot(wx - n.x, wy - n.y) <= n.r && (!best || n.depth > best.depth)) best = n;
    }
    return best;
  }

  function showTip(n: C | null, mx: number, my: number) {
    if (!n) {
      tip.hidden = true;
      return;
    }
    tip.replaceChildren();
    if (n.data.file) {
      const f = n.data.file;
      tip.append(
        ...kids(
          h("div", { class: "path" }, f.path),
          h(
            "div",
            { class: "facts" },
            `${fmt(f.code_lines)} code lines \u00b7 complexity ${fmt(f.complexity)} \u00b7 imports ${f.fan_out} \u00b7 imported by ${f.fan_in}${f.commits ? ` \u00b7 ${plural(f.commits, "commit")}` : ""}`,
          ),
          f.cycle != null ? h("div", { class: "facts oxide" }, "In an import cycle") : null,
        ),
      );
    } else {
      const fl = n.leaves().filter((l) => l.data.file);
      const cyc = fl.filter((l) => l.data.file!.cycle != null).length;
      tip.append(
        h("div", { class: "path" }, `${n.data.path}/`),
        h("div", { class: "facts" }, `${plural(fl.length, "file")} \u00b7 ${fmt(n.value ?? 0)} code lines${cyc ? ` \u00b7 ${cyc} in cycles` : ""}`),
      );
    }
    tip.hidden = false;
    const fw = frame.clientWidth;
    const left = mx + 16 + 360 > fw ? mx - 16 - Math.min(360, tip.offsetWidth) : mx + 16;
    tip.style.left = `${Math.max(4, left)}px`;
    tip.style.top = `${my + 14}px`;
  }

  const selBox = h("section", { "aria-live": "polite" });

  function select(n: C | null) {
    selected = n && n.data.file ? n : null;
    selBox.replaceChildren();
    if (selected) {
      const f = selected.data.file!;
      selBox.append(
        h("h2", {}, "Selected file"),
        h("p", { class: "mono", style: "margin:0 0 8px" }, wrapPath(f.path)),
        factsTable([
          ["Language", LANG_NAMES[f.lang] ?? f.lang],
          ["Code lines", f.code_lines],
          ["Complexity (sum)", f.complexity],
          ["Imports / imported by", `${f.fan_out} / ${f.fan_in}`],
          ["Commits", f.commits],
          ["Cycle", f.cycle != null ? h("span", { class: "oxide" }, "runtime cycle") : f.cycle_all != null ? SOFT_CYCLE : "none"],
        ]),
        h(
          "p",
          { style: "margin:10px 0 0;display:flex;gap:14px" },
          h("a", { href: `#/file/${f.id}` }, "Survey of this file"),
          h("a", { href: `#/impact/${f.id}` }, "Change impact"),
        ),
      );
      // Files are selected on the map, so bring the box, last in the margin, into view. Only the
      // margin scrolls (it is its own scroll box on wide screens); the page stays where it is.
      requestAnimationFrame(() => margin.scrollTo({ top: margin.scrollHeight }));
    }
    schedule();
  }

  canvas.addEventListener("pointermove", (e) => {
    const r = canvas.getBoundingClientRect();
    const n = pick(e.clientX - r.left, e.clientY - r.top);
    if (n !== hover) {
      hover = n;
      schedule();
    }
    canvas.style.cursor = n ? "pointer" : "";
    showTip(n, e.clientX - r.left, e.clientY - r.top);
  });
  canvas.addEventListener("pointerleave", () => {
    hover = null;
    tip.hidden = true;
    schedule();
  });
  canvas.addEventListener("click", (e) => {
    if (pz.dragged) return;
    const r = canvas.getBoundingClientRect();
    const n = pick(e.clientX - r.left, e.clientY - r.top);
    if (!n) return select(null);
    if (n.data.file) select(n);
    else zoomTo(n);
  });
  canvas.addEventListener("dblclick", (e) => {
    const r = canvas.getBoundingClientRect();
    const n = pick(e.clientX - r.left, e.clientY - r.top);
    if (n?.data.file) location.hash = `#/file/${n.data.file.id}`;
  });
  frame.addEventListener("keydown", (e) => {
    const step = 60;
    const keys: Record<string, () => void> = {
      ArrowLeft: () => pz.pan(step, 0),
      ArrowRight: () => pz.pan(-step, 0),
      ArrowUp: () => pz.pan(0, step),
      ArrowDown: () => pz.pan(0, -step),
      "+": () => zoomBy(1.4),
      "=": () => zoomBy(1.4),
      "-": () => zoomBy(1 / 1.4),
      "0": () => reset(true),
      Escape: () => select(null),
      Enter: () => {
        if (selected?.data.file) location.hash = `#/file/${selected.data.file.id}`;
      },
    };
    const fn = keys[e.key];
    if (fn) {
      e.preventDefault();
      fn();
    }
  });

  const ro = new ResizeObserver(() => schedule());
  ro.observe(frame);

  // Margin: legend, survey facts, territories.
  const glyph = (...shapes: SVGElement[]) => s("svg", { width: 26, height: 18, viewBox: "0 0 26 18", "aria-hidden": "true" }, ...shapes);
  margin.append(
    h(
      "section",
      {},
      h("h2", {}, "Legend"),
      h(
        "div",
        { class: "legend" },
        glyph(s("circle", { cx: 13, cy: 9, r: 8, fill: `rgba(${INK},0.03)`, stroke: `rgba(${INK},0.6)`, "stroke-width": 1.2 })),
        h("span", {}, "Folder (territory), area by code lines"),
        glyph(s("circle", { cx: 9, cy: 9, r: 5, fill: `rgba(${INK},0.8)` }), s("circle", { cx: 20, cy: 9, r: 2.5, fill: `rgba(${INK},0.8)` })),
        h("span", {}, "File, sized by code lines"),
        glyph(s("circle", { cx: 13, cy: 9, r: 4.5, fill: PAPER, stroke: `rgba(${INK},0.8)` })),
        h("span", {}, "Test file"),
        glyph(s("circle", { cx: 13, cy: 9, r: 4.5, fill: OXIDE })),
        h("span", {}, "File in a runtime import cycle"),
        glyph(s("path", { d: "M2 13 Q13 2 24 13", fill: "none", stroke: `rgba(${INK},0.45)`, "stroke-width": 2.4 })),
        h("span", {}, "Imports between territories"),
      ),
    ),
    h(
      "section",
      {},
      h("h2", {}, "This survey"),
      factsTable([
        ["Files", ov.files],
        ["Code lines", ov.code_lines],
        ["Languages", ov.languages.map((l) => LANG_NAMES[l.lang] ?? l.lang).join(", ")],
        ["Imports to files", ov.imports.file],
        ["External / unresolved", `${fmt(ov.imports.external)} / ${fmt(ov.imports.unresolved)}`],
        ["Runtime cycles", h("span", { class: ov.runtime_cycles ? "oxide" : "" }, `${ov.runtime_cycles} (${ov.files_in_runtime_cycles} files)`)],
        ["Dead-code candidates", ov.dead_candidates],
        ...(ov.git
          ? ([
              ["Commits", `${fmt(ov.git.commits)}${ov.git.shallow ? " (shallow)" : ""}`],
              ["History", `${date(ov.git.first_ts)} \u2013 ${date(ov.git.last_ts)}`],
            ] as [string, string][])
          : []),
      ]),
    ),
    h(
      "section",
      {},
      h("h2", {}, "Territories"),
      h(
        "ul",
        { class: "list" },
        [...terr]
          .sort((a, b) => (b.value ?? 0) - (a.value ?? 0))
          .map((t) =>
            h(
              "li",
              {},
              h("button", { type: "button", class: "p", onclick: () => zoomTo(t) }, `${t.data.path}/`),
              h("span", { class: "n" }, `${t.leaves().filter((l) => l.data.file).length} files`),
            ),
          ),
      ),
    ),
    selBox,
  );

  requestAnimationFrame(() => {
    reset(false);
    const focus = Number(params.get("file"));
    const leaf = focus ? leafById.get(focus) : undefined;
    if (leaf) {
      select(leaf);
      const parent = leaf.parent ?? root;
      zoomTo(parent);
    }
  });

  return {
    plate,
    margin,
    dispose: () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      pz.dispose();
    },
  };
}
