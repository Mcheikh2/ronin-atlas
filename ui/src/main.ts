import "./style.css";
import { api, ApiError, type Overview, type SearchResult } from "./api";
import { drawContours } from "./contours";
import { date, debounce, fmt, h, type View } from "./dom";
import { cyclesView } from "./views/cycles";
import { deadView } from "./views/dead";
import { evolutionView } from "./views/evolution";
import { fileView } from "./views/file";
import { hotspotsView } from "./views/hotspots";
import { impactView } from "./views/impact";
import { mapView } from "./views/map";
import { networkView } from "./views/network";

const PLATES: { route: string; num: string; name: string }[] = [
  { route: "map", num: "I", name: "Map" },
  { route: "network", num: "II", name: "Network" },
  { route: "cycles", num: "III", name: "Cycles" },
  { route: "hotspots", num: "IV", name: "Hotspots" },
  { route: "evolution", num: "V", name: "Evolution" },
  { route: "impact", num: "VI", name: "Impact" },
  { route: "dead", num: "VII", name: "Dead code" },
];

type Route = (ov: Overview, args: string[], params: URLSearchParams) => Promise<View>;

const ROUTES: Record<string, Route> = {
  map: (ov, _a, p) => mapView(ov, p),
  network: (ov, _a, p) => networkView(ov, p),
  cycles: (ov, a) => cyclesView(ov, a[0] != null ? Number(a[0]) : null),
  hotspots: (ov) => hotspotsView(ov),
  evolution: (ov, _a, p) => evolutionView(ov, p),
  impact: (ov, a, p) => impactView(ov, a[0] != null ? Number(a[0]) : null, p),
  dead: (ov) => deadView(ov),
  file: (ov, a) => fileView(ov, Number(a[0])),
};

const app = document.getElementById("app")!;
const contours = document.getElementById("contours") as HTMLCanvasElement;
drawContours(contours);
window.addEventListener("resize", debounce(() => drawContours(contours), 150));

let current: View | null = null;
let renderToken = 0;

function parseHash(): { route: string; args: string[]; params: URLSearchParams } {
  const raw = location.hash.replace(/^#\/?/, "");
  const [path, query = ""] = raw.split("?");
  const parts = path.split("/").filter(Boolean);
  return { route: parts[0] ?? "map", args: parts.slice(1), params: new URLSearchParams(query) };
}

function masthead(ov: Overview): HTMLElement {
  const nav = h(
    "nav",
    { class: "plates", "aria-label": "Plates" },
    PLATES.map((p) => h("a", { href: `#/${p.route}`, "data-route": p.route }, h("span", { class: "num" }, p.num), p.name)),
  );
  const facts = [`${fmt(ov.files)} files`, `${fmt(ov.code_lines)} code lines`];
  if (ov.indexed_at) facts.push(`surveyed ${date(ov.indexed_at)}`);
  return h(
    "header",
    { class: "masthead" },
    h(
      "div",
      { class: "mark" },
      h("span", { class: "name" }, "Ronin Atlas"),
      h("span", { class: "repo" }, ov.repo_name || "repository"),
      h("span", { class: "meta" }, facts.join(" \u00b7 ")),
    ),
    nav,
    searchBox(),
  );
}

function searchBox(): HTMLElement {
  const input = h("input", {
    type: "search",
    placeholder: "Find a file or symbol  ( / )",
    "aria-label": "Find a file or symbol",
    role: "combobox",
    "aria-expanded": "false",
    "aria-controls": "search-results",
    "aria-autocomplete": "list",
    autocomplete: "off",
    spellcheck: "false",
  });
  const box = h("div", { class: "results", id: "search-results", role: "listbox", hidden: true });
  let options: { el: HTMLElement; href: string }[] = [];
  let active = -1;

  const close = () => {
    box.hidden = true;
    input.setAttribute("aria-expanded", "false");
    active = -1;
  };
  const setActive = (i: number) => {
    options.forEach((o, j) => o.el.setAttribute("aria-selected", String(j === i)));
    active = i;
    if (i >= 0) {
      options[i].el.scrollIntoView({ block: "nearest" });
      input.setAttribute("aria-activedescendant", options[i].el.id);
    }
  };
  const go = (href: string) => {
    close();
    input.value = "";
    location.hash = href;
  };
  const render = (q: string, res: SearchResult) => {
    box.replaceChildren();
    options = [];
    const add = (label: string, where: string, href: string) => {
      const el = h("div", { role: "option", id: `opt-${options.length}`, "aria-selected": "false" }, h("span", {}, label), h("span", { class: "where" }, where));
      el.addEventListener("mousedown", (e) => {
        e.preventDefault();
        go(href);
      });
      options.push({ el, href });
      box.append(el);
    };
    if (res.files.length) {
      box.append(h("h3", { class: "sc" }, "Files"));
      for (const f of res.files) add(f.path.split("/").pop() ?? f.path, f.path, `#/file/${f.id}`);
    }
    if (res.symbols.length) {
      box.append(h("h3", { class: "sc" }, "Symbols"));
      for (const s of res.symbols) add(`${s.container ? `${s.container}.` : ""}${s.name}`, `${s.kind} \u00b7 ${s.file.path}:${s.line}`, `#/file/${s.file.id}`);
    }
    if (!options.length) box.append(h("h3", {}, `Nothing named like \u201c${q}\u201d`));
    box.hidden = false;
    input.setAttribute("aria-expanded", "true");
    setActive(options.length ? 0 : -1);
  };
  const run = debounce(async (q: string) => {
    if (!q.trim()) return close();
    try {
      const res = await api.search(q.trim());
      if (input.value === q) render(q, res);
    } catch {
      close();
    }
  }, 120);

  input.addEventListener("input", () => run(input.value));
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" && options.length) {
      e.preventDefault();
      setActive((active + 1) % options.length);
    } else if (e.key === "ArrowUp" && options.length) {
      e.preventDefault();
      setActive((active - 1 + options.length) % options.length);
    } else if (e.key === "Enter" && active >= 0) {
      e.preventDefault();
      go(options[active].href);
    } else if (e.key === "Escape") {
      close();
      input.blur();
    }
  });
  input.addEventListener("blur", () => setTimeout(close, 100));
  document.addEventListener("keydown", (e) => {
    const t = e.target as HTMLElement;
    if (e.key === "/" && !(t instanceof HTMLInputElement) && !(t instanceof HTMLTextAreaElement)) {
      e.preventDefault();
      input.focus();
    }
  });
  return h("div", { class: "search", role: "search" }, h("span", { class: "glyph", "aria-hidden": "true" }), input, box);
}

function showError(err: unknown) {
  const msg = err instanceof Error ? err.message : String(err);
  const hint =
    err instanceof ApiError && err.status === 503
      ? "Index the repository with `atlas index <repo>`, then reload."
      : "Check that `atlas serve` is still running, then reload.";
  app.replaceChildren(
    h("div", { class: "error-box", role: "alert" }, h("h1", { style: "margin-top:0;font-weight:400" }, "The atlas could not be opened"), h("p", {}, msg), h("p", { class: "muted" }, hint)),
  );
}

async function start() {
  let ov: Overview;
  try {
    ov = await api.overview();
  } catch (err) {
    showError(err);
    return;
  }
  document.title = `${ov.repo_name} \u00b7 Ronin Atlas`;
  const head = masthead(ov);
  const sheet = h("main", { class: "sheet", id: "main" });
  app.replaceChildren(head, sheet);

  const render = async () => {
    const token = ++renderToken;
    const { route, args, params } = parseHash();
    const fn = ROUTES[route] ?? ROUTES.map;
    head.querySelectorAll<HTMLAnchorElement>(".plates a").forEach((a) => {
      if (a.dataset.route === route) a.setAttribute("aria-current", "page");
      else a.removeAttribute("aria-current");
    });
    current?.dispose?.();
    current = null;
    sheet.replaceChildren(h("p", { class: "loading", role: "status" }, "Drawing the plate\u2026"));
    try {
      const view = await fn(ov, args, params);
      if (token !== renderToken) {
        view.dispose?.();
        return;
      }
      current = view;
      sheet.classList.toggle("wide", !view.margin || !!view.wide);
      sheet.replaceChildren(view.plate, ...(view.margin ? [view.margin] : []));
      document.body.dataset.ready = route;
    } catch (err) {
      if (token !== renderToken) return;
      const msg = err instanceof Error ? err.message : String(err);
      sheet.replaceChildren(h("div", { class: "error-box", role: "alert" }, h("p", { style: "margin:0" }, msg)));
      document.body.dataset.ready = "error";
    }
  };
  window.addEventListener("hashchange", render);
  await render();
}

void start();
