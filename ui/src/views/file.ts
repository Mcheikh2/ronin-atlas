// The survey of one file: its symbols with complexity, the calls in and out, its imports and
// importers, and what git remembers about it.

import { api, type FileDetail, type Overview, type SymbolGraph } from "../api";
import { date, dirname, fileLink, fmt, h, kids, LANG_NAMES, monthLabel, pct, plural, s, shortName, SOFT_CYCLE, type View } from "../dom";

const HOT = 15; // cyclomatic complexity from which a function is drawn as a hotspot

export async function fileView(_ov: Overview, id: number): Promise<View> {
  if (!Number.isFinite(id)) throw new Error("No such file.");
  const [d, sg] = await Promise.all([api.file(id), api.symbols(id)]);
  const f = d.file;
  const plate = h("section", { class: "plate", "aria-labelledby": "plate-h" });
  const tags = h(
    "span",
    { style: "display:inline-flex;gap:6px;margin-left:10px;vertical-align:4px" },
    h("span", { class: "tag" }, LANG_NAMES[f.lang] ?? f.lang),
    f.test ? h("span", { class: "tag" }, "test") : null,
    f.cycle != null ? h("span", { class: "tag red" }, "runtime cycle") : f.cycle_all != null ? h("span", { class: "tag", title: "The loop closes only through imports that do not run when the file loads." }, SOFT_CYCLE) : null,
    f.orphan ? h("span", { class: "tag" }, "orphan") : null,
  );
  plate.append(
    h(
      "div",
      { class: "plate-title" },
      h(
        "div",
        { style: "min-width:0" },
        h("div", { class: "crumbs sc" }, "Survey of a file", dirname(f.path) ? ` \u00b7 ${dirname(f.path)}/` : ""),
        h("h1", { id: "plate-h", class: "path-title" }, f.path, tags),
      ),
      h(
        "p",
        { style: "margin:0;display:flex;gap:16px" },
        h("a", { href: `#/impact/${f.id}` }, "Change impact"),
        h("a", { href: `#/map?file=${f.id}` }, "On the map"),
        h("a", { href: `#/network?file=${f.id}` }, "In the network"),
      ),
    ),
  );
  const strip = h("div", { class: "strip", role: "list" });
  const metric = (k: string, v: string | number, red = false) =>
    strip.append(h("div", { role: "listitem" }, h("div", { class: `v${red ? " red" : ""}` }, typeof v === "number" ? fmt(v) : v), h("div", { class: "k" }, k)));
  metric("lines", f.lines);
  metric("code lines", f.code_lines);
  metric("functions", f.functions);
  metric("complexity (sum)", f.complexity);
  metric("deepest nesting", f.max_nesting);
  metric("imports", f.fan_out);
  metric("imported by", f.fan_in);
  if (d.history) {
    metric("commits", d.history.commits);
    metric("lines changed", d.history.added + d.history.deleted);
    metric("authors", d.history.authors);
  }
  plate.append(strip);

  const left = h("div", { class: "section" });
  const right = h("div", { class: "section", style: "display:flex;flex-direction:column;gap:26px" });
  plate.append(h("div", { class: "survey" }, left, right));

  left.append(symbolsTable(d), callGraph(sg));
  right.append(historyBlock(d), importsBlock(d), importersBlock(d), cochangeBlock(d));
  if (d.cycle) {
    right.prepend(
      h(
        "div",
        {},
        h("h2", {}, d.cycle.runtime ? "In a runtime cycle" : `In a ${SOFT_CYCLE}`),
        h("p", { style: "margin:0" }, `With ${plural(d.cycle.size - 1, "other file")}. Shortest loop: `, h("span", { class: "mono" }, [...d.cycle.sample, d.cycle.sample[0]].filter(Boolean).map((x) => shortName(x.path)).join(" \u2192 ")), ". ", h("a", { href: `#/cycles/${d.cycle.id}` }, "See the cycle")),
      ),
    );
  }
  return { plate, wide: true };
}

function symbolsTable(d: FileDetail): HTMLElement {
  const syms = d.symbols.filter((x) => x.kind !== "variable" || x.dead);
  const maxC = Math.max(1, ...syms.map((x) => x.complexity));
  if (!syms.length) return h("div", {}, h("h2", {}, "Symbols"), h("p", { class: "muted" }, "No functions, classes or types are declared here."));
  return h(
    "table",
    { class: "ledger" },
    h("caption", {}, `Symbols \u00b7 ${syms.length}`),
    h(
      "thead",
      {},
      h("tr", {}, h("th", {}, "Name"), h("th", {}, "Kind"), h("th", { class: "r" }, "Lines"), h("th", {}, "Complexity"), h("th", { class: "r" }, "Nesting"), h("th", { class: "r" }, "Calls in / out")),
    ),
    h(
      "tbody",
      {},
      syms.map((x) => {
        const hot = x.complexity >= HOT;
        const callable = x.kind === "function" || x.kind === "method";
        return h(
          "tr",
          {},
          h(
            "td",
            { class: "mono", style: `padding-left:${x.parent != null ? 14 : 0}px` },
            x.container && x.parent == null ? h("span", { class: "faint" }, `${x.container}.`) : null,
            x.name,
            x.dead ? h("span", { class: "tag", style: "margin-left:6px", title: x.dead.reason }, `unused? ${x.dead.confidence}`) : null,
          ),
          h("td", { class: "muted" }, x.kind),
          h("td", { class: "num" }, `${x.start_line}\u2013${x.end_line}`),
          h(
            "td",
            { style: "white-space:nowrap" },
            callable ? h("span", { class: `bar${hot ? " red" : ""}`, style: `width:${Math.max(2, (x.complexity / maxC) * 120)}px` }) : null,
            callable ? h("span", { class: `mono${hot ? " oxide" : ""}`, style: "margin-left:6px;font-size:12px" }, x.complexity) : h("span", { class: "faint" }, "\u2013"),
          ),
          h("td", { class: "num" }, callable ? x.max_nesting : "\u2013"),
          h(
            "td",
            { class: "num" },
            x.callers || x.callees ? (callable ? h("a", { href: `#/impact/${d.file.id}?symbol=${x.ord}`, title: "Impact of changing this symbol" }, `${x.callers} / ${x.callees}`) : `${x.callers} / ${x.callees}`) : "\u2013",
          ),
        );
      }),
    ),
  );
}

// Call-graph labels: sizes in the chart's own units, and the room each column has before it
// meets the left edge, the links to the next column, or the right edge.
const LABEL_PX = 12.5;
const FILE_PX = 10.5;
const ROOM = [218, 196, 236];

/** Shortens a label to its column's room, cutting the file name first and then the symbol.
 * Plex Mono advances 0.6 em a character. */
function fitLabel(name: string, where: string, room: number): [string, string] {
  const nameW = LABEL_PX * 0.6;
  const whereW = FILE_PX * 0.6;
  const cut = (t: string, n: number) => (t.length <= n ? t : `${t.slice(0, Math.max(1, n - 1))}\u2026`);
  const file = cut(where, Math.min(where.length, Math.max(12, Math.floor((room - name.length * nameW) / whereW))));
  return [cut(name, Math.floor((room - file.length * whereW) / nameW)), file];
}

/** Three columns: who calls into this file, its own symbols, what it calls elsewhere. */
function callGraph(sg: SymbolGraph): HTMLElement {
  const wrap = h("div", { style: "margin-top:26px" }, h("h2", {}, "Calls"));
  const local = sg.nodes.filter((n) => n.local && n.ord >= 0);
  const callers = sg.nodes.filter((n) => !n.local);
  const external = new Set(sg.edges.filter((e) => sg.nodes.find((n) => n.key === e.s)?.local).map((e) => e.t));
  const inbound = new Set(sg.edges.filter((e) => sg.nodes.find((n) => n.key === e.t)?.local).map((e) => e.s));
  const leftCol = callers.filter((n) => inbound.has(n.key)).slice(0, 40);
  const rightCol = callers.filter((n) => external.has(n.key) && !inbound.has(n.key)).slice(0, 40);
  const mid = local.filter((n) => sg.edges.some((e) => e.s === n.key || e.t === n.key) || n.kind === "function" || n.kind === "method").slice(0, 60);
  if (!sg.edges.length) {
    wrap.append(h("p", { class: "muted", style: "margin:0" }, "No resolved calls into or out of this file."));
    return wrap;
  }
  const row = 19;
  const rows = Math.max(leftCol.length, mid.length, rightCol.length);
  const W = 760;
  const H = rows * row + 34;
  const colX = [10, 290, 520];
  const pos = new Map<string, { x: number; y: number; side: number }>();
  const svg = s("svg", { viewBox: `0 0 ${W} ${H}`, width: "100%", class: "chart", role: "img", "aria-label": `Calls: ${leftCol.length} callers in other files, ${mid.length} symbols here, ${rightCol.length} symbols called in other files.` });
  const head = (x: number, t: string) => svg.append(s("text", { x, y: 12, "font-size": 12, fill: "#625a4c" }, t));
  head(colX[0], "called from");
  head(colX[1], "in this file");
  head(colX[2], "calls into");
  const label = (n: (typeof sg.nodes)[number], col: number, i: number) => {
    const y = 34 + i * row;
    const x = colX[col];
    pos.set(n.key, { x, y, side: col });
    const short = n.ord < 0 ? n.name : `${n.container && !n.local ? `${n.container}.` : ""}${n.name}`;
    const where = n.local || col === 1 ? "" : `  ${n.path.split("/").pop()}`;
    const [name, file] = fitLabel(short, where, ROOM[col]);
    const g = s("g", {});
    g.append(s("circle", { cx: col === 0 ? x + 220 : x - 6, cy: y - 4, r: 2.6, fill: n.dead ? "none" : n.complexity >= HOT ? "#a2381f" : "#1c1a16", stroke: "#1c1a16" }));
    // The size is set inline: the .mono class would otherwise override a font-size attribute,
    // and fitLabel's arithmetic needs the size that is drawn.
    const t = s("text", { x: col === 0 ? x + 212 : x, y, class: "mono", style: `font-size:${LABEL_PX}px;letter-spacing:0`, "text-anchor": col === 0 ? "end" : "start", fill: "#1c1a16" }, name);
    if (file) t.append(s("tspan", { fill: "#625a4c", "font-size": FILE_PX }, file));
    const a = s("a", { href: `#/file/${n.file_id}` });
    if (name !== short || file !== where) a.append(s("title", {}, n.local ? short : `${short} in ${n.path}`));
    a.append(t);
    g.append(a);
    svg.append(g);
  };
  leftCol.forEach((n, i) => label(n, 0, i));
  mid.forEach((n, i) => label(n, 1, i));
  rightCol.forEach((n, i) => label(n, 2, i));
  const paths = s("g", { fill: "none" });
  for (const e of sg.edges) {
    const a = pos.get(e.s);
    const b = pos.get(e.t);
    if (!a || !b || e.s === e.t) continue;
    const dashed = e.confidence === "inferred";
    let d: string;
    if (a.side === 1 && b.side === 1) {
      // Calls inside the file: arcs left of the middle column.
      const x = colX[1] - 10;
      const bend = 14 + Math.abs(b.y - a.y) * 0.25;
      d = `M${x},${a.y - 4} C${x - bend},${a.y - 4} ${x - bend},${b.y - 4} ${x},${b.y - 4}`;
    } else {
      const x1 = a.side === 0 ? colX[0] + 226 : a.side === 1 ? colX[1] + 200 : colX[2] - 10;
      const x2 = b.side === 2 ? colX[2] - 10 : b.side === 1 ? colX[1] - 10 : colX[0] + 226;
      const mx = (x1 + x2) / 2;
      d = `M${x1},${a.y - 4} C${mx},${a.y - 4} ${mx},${b.y - 4} ${x2},${b.y - 4}`;
    }
    paths.append(s("path", { d, stroke: "rgba(28,26,22,0.4)", "stroke-width": Math.min(2.4, 0.8 + Math.log2(e.count)), "stroke-dasharray": dashed ? "3 3" : null }));
  }
  svg.prepend(paths);
  wrap.append(svg, h("p", { class: "faint", style: "margin:6px 0 0;font-size:12.5px" }, "Dashed: inferred from a unique name, not from an import. Red dot: complexity 15 or more; hollow: unused candidate."));
  return wrap;
}

function historyBlock(d: FileDetail): HTMLElement {
  const box = h("div", {}, h("h2", {}, "History"));
  const hi = d.history;
  if (!hi) {
    box.append(h("p", { class: "muted", style: "margin:0" }, "No commits touch this file in the history that was read."));
    return box;
  }
  box.append(
    h(
      "p",
      { style: "margin:0 0 8px" },
      `${plural(hi.commits, "commit")} from ${date(hi.first_ts)} to ${date(hi.last_ts)}. `,
      hi.authors > 1 ? `${plural(hi.authors, "author")}; ${hi.top_author} wrote ${pct(hi.top_author_share)} of the commits.` : `All by ${hi.top_author}.`,
    ),
  );
  // Monthly commits, gaps included.
  const months: string[] = [];
  if (hi.months.length) {
    const [y0, m0] = hi.months[0].month.split("-").map(Number);
    const [y1, m1] = hi.months[hi.months.length - 1].month.split("-").map(Number);
    for (let y = y0, m = m0; y < y1 || (y === y1 && m <= m1); m === 12 ? ((m = 1), y++) : m++) months.push(`${y}-${String(m).padStart(2, "0")}`);
  }
  const byMonth = new Map(hi.months.map((m) => [m.month, m]));
  const W = 460;
  const H = 86;
  const max = Math.max(1, ...hi.months.map((m) => m.commits));
  const bw = Math.max(1.5, Math.min(14, (W - 10) / Math.max(months.length, 1) - 1));
  const svg = s("svg", { viewBox: `0 0 ${W} ${H}`, width: "100%", class: "chart", role: "img", "aria-label": `Commits per month, ${months.length} months, at most ${max} in a month.` });
  svg.append(s("line", { x1: 0, x2: W, y1: H - 18, y2: H - 18, stroke: "#1c1a16" }));
  months.forEach((mo, i) => {
    const m = byMonth.get(mo);
    const x = 2 + i * (bw + 1);
    if (m) {
      const bh = (m.commits / max) * (H - 26);
      svg.append(s("rect", { x, y: H - 18 - bh, width: bw, height: bh, fill: "#1c1a16" }, s("title", {}, `${monthLabel(mo)}: ${plural(m.commits, "commit")}, +${m.added} \u2212${m.deleted}`)));
    }
    if (mo.endsWith("-01") || i === 0) svg.append(s("text", { x, y: H - 4, "font-size": 10.5 }, mo.slice(0, 4)));
  });
  box.append(svg);
  if (hi.top_authors.length) {
    box.append(h("ul", { class: "list", style: "margin-top:8px" }, hi.top_authors.map((a) => h("li", {}, h("span", {}, a.author), h("span", { class: "n" }, plural(a.commits, "commit"))))));
  }
  if (hi.recent.length) {
    box.append(
      h(
        "table",
        { class: "ledger", style: "margin-top:12px" },
        h("caption", {}, "Recent commits"),
        h(
          "tbody",
          {},
          hi.recent.map((c) =>
            h("tr", {}, h("td", { class: "num", style: "text-align:left" }, date(c.ts)), h("td", {}, c.subject.length > 64 ? `${c.subject.slice(0, 63)}\u2026` : c.subject), h("td", { class: "num" }, `+${c.added} \u2212${c.deleted}`)),
          ),
        ),
      ),
    );
  }
  return box;
}

function importsBlock(d: FileDetail): HTMLElement {
  const box = h("div", {}, h("h2", {}, `Imports \u00b7 ${d.imports.length}`));
  if (!d.imports.length) {
    box.append(h("p", { class: "muted", style: "margin:0" }, "No imports."));
    return box;
  }
  box.append(
    h(
      "ul",
      { class: "list" },
      d.imports.map((i) =>
        h(
          "li",
          {},
          h(
            "span",
            { style: "min-width:0" },
            i.targets.length ? i.targets.map((t, k) => [k ? ", " : "", fileLink(t)]) : h("span", { class: "p" }, i.spec),
            i.status === "external" ? h("span", { class: "faint", style: "font-size:12px" }, "  external") : null,
            i.status === "asset" ? h("span", { class: "faint", style: "font-size:12px" }, "  asset") : null,
            i.status === "unresolved" ? h("span", { class: "tag", style: "margin-left:6px", title: i.detail ?? "" }, "unresolved") : null,
            i.elided ? h("span", { class: "tag", style: "margin-left:6px", title: "Its names are used only as types; the compiler drops this import." }, "erased") : i.type_only ? h("span", { class: "tag", style: "margin-left:6px" }, "type") : null,
            i.deferred ? h("span", { class: "tag", style: "margin-left:6px", title: "Inside a function: it runs when the function is first called, not when the file loads." }, "deferred") : null,
          ),
          h("span", { class: "n" }, `line ${i.line}`),
        ),
      ),
    ),
  );
  return box;
}

function importersBlock(d: FileDetail): HTMLElement {
  const box = h("div", {}, h("h2", {}, `Imported by \u00b7 ${d.imported_by.length}`));
  if (!d.imported_by.length) {
    box.append(h("p", { class: "muted", style: "margin:0" }, d.file.orphan ?? "No file imports this one."));
    return box;
  }
  box.append(
    ...kids(
    h(
      "ul",
      { class: "list" },
      d.imported_by.slice(0, 60).map((i) => h("li", {}, h("span", {}, fileLink(i.file), i.type_only ? h("span", { class: "tag", style: "margin-left:6px" }, "type") : i.deferred ? h("span", { class: "tag", style: "margin-left:6px" }, "deferred") : null), h("span", { class: "n" }, i.calls ? plural(i.calls, "call") : ""))),
    ),
    d.imported_by.length > 60 ? h("p", { class: "faint", style: "margin:4px 0 0" }, `and ${d.imported_by.length - 60} more`) : null,
    ),
  );
  return box;
}

function cochangeBlock(d: FileDetail): HTMLElement {
  const box = h("div", {}, h("h2", {}, "Changes together with"));
  if (!d.cochange.length) {
    box.append(h("p", { class: "muted", style: "margin:0" }, d.history ? "No file shares two or more commits with this one." : "No history."));
    return box;
  }
  box.append(
    h(
      "ul",
      { class: "list" },
      d.cochange.map((c) =>
        h(
          "li",
          {},
          h(
            "span",
            {},
            c.id != null ? fileLink({ id: c.id, path: c.path }) : h("span", { class: "p" }, c.path),
            !c.linked ? h("span", { class: "tag", style: "margin-left:6px", title: "They change together but neither imports the other." }, "no import link") : null,
          ),
          h("span", { class: "n" }, h("span", { class: "bar hollow", style: `width:${Math.round(c.degree * 50)}px;margin-right:6px` }), `${c.shared} \u00b7 ${pct(c.degree)}`),
        ),
      ),
    ),
    h("p", { class: "faint", style: "margin:6px 0 0;font-size:12.5px" }, "Shared commits and coupling degree (shared commits over the average of both files' commits)."),
  );
  return box;
}
