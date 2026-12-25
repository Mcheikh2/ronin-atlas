// Plate VII: dead code candidates, orphan files and imports that lead nowhere. Everything here is
// a candidate found by static reading; the plate says so and says why each one was listed.

import { api, type DeadCode, type Overview, type Unresolved } from "../api";
import { basename, dirname, fileLink, fmt, h, plural, type View, wrapPath } from "../dom";

type Filter = "all" | "high" | "medium";

export async function deadView(ov: Overview): Promise<View> {
  const [dead, unresolved] = await Promise.all([api.dead(), api.unresolved()]);
  const plate = h("section", { class: "plate", "aria-labelledby": "plate-h" });
  const margin = h("aside", { class: "margin", "aria-label": "How candidates are found" });
  const high = dead.symbols.filter((x) => x.confidence === "high").length;
  plate.append(
    h(
      "div",
      { class: "plate-title" },
      h(
        "div",
        {},
        h("h1", { id: "plate-h" }, h("span", { class: "num" }, "PLATE VII"), "Dead code"),
        h(
          "p",
          { class: "lede" },
          `${plural(dead.symbols.length, "symbol")} that nothing in the repository refers to (${fmt(high)} with high confidence), ${plural(dead.orphans.length, "file")} that nothing imports, and ${plural(unresolved.length, "import")} that could not be followed. These are candidates: confirm each one before deleting it.`,
        ),
      ),
    ),
  );

  let filter: Filter = "all";
  let text = "";
  const seg = h(
    "div",
    { class: "seg", role: "group", "aria-label": "Confidence" },
    (["all", "high", "medium"] as Filter[]).map((f) =>
      h(
        "button",
        {
          type: "button",
          "aria-pressed": String(f === filter),
          onclick: (e: Event) => {
            filter = f;
            seg.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(b === e.currentTarget)));
            render();
          },
        },
        f === "all" ? "All" : f === "high" ? "High" : "Medium",
      ),
    ),
  );
  const search = h("input", {
    type: "search",
    placeholder: "Filter by path or name",
    "aria-label": "Filter candidates by path or name",
    style: "font:13px var(--mono);padding:5px 9px;width:260px;background:var(--paper);border:1px solid var(--rule);color:var(--ink)",
  });
  search.addEventListener("input", () => {
    text = search.value.trim().toLowerCase();
    render();
  });
  const count = h("span", { class: "faint", role: "status", style: "font-size:13px" });
  plate.append(h("div", { style: "display:flex;gap:16px;align-items:center;flex-wrap:wrap" }, seg, search, count));

  const tableWrap = h("div", {});
  plate.append(tableWrap);
  const render = () => {
    const rows = dead.symbols.filter((x) => (filter === "all" || x.confidence === filter) && (!text || x.file.path.toLowerCase().includes(text) || x.name.toLowerCase().includes(text)));
    count.textContent = `${plural(rows.length, "candidate")} shown`;
    tableWrap.replaceChildren(symbolsTable(rows));
  };
  render();
  plate.append(h("div", { class: "survey", style: "margin-top:10px" }, orphansBlock(dead), unresolvedBlock(unresolved)));

  margin.append(
    h(
      "section",
      {},
      h("h2", {}, "How they are found"),
      h(
        "p",
        { style: "margin:0 0 8px;font-size:13.5px" },
        "A symbol is listed when no resolved call, no import and no use of its name anywhere outside its own body refers to it. Tests, entry points, decorated functions, trait implementations, default exports and the public API of entry files (index.ts, lib.rs, __init__.py) are never listed.",
      ),
      h("p", { style: "margin:0 0 8px;font-size:13.5px" }, h("strong", {}, "High"), ": not exported and never referenced. ", h("strong", {}, "Medium"), ": exported but unused in this repository, or a method that dynamic dispatch could still reach."),
      h("p", { class: "note" }, dead.note),
    ),
    h(
      "section",
      {},
      h("h2", {}, "What static reading misses"),
      h(
        "ul",
        { style: "margin:0;padding-left:18px;font-size:13.5px" },
        h("li", {}, "names built at run time: reflection, getattr, string keys"),
        h("li", {}, "code loaded by a framework from configuration or file names"),
        h("li", {}, "public API used by other repositories"),
        h("li", {}, "code generated at build time"),
      ),
    ),
    h("section", {}, h("h2", {}, "In this survey"), h("p", { style: "margin:0;font-size:13.5px" }, `${fmt(ov.functions)} functions and ${fmt(ov.symbols)} symbols read in ${plural(ov.files, "file")}.`)),
  );
  return { plate, margin };
}

function symbolsTable(rows: DeadCode["symbols"]): HTMLElement {
  if (!rows.length) return h("p", { class: "empty" }, "No candidates match.");
  const shown = rows.slice(0, 600);
  return h(
    "div",
    {},
    h(
      "table",
      { class: "ledger" },
      h("thead", {}, h("tr", {}, h("th", {}, "Confidence"), h("th", {}, "Symbol"), h("th", {}, "Kind"), h("th", {}, "File"), h("th", { class: "r" }, "Line"), h("th", { class: "r" }, "Lines"), h("th", {}, "Why"))),
      h(
        "tbody",
        {},
        shown.map((x) =>
          h(
            "tr",
            {},
            h("td", {}, h("span", { class: x.confidence === "high" ? "tag ink" : "tag" }, x.confidence)),
            h("td", { class: "mono" }, x.container ? h("span", { class: "faint" }, `${x.container}.`) : null, x.name),
            h("td", { class: "muted" }, x.kind),
            h(
              "td",
              {},
              h("a", { href: `#/file/${x.file.id}`, class: "mono", style: "font-size:12.5px" }, basename(x.file.path)),
              h("div", { class: "faint", style: "font-size:11.5px;line-height:1.3" }, wrapPath(dirname(x.file.path) || "(root)")),
            ),
            h("td", { class: "num" }, x.line),
            h("td", { class: "num" }, x.lines),
            h("td", { class: "muted", style: "font-size:13px" }, x.reason),
          ),
        ),
      ),
    ),
    rows.length > shown.length ? h("p", { class: "faint" }, `Showing the first ${fmt(shown.length)} of ${fmt(rows.length)}; filter to narrow the list.`) : null,
  );
}

function orphansBlock(dead: DeadCode): HTMLElement {
  return h(
    "div",
    { class: "section" },
    h("h2", {}, `Orphan files \u00b7 ${dead.orphans.length}`),
    dead.orphans.length
      ? h(
          "ul",
          { class: "list" },
          dead.orphans.map((o) => h("li", { style: "flex-direction:column;align-items:flex-start;gap:0" }, fileLink(o.file), h("span", { class: "faint", style: "font-size:12.5px" }, o.reason))),
        )
      : h("p", { class: "muted", style: "margin:0" }, "Every file is imported by another, or is an entry point."),
  );
}

function unresolvedBlock(list: Unresolved[]): HTMLElement {
  return h(
    "div",
    { class: "section" },
    h("h2", {}, `Imports that lead nowhere \u00b7 ${list.length}`),
    list.length
      ? h(
          "table",
          { class: "ledger" },
          h("thead", {}, h("tr", {}, h("th", {}, "Import"), h("th", {}, "In"), h("th", {}, "Why"))),
          h(
            "tbody",
            {},
            list.slice(0, 200).map((u) =>
              h("tr", {}, h("td", { class: "mono" }, u.spec), h("td", { class: "mono" }, fileLink(u.file), `:${u.line}`), h("td", { class: "muted", style: "font-size:13px" }, u.reason)),
            ),
          ),
        )
      : h("p", { class: "muted", style: "margin:0" }, "Every local import was resolved to a file, a package or an asset."),
  );
}
