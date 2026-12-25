// Plate III: import cycles. Each strongly connected group of files drawn on its own, its shortest
// loop in heavy oxide, with the members and the loop listed for reading.

import Graph from "graphology";
import { api, type Cycle, type FileNode, type Overview } from "../api";
import { basename, fileLink, fmt, h, plural, shortName, type View } from "../dom";
import { INK, INK_FAINT, layout, makeRenderer, OXIDE, OXIDE_FAINT } from "../graphkit";

export async function cyclesView(ov: Overview, selectedId: number | null): Promise<View> {
  const [cycles, fg] = await Promise.all([api.cycles(), api.files()]);
  const byId = new Map<number, FileNode>(fg.nodes.map((n) => [n.id, n]));
  const plate = h("section", { class: "plate", "aria-labelledby": "plate-h" });
  const margin = h("aside", { class: "margin", "aria-label": "Cycles" });
  const runtime = cycles.filter((c) => c.runtime);
  const typeOnly = cycles.filter((c) => !c.runtime);
  // What "never runs when a file loads" means depends on the languages of the repository.
  const langs = new Set(ov.languages.map((l) => l.lang));
  const ecma = ["typescript", "tsx", "javascript"].some((l) => langs.has(l));
  const python = langs.has("python");
  const typed = python || langs.has("typescript") || langs.has("tsx");
  const softKinds = [typed ? "type imports" : null, ecma || python ? "imports inside a function, which run only when it is called" : null].filter(Boolean).join(", or ");
  plate.append(
    h(
      "div",
      { class: "plate-title" },
      h(
        "div",
        {},
        h("h1", { id: "plate-h" }, h("span", { class: "num" }, "PLATE III"), "Import cycles"),
        h(
          "p",
          { class: "lede" },
          `Files in a cycle import each other in a loop, so none of them can be loaded, tested or moved alone. ${ov.repo_name} has ${plural(runtime.length, "runtime cycle")} through ${plural(ov.files_in_runtime_cycles, "file")}, and ${plural(typeOnly.length, "more cycle")} that close only through imports that never run when a file loads${softKinds ? `: ${softKinds}` : ""}.`,
        ),
      ),
    ),
  );
  if (!cycles.length) {
    plate.append(h("p", { class: "empty" }, "No import cycles: every file can be loaded after the files it imports."));
    return { plate, margin };
  }
  const current: Cycle = cycles.find((c) => c.id === selectedId) ?? runtime[0] ?? cycles[0];
  const members = new Set(current.files.map((f) => f.id));
  const loop = current.sample.map((f) => f.id);
  const loopEdges = new Set<string>();
  for (let i = 0; i < loop.length; i++) loopEdges.add(`${loop[i]}>${loop[(i + 1) % loop.length]}`);

  const frame = h("div", {
    class: "neatline",
    role: "img",
    "aria-label": `Cycle of ${current.size} files. Its shortest loop and its members are listed below the drawing.`,
  });
  const holder = h("div", { class: "sigma" });
  const note = h("div", { class: "map-note" }, `${plural(current.size, "file")} \u00b7 ${plural(current.edges, "import link")} inside the cycle \u00b7 heavy line: shortest loop`);
  frame.append(holder, note);
  plate.append(frame);

  // Members sit on a wide ellipse: the shortest loop first, as one arc centred on the ellipse's right
  // end, where neighbours stack vertically and their labels do not collide; then the rest grouped by
  // folder. Very large tangles get a force layout instead.
  const g = new Graph({ type: "directed" });
  const rest = current.files
    .filter((f) => !loop.includes(f.id))
    .sort((a, b) => a.path.localeCompare(b.path))
    .map((f) => f.id);
  const order = [...loop, ...rest];
  order.forEach((id, i) => {
    const f = byId.get(id);
    const angle = ((i - (loop.length - 1) / 2) / order.length) * Math.PI * 2;
    g.addNode(String(id), {
      label: f ? shortName(f.path) : String(id),
      x: Math.cos(angle) * 240,
      y: Math.sin(angle) * 100,
      size: loop.includes(id) ? 7 : 4 + Math.min(4, Math.sqrt(f?.fan_in ?? 0)),
      color: current.runtime ? OXIDE : INK,
      zIndex: loop.includes(id) ? 2 : 1,
      // Forced labels skip sigma's collision grid: force only the loop, and every label of a small cycle.
      forceLabel: order.length <= 16 || loop.includes(id),
    });
  });
  const inCount = new Map<number, number>();
  const outCount = new Map<number, number>();
  for (const e of fg.edges) {
    if (!members.has(e.s) || !members.has(e.t)) continue;
    if (current.runtime && (e.type_only || e.deferred)) continue;
    const key = `${e.s}>${e.t}`;
    const onLoop = loopEdges.has(key);
    g.addDirectedEdgeWithKey(key, String(e.s), String(e.t), {
      size: onLoop ? 3 : 0.9,
      color: onLoop ? (current.runtime ? OXIDE : INK) : e.deferred ? INK_FAINT : current.runtime ? OXIDE_FAINT : INK_FAINT,
      zIndex: onLoop ? 2 : 0,
    });
    outCount.set(e.s, (outCount.get(e.s) ?? 0) + 1);
    inCount.set(e.t, (inCount.get(e.t) ?? 0) + 1);
  }
  if (g.order > 60) layout(g, 260);
  const renderer = makeRenderer(g, holder, { labelRenderedSizeThreshold: g.order <= 60 ? 0 : 6, labelDensity: 1, stagePadding: 60 });
  renderer.on("doubleClickNode", ({ node, event }) => {
    event.preventSigmaDefault();
    location.hash = `#/file/${node}`;
  });
  renderer.on("clickNode", ({ node }) => {
    location.hash = `#/file/${node}`;
  });

  // The loop, readable without the drawing.
  const chain = h("ol", { class: "chain", style: "margin:0;padding:0;list-style:none;display:flex;flex-wrap:wrap;gap:4px 8px;align-items:baseline" });
  current.sample.forEach((f) => {
    chain.append(h("li", { style: "display:contents" }, fileLink(f), h("span", { class: "faint", "aria-hidden": "true" }, "\u2192")));
  });
  if (current.sample[0]) chain.append(h("li", { style: "display:contents" }, h("span", { class: "mono faint" }, basename(current.sample[0].path))));
  plate.append(
    h("div", { class: "section" }, h("h2", {}, `Shortest loop \u00b7 ${plural(current.sample.length, "step")}`), chain),
    h(
      "table",
      { class: "ledger" },
      h("caption", {}, "Members"),
      h("thead", {}, h("tr", {}, h("th", {}, "File"), h("th", { class: "r" }, "Imports in cycle"), h("th", { class: "r" }, "Imported in cycle"), h("th", { class: "r" }, "Code lines"))),
      h(
        "tbody",
        {},
        current.files
          .map((f) => ({ f, out: outCount.get(f.id) ?? 0, inn: inCount.get(f.id) ?? 0 }))
          .sort((a, b) => b.out + b.inn - (a.out + a.inn))
          .map(({ f, out, inn }) =>
            h("tr", {}, h("td", { class: "mono" }, fileLink(f)), h("td", { class: "num" }, out), h("td", { class: "num" }, inn), h("td", { class: "num" }, fmt(byId.get(f.id)?.code_lines ?? 0))),
          ),
      ),
    ),
  );

  const item = (c: Cycle, n: number) =>
    h(
      "li",
      { style: "display:block" },
      h(
        "a",
        { href: `#/cycles/${c.id}`, "aria-current": c.id === current.id ? "true" : null, style: `display:block;text-decoration:none;padding:2px 0;${c.id === current.id ? "font-weight:600" : ""}` },
        h("span", { class: c.runtime ? "oxide" : "" }, `Cycle ${n}`),
        ` \u00b7 ${plural(c.size, "file")}`,
        h("div", { class: "mono faint", style: "font-size:11.5px;font-weight:400" }, c.sample.map((f) => shortName(f.path)).join(" \u2192 ")),
      ),
    );
  margin.append(
    h("section", {}, h("h2", {}, `Runtime cycles \u00b7 ${runtime.length}`), runtime.length ? h("ul", { class: "list" }, runtime.map((c, i) => item(c, i + 1))) : h("p", { class: "muted", style: "margin:0" }, "None.")),
    h(
      "section",
      {},
      h("h2", {}, `Only through type or deferred imports \u00b7 ${typeOnly.length}`),
      typeOnly.length ? h("ul", { class: "list" }, typeOnly.map((c, i) => item(c, runtime.length + i + 1))) : h("p", { class: "muted", style: "margin:0" }, "None."),
    ),
    h(
      "p",
      { class: "note" },
      ...(ecma
        ? ["In TypeScript and JavaScript these cycles go through ", h("code", {}, "import type"), ", through imports whose names are used only as types, or through ", h("code", {}, "require()"), " and ", h("code", {}, "import()"), " inside a function. "]
        : []),
      ...(python ? ["In Python they go through imports placed inside a function or under ", h("code", {}, "if TYPE_CHECKING:"), ". "] : []),
      "They cost nothing when the files load, but still tie the files together for readers and tools.",
    ),
  );
  return { plate, margin, dispose: () => renderer.kill() };
}

