// Small DOM helpers: no framework, the views build their own elements.

type Attrs = Record<string, string | number | boolean | null | undefined | EventListener>;
type Child = Node | string | number | null | undefined | false | Child[];

export function h<K extends keyof HTMLElementTagNameMap>(tag: K, attrs: Attrs = {}, ...children: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k.startsWith("on") && typeof v === "function") {
      el.addEventListener(k.slice(2).toLowerCase(), v as EventListener);
    } else if (k === "class") {
      el.className = String(v);
    } else if (k === "text") {
      el.textContent = String(v);
    } else if (v === true) {
      el.setAttribute(k, "");
    } else {
      el.setAttribute(k, String(v));
    }
  }
  append(el, children);
  return el;
}

function append(el: Node, children: Child[]) {
  for (const c of children) {
    if (c == null || c === false) continue;
    if (Array.isArray(c)) append(el, c);
    else el.appendChild(typeof c === "string" || typeof c === "number" ? document.createTextNode(String(c)) : c);
  }
}

/** Children for append() and replaceChildren(), with the empty ones left out. */
export function kids(...c: (Node | string | null | undefined | false)[]): (Node | string)[] {
  return c.filter((x): x is Node | string => x != null && x !== false);
}

const SVG_NS = "http://www.w3.org/2000/svg";

export function s<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number | null | undefined> = {}, ...children: (SVGElement | string | null | undefined | false)[]): SVGElementTagNameMap[K] {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null) continue;
    el.setAttribute(k, String(v));
  }
  // A font-size attribute is only a presentation hint: any CSS rule that sets font-size beats it,
  // and .mono's 0.86em drew chart labels at about 12.9 units where the code, and its label
  // placement, asked for 10.5 to 12.5. The same size as an inline style wins over class rules.
  const size = attrs["font-size"];
  if (size != null && !el.style.fontSize) el.style.fontSize = typeof size === "number" ? `${size}px` : size;
  for (const c of children) {
    if (c == null || c === false) continue;
    el.appendChild(typeof c === "string" ? document.createTextNode(c) : c);
  }
  return el;
}

export const nf = new Intl.NumberFormat("en-US");
export const fmt = (n: number) => nf.format(Math.round(n));
export const pct = (x: number) => `${(x * 100).toFixed(x < 0.1 ? 1 : 0)}%`;

export const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

export function date(ts: number | null | undefined): string {
  if (!ts) return "unknown";
  const d = new Date(ts * 1000);
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}

export function monthLabel(label: string): string {
  const [y, m] = label.split("-");
  const i = Number(m) - 1;
  return i >= 0 && i < 12 ? `${MONTHS[i]} ${y}` : label;
}

export function basename(path: string): string {
  const i = path.lastIndexOf("/");
  return i < 0 ? path : path.slice(i + 1);
}

export function dirname(path: string): string {
  const i = path.lastIndexOf("/");
  return i < 0 ? "" : path.slice(0, i);
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${fmt(n)} ${n === 1 ? one : many}`;
}

export const LANG_NAMES: Record<string, string> = {
  typescript: "TypeScript",
  tsx: "TSX",
  javascript: "JavaScript",
  python: "Python",
  rust: "Rust",
  go: "Go",
};

/** The file name, with its folder when the name alone says little (`index.ts`, `App.tsx`). */
/** File names that many folders share: shown with their folder so that two of them can be told apart. */
const COMMON_NAMES = /^(index|main|mod|lib|types|utils|constants|App|__init__|__main__|base|models|views|helpers|common|config|settings)\./;

/** What a cycle is called when it closes only through imports that do not run while a file loads:
 * type imports (erased by TypeScript, or under Python's TYPE_CHECKING) or imports inside a function. */
export const SOFT_CYCLE = "type/deferred cycle";

export function shortName(path: string): string {
  const base = basename(path);
  const parent = basename(dirname(path));
  return COMMON_NAMES.test(base) && parent ? `${parent}/${base}` : base;
}

/** A path that may break after each slash rather than inside a name. */
export function wrapPath(path: string): (string | HTMLElement)[] {
  const out: (string | HTMLElement)[] = [];
  path.split("/").forEach((part, i, all) => {
    out.push(i < all.length - 1 ? `${part}/` : part);
    if (i < all.length - 1) out.push(document.createElement("wbr"));
  });
  return out;
}

export function fileLink(f: { id: number; path: string }, label?: string): HTMLAnchorElement {
  return h("a", { href: `#/file/${f.id}`, class: "p" }, label ?? wrapPath(f.path));
}

export function factsTable(rows: [string, string | number | Node][]): HTMLTableElement {
  return h(
    "table",
    { class: "facts-table" },
    h(
      "tbody",
      {},
      rows.map(([k, v]) => h("tr", {}, h("td", {}, k), h("td", {}, typeof v === "number" ? fmt(v) : v))),
    ),
  );
}

/** Text size in the canvas: fonts must be loaded before measuring. */
export async function fontsReady(): Promise<void> {
  try {
    await Promise.all([
      document.fonts.load('13px "Source Serif 4"'),
      document.fonts.load('italic 13px "Source Serif 4"'),
      document.fonts.load('600 13px "Source Serif 4"'),
      document.fonts.load('12px "IBM Plex Mono"'),
    ]);
  } catch {
    // Fall back to system fonts.
  }
}

export function debounce<A extends unknown[]>(fn: (...a: A) => void, ms: number): (...a: A) => void {
  let t: number | undefined;
  return (...a: A) => {
    window.clearTimeout(t);
    t = window.setTimeout(() => fn(...a), ms);
  };
}

/** A view returns its root element and a cleanup function run when the route changes. */
export interface View {
  plate: HTMLElement;
  margin?: HTMLElement;
  wide?: boolean;
  dispose?: () => void;
}
