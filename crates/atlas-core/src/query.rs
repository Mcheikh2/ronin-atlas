//! Read-only questions asked of an index. The HTTP API and `atlas query` both answer from here, so the
//! JSON they print is the same.

use std::collections::{HashMap, HashSet, VecDeque};

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::store::{Store, StoreError};

type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
pub struct FileRef {
    pub id: i64,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LangCount {
    pub lang: String,
    pub files: i64,
    pub code_lines: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportCounts {
    pub total: i64,
    pub file: i64,
    pub external: i64,
    pub asset: i64,
    pub unresolved: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitSummary {
    pub commits: i64,
    pub authors: i64,
    pub first_ts: Option<i64>,
    pub last_ts: Option<i64>,
    pub head: Option<String>,
    /// The clone is shallow: history before the boundary commit is not available.
    pub shallow: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExternalCount {
    pub name: String,
    pub files: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub repo_name: String,
    pub repo_root: String,
    pub indexed_at: Option<i64>,
    pub atlas_version: Option<String>,
    pub files: i64,
    pub lines: i64,
    pub code_lines: i64,
    pub symbols: i64,
    pub functions: i64,
    pub languages: Vec<LangCount>,
    pub file_edges: i64,
    pub symbol_edges: i64,
    pub imports: ImportCounts,
    pub runtime_cycles: i64,
    pub files_in_runtime_cycles: i64,
    /// Cycles that close only through type-only or deferred imports.
    pub cycles_with_type_imports: i64,
    pub dead_candidates: i64,
    pub dead_high: i64,
    pub orphans: i64,
    pub skipped_files: i64,
    pub externals: Vec<ExternalCount>,
    pub git: Option<GitSummary>,
}

fn meta(store: &Store, key: &str) -> Result<Option<String>> {
    store.meta(key)
}

fn count(store: &Store, sql: &str) -> Result<i64> {
    Ok(store.conn().query_row(sql, [], |r| r.get(0))?)
}

pub fn overview(store: &Store) -> Result<Overview> {
    let c = store.conn();
    let (files, lines, code_lines, functions): (i64, i64, i64, i64) = c.query_row(
        "SELECT COUNT(*), COALESCE(SUM(lines),0), COALESCE(SUM(code_lines),0), COALESCE(SUM(functions),0) FROM files",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let mut stmt =
        c.prepare("SELECT lang, COUNT(*), SUM(code_lines) FROM files GROUP BY lang ORDER BY SUM(code_lines) DESC")?;
    let languages = stmt
        .query_map([], |r| Ok(LangCount { lang: r.get(0)?, files: r.get(1)?, code_lines: r.get(2)? }))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut imports = ImportCounts { total: 0, file: 0, external: 0, asset: 0, unresolved: 0 };
    let mut stmt = c.prepare("SELECT status, COUNT(*) FROM imports GROUP BY status")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (s, n) = row?;
        imports.total += n;
        match s.as_str() {
            "file" => imports.file = n,
            "external" => imports.external = n,
            "asset" => imports.asset = n,
            _ => imports.unresolved = n,
        }
    }
    let mut stmt = c.prepare(
        "SELECT detail, COUNT(DISTINCT file_id) n FROM imports WHERE status = 'external' GROUP BY detail ORDER BY n DESC, detail LIMIT 12",
    )?;
    let externals = stmt
        .query_map([], |r| Ok(ExternalCount { name: r.get(0)?, files: r.get(1)? }))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let commits = count(store, "SELECT COUNT(*) FROM commits")?;
    let git = if commits > 0 {
        let (authors, first, last): (i64, Option<i64>, Option<i64>) =
            c.query_row("SELECT COUNT(DISTINCT author), MIN(ts), MAX(ts) FROM commits WHERE boundary = 0", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        Some(GitSummary {
            commits: count(store, "SELECT COUNT(*) FROM commits WHERE boundary = 0")?,
            authors,
            first_ts: first,
            last_ts: last,
            head: meta(store, "git_head")?,
            shallow: count(store, "SELECT COUNT(*) FROM commits WHERE boundary = 1")? > 0,
        })
    } else {
        None
    };
    Ok(Overview {
        repo_name: meta(store, "repo_name")?.unwrap_or_default(),
        repo_root: meta(store, "repo_root")?.unwrap_or_default(),
        indexed_at: meta(store, "indexed_at")?.and_then(|s| s.parse().ok()),
        atlas_version: meta(store, "atlas_version")?,
        files,
        lines,
        code_lines,
        symbols: count(store, "SELECT COUNT(*) FROM symbols")?,
        functions,
        languages,
        file_edges: count(store, "SELECT COUNT(*) FROM file_edges")?,
        symbol_edges: count(store, "SELECT COUNT(*) FROM symbol_edges")?,
        imports,
        runtime_cycles: count(store, "SELECT COUNT(*) FROM cycles WHERE runtime = 1")?,
        files_in_runtime_cycles: count(store, "SELECT COUNT(*) FROM file_metrics WHERE cycle_runtime IS NOT NULL")?,
        cycles_with_type_imports: count(store, "SELECT COUNT(*) FROM cycles WHERE runtime = 0")?,
        dead_candidates: count(store, "SELECT COUNT(*) FROM dead_symbols")?,
        dead_high: count(store, "SELECT COUNT(*) FROM dead_symbols WHERE confidence = 'high'")?,
        orphans: count(store, "SELECT COUNT(*) FROM file_metrics WHERE orphan IS NOT NULL")?,
        skipped_files: meta(store, "skipped_files")?.and_then(|s| s.parse().ok()).unwrap_or(0),
        externals,
        git,
    })
}

// ---- files and the file graph --------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct FileNode {
    pub id: i64,
    pub path: String,
    pub lang: String,
    pub lines: i64,
    pub code_lines: i64,
    pub complexity: i64,
    pub max_nesting: i64,
    pub functions: i64,
    pub test: bool,
    pub fan_in: i64,
    pub fan_out: i64,
    /// Id of the runtime cycle the file belongs to.
    pub cycle: Option<i64>,
    /// Id of the cycle when type-only imports count.
    pub cycle_all: Option<i64>,
    pub dead: i64,
    pub orphan: Option<String>,
    pub commits: i64,
    pub churn: i64,
    pub authors: i64,
    pub last_ts: Option<i64>,
}

const FILE_NODE_SQL: &str = "SELECT f.id, f.path, f.lang, f.lines, f.code_lines, f.complexity, f.max_nesting, f.functions, f.is_test,
       COALESCE(m.fan_in, 0), COALESCE(m.fan_out, 0), m.cycle_runtime, m.cycle_all, COALESCE(m.dead_symbols, 0), m.orphan,
       COALESCE(h.commits, 0), COALESCE(h.added + h.deleted, 0), COALESCE(h.authors, 0), h.last_ts
FROM files f LEFT JOIN file_metrics m ON m.file_id = f.id LEFT JOIN file_history h ON h.path = f.path";

fn file_node(r: &rusqlite::Row<'_>) -> rusqlite::Result<FileNode> {
    Ok(FileNode {
        id: r.get(0)?,
        path: r.get(1)?,
        lang: r.get(2)?,
        lines: r.get(3)?,
        code_lines: r.get(4)?,
        complexity: r.get(5)?,
        max_nesting: r.get(6)?,
        functions: r.get(7)?,
        test: r.get(8)?,
        fan_in: r.get(9)?,
        fan_out: r.get(10)?,
        cycle: r.get(11)?,
        cycle_all: r.get(12)?,
        dead: r.get(13)?,
        orphan: r.get(14)?,
        commits: r.get(15)?,
        churn: r.get(16)?,
        authors: r.get(17)?,
        last_ts: r.get(18)?,
    })
}

pub fn files(store: &Store) -> Result<Vec<FileNode>> {
    let mut stmt = store.conn().prepare(&format!("{FILE_NODE_SQL} ORDER BY f.path"))?;
    Ok(stmt.query_map([], file_node)?.collect::<std::result::Result<Vec<_>, _>>()?)
}

pub fn file_node_by_id(store: &Store, id: i64) -> Result<Option<FileNode>> {
    Ok(store.conn().query_row(&format!("{FILE_NODE_SQL} WHERE f.id = ?1"), [id], file_node).optional()?)
}

pub fn file_by_path(store: &Store, path: &str) -> Result<Option<FileRef>> {
    let p = path.trim_start_matches("./").replace('\\', "/");
    Ok(store
        .conn()
        .query_row("SELECT id, path FROM files WHERE path = ?1", [&p], |r| {
            Ok(FileRef { id: r.get(0)?, path: r.get(1)? })
        })
        .optional()?)
}

#[derive(Debug, Clone, Serialize)]
pub struct FileEdgeOut {
    pub s: i64,
    pub t: i64,
    pub imports: i64,
    pub type_only: bool,
    /// No import behind the edge runs when the file loads (type-only, or inside a Python function).
    pub deferred: bool,
    pub calls: i64,
    /// Both ends sit in the same runtime cycle and the edge runs at load time, so it is part of it.
    pub cycle: bool,
    /// Both ends sit in the same cycle once type-only and deferred imports count.
    pub cycle_all: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileGraph {
    pub nodes: Vec<FileNode>,
    pub edges: Vec<FileEdgeOut>,
}

pub fn file_graph(store: &Store) -> Result<FileGraph> {
    let nodes = files(store)?;
    let mut stmt = store.conn().prepare(
        "SELECT e.src, e.dst, e.imports, e.type_only, e.calls,
                IFNULL(ma.cycle_runtime = mb.cycle_runtime, 0) AND NOT e.deferred,
                IFNULL(ma.cycle_all = mb.cycle_all, 0), e.deferred
         FROM file_edges e JOIN file_metrics ma ON ma.file_id = e.src JOIN file_metrics mb ON mb.file_id = e.dst",
    )?;
    let edges = stmt
        .query_map([], |r| {
            Ok(FileEdgeOut {
                s: r.get(0)?,
                t: r.get(1)?,
                imports: r.get(2)?,
                type_only: r.get(3)?,
                deferred: r.get(7)?,
                calls: r.get(4)?,
                cycle: r.get(5)?,
                cycle_all: r.get(6)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(FileGraph { nodes, edges })
}

// ---- cycles ----------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct CycleOut {
    pub id: i64,
    pub runtime: bool,
    pub size: i64,
    pub edges: i64,
    pub files: Vec<FileRef>,
    /// Shortest loop: each file imports the next; the last imports the first.
    pub sample: Vec<FileRef>,
}

fn paths_of(store: &Store) -> Result<HashMap<i64, String>> {
    let mut stmt = store.conn().prepare("SELECT id, path FROM files")?;
    Ok(stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<HashMap<_, _>, _>>()?)
}

fn refs(ids: &[i64], paths: &HashMap<i64, String>) -> Vec<FileRef> {
    ids.iter().map(|&id| FileRef { id, path: paths.get(&id).cloned().unwrap_or_default() }).collect()
}

/// Runtime cycles first (largest first), then the cycles that appear only with type-only imports.
pub fn cycles(store: &Store, include_type_cycles: bool) -> Result<Vec<CycleOut>> {
    let paths = paths_of(store)?;
    let sql = if include_type_cycles {
        "SELECT id, runtime, size, edges, files, sample FROM cycles ORDER BY runtime DESC, size DESC, id"
    } else {
        "SELECT id, runtime, size, edges, files, sample FROM cycles WHERE runtime = 1 ORDER BY size DESC, id"
    };
    let mut stmt = store.conn().prepare(sql)?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, bool>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, runtime, size, edges, files, sample) = row?;
        let files: Vec<i64> = serde_json::from_str(&files)?;
        let sample: Vec<i64> = serde_json::from_str(&sample)?;
        out.push(CycleOut { id, runtime, size, edges, files: refs(&files, &paths), sample: refs(&sample, &paths) });
    }
    Ok(out)
}

// ---- file detail -----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct DeadOut {
    pub confidence: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SymbolOut {
    pub ord: i64,
    pub name: String,
    pub kind: String,
    pub container: Option<String>,
    pub parent: Option<i64>,
    pub exported: bool,
    pub start_line: i64,
    pub end_line: i64,
    pub complexity: i64,
    pub max_nesting: i64,
    pub flags: Vec<&'static str>,
    pub dead: Option<DeadOut>,
    pub callers: i64,
    pub callees: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportOut {
    pub line: i64,
    pub spec: String,
    pub kind: String,
    /// Gone at runtime: `import type`, or (with `elided`) used only as a type.
    pub type_only: bool,
    /// TypeScript drops this import because none of its names is used as a value.
    pub elided: bool,
    /// Python: inside a function, so it runs only when the function is called.
    pub deferred: bool,
    pub reexport: bool,
    pub status: String,
    pub detail: Option<String>,
    pub targets: Vec<FileRef>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Importer {
    pub file: FileRef,
    pub imports: i64,
    pub type_only: bool,
    /// None of its imports of this file runs when it loads.
    pub deferred: bool,
    pub calls: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonthStat {
    pub month: String,
    pub commits: i64,
    pub added: i64,
    pub deleted: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuthorStat {
    pub author: String,
    pub commits: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommitOut {
    pub hash: String,
    pub ts: i64,
    pub author: String,
    pub subject: String,
    pub added: i64,
    pub deleted: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileHistory {
    pub commits: i64,
    pub added: i64,
    pub deleted: i64,
    pub authors: i64,
    pub first_ts: i64,
    pub last_ts: i64,
    pub top_author: String,
    pub top_author_share: f64,
    pub months: Vec<MonthStat>,
    pub top_authors: Vec<AuthorStat>,
    pub recent: Vec<CommitOut>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoChange {
    pub path: String,
    pub id: Option<i64>,
    pub shared: i64,
    pub degree: f64,
    /// The two files are also linked by imports (either direction).
    pub linked: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileDetail {
    pub file: FileNode,
    pub symbols: Vec<SymbolOut>,
    pub imports: Vec<ImportOut>,
    pub imported_by: Vec<Importer>,
    pub history: Option<FileHistory>,
    pub cochange: Vec<CoChange>,
    pub cycle: Option<CycleOut>,
}

fn flag_names(flags: i64) -> Vec<&'static str> {
    use crate::model::flags as f;
    let mut v = Vec::new();
    for (bit, name) in [
        (f::TEST, "test"),
        (f::DECORATED, "decorated"),
        (f::TRAIT_IMPL, "trait_impl"),
        (f::ENTRY, "entry"),
        (f::DEFAULT_EXPORT, "default_export"),
    ] {
        if flags & bit as i64 != 0 {
            v.push(name);
        }
    }
    v
}

pub fn file_detail(store: &Store, id: i64) -> Result<Option<FileDetail>> {
    let Some(file) = file_node_by_id(store, id)? else { return Ok(None) };
    let c = store.conn();
    let paths = paths_of(store)?;

    let mut callers: HashMap<i64, i64> = HashMap::new();
    let mut stmt = c.prepare("SELECT dst_ord, COUNT(*) FROM symbol_edges WHERE dst_file = ?1 AND NOT (src_file = ?1 AND src_ord = dst_ord) GROUP BY dst_ord")?;
    for row in stmt.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (o, n) = row?;
        callers.insert(o, n);
    }
    let mut callees: HashMap<i64, i64> = HashMap::new();
    let mut stmt = c.prepare("SELECT src_ord, COUNT(*) FROM symbol_edges WHERE src_file = ?1 GROUP BY src_ord")?;
    for row in stmt.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (o, n) = row?;
        callees.insert(o, n);
    }
    let mut stmt = c.prepare(
        "SELECT s.ord, s.name, s.kind, s.container, s.parent_ord, s.exported, s.start_line, s.end_line, s.complexity, s.max_nesting, s.flags,
                d.confidence, d.reason
         FROM symbols s LEFT JOIN dead_symbols d ON d.file_id = s.file_id AND d.ord = s.ord
         WHERE s.file_id = ?1 ORDER BY s.ord",
    )?;
    let symbols = stmt
        .query_map([id], |r| {
            let ord: i64 = r.get(0)?;
            let conf: Option<String> = r.get(11)?;
            let reason: Option<String> = r.get(12)?;
            Ok(SymbolOut {
                ord,
                name: r.get(1)?,
                kind: r.get(2)?,
                container: r.get(3)?,
                parent: r.get(4)?,
                exported: r.get(5)?,
                start_line: r.get(6)?,
                end_line: r.get(7)?,
                complexity: r.get(8)?,
                max_nesting: r.get(9)?,
                flags: flag_names(r.get(10)?),
                dead: conf.map(|confidence| DeadOut { confidence, reason: reason.unwrap_or_default() }),
                callers: callers.get(&ord).copied().unwrap_or(0),
                callees: callees.get(&ord).copied().unwrap_or(0),
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;

    let mut stmt = c.prepare("SELECT line, spec, kind, type_only, reexport, status, detail, targets, elided, deferred FROM imports WHERE file_id = ?1 ORDER BY ord")?;
    let imports = stmt
        .query_map([id], |r| {
            let targets: Option<String> = r.get(7)?;
            let ids: Vec<i64> = targets.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            Ok(ImportOut {
                line: r.get(0)?,
                spec: r.get(1)?,
                kind: r.get(2)?,
                type_only: r.get(3)?,
                elided: r.get(8)?,
                deferred: r.get(9)?,
                reexport: r.get(4)?,
                status: r.get(5)?,
                detail: r.get(6)?,
                targets: refs(&ids, &paths),
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;

    let mut stmt =
        c.prepare("SELECT src, imports, type_only, calls, deferred FROM file_edges WHERE dst = ?1 ORDER BY src")?;
    let imported_by = stmt
        .query_map([id], |r| {
            let src: i64 = r.get(0)?;
            Ok(Importer {
                file: FileRef { id: src, path: paths.get(&src).cloned().unwrap_or_default() },
                imports: r.get(1)?,
                type_only: r.get(2)?,
                deferred: r.get(4)?,
                calls: r.get(3)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;

    let history = file_history(store, &file.path)?;
    let cochange = cochange_of(store, id, &file.path, 12)?;
    let cycle = match file.cycle.or(file.cycle_all) {
        Some(cid) => cycles(store, true)?.into_iter().find(|c| c.id == cid),
        None => None,
    };
    Ok(Some(FileDetail { file, symbols, imports, imported_by, history, cochange, cycle }))
}

fn file_history(store: &Store, path: &str) -> Result<Option<FileHistory>> {
    let c = store.conn();
    let row = c
        .query_row(
            "SELECT commits, added, deleted, authors, first_ts, last_ts, top_author, top_author_share FROM file_history WHERE path = ?1",
            [path],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        )
        .optional()?;
    let Some((commits, added, deleted, authors, first_ts, last_ts, top_author, top_author_share)) = row else {
        return Ok(None);
    };
    let mut stmt = c.prepare(
        "SELECT strftime('%Y-%m', m.ts, 'unixepoch') mo, COUNT(*), SUM(ch.added), SUM(ch.deleted)
         FROM changes ch JOIN commits m ON m.id = ch.commit_id WHERE ch.path = ?1 GROUP BY mo ORDER BY mo",
    )?;
    let months = stmt
        .query_map([path], |r| {
            Ok(MonthStat { month: r.get(0)?, commits: r.get(1)?, added: r.get(2)?, deleted: r.get(3)? })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut stmt = c.prepare(
        "SELECT m.author, COUNT(*) n FROM changes ch JOIN commits m ON m.id = ch.commit_id WHERE ch.path = ?1 GROUP BY m.author ORDER BY n DESC, m.author LIMIT 6",
    )?;
    let top_authors = stmt
        .query_map([path], |r| Ok(AuthorStat { author: r.get(0)?, commits: r.get(1)? }))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut stmt = c.prepare(
        "SELECT m.hash, m.ts, m.author, m.subject, ch.added, ch.deleted FROM changes ch JOIN commits m ON m.id = ch.commit_id
         WHERE ch.path = ?1 ORDER BY m.ts DESC LIMIT 8",
    )?;
    let recent = stmt
        .query_map([path], |r| {
            Ok(CommitOut {
                hash: r.get(0)?,
                ts: r.get(1)?,
                author: r.get(2)?,
                subject: r.get(3)?,
                added: r.get(4)?,
                deleted: r.get(5)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(Some(FileHistory {
        commits,
        added,
        deleted,
        authors,
        first_ts,
        last_ts,
        top_author,
        top_author_share,
        months,
        top_authors,
        recent,
    }))
}

fn cochange_of(store: &Store, id: i64, path: &str, limit: usize) -> Result<Vec<CoChange>> {
    let c = store.conn();
    let mut linked: HashSet<i64> = HashSet::new();
    let mut stmt =
        c.prepare("SELECT dst FROM file_edges WHERE src = ?1 UNION SELECT src FROM file_edges WHERE dst = ?1")?;
    for row in stmt.query_map([id], |r| r.get::<_, i64>(0))? {
        linked.insert(row?);
    }
    let mut stmt = c.prepare(
        "SELECT other, shared, degree, f.id FROM (
            SELECT b AS other, shared, degree FROM cochange WHERE a = ?1
            UNION ALL SELECT a AS other, shared, degree FROM cochange WHERE b = ?1)
         LEFT JOIN files f ON f.path = other ORDER BY degree DESC, shared DESC, other LIMIT ?2",
    )?;
    let out = stmt
        .query_map(params![path, limit as i64], |r| {
            let fid: Option<i64> = r.get(3)?;
            Ok(CoChange {
                path: r.get(0)?,
                id: fid,
                shared: r.get(1)?,
                degree: r.get(2)?,
                linked: fid.is_some_and(|f| linked.contains(&f)),
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(out)
}

// ---- symbol graph ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct SymNode {
    /// `file:ord`, or `file:-1` for module-level code.
    pub key: String,
    pub file_id: i64,
    pub path: String,
    pub ord: i64,
    pub name: String,
    pub kind: String,
    pub container: Option<String>,
    /// Declared in the file being explored.
    pub local: bool,
    pub complexity: i64,
    pub dead: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SymEdgeOut {
    pub s: String,
    pub t: String,
    pub kind: String,
    pub confidence: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SymbolGraph {
    pub file: FileRef,
    pub nodes: Vec<SymNode>,
    pub edges: Vec<SymEdgeOut>,
}

/// The symbols of one file, what they call and what calls them.
pub fn symbol_graph(store: &Store, id: i64) -> Result<Option<SymbolGraph>> {
    let c = store.conn();
    let Some(path) = c.query_row("SELECT path FROM files WHERE id = ?1", [id], |r| r.get::<_, String>(0)).optional()?
    else {
        return Ok(None);
    };
    let mut stmt = c.prepare(
        "SELECT src_file, src_ord, dst_file, dst_ord, kind, confidence, count FROM symbol_edges WHERE src_file = ?1 OR dst_file = ?1",
    )?;
    let edges_raw: Vec<(i64, i64, i64, i64, String, String, i64)> = stmt
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut wanted: HashSet<(i64, i64)> = HashSet::new();
    let mut stmt = c.prepare("SELECT ord FROM symbols WHERE file_id = ?1 AND kind NOT IN ('module', 'variable')")?;
    for row in stmt.query_map([id], |r| r.get::<_, i64>(0))? {
        wanted.insert((id, row?));
    }
    for e in &edges_raw {
        wanted.insert((e.0, e.1));
        wanted.insert((e.2, e.3));
    }
    let paths = paths_of(store)?;
    let mut sym_stmt = c.prepare(
        "SELECT s.name, s.kind, s.container, s.complexity, d.ord IS NOT NULL FROM symbols s
         LEFT JOIN dead_symbols d ON d.file_id = s.file_id AND d.ord = s.ord WHERE s.file_id = ?1 AND s.ord = ?2",
    )?;
    let mut nodes = Vec::new();
    let mut keys: Vec<(i64, i64)> = wanted.into_iter().collect();
    keys.sort();
    for (f, o) in keys {
        let p = paths.get(&f).cloned().unwrap_or_default();
        if o < 0 {
            let base = p.rsplit('/').next().unwrap_or(&p).to_string();
            nodes.push(SymNode {
                key: format!("{f}:{o}"),
                file_id: f,
                path: p,
                ord: o,
                name: format!("{base} (module)"),
                kind: "module".into(),
                container: None,
                local: f == id,
                complexity: 0,
                dead: false,
            });
            continue;
        }
        let row = sym_stmt
            .query_row(params![f, o], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, bool>(4)?,
                ))
            })
            .optional()?;
        if let Some((name, kind, container, complexity, dead)) = row {
            nodes.push(SymNode {
                key: format!("{f}:{o}"),
                file_id: f,
                path: p,
                ord: o,
                name,
                kind,
                container,
                local: f == id,
                complexity,
                dead,
            });
        }
    }
    let edges = edges_raw
        .into_iter()
        .map(|(sf, so, df, d_o, kind, confidence, count)| SymEdgeOut {
            s: format!("{sf}:{so}"),
            t: format!("{df}:{d_o}"),
            kind,
            confidence,
            count,
        })
        .collect();
    Ok(Some(SymbolGraph { file: FileRef { id, path }, nodes, edges }))
}

// ---- hotspots --------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Hotspot {
    pub id: i64,
    pub path: String,
    pub lang: String,
    pub code_lines: i64,
    pub complexity: i64,
    pub commits: i64,
    pub churn: i64,
    pub authors: i64,
    /// complexity / max complexity × commits / max commits, in 0..1.
    pub score: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Hotspots {
    pub has_history: bool,
    pub max_complexity: i64,
    pub max_commits: i64,
    pub files: Vec<Hotspot>,
}

/// Files that are both complex and often changed (change frequency × complexity, as in Tornhill's
/// hotspot analysis). Without history the ranking falls back to complexity alone.
pub fn hotspots(store: &Store, limit: usize) -> Result<Hotspots> {
    let all = files(store)?;
    let max_complexity = all.iter().map(|f| f.complexity).max().unwrap_or(0).max(1);
    let max_commits = all.iter().map(|f| f.commits).max().unwrap_or(0);
    let has_history = max_commits > 0;
    let mut list: Vec<Hotspot> = all
        .into_iter()
        .filter(|f| !f.test)
        .map(|f| {
            let c = f.complexity as f64 / max_complexity as f64;
            let score = if has_history { c * f.commits as f64 / max_commits as f64 } else { c };
            Hotspot {
                id: f.id,
                path: f.path,
                lang: f.lang,
                code_lines: f.code_lines,
                complexity: f.complexity,
                commits: f.commits,
                churn: f.churn,
                authors: f.authors,
                score,
            }
        })
        .collect();
    list.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.complexity.cmp(&a.complexity)).then(a.path.cmp(&b.path)));
    list.truncate(limit);
    Ok(Hotspots { has_history, max_complexity, max_commits, files: list })
}

// ---- evolution -------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Period {
    pub label: String,
    pub start_ts: i64,
    pub commits: i64,
    pub authors: i64,
    pub added: i64,
    pub deleted: i64,
    pub files_touched: i64,
    /// Indexed files whose first recorded change falls in this period.
    pub files_first_seen: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AreaSeries {
    pub area: String,
    pub churn: Vec<i64>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Timeline {
    pub bucket: String,
    pub periods: Vec<Period>,
    pub areas: Vec<AreaSeries>,
    /// Shallow clone: the oldest commit stands for all history before it, which was not read.
    pub boundary_ts: Option<i64>,
}

/// Folders for the evolution strata: the top folders, with the one holding most of the change split
/// into its subfolders until no folder holds more than half of it (`packages/` becomes
/// `packages/core`, `packages/ui`, ...). Files directly in a split folder stay with its name.
fn choose_areas(churn_by_path: &HashMap<&str, i64>) -> Vec<String> {
    let total: i64 = churn_by_path.values().sum();
    let top = |p: &str| p.split_once('/').map_or_else(|| "(root)".to_string(), |(a, _)| a.to_string());
    let mut areas: Vec<String> = churn_by_path.keys().map(|p| top(p)).collect::<HashSet<_>>().into_iter().collect();
    for _ in 0..12 {
        let (big, big_churn) = {
            let mut per: HashMap<&str, i64> = HashMap::new();
            for (p, c) in churn_by_path {
                *per.entry(area_of(p, &areas)).or_default() += c;
            }
            match per.into_iter().max_by(|x, y| x.1.cmp(&y.1).then(y.0.cmp(x.0))) {
                Some((a, c)) => (a.to_string(), c),
                None => break,
            }
        };
        if total == 0 || big_churn * 2 <= total || big == "(root)" {
            break;
        }
        // The subfolders, one level down, of the files that fall in `big`.
        let prefix = format!("{big}/");
        let mut subs: HashSet<String> = HashSet::new();
        let mut direct = false;
        for p in churn_by_path.keys() {
            if area_of(p, &areas) != big {
                continue;
            }
            let Some(rest) = p.strip_prefix(&prefix) else { continue };
            match rest.split_once('/') {
                Some((d, _)) => {
                    subs.insert(format!("{prefix}{d}"));
                }
                None => direct = true,
            }
        }
        if subs.is_empty() {
            break;
        }
        if !direct {
            areas.retain(|a| a != &big);
        }
        areas.extend(subs);
        if areas.len() > 40 {
            break;
        }
    }
    areas.sort();
    areas
}

/// Whether `path` lies in area `area` (and not in a deeper area chosen beside it: see `area_of`).
fn area_in(path: &str, area: &str) -> bool {
    if area == "(root)" {
        return !path.contains('/');
    }
    path.strip_prefix(area).is_some_and(|rest| rest.starts_with('/'))
}

/// The deepest chosen area containing `path`.
fn area_of<'a>(path: &str, areas: &'a [String]) -> &'a str {
    areas.iter().filter(|a| area_in(path, a)).max_by_key(|a| a.len()).map_or("(root)", |a| a.as_str())
}

pub fn timeline(store: &Store, bucket: &str) -> Result<Timeline> {
    let c = store.conn();
    let bucket = if bucket == "week" { "week" } else { "month" };
    // Weeks are labelled by their Monday, so a week never splits at the turn of a year.
    let label = |col: &str| {
        if bucket == "week" {
            format!("date({col}, 'unixepoch', '-6 days', 'weekday 1')")
        } else {
            format!("strftime('%Y-%m', {col}, 'unixepoch')")
        }
    };
    let indexed: HashSet<String> = files(store)?.into_iter().map(|f| f.path).collect();

    let mut stmt = c.prepare(&format!(
        "SELECT {} b, MIN(ts), COUNT(*), COUNT(DISTINCT author), SUM(added), SUM(deleted)
         FROM commits WHERE boundary = 0 GROUP BY b ORDER BY b",
        label("ts")
    ))?;
    let mut periods: Vec<Period> = stmt
        .query_map([], |r| {
            Ok(Period {
                label: r.get(0)?,
                start_ts: r.get(1)?,
                commits: r.get(2)?,
                authors: r.get(3)?,
                added: r.get(4)?,
                deleted: r.get(5)?,
                files_touched: 0,
                files_first_seen: 0,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let index_of: HashMap<String, usize> = periods.iter().enumerate().map(|(i, p)| (p.label.clone(), i)).collect();

    let mut stmt = c.prepare(&format!(
        "SELECT {} b, ch.path, ch.added + ch.deleted FROM changes ch JOIN commits m ON m.id = ch.commit_id",
        label("m.ts")
    ))?;
    let mut touched: Vec<HashSet<String>> = vec![HashSet::new(); periods.len()];
    let mut changes: Vec<(usize, String, i64)> = Vec::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))? {
        let (b, path, churn) = row?;
        let Some(&i) = index_of.get(&b) else { continue };
        touched[i].insert(path.clone());
        if indexed.contains(&path) {
            changes.push((i, path, churn));
        }
    }
    let mut by_path: HashMap<&str, i64> = HashMap::new();
    for (_, path, churn) in &changes {
        *by_path.entry(path.as_str()).or_default() += churn;
    }
    let chosen = choose_areas(&by_path);
    let mut area_churn: HashMap<String, Vec<i64>> = HashMap::new();
    for (i, path, churn) in &changes {
        let series = area_churn.entry(area_of(path, &chosen).to_string()).or_insert_with(|| vec![0; periods.len()]);
        series[*i] += churn;
    }
    for (i, t) in touched.into_iter().enumerate() {
        periods[i].files_touched = t.len() as i64;
    }
    let mut stmt = c.prepare(&format!("SELECT {}, path FROM file_history", label("first_ts")))?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (b, path) = row?;
        if let (Some(&i), true) = (index_of.get(&b), indexed.contains(&path)) {
            periods[i].files_first_seen += 1;
        }
    }
    let mut areas: Vec<AreaSeries> = area_churn
        .into_iter()
        .map(|(area, churn)| {
            let total = churn.iter().sum();
            AreaSeries { area, churn, total }
        })
        .collect();
    areas.sort_by(|a, b| b.total.cmp(&a.total).then(a.area.cmp(&b.area)));
    if areas.len() > 8 {
        let rest: Vec<AreaSeries> = areas.split_off(7);
        let mut other = vec![0i64; periods.len()];
        for a in &rest {
            for (i, v) in a.churn.iter().enumerate() {
                other[i] += v;
            }
        }
        let total = other.iter().sum();
        areas.push(AreaSeries { area: format!("{} other folders", rest.len()), churn: other, total });
    }
    let boundary_ts =
        c.query_row("SELECT MAX(ts) FROM commits WHERE boundary = 1", [], |r| r.get::<_, Option<i64>>(0))?;
    Ok(Timeline { bucket: bucket.into(), periods, areas, boundary_ts })
}

// ---- change impact ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Affected {
    pub file: FileRef,
    pub distance: u32,
    /// The file through which the change reaches this one (one step closer to the target).
    pub via: Option<i64>,
    pub test: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AffectedSymbol {
    pub file: FileRef,
    pub ord: i64,
    pub name: String,
    pub distance: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct HiddenCoupling {
    pub file: FileRef,
    pub shared: i64,
    pub degree: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Impact {
    pub target: FileRef,
    pub symbol: Option<String>,
    pub include_type_imports: bool,
    pub total_files: i64,
    /// Files that depend on the target, directly or transitively (the target itself excluded).
    pub affected: Vec<Affected>,
    pub affected_share: f64,
    pub tests_affected: i64,
    /// Files per distance: index 0 is distance 1.
    pub by_distance: Vec<i64>,
    pub symbols: Vec<AffectedSymbol>,
    /// Files that historically change together with the target but are not in its dependency
    /// closure in either direction: coupling the import graph does not show.
    pub hidden_coupling: Vec<HiddenCoupling>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImpactTarget {
    File(i64),
    Symbol(i64, i64),
}

fn bfs(start: &[i64], next: &HashMap<i64, Vec<i64>>) -> HashMap<i64, (u32, Option<i64>)> {
    let mut seen: HashMap<i64, (u32, Option<i64>)> = start.iter().map(|&s| (s, (0, None))).collect();
    let mut q: VecDeque<i64> = start.iter().copied().collect();
    while let Some(v) = q.pop_front() {
        let d = seen[&v].0;
        for &w in next.get(&v).into_iter().flatten() {
            if let std::collections::hash_map::Entry::Vacant(e) = seen.entry(w) {
                e.insert((d + 1, Some(v)));
                q.push_back(w);
            }
        }
    }
    seen
}

/// Change impact: the reverse dependency closure of a file (who imports it, transitively) or of a
/// symbol (who calls it, transitively, through resolved calls of local/import/package confidence).
pub fn impact(store: &Store, target: ImpactTarget, include_type_imports: bool) -> Result<Option<Impact>> {
    let c = store.conn();
    let (file_id, symbol) = match target {
        ImpactTarget::File(f) => (f, None),
        ImpactTarget::Symbol(f, o) => (f, Some(o)),
    };
    let paths = paths_of(store)?;
    let Some(target_path) = paths.get(&file_id).cloned() else { return Ok(None) };
    let tests: HashSet<i64> = {
        let mut stmt = c.prepare("SELECT id FROM files WHERE is_test = 1")?;
        stmt.query_map([], |r| r.get::<_, i64>(0))?.collect::<std::result::Result<_, _>>()?
    };
    let mut importers: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut imported: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut stmt = c.prepare("SELECT src, dst, type_only FROM file_edges")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?)))? {
        let (s, d, t) = row?;
        if include_type_imports || !t {
            importers.entry(d).or_default().push(s);
            imported.entry(s).or_default().push(d);
        }
    }

    let mut symbol_name = None;
    let mut affected_symbols = Vec::new();
    let reached: HashMap<i64, (u32, Option<i64>)> = match symbol {
        None => bfs(&[file_id], &importers),
        Some(ord) => {
            symbol_name = c
                .query_row("SELECT name FROM symbols WHERE file_id = ?1 AND ord = ?2", params![file_id, ord], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?;
            if symbol_name.is_none() {
                return Ok(None);
            }
            // Reverse call graph over symbols; module-level callers count for their file.
            let mut callers: HashMap<(i64, i64), Vec<(i64, i64)>> = HashMap::new();
            let mut stmt = c.prepare(
                "SELECT src_file, src_ord, dst_file, dst_ord FROM symbol_edges WHERE confidence != 'inferred'",
            )?;
            for row in stmt.query_map([], |r| {
                Ok(((r.get::<_, i64>(2)?, r.get::<_, i64>(3)?), (r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            })? {
                let (dst, src) = row?;
                if dst != src {
                    callers.entry(dst).or_default().push(src);
                }
            }
            // Breadth first, so the first time a symbol is reached is along a shortest chain; `via`
            // keeps the callee it was reached from.
            // (file, symbol ordinal) -> (distance, the symbol it was reached from)
            type Reached = HashMap<(i64, i64), (u32, Option<(i64, i64)>)>;
            let mut seen: Reached = HashMap::from([((file_id, ord), (0, None))]);
            let mut order = vec![(file_id, ord)];
            let mut q = VecDeque::from([(file_id, ord)]);
            while let Some(v) = q.pop_front() {
                let d = seen[&v].0;
                for &w in callers.get(&v).into_iter().flatten() {
                    if let std::collections::hash_map::Entry::Vacant(e) = seen.entry(w) {
                        e.insert((d + 1, Some(v)));
                        order.push(w);
                        q.push_back(w);
                    }
                }
            }
            let mut name_stmt = c.prepare("SELECT name FROM symbols WHERE file_id = ?1 AND ord = ?2")?;
            let mut files: HashMap<i64, (u32, Option<i64>)> = HashMap::from([(file_id, (0, None))]);
            for &(f, o) in order.iter().skip(1) {
                let (d, via) = seen[&(f, o)];
                let name = if o < 0 {
                    "(module code)".to_string()
                } else {
                    name_stmt.query_row(params![f, o], |r| r.get(0)).optional()?.unwrap_or_default()
                };
                affected_symbols.push(AffectedSymbol {
                    file: FileRef { id: f, path: paths.get(&f).cloned().unwrap_or_default() },
                    ord: o,
                    name,
                    distance: d,
                });
                // Files are visited in distance order, so the first entry for a file is its nearest.
                files.entry(f).or_insert((d, via.map(|v| v.0).filter(|&vf| vf != f)));
            }
            affected_symbols.sort_by(|a, b| {
                a.distance.cmp(&b.distance).then(a.file.path.cmp(&b.file.path)).then(a.name.cmp(&b.name))
            });
            files
        }
    };

    let mut affected: Vec<Affected> = reached
        .iter()
        .filter(|(f, _)| **f != file_id)
        .map(|(&f, &(distance, via))| Affected {
            file: FileRef { id: f, path: paths.get(&f).cloned().unwrap_or_default() },
            distance,
            via,
            test: tests.contains(&f),
        })
        .collect();
    affected.sort_by(|a, b| a.distance.cmp(&b.distance).then(a.file.path.cmp(&b.file.path)));
    let max_d = affected.iter().map(|a| a.distance).max().unwrap_or(0);
    let mut by_distance = vec![0i64; max_d as usize];
    for a in &affected {
        by_distance[a.distance as usize - 1] += 1;
    }
    let total_files = paths.len() as i64;
    let forward: HashSet<i64> = bfs(&[file_id], &imported).into_keys().collect();
    let mut hidden = Vec::new();
    for co in cochange_of(store, file_id, &target_path, 50)? {
        let Some(id) = co.id else { continue };
        if id == file_id || reached.contains_key(&id) || forward.contains(&id) || co.shared < 2 {
            continue;
        }
        hidden.push(HiddenCoupling { file: FileRef { id, path: co.path }, shared: co.shared, degree: co.degree });
    }
    hidden.truncate(12);
    Ok(Some(Impact {
        target: FileRef { id: file_id, path: target_path },
        symbol: symbol_name,
        include_type_imports,
        total_files,
        affected_share: if total_files > 1 { affected.len() as f64 / (total_files - 1) as f64 } else { 0.0 },
        tests_affected: affected.iter().filter(|a| a.test).count() as i64,
        affected,
        by_distance,
        symbols: affected_symbols,
        hidden_coupling: hidden,
    }))
}

// ---- search, dead code, unresolved -----------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct SymbolHit {
    pub file: FileRef,
    pub ord: i64,
    pub name: String,
    pub kind: String,
    pub container: Option<String>,
    pub line: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub files: Vec<FileRef>,
    pub symbols: Vec<SymbolHit>,
}

fn like_pattern(q: &str) -> String {
    let escaped = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{escaped}%")
}

pub fn search(store: &Store, q: &str, limit: usize) -> Result<SearchResult> {
    let q = q.trim();
    // No path or name contains a NUL, and SQLite's LIKE stops reading its pattern at one: `%\0%`
    // would act as `%` and match everything (`/api/search?q=%00`).
    if q.is_empty() || q.contains('\0') {
        return Ok(SearchResult { files: Vec::new(), symbols: Vec::new() });
    }
    let pat = like_pattern(q);
    let c = store.conn();
    let mut stmt = c.prepare(
        "SELECT id, path FROM files WHERE path LIKE ?1 ESCAPE '\\' ORDER BY (instr(lower(path), lower(?2)) = 0), length(path), path LIMIT ?3",
    )?;
    let files = stmt
        .query_map(params![pat, q, limit as i64], |r| Ok(FileRef { id: r.get(0)?, path: r.get(1)? }))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut stmt = c.prepare(
        "SELECT s.file_id, f.path, s.ord, s.name, s.kind, s.container, s.start_line FROM symbols s JOIN files f ON f.id = s.file_id
         WHERE s.name LIKE ?1 ESCAPE '\\' AND s.kind != 'variable'
         ORDER BY (s.name != ?2), length(s.name), s.name, f.path LIMIT ?3",
    )?;
    let symbols = stmt
        .query_map(params![pat, q, limit as i64], |r| {
            Ok(SymbolHit {
                file: FileRef { id: r.get(0)?, path: r.get(1)? },
                ord: r.get(2)?,
                name: r.get(3)?,
                kind: r.get(4)?,
                container: r.get(5)?,
                line: r.get(6)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(SearchResult { files, symbols })
}

#[derive(Debug, Clone, Serialize)]
pub struct DeadSymbolOut {
    pub file: FileRef,
    pub ord: i64,
    pub name: String,
    pub kind: String,
    pub container: Option<String>,
    pub line: i64,
    pub lines: i64,
    pub confidence: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrphanOut {
    pub file: FileRef,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeadCode {
    /// Dead-code results are candidates: static analysis cannot see reflection, dynamic dispatch or
    /// callers outside the repository.
    pub note: &'static str,
    pub symbols: Vec<DeadSymbolOut>,
    pub orphans: Vec<OrphanOut>,
}

pub fn dead_code(store: &Store, limit: usize) -> Result<DeadCode> {
    let c = store.conn();
    let mut stmt = c.prepare(
        "SELECT d.file_id, f.path, d.ord, s.name, s.kind, s.container, s.start_line, s.end_line - s.start_line + 1, d.confidence, d.reason
         FROM dead_symbols d JOIN symbols s ON s.file_id = d.file_id AND s.ord = d.ord JOIN files f ON f.id = d.file_id
         ORDER BY d.confidence = 'high' DESC, f.path, s.start_line LIMIT ?1",
    )?;
    let symbols = stmt
        .query_map([limit as i64], |r| {
            Ok(DeadSymbolOut {
                file: FileRef { id: r.get(0)?, path: r.get(1)? },
                ord: r.get(2)?,
                name: r.get(3)?,
                kind: r.get(4)?,
                container: r.get(5)?,
                line: r.get(6)?,
                lines: r.get(7)?,
                confidence: r.get(8)?,
                reason: r.get(9)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut stmt = c.prepare("SELECT m.file_id, f.path, m.orphan FROM file_metrics m JOIN files f ON f.id = m.file_id WHERE m.orphan IS NOT NULL ORDER BY f.path")?;
    let orphans = stmt
        .query_map([], |r| Ok(OrphanOut { file: FileRef { id: r.get(0)?, path: r.get(1)? }, reason: r.get(2)? }))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(DeadCode { note: "candidates only: confirm before deleting", symbols, orphans })
}

#[derive(Debug, Clone, Serialize)]
pub struct UnresolvedImport {
    pub file: FileRef,
    pub line: i64,
    pub spec: String,
    pub kind: String,
    pub reason: String,
}

pub fn unresolved(store: &Store, limit: usize) -> Result<Vec<UnresolvedImport>> {
    let mut stmt = store.conn().prepare(
        "SELECT i.file_id, f.path, i.line, i.spec, i.kind, COALESCE(i.detail, '') FROM imports i JOIN files f ON f.id = i.file_id
         WHERE i.status = 'unresolved' ORDER BY f.path, i.line LIMIT ?1",
    )?;
    Ok(stmt
        .query_map([limit as i64], |r| {
            Ok(UnresolvedImport {
                file: FileRef { id: r.get(0)?, path: r.get(1)? },
                line: r.get(2)?,
                spec: r.get(3)?,
                kind: r.get(4)?,
                reason: r.get(5)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{area_in, area_of, choose_areas, like_pattern};

    #[test]
    fn helpers() {
        let areas = vec!["(root)".to_string(), "src".to_string(), "src/a".to_string()];
        assert_eq!(area_of("src/a/b.ts", &areas), "src/a");
        assert_eq!(area_of("src/b.ts", &areas), "src");
        assert_eq!(area_of("README.ts", &areas), "(root)");
        assert!(!area_in("srcx/b.ts", "src"));
        assert_eq!(like_pattern("a_b%"), "%a\\_b\\%%");
    }

    #[test]
    fn the_dominant_folder_is_split() {
        let churn: HashMap<&str, i64> = HashMap::from([
            ("packages/core/a.ts", 70),
            ("packages/ui/b.ts", 20),
            ("packages/x.ts", 1),
            ("docs/c.ts", 9),
        ]);
        assert_eq!(choose_areas(&churn), vec!["docs", "packages", "packages/core", "packages/ui"]);
        // Nothing dominates: the top folders stay.
        let even: HashMap<&str, i64> = HashMap::from([("a/x/1.ts", 40), ("b/2.ts", 35), ("c/3.ts", 25)]);
        assert_eq!(choose_areas(&even), vec!["a", "b", "c"]);
        // A chain of single folders is followed down.
        let chain: HashMap<&str, i64> =
            HashMap::from([("src/lib/core/a.ts", 5), ("src/lib/core/b.ts", 5), ("src/lib/ui/c.ts", 1)]);
        assert_eq!(choose_areas(&chain), vec!["src/lib/core", "src/lib/ui"]);
    }
}
