// Plate II: the file network. Every file and every import, laid out by ForceAtlas2 and drawn with
// sigma.js (WebGL), with runtime import cycles in oxide.

import Graph from "graphology";
import { api, type FileNode, type Overview } from "../api";
import { basename, factsTable, fmt, h, LANG_NAMES, plural, type View, wrapPath } from "../dom";
import { focusNode, INK, INK_HAIR, INK_MUTED, layout, makeRenderer, OXIDE, seedPositions } from "../graphkit";

const positions = new Map<string, { x: number; y: number }>();
// A hub's neighbours all get labels only when there are few of them; past this, forcing every
// label piles hundreds on top of each other, and sigma's own label grid picks a readable set.
const LABEL_ALL_NEIGHBOURS = 30;

export async function networkView(ov: Overview, params: URLSearchParams): Promise<View> {
  const fg = await api.files();
  const byId = new Map<number, FileNode>(fg.nodes.map((n) => [n.id, n]));
  const plate = h("section", { class: "plate", "aria-labelledby": "plate-h" });
  const margin = h("aside", { class: "margin", "aria-label": "Legend and details" });
  plate.append(
    h(
      "div",
      { class: "plate-title" },
      h(
        "div",
        {},
        h("h1", { id: "plate-h" }, h("span", { class: "num" }, "PLATE II"), "Import network"),
        h(
          "p",
          { class: "lede" },
          `${plural(fg.nodes.length, "file")} and ${plural(fg.edges.length, "import link")}. Files that import each other settle close together; dot size follows how many files import it. Hover to follow a file's links, click to select, double-click to open its survey.`,
        ),
      ),
    ),
  );
  if (!fg.nodes.length) {
    plate.append(h("p", { class: "empty" }, "No files in this index."));
    return { plate, margin };
  }

  const frame = h("div", { class: "neatline", role: "img", "aria-label": `Import network of ${ov.repo_name}. The list of most imported files in the margin is the keyboard route.` });
  const holder = h("div", { class: "sigma" });
  const note = h("div", { class: "map-note" }, "laying out\u2026");
  frame.append(holder, note);
  plate.append(frame);

  let showTypes = params.get("types") === "1";
  let showTests = true;
  const g = new Graph({ type: "directed", allowSelfLoops: false });
  for (const n of fg.nodes) {
    g.addNode(String(n.id), {
      label: basename(n.path),
      size: Math.min(13, 1.8 + 0.55 * Math.sqrt(n.fan_in)),
      color: n.cycle != null ? OXIDE : n.test ? INK_MUTED : INK,
      zIndex: n.cycle != null ? 2 : 1,
      x: 0,
      y: 0,
    });
  }
  for (const e of fg.edges) {
    const key = `${e.s}>${e.t}`;
    if (g.hasEdge(key)) continue;
    g.addDirectedEdgeWithKey(key, String(e.s), String(e.t), {
      size: e.cycle ? 1.4 : 0.5,
      color: e.cycle ? OXIDE : INK_HAIR,
      typeOnly: e.type_only,
      cycle: e.cycle,
      zIndex: e.cycle ? 2 : 0,
    });
  }

  const top = (path: string) => path.split("/").slice(0, 2).join("/");
  const cached = fg.nodes.every((n) => positions.has(String(n.id)));
  const run = () => {
    if (cached) {
      g.forEachNode((n) => g.mergeNodeAttributes(n, positions.get(n)!));
    } else {
      seedPositions(g, (n) => top(byId.get(Number(n))?.path ?? ""));
      layout(g, fg.nodes.length > 3000 ? 80 : 300);
      g.forEachNode((n, a) => positions.set(n, { x: a.x as number, y: a.y as number }));
    }
  };

  let hovered: string | null = null;
  let selected: string | null = null;
  let neighbours = new Set<string>();
  const renderer = await new Promise<ReturnType<typeof makeRenderer>>((resolve) => {
    // Let the "laying out" note paint before the layout blocks the thread.
    requestAnimationFrame(() =>
      setTimeout(() => {
        run();
        const r = makeRenderer(g, holder, {
          defaultEdgeType: "line",
          nodeReducer: (node, data) => {
            const f = byId.get(Number(node));
            const res = { ...data };
            if (!showTests && f?.test) res.hidden = true;
            const focus = hovered ?? selected;
            if (focus && node !== focus && !neighbours.has(node)) {
              res.color = "#d9d0bd";
              res.label = "";
              res.zIndex = 0;
            }
            if (focus && (node === focus || (neighbours.size <= LABEL_ALL_NEIGHBOURS && neighbours.has(node)))) res.forceLabel = true;
            if (node === selected) res.highlighted = true;
            return res;
          },
          edgeReducer: (edge, data) => {
            const res = { ...data };
            if (data.typeOnly && !showTypes) res.hidden = true;
            const [s, t] = g.extremities(edge);
            if (!showTests && (byId.get(Number(s))?.test || byId.get(Number(t))?.test)) res.hidden = true;
            const focus = hovered ?? selected;
            if (focus) {
              if (s === focus || t === focus) {
                res.color = data.cycle ? OXIDE : s === focus ? INK : "#625a4c";
                res.size = 1.3;
                res.zIndex = 3;
                res.type = "arrow";
              } else {
                res.hidden = true;
              }
            }
            return res;
          },
        });
        resolve(r);
      }, 30),
    );
  });
  note.textContent = `${plural(fg.nodes.length, "file")} \u00b7 ${plural(fg.edges.length, "link")} \u00b7 ForceAtlas2 layout`;

  const setFocus = (node: string | null) => {
    neighbours = node ? new Set([...g.inNeighbors(node), ...g.outNeighbors(node)]) : new Set();
  };
  renderer.on("enterNode", ({ node }) => {
    hovered = node;
    setFocus(node);
    renderer.refresh({ skipIndexation: true });
  });
  renderer.on("leaveNode", () => {
    hovered = null;
    setFocus(selected);
    renderer.refresh({ skipIndexation: true });
  });
  renderer.on("clickNode", ({ node }) => select(node, true));
  renderer.on("doubleClickNode", ({ node, event }) => {
    event.preventSigmaDefault();
    location.hash = `#/file/${node}`;
  });
  renderer.on("clickStage", () => select(null));

  const selBox = h("section", { "aria-live": "polite" });
  /** `reveal` scrolls the margin (its own scroll box on wide screens, never the page) down to
   * the box, for a selection made on the graph; a click in the list leaves the list in place. */
  function select(node: string | null, reveal = false) {
    selected = node;
    setFocus(node);
    renderer.refresh({ skipIndexation: true });
    selBox.replaceChildren();
    if (!node) return;
    const f = byId.get(Number(node));
    if (!f) return;
    if (reveal) requestAnimationFrame(() => margin.scrollTo({ top: margin.scrollHeight }));
    selBox.append(
      h("h2", {}, "Selected file"),
      h("p", { class: "mono", style: "margin:0 0 8px" }, wrapPath(f.path)),
      factsTable([
        ["Language", LANG_NAMES[f.lang] ?? f.lang],
        ["Imports", f.fan_out],
        ["Imported by", f.fan_in],
        ["Code lines", f.code_lines],
        ["Cycle", f.cycle != null ? h("span", { class: "oxide" }, "runtime cycle") : "none"],
      ]),
      h(
        "p",
        { style: "margin:10px 0 0;display:flex;gap:14px;flex-wrap:wrap" },
        h("a", { href: `#/file/${f.id}` }, "Survey"),
        h("a", { href: `#/impact/${f.id}` }, "Change impact"),
        h("a", { href: `#/map?file=${f.id}` }, "On the map"),
      ),
    );
  }

  const toggles = h(
    "section",
    {},
    h("h2", {}, "Show"),
    h(
      "label",
      { class: "toggle" },
      h("input", {
        type: "checkbox",
        checked: showTypes,
        onchange: (e: Event) => {
          showTypes = (e.target as HTMLInputElement).checked;
          renderer.refresh({ skipIndexation: true });
        },
      }),
      "Type-only imports",
    ),
    h(
      "label",
      { class: "toggle", style: "margin-top:6px" },
      h("input", {
        type: "checkbox",
        checked: showTests,
        onchange: (e: Event) => {
          showTests = (e.target as HTMLInputElement).checked;
          renderer.refresh({ skipIndexation: true });
        },
      }),
      "Test files",
    ),
  );
  const mostImported = [...fg.nodes].sort((a, b) => b.fan_in - a.fan_in).slice(0, 14);
  margin.append(
    h(
      "section",
      {},
      h("h2", {}, "Legend"),
      h(
        "div",
        { class: "legend" },
        legendDot(INK, 6),
        h("span", {}, "File; larger when more files import it"),
        legendDot(OXIDE, 5),
        h("span", {}, "File in a runtime import cycle"),
        legendDot(INK_MUTED, 4),
        h("span", {}, "Test file"),
      ),
    ),
    toggles,
    h(
      "section",
      {},
      h("h2", {}, "Most imported"),
      h(
        "ul",
        { class: "list" },
        mostImported.map((f) =>
          h(
            "li",
            {},
            h(
              "button",
              {
                type: "button",
                class: "p",
                onclick: () => {
                  select(String(f.id));
                  focusNode(renderer, String(f.id));
                },
              },
              wrapPath(f.path),
            ),
            h("span", { class: "n" }, `${fmt(f.fan_in)}`),
          ),
        ),
      ),
    ),
    selBox,
  );
  const focus = params.get("file");
  if (focus && g.hasNode(focus)) {
    select(focus, true);
    setTimeout(() => focusNode(renderer, focus), 60);
  }
  return { plate, margin, dispose: () => renderer.kill() };
}

function legendDot(color: string, r: number): HTMLElement {
  const span = h("span", {});
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("width", "26");
  svg.setAttribute("height", "18");
  svg.setAttribute("aria-hidden", "true");
  const c = document.createElementNS("http://www.w3.org/2000/svg", "circle");
  c.setAttribute("cx", "13");
  c.setAttribute("cy", "9");
  c.setAttribute("r", String(r));
  c.setAttribute("fill", color);
  svg.append(c);
  span.append(svg);
  return span;
}
