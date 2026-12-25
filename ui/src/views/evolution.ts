// Plate V: evolution. Commits per month or week; the lines changed in each top folder, stacked as
// strata; and when today's files were first touched, as a growth curve. Arrow keys move a cursor.

import { api, type Overview, type Timeline } from "../api";
import { date, factsTable, fmt, h, kids, MONTHS, monthLabel, plural, s, type View, wrapPath } from "../dom";

type Bucket = "month" | "week";

interface Col {
  key: number;
  label: string;
  commits: number;
  authors: number;
  added: number;
  deleted: number;
  touched: number;
  first: number;
  churn: number[];
}

interface Chart {
  show: (i: number) => void;
  at: (clientX: number) => number;
}

const DAY_MS = 86_400_000;
// Ink tones for the strata, darkest at the bottom: colour is kept for cycles and hotspots.
const TONES = [0.8, 0.6, 0.45, 0.34, 0.25, 0.18, 0.12, 0.07];

function keyOfLabel(label: string, bucket: Bucket): number {
  const [y, m, d] = label.split("-").map(Number);
  return Date.UTC(y, m - 1, bucket === "week" ? d : 1);
}

function keyOfTs(ts: number, bucket: Bucket): number {
  if (bucket === "week") {
    const day = Math.floor(ts / 86_400);
    return (day - ((day + 3) % 7)) * DAY_MS; // 1 January 1970 was a Thursday
  }
  const d = new Date(ts * 1000);
  return Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1);
}

function nextKey(k: number, bucket: Bucket): number {
  if (bucket === "week") return k + 7 * DAY_MS;
  const d = new Date(k);
  return Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + 1, 1);
}

function colName(c: Col, bucket: Bucket): string {
  return bucket === "month" ? monthLabel(c.label) : `week of ${date(c.key / 1000)}`;
}

/** Every month or week from the first to the last, quiet ones included, so the axis is time. */
function columns(t: Timeline, bucket: Bucket): { cols: Col[]; boundary: number | null } {
  const byKey = new Map(t.periods.map((p, i) => [keyOfLabel(p.label, bucket), i]));
  let k = keyOfLabel(t.periods[0].label, bucket);
  const boundaryKey = t.boundary_ts != null ? keyOfTs(t.boundary_ts, bucket) : null;
  if (boundaryKey != null && boundaryKey < k) k = boundaryKey;
  const last = keyOfLabel(t.periods[t.periods.length - 1].label, bucket);
  const cols: Col[] = [];
  for (let guard = 0; k <= last && guard < 6000; guard++, k = nextKey(k, bucket)) {
    const i = byKey.get(k);
    const p = i != null ? t.periods[i] : null;
    cols.push({
      key: k,
      label: p?.label ?? new Date(k).toISOString().slice(0, bucket === "month" ? 7 : 10),
      commits: p?.commits ?? 0,
      authors: p?.authors ?? 0,
      added: p?.added ?? 0,
      deleted: p?.deleted ?? 0,
      touched: p?.files_touched ?? 0,
      first: p?.files_first_seen ?? 0,
      churn: t.areas.map((a) => (i != null ? (a.churn[i] ?? 0) : 0)),
    });
  }
  const b = boundaryKey != null ? cols.findIndex((c) => c.key === boundaryKey) : -1;
  return { cols, boundary: b >= 0 ? b : null };
}

export async function evolutionView(ov: Overview, params: URLSearchParams): Promise<View> {
  const bucket: Bucket = params.get("bucket") === "week" ? "week" : "month";
  const t = await api.timeline(bucket);
  const plate = h("section", { class: "plate", "aria-labelledby": "plate-h" });
  const margin = h("aside", { class: "margin", "aria-label": "About this history" });
  const seg = h(
    "div",
    { class: "seg", role: "group", "aria-label": "Bucket size" },
    (["month", "week"] as Bucket[]).map((b) =>
      h("button", { type: "button", "aria-pressed": String(b === bucket), onclick: () => (location.hash = b === "month" ? "#/evolution" : "#/evolution?bucket=week") }, b === "month" ? "Months" : "Weeks"),
    ),
  );
  plate.append(
    h(
      "div",
      { class: "plate-title" },
      h(
        "div",
        {},
        h("h1", { id: "plate-h" }, h("span", { class: "num" }, "PLATE V"), "Evolution"),
        h("p", { class: "lede" }, `How the repository moved: commits in each ${bucket}, the lines changed in each top folder laid down as strata, and when each of today\u2019s files was first touched.`),
      ),
      seg,
    ),
  );
  if (!t.periods.length) {
    plate.append(h("p", { class: "empty" }, ov.git ? "No commits in the history that was read." : "This index has no git history: the folder is not a git repository, or it was indexed with --no-git."));
    return { plate, wide: true };
  }

  const { cols, boundary } = columns(t, bucket);
  const frame = h("div", {
    class: "neatline",
    tabindex: 0,
    role: "group",
    "aria-roledescription": "chart",
    "aria-label": `${plural(cols.length, bucket)} of history. Left and right arrow keys read one ${bucket} at a time.`,
  });
  const tip = h("div", { class: "tooltip", hidden: true, role: "status" });
  frame.append(tip);
  plate.append(frame);

  let cursor = -1;
  let ch: Chart = { show: () => {}, at: () => -1 };
  const draw = () => {
    ch = chart(frame, tip, t, cols, boundary, bucket, ov);
    ch.show(cursor);
  };
  const ro = new ResizeObserver(() => draw());
  ro.observe(frame);
  frame.addEventListener("keydown", (e) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (step) cursor = cursor < 0 ? (step > 0 ? 0 : cols.length - 1) : Math.max(0, Math.min(cols.length - 1, cursor + step));
    else if (e.key === "Home") cursor = 0;
    else if (e.key === "End") cursor = cols.length - 1;
    else if (e.key === "Escape") cursor = -1;
    else return;
    e.preventDefault();
    ch.show(cursor);
  });
  frame.addEventListener("pointermove", (e) => {
    const i = ch.at(e.clientX);
    if (i !== cursor) {
      cursor = i;
      ch.show(cursor);
    }
  });
  frame.addEventListener("pointerleave", () => {
    cursor = -1;
    ch.show(cursor);
  });

  // ---- margin ----
  const commits = cols.reduce((a, c) => a + c.commits, 0);
  margin.append(
    h(
      "section",
      {},
      h("h2", {}, "This history"),
      factsTable([
        ["Commits", commits],
        ["Authors", ov.git?.authors ?? 0],
        ["First commit read", date(t.periods[0].start_ts)],
        ["Latest commit", date(ov.git?.last_ts ?? null)],
        [`${bucket === "month" ? "Months" : "Weeks"} with commits`, `${fmt(t.periods.length)} of ${fmt(cols.length)}`],
      ]),
      boundary != null || ov.git?.shallow
        ? h("p", { class: "note", style: "margin-top:10px" }, "A shallow clone: history before the dashed line was not cloned, so older work is missing and a file\u2019s first touch can be later than its creation. The clone\u2019s oldest commit is not counted: without its parent it would show every file as added.")
        : null,
    ),
  );
  const legend = h("div", { class: "legend" });
  t.areas.forEach((a, j) => {
    const sw = s("svg", { width: 26, height: 14, "aria-hidden": "true" });
    sw.append(s("rect", { x: 0.5, y: 0.5, width: 25, height: 13, fill: `rgba(28,26,22,${TONES[j] ?? 0.05})`, stroke: "rgba(28,26,22,0.5)" }));
    legend.append(
      sw,
      h("div", { style: "display:flex;justify-content:space-between;gap:10px" }, h("span", { class: "mono" }, wrapPath(a.area)), h("span", { class: "mono faint", style: "font-size:12px" }, fmt(a.total))),
    );
  });
  margin.append(
    h(
      "section",
      {},
      h("h2", {}, "Strata \u00b7 lines changed"),
      legend,
      h("p", { class: "faint", style: "font-size:12.5px;margin:8px 0 0" }, "Lines added plus lines deleted in files that exist today; renamed files are followed. Very large periods are cut at the top and marked with their total."),
    ),
  );
  const busiest = cols
    .filter((c) => c.commits > 0)
    .sort((a, b) => b.commits - a.commits || a.key - b.key)
    .slice(0, 6);
  margin.append(
    h(
      "section",
      {},
      h("h2", {}, `Busiest ${bucket}s`),
      h("ul", { class: "list" }, busiest.map((c) => h("li", {}, h("span", {}, colName(c, bucket)), h("span", { class: "n" }, `${plural(c.commits, "commit")} \u00b7 ${plural(c.authors, "author")}`)))),
    ),
  );
  return { plate, margin, dispose: () => ro.disconnect() };
}

function chart(frame: HTMLElement, tip: HTMLElement, t: Timeline, cols: Col[], boundary: number | null, bucket: Bucket, ov: Overview): Chart {
  frame.querySelector("svg")?.remove();
  const W = frame.clientWidth;
  const H = frame.clientHeight;
  if (W < 80 || H < 160) return { show: () => {}, at: () => -1 };
  const pad = { l: 66, r: 28, t: 30, b: boundary != null ? 54 : 36 };
  const gap = 34;
  const inner = H - pad.t - pad.b - 2 * gap;
  const hA = inner * 0.22;
  const hB = inner * 0.56;
  const hC = inner * 0.22;
  const yA = pad.t;
  const yB = yA + hA + gap;
  const yC = yB + hB + gap;
  const base = yC + hC;
  const n = cols.length;
  const cw = (W - pad.l - pad.r) / n;
  const x0 = (i: number) => pad.l + i * cw;
  const xc = (i: number) => pad.l + (i + 0.5) * cw;

  const svg = s("svg", { class: "fill chart", viewBox: `0 0 ${W} ${H}`, "aria-hidden": "true" });
  const defs = s("defs", {});
  const clip = s("clipPath", { id: "strata-clip" });
  clip.append(s("rect", { x: pad.l, y: yB, width: W - pad.l - pad.r, height: hB }));
  const hatch = s("pattern", { id: "strata-hatch", width: 5, height: 5, patternUnits: "userSpaceOnUse", patternTransform: "rotate(-35)" });
  hatch.append(s("line", { x1: 0, y1: 0, x2: 0, y2: 5, stroke: "rgba(28,26,22,0.4)", "stroke-width": 0.8 }));
  defs.append(clip, hatch);
  svg.append(defs);
  const title = (y: number, text: string) => svg.append(s("text", { x: pad.l, y: y - 9, "font-size": 12.5, "font-style": "italic", fill: "#474137" }, text));
  const yTick = (y: number, v: number) => svg.append(s("text", { x: pad.l - 8, y: y + 4, "text-anchor": "end", "font-size": 11, class: "mono" }, fmt(v)));

  // Time grid: years, and months when the span is short.
  const span = (cols[n - 1].key - cols[0].key) / DAY_MS;
  const marks: { i: number; text: string; major: boolean }[] = [];
  let prevY = -1;
  let prevM = -1;
  cols.forEach((c, i) => {
    const d = new Date(c.key);
    const y = d.getUTCFullYear();
    const m = d.getUTCMonth();
    if (y !== prevY) marks.push({ i, text: String(y), major: true });
    else if (m !== prevM && span < 800 && (bucket === "week" || m % 3 === 0)) marks.push({ i, text: MONTHS[m], major: false });
    prevY = y;
    prevM = m;
  });
  if (marks.length > 1 && marks[1].major && x0(marks[1].i) - x0(0) < 40) marks.shift();
  const grid = s("g", { class: "grid" });
  const axis = s("g", {});
  let lastX = -Infinity;
  for (const mk of marks) {
    const x = x0(mk.i);
    if (mk.major && mk.i > 0) grid.append(s("line", { x1: x, x2: x, y1: yA, y2: base, stroke: "rgba(28,26,22,0.2)" }));
    grid.append(s("line", { x1: x, x2: x, y1: base, y2: base + (mk.major ? 7 : 4), stroke: "#1c1a16" }));
    if (x - lastX < (mk.major ? 36 : 28)) continue;
    lastX = x;
    axis.append(s("text", { x: x + 3, y: base + 18, "font-size": mk.major ? 12 : 11, class: mk.major ? "mono" : null, fill: mk.major ? "#1c1a16" : "#625a4c" }, mk.text));
  }
  svg.append(grid);

  // A: commits.
  title(yA, `Commits per ${bucket}`);
  const maxCommits = Math.max(1, ...cols.map((c) => c.commits));
  const bw = Math.max(0.6, cw - (cw > 5 ? 1.2 : 0.2));
  const gA = s("g", { fill: "rgba(28,26,22,0.72)" });
  cols.forEach((c, i) => {
    if (!c.commits) return;
    const hh = Math.max(1, (c.commits / maxCommits) * hA);
    gA.append(s("rect", { x: x0(i) + (cw - bw) / 2, y: yA + hA - hh, width: bw, height: hh }));
  });
  svg.append(gA, s("line", { x1: pad.l, x2: W - pad.r, y1: yA + hA, y2: yA + hA, stroke: "#1c1a16" }));
  yTick(yA, maxCommits);
  yTick(yA + hA, 0);

  // B: strata of lines changed per folder, cut at the top where one period dwarfs the rest.
  title(yB, "Lines changed, by folder");
  const totals = cols.map((c) => c.churn.reduce((a, b) => a + b, 0));
  const sorted = [...totals].sort((a, b) => a - b);
  const max = sorted[n - 1] || 1;
  const p90 = sorted[Math.floor(0.9 * (n - 1))] || 0;
  const cap = p90 > 0 && max > 3 * p90 ? p90 * 1.8 : max;
  const yv = (v: number) => yB + hB - (Math.min(v, cap * 1.08) / cap) * hB;
  const gB = s("g", { "clip-path": "url(#strata-clip)" });
  const running = cols.map(() => 0);
  const bands = t.areas.map((_a, j) => {
    const low = [...running];
    cols.forEach((c, i) => (running[i] += c.churn[j]));
    return { j, low, up: [...running] };
  });
  const line = (vals: number[]) => vals.map((v, i) => `L${xc(i).toFixed(1)},${yv(v).toFixed(1)}`);
  for (const b of bands) {
    const d = `M${x0(0)},${yv(b.low[0])} L${x0(0)},${yv(b.up[0])} ${line(b.up).join(" ")} L${x0(n)},${yv(b.up[n - 1])} L${x0(n)},${yv(b.low[n - 1])} ${line(b.low).reverse().join(" ")} Z`;
    gB.append(s("path", { d, fill: `rgba(28,26,22,${TONES[b.j] ?? 0.05})`, stroke: "#f2ecdf", "stroke-width": 0.9, "stroke-linejoin": "round" }));
    if (/other folders$/.test(t.areas[b.j].area)) gB.append(s("path", { d, fill: "url(#strata-hatch)" }));
  }
  svg.append(gB);
  // Each stratum is named where it is thickest over the width of its name.
  const names = s("g", {});
  for (const b of bands) {
    // In the drawing the last folder name is enough; the legend in the margin has the full path.
    const name = t.areas[b.j].area.split("/").pop() ?? t.areas[b.j].area;
    const tw = name.length * 6.6;
    const half = Math.max(0, Math.ceil(tw / cw / 2));
    let best = -1;
    let thick = 0;
    for (let i = half; i < n - half; i++) {
      let th = Infinity;
      for (let k = i - half; k <= i + half; k++) th = Math.min(th, yv(b.low[k]) - yv(b.up[k]));
      if (th > thick) [thick, best] = [th, i];
    }
    if (best < 0 || thick < 15) continue;
    const x = Math.max(pad.l + tw / 2 + 4, Math.min(W - pad.r - tw / 2 - 4, xc(best)));
    const y = (yv(b.low[best]) + yv(b.up[best])) / 2 + 4;
    const dark = (TONES[b.j] ?? 0) >= 0.42;
    names.append(
      s(
        "text",
        { x, y, "text-anchor": "middle", "font-size": 12.5, "font-style": "italic", fill: dark ? "#f2ecdf" : "#1c1a16", stroke: dark ? null : "rgba(242,236,223,0.85)", "stroke-width": dark ? null : 3, "paint-order": "stroke" },
        name,
      ),
    );
  }
  svg.append(names, s("line", { x1: pad.l, x2: W - pad.r, y1: yB + hB, y2: yB + hB, stroke: "#1c1a16" }));
  yTick(yB, cap);
  yTick(yB + hB, 0);
  // Periods above the cut carry a mark and their true total.
  const over = totals
    .map((v, i) => [v, i] as const)
    .filter(([v]) => v > cap * 1.08)
    .sort((a, b) => b[0] - a[0]);
  const labelled: number[] = [];
  for (const [v, i] of over) {
    const x = xc(i);
    svg.append(s("path", { d: `M${x - 4},${yB - 1} L${x + 4},${yB - 1} L${x},${yB - 7} Z`, fill: "#1c1a16" }));
    if (labelled.length < 6 && labelled.every((u) => Math.abs(u - x) > 70) && x > pad.l + 190) {
      labelled.push(x);
      svg.append(s("text", { x: Math.min(x + 6, W - pad.r - 52), y: yB - 2, "font-size": 10.5, class: "mono", fill: "#474137" }, fmt(v)));
    }
  }

  // C: growth of today's files, by the period of their first change.
  const cum: number[] = [];
  cols.reduce((a, c, i) => (cum[i] = a + c.first), 0);
  const seen = cum[n - 1] ?? 0;
  title(yC, `Today\u2019s files by first change: ${fmt(seen)} of ${fmt(ov.files)} changed in the history read`);
  const top = Math.max(1, seen);
  const yc = (v: number) => yC + hC - (v / top) * hC;
  let step = `M${x0(0)},${yc(cum[0]).toFixed(1)}`;
  cols.forEach((_c, i) => (step += ` L${x0(i)},${yc(cum[i]).toFixed(1)} L${x0(i + 1)},${yc(cum[i]).toFixed(1)}`));
  svg.append(
    s("path", { d: `${step} L${x0(n)},${yC + hC} L${x0(0)},${yC + hC} Z`, fill: "rgba(28,26,22,0.08)" }),
    s("path", { d: step, fill: "none", stroke: "#1c1a16", "stroke-width": 1.3 }),
    s("line", { x1: pad.l, x2: W - pad.r, y1: base, y2: base, stroke: "#1c1a16" }),
  );
  yTick(yC, top);
  yTick(base, 0);
  svg.append(axis);

  if (boundary != null) {
    const x = x0(boundary);
    svg.append(s("line", { x1: x, x2: x, y1: yA - 4, y2: base + 30, stroke: "#1c1a16", "stroke-dasharray": "5 4" }));
    svg.append(s("text", { x: x + 6, y: base + 38, "font-size": 11.5, "font-style": "italic", fill: "#474137" }, "shallow clone: history before this line was not read"));
  }

  const cursorLine = s("line", { x1: 0, x2: 0, y1: yA - 4, y2: base, stroke: "#1c1a16", "stroke-width": 1, visibility: "hidden" });
  svg.append(cursorLine);
  frame.prepend(svg);

  const show = (i: number) => {
    if (i < 0 || i >= n) {
      cursorLine.setAttribute("visibility", "hidden");
      tip.hidden = true;
      return;
    }
    const c = cols[i];
    cursorLine.setAttribute("x1", String(xc(i)));
    cursorLine.setAttribute("x2", String(xc(i)));
    cursorLine.setAttribute("visibility", "visible");
    const parts = t.areas
      .map((a, j) => [a.area, c.churn[j]] as const)
      .filter(([, v]) => v > 0)
      .sort((a, b) => b[1] - a[1])
      .slice(0, 4);
    tip.replaceChildren(
      ...kids(
      h("div", { style: "font-weight:600" }, colName(c, bucket)),
      h("div", { class: "facts" }, c.commits ? `${plural(c.commits, "commit")} by ${plural(c.authors, "author")} \u00b7 +${fmt(c.added)} \u2212${fmt(c.deleted)} lines \u00b7 ${plural(c.touched, "file")} touched` : "No commits."),
      c.first ? h("div", { class: "facts" }, `${fmt(c.first)} of today\u2019s files changed for the first time`) : null,
      parts.length ? h("div", { class: "facts mono", style: "font-size:11.5px;margin-top:4px" }, parts.map(([a, v]) => `${a} ${fmt(v)}`).join(" \u00b7 ")) : null,
      ),
    );
    tip.hidden = false;
    const tx = xc(i) + 14;
    tip.style.left = `${tx + 320 > W ? Math.max(8, xc(i) - 334) : tx}px`;
    tip.style.top = `${yB + 8}px`;
  };
  const at = (clientX: number) => {
    const x = clientX - svg.getBoundingClientRect().left;
    const i = Math.floor((x - pad.l) / cw);
    return i >= 0 && i < n ? i : -1;
  };
  return { show, at };
}
