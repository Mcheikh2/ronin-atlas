// Types mirror crates/atlas-core/src/query.rs; the server returns them as JSON.

export interface FileRef {
  id: number;
  path: string;
}

export interface Overview {
  repo_name: string;
  repo_root: string;
  indexed_at: number | null;
  atlas_version: string | null;
  files: number;
  lines: number;
  code_lines: number;
  symbols: number;
  functions: number;
  languages: { lang: string; files: number; code_lines: number }[];
  file_edges: number;
  symbol_edges: number;
  imports: { total: number; file: number; external: number; asset: number; unresolved: number };
  runtime_cycles: number;
  files_in_runtime_cycles: number;
  cycles_with_type_imports: number;
  dead_candidates: number;
  dead_high: number;
  orphans: number;
  skipped_files: number;
  externals: { name: string; files: number }[];
  git: { commits: number; authors: number; first_ts: number | null; last_ts: number | null; head: string | null; shallow: boolean } | null;
}

export interface FileNode {
  id: number;
  path: string;
  lang: string;
  lines: number;
  code_lines: number;
  complexity: number;
  max_nesting: number;
  functions: number;
  test: boolean;
  fan_in: number;
  fan_out: number;
  cycle: number | null;
  cycle_all: number | null;
  dead: number;
  orphan: string | null;
  commits: number;
  churn: number;
  authors: number;
  last_ts: number | null;
}

export interface FileEdge {
  s: number;
  t: number;
  imports: number;
  type_only: boolean;
  /** No import behind it runs when the file loads (type-only, or inside a Python function). */
  deferred: boolean;
  calls: number;
  cycle: boolean;
  cycle_all: boolean;
}

export interface FileGraph {
  nodes: FileNode[];
  edges: FileEdge[];
}

export interface Cycle {
  id: number;
  runtime: boolean;
  size: number;
  edges: number;
  files: FileRef[];
  sample: FileRef[];
}

export interface SymbolOut {
  ord: number;
  name: string;
  kind: string;
  container: string | null;
  parent: number | null;
  exported: boolean;
  start_line: number;
  end_line: number;
  complexity: number;
  max_nesting: number;
  flags: string[];
  dead: { confidence: string; reason: string } | null;
  callers: number;
  callees: number;
}

export interface ImportOut {
  line: number;
  spec: string;
  kind: string;
  type_only: boolean;
  elided: boolean;
  /** Python: inside a function, so it runs only when the function is called. */
  deferred: boolean;
  reexport: boolean;
  status: "file" | "external" | "asset" | "unresolved";
  detail: string | null;
  targets: FileRef[];
}

export interface FileHistory {
  commits: number;
  added: number;
  deleted: number;
  authors: number;
  first_ts: number;
  last_ts: number;
  top_author: string;
  top_author_share: number;
  months: { month: string; commits: number; added: number; deleted: number }[];
  top_authors: { author: string; commits: number }[];
  recent: { hash: string; ts: number; author: string; subject: string; added: number; deleted: number }[];
}

export interface FileDetail {
  file: FileNode;
  symbols: SymbolOut[];
  imports: ImportOut[];
  imported_by: { file: FileRef; imports: number; type_only: boolean; deferred: boolean; calls: number }[];
  history: FileHistory | null;
  cochange: { path: string; id: number | null; shared: number; degree: number; linked: boolean }[];
  cycle: Cycle | null;
}

export interface SymNode {
  key: string;
  file_id: number;
  path: string;
  ord: number;
  name: string;
  kind: string;
  container: string | null;
  local: boolean;
  complexity: number;
  dead: boolean;
}

export interface SymbolGraph {
  file: FileRef;
  nodes: SymNode[];
  edges: { s: string; t: string; kind: string; confidence: string; count: number }[];
}

export interface Hotspots {
  has_history: boolean;
  max_complexity: number;
  max_commits: number;
  files: { id: number; path: string; lang: string; code_lines: number; complexity: number; commits: number; churn: number; authors: number; score: number }[];
}

export interface Timeline {
  bucket: string;
  periods: { label: string; start_ts: number; commits: number; authors: number; added: number; deleted: number; files_touched: number; files_first_seen: number }[];
  areas: { area: string; churn: number[]; total: number }[];
  boundary_ts: number | null;
}

export interface Impact {
  target: FileRef;
  symbol: string | null;
  include_type_imports: boolean;
  total_files: number;
  affected: { file: FileRef; distance: number; via: number | null; test: boolean }[];
  affected_share: number;
  tests_affected: number;
  by_distance: number[];
  symbols: { file: FileRef; ord: number; name: string; distance: number }[];
  hidden_coupling: { file: FileRef; shared: number; degree: number }[];
}

export interface SearchResult {
  files: FileRef[];
  symbols: { file: FileRef; ord: number; name: string; kind: string; container: string | null; line: number }[];
}

export interface DeadCode {
  note: string;
  symbols: { file: FileRef; ord: number; name: string; kind: string; container: string | null; line: number; lines: number; confidence: string; reason: string }[];
  orphans: { file: FileRef; reason: string }[];
}

export interface Unresolved {
  file: FileRef;
  line: number;
  spec: string;
  kind: string;
  reason: string;
}

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}

const cache = new Map<string, Promise<unknown>>();

async function fetchJson<T>(path: string): Promise<T> {
  const res = await fetch(path, { headers: { Accept: "application/json" } });
  const text = await res.text();
  let body: unknown = null;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    throw new ApiError(`The server sent something that is not JSON (${res.status}).`, res.status);
  }
  if (!res.ok) {
    const msg = (body as { error?: string } | null)?.error ?? `Request failed with status ${res.status}.`;
    throw new ApiError(msg, res.status);
  }
  return body as T;
}

/** GET with a per-session cache: the index does not change while a page is open. */
export function get<T>(path: string, fresh = false): Promise<T> {
  if (!fresh && cache.has(path)) return cache.get(path) as Promise<T>;
  const p = fetchJson<T>(path);
  cache.set(path, p);
  p.catch(() => cache.delete(path));
  return p;
}

export const api = {
  overview: () => get<Overview>("api/overview"),
  files: () => get<FileGraph>("api/files"),
  cycles: () => get<Cycle[]>("api/cycles"),
  file: (id: number) => get<FileDetail>(`api/file/${id}`),
  symbols: (id: number) => get<SymbolGraph>(`api/file/${id}/symbols`),
  hotspots: (limit = 400) => get<Hotspots>(`api/hotspots?limit=${limit}`),
  timeline: (bucket: "month" | "week") => get<Timeline>(`api/timeline?bucket=${bucket}`),
  impact: (file: number, symbol: number | null, types: boolean) =>
    get<Impact>(`api/impact?file=${file}${symbol != null ? `&symbol=${symbol}` : ""}${types ? "&types=1" : ""}`),
  search: (q: string) => get<SearchResult>(`api/search?q=${encodeURIComponent(q)}&limit=12`),
  dead: () => get<DeadCode>("api/dead?limit=2000"),
  unresolved: () => get<Unresolved[]>("api/unresolved?limit=500"),
};
