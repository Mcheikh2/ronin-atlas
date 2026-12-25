// Plate IV: hotspots. Change frequency against complexity, on log scales, with the files that are
// high on both marked in oxide (after Tornhill's hotspot analysis).

import { api, type Hotspots, type Overview } from "../api";
import { basename, dirname, fmt, h, plural, s, type View, wrapPath } from "../dom";

const TOP = 10;

export async function hotspotsView(ov: Overview): Promise<View> {
  const hs = await api.hotspots(600);
  const plate = h("section", { class: "plate", "aria-labelledby": "plate-h" });
  const margin = h("aside", { class: "margin", "aria-label": "Ranked hotspots" });
  plate.append(
    h(
      "div",
      { class: "plate-title" },
      h(
        "div",
        {},
        h("h1", { id: "plate-h" }, h("span", { class: "num" }, "PLATE IV"), "Hotspots"),
        h(
          "p",
          { class: "lede" },
          hs.has_history
            ? `Code that is both complicated and often changed is where defects and slow work collect. Across: commits that touched the file${ov.git?.shallow ? " (in the history that was cloned)" : ""}. Up: complexity, the sum of its functions' cyclomatic complexity. The ${TOP} highest products are in red.`
            : "There is no git history in this index, so files are ranked by complexity alone. Index a git repository to weigh complexity by change frequency.",
        ),
      ),
    ),
  );
  if (!hs.files.length) {
    plate.append(h("p", { class: "empty" }, "No source files to rank."));
    return { plate, margin };
  }
  const frame = h("div", { class: "neatline", role: "img", "aria-label": `Scatter of ${hs.files.length} files by commits and complexity. The ranked table lists the same files.` });
  const tip = h("div", { class: "tooltip", hidden: true });
  frame.append(tip);
  plate.append(frame);
  const draw = () => scatter(frame, tip, hs);
  const ro = new ResizeObserver(() => draw());
  ro.observe(frame);

  margin.append(
    h(
      "section",
      {},
      h("h2", {}, hs.has_history ? "Ranked by complexity \u00d7 commits" : "Ranked by complexity"),
      h(
        "table",
        { class: "ledger" },
        h("thead", {}, h("tr", {}, h("th", {}, "#"), h("th", {}, "File"), h("th", { class: "r" }, "Cx"), hs.has_history ? h("th", { class: "r" }, "Commits") : null)),
        h(
          "tbody",
          {},
          hs.files.slice(0, 30).map((f, i) =>
            h(
              "tr",
              {},
              h("td", { class: `num${i < TOP ? " oxide" : ""}`, style: "text-align:left" }, i + 1),
              h(
                "td",
                {},
                h("a", { href: `#/file/${f.id}`, class: "mono", style: "font-size:12.5px" }, basename(f.path)),
                h("div", { class: "faint", style: "font-size:11.5px;line-height:1.3" }, wrapPath(dirname(f.path) || "(root)")),
              ),
              h("td", { class: "num" }, fmt(f.complexity)),
              hs.has_history ? h("td", { class: "num" }, fmt(f.commits)) : null,
            ),
          ),
        ),
      ),
    ),
    h("p", { class: "note" }, `Test files are left out. ${plural(hs.files.length, "file")} plotted; complexity counts decision points (if, loops, cases, catch, && and ||) plus one per function.`),
  );
  return { plate, margin, dispose: () => ro.disconnect() };
}

function ticks(max: number): number[] {
  const out = [0];
  for (let p = 1; p <= max * 1.0001; p *= 10) for (const m of [1, 2, 5]) if (p * m <= max * 1.0001) out.push(p * m);
  return out;
}

function scatter(frame: HTMLElement, tip: HTMLElement, hs: Hotspots) {
  frame.querySelector("svg")?.remove();
  const W = frame.clientWidth;
  const H = frame.clientHeight;
  if (W < 50 || H < 50) return;
  const pad = { l: 64, r: 30, t: 26, b: 50 };
  const maxX = Math.max(1, ...hs.files.map((f) => (hs.has_history ? f.commits : f.code_lines)));
  const maxY = Math.max(1, ...hs.files.map((f) => f.complexity));
  const lx = (v: number) => pad.l + (Math.log1p(v) / Math.log1p(maxX)) * (W - pad.l - pad.r);
  const ly = (v: number) => H - pad.b - (Math.log1p(v) / Math.log1p(maxY)) * (H - pad.t - pad.b);
  const svg = s("svg", { class: "fill chart", viewBox: `0 0 ${W} ${H}`, "aria-hidden": "true" });
  const defs = s("defs", {});
  const hatch = s("pattern", { id: "hatch", width: 7, height: 7, patternUnits: "userSpaceOnUse", patternTransform: "rotate(45)" });
  hatch.append(s("line", { x1: 0, y1: 0, x2: 0, y2: 7, stroke: "rgba(162,56,31,0.22)", "stroke-width": 1 }));
  defs.append(hatch);
  svg.append(defs);

  // The hotspot corner: above the 80th percentile on both axes.
  const q = (vals: number[], p: number) => {
    const v = [...vals].sort((a, b) => a - b);
    return v[Math.min(v.length - 1, Math.floor(p * v.length))] ?? 0;
  };
  const xs = hs.files.map((f) => (hs.has_history ? f.commits : f.code_lines));
  const qx = q(xs, 0.8);
  const qy = q(hs.files.map((f) => f.complexity), 0.8);
  svg.append(s("rect", { x: lx(qx), y: pad.t, width: W - pad.r - lx(qx), height: ly(qy) - pad.t, fill: "url(#hatch)" }));
  svg.append(s("text", { x: lx(qx) + 8, y: pad.t + 17, "font-size": 13, "font-style": "italic", fill: "#a2381f", "letter-spacing": "0.12em" }, "hotspots: top fifth on both axes"));

  const grid = s("g", { class: "grid" });
  for (const t of ticks(maxX)) {
    grid.append(s("line", { x1: lx(t), x2: lx(t), y1: pad.t, y2: H - pad.b }));
    svg.append(s("text", { x: lx(t), y: H - pad.b + 16, "text-anchor": "middle", "font-size": 11, class: "mono" }, fmt(t)));
  }
  for (const t of ticks(maxY)) {
    grid.append(s("line", { x1: pad.l, x2: W - pad.r, y1: ly(t), y2: ly(t) }));
    svg.append(s("text", { x: pad.l - 8, y: ly(t) + 4, "text-anchor": "end", "font-size": 11, class: "mono" }, fmt(t)));
  }
  svg.prepend(grid);
  svg.append(s("line", { x1: pad.l, x2: W - pad.r, y1: H - pad.b, y2: H - pad.b, stroke: "#1c1a16" }));
  svg.append(s("line", { x1: pad.l, x2: pad.l, y1: pad.t, y2: H - pad.b, stroke: "#1c1a16" }));
  svg.append(s("text", { x: (W + pad.l) / 2, y: H - 12, "text-anchor": "middle", "font-size": 12.5 }, hs.has_history ? "commits touching the file (log scale)" : "code lines (log scale)"));
  svg.append(s("text", { x: 16, y: (H - pad.b + pad.t) / 2, "text-anchor": "middle", "font-size": 12.5, transform: `rotate(-90 16 ${(H - pad.b + pad.t) / 2})` }, "complexity (log scale)"));

  const top = new Set(hs.files.slice(0, TOP).map((f) => f.id));
  const pts = s("g", {});
  const labels = s("g", {});
  // Draw the ordinary files first and the red ones on top.
  const ordered = [...hs.files].sort((a, b) => Number(top.has(a.id)) - Number(top.has(b.id)));
  const placed: [number, number, number, number][] = [];
  const hotDots: { x: number; y: number; r: number; text: string }[] = [];
  for (const f of ordered) {
    const x = lx(hs.has_history ? f.commits : f.code_lines);
    const y = ly(f.complexity);
    const r = Math.min(11, 1.8 + Math.sqrt(f.code_lines) / 7);
    const hot = top.has(f.id);
    const c = s("circle", { cx: x, cy: y, r, fill: hot ? "#a2381f" : "rgba(242,236,223,0.6)", stroke: hot ? "#7c2914" : "rgba(28,26,22,0.6)", "stroke-width": hot ? 1 : 0.8, style: "cursor:pointer" });
    c.addEventListener("mouseenter", () => {
      tip.replaceChildren(h("div", { class: "path" }, f.path), h("div", { class: "facts" }, `complexity ${fmt(f.complexity)} \u00b7 ${plural(f.commits, "commit")} \u00b7 ${fmt(f.code_lines)} code lines \u00b7 ${plural(f.authors, "author")}`));
      tip.hidden = false;
      tip.style.left = `${Math.min(x + 14, W - 300)}px`;
      tip.style.top = `${y + 12}px`;
      c.setAttribute("stroke-width", "2");
    });
    c.addEventListener("mouseleave", () => {
      tip.hidden = true;
      c.setAttribute("stroke-width", hot ? "1" : "0.8");
    });
    c.addEventListener("click", () => (location.hash = `#/file/${f.id}`));
    pts.append(c);
    if (hot) hotDots.push({ x, y, r, text: basename(f.path) });
  }
  // Labels for the red files: beside the dot when there is room, otherwise moved down with a leader.
  hotDots.sort((a, b) => a.y - b.y);
  for (const d of hotDots) {
    const tw = d.text.length * 6.6;
    const left = d.x + d.r + 6 + tw > W - pad.r;
    const tx = left ? d.x - d.r - 6 - tw : d.x + d.r + 6;
    let ty = d.y + 4;
    const hits = (y: number) => placed.some((p) => tx < p[0] + p[2] && tx + tw > p[0] && y - 10 < p[1] + p[3] && y + 2 > p[1]);
    for (let tries = 0; tries < 8 && hits(ty); tries++) ty += 13;
    placed.push([tx, ty - 10, tw, 12]);
    if (Math.abs(ty - (d.y + 4)) > 6) {
      const lx2 = left ? tx + tw + 2 : tx - 2;
      labels.append(s("path", { d: `M${d.x},${d.y} L${lx2},${ty - 4}`, stroke: "#7c2914", "stroke-width": 0.7, fill: "none" }));
    }
    labels.append(s("text", { x: tx, y: ty, "font-size": 11, class: "mono", fill: "#7c2914", stroke: "#f2ecdf", "stroke-width": 3.5, "paint-order": "stroke", "stroke-linejoin": "round" }, d.text));
  }
  svg.append(pts, labels);
  frame.prepend(svg);
}
