//! The indexing pipeline. Incremental by content hash:
//!
//! 1. discover files;
//! 2. compare size and mtime with the index, and hash the content of files whose stat changed;
//! 3. parse only new or changed content (in parallel);
//! 4. store facts;
//! 5. load all facts;
//! 6. resolve imports and calls;
//! 7. analyse;
//! 8. write derived tables;
//! 9. update git history.
//!
//! Steps 5–8 always run over the whole repository: they are cheap next to parsing, and a change in one
//! file can change how imports in unchanged files resolve.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use rusqlite::params;
use serde::Serialize;

use crate::analysis::{self, Analysis};
use crate::discover::{self, DiscoverOptions, SourceFile};
use crate::extract::{Extractor, is_test_path};
use crate::git::{self, GitReport};
use crate::link::{self, Linked};
use crate::model::FileFacts;
use crate::resolve::{Layout, Resolution};
use crate::store::{self, Store, StoreError};

#[derive(Debug, Clone)]
pub struct IndexOptions {
    pub discover: DiscoverOptions,
    /// Worker threads for hashing, parsing and linking.
    pub jobs: usize,
    pub git: bool,
    pub max_commits: usize,
    /// Re-parse every file even when its hash did not change.
    pub full: bool,
}

impl Default for IndexOptions {
    fn default() -> Self {
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        IndexOptions {
            discover: DiscoverOptions::default(),
            jobs: cpus.min(8),
            git: true,
            max_commits: 20_000,
            full: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PhaseTiming {
    pub phase: &'static str,
    pub ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexReport {
    pub repo: String,
    pub database: String,
    pub files: usize,
    /// Files parsed this run (new or changed content).
    pub parsed: usize,
    /// Files whose size and mtime matched the index (not read).
    pub unchanged: usize,
    /// Files whose stat changed but whose content hash did not (read, not parsed).
    pub rehashed: usize,
    pub removed: usize,
    pub skipped: usize,
    pub failed: Vec<String>,
    pub by_language: BTreeMap<String, usize>,
    pub lines: u64,
    pub symbols: usize,
    pub imports: usize,
    pub imports_resolved: usize,
    pub imports_external: usize,
    pub imports_unresolved: usize,
    pub file_edges: usize,
    pub symbol_edges: usize,
    pub runtime_cycles: usize,
    /// Cycles that close only through type-only or deferred imports (the name predates deferred ones).
    pub cycles_with_type_imports: usize,
    pub dead_candidates: usize,
    pub orphan_files: usize,
    pub git: Option<GitReport>,
    pub timings: Vec<PhaseTiming>,
    pub total_ms: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error(transparent)]
    Discover(#[from] discover::DiscoverError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Git(#[from] git::GitError),
    #[error("could not start worker threads: {0}")]
    Threads(String),
}

/// `canonicalize` on Windows returns `\\?\C:\...`; the plain `C:\...` form is what people read
/// and what git and other tools accept. UNC shares (`\\?\UNC\...`) keep the prefix.
fn plain_path(p: PathBuf) -> PathBuf {
    let plain =
        p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|rest| !rest.starts_with("UNC\\")).map(PathBuf::from);
    plain.unwrap_or(p)
}

/// The default index location: `<repo>/.atlas/atlas.db`.
pub fn default_db_path(repo: &Path) -> PathBuf {
    repo.join(".atlas").join("atlas.db")
}

pub fn hash_bytes(bytes: &[u8]) -> String {
    format!("{:032x}", xxhash_rust::xxh3::xxh3_128(bytes))
}

struct Timer {
    start: Instant,
    last: Instant,
    phases: Vec<PhaseTiming>,
}

impl Timer {
    fn new() -> Timer {
        let now = Instant::now();
        Timer { start: now, last: now, phases: Vec::new() }
    }
    fn lap(&mut self, phase: &'static str) {
        let now = Instant::now();
        self.phases.push(PhaseTiming { phase, ms: (now - self.last).as_secs_f64() * 1000.0 });
        self.last = now;
    }
}

enum Work {
    Unchanged,
    Rehashed {
        id: i64,
    },
    Parse {
        content: String,
        hash: String,
    },
    /// The file was found but could not be read (locked, permissions): reported as failed, and the
    /// stored facts, if any, are kept, so the next run tries again.
    Unreadable(String),
}

/// Indexes `repo` into the database at `db`.
pub fn index_repository(repo: &Path, db: &Path, opts: &IndexOptions) -> Result<IndexReport, IndexError> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(opts.jobs.max(1))
        .build()
        .map_err(|e| IndexError::Threads(e.to_string()))?;
    pool.install(|| run(repo, db, opts))
}

fn run(repo: &Path, db: &Path, opts: &IndexOptions) -> Result<IndexReport, IndexError> {
    let mut t = Timer::new();
    let repo = plain_path(
        repo.canonicalize().map_err(|_| discover::DiscoverError::NotADirectory(repo.display().to_string()))?,
    );
    // Options are checked before the index file (and, for the default path, `<repo>/.atlas/`) is
    // created: a failed run must not leave an empty index behind.
    discover::check_options(&repo, &opts.discover)?;
    let mut store = Store::open(db)?;
    let found = discover::discover(&repo, &opts.discover)?;
    t.lap("discover");

    let states = store.file_states()?;
    let work: Vec<(SourceFile, Work)> = found
        .files
        .par_iter()
        .map(|f| {
            let prev = states.get(&f.path);
            if !opts.full {
                if let Some(p) = prev {
                    if p.size == f.size as i64 && p.mtime_ns == f.mtime_ns {
                        return (f.clone(), Work::Unchanged);
                    }
                }
            }
            // Never index an unreadable file as empty: with its stat stored, the next run would take
            // the empty facts as current and keep them until the file changes again.
            let bytes = match std::fs::read(repo.join(&f.path)) {
                Ok(b) => b,
                Err(e) => return (f.clone(), Work::Unreadable(e.to_string())),
            };
            let hash = hash_bytes(&bytes);
            if !opts.full {
                if let Some(p) = prev.filter(|p| p.hash == hash) {
                    return (f.clone(), Work::Rehashed { id: p.id });
                }
            }
            (f.clone(), Work::Parse { content: String::from_utf8_lossy(&bytes).into_owned(), hash })
        })
        .collect();
    t.lap("hash");

    let parsed: Vec<(usize, Result<FileFacts, String>)> = work
        .par_iter()
        .enumerate()
        .filter_map(|(i, (f, w))| match w {
            Work::Parse { content, .. } => Some((i, f, content)),
            _ => None,
        })
        .map_init(Extractor::new, |ex, (i, f, content)| {
            (i, ex.extract(f.lang, &f.path, content).map_err(|e| e.to_string()))
        })
        .collect();
    t.lap("parse");

    let seen: HashSet<&str> = found.files.iter().map(|f| f.path.as_str()).collect();
    let mut failed = Vec::new();
    let (mut n_parsed, mut n_unchanged, mut n_rehashed, mut n_removed) = (0, 0, 0, 0);
    {
        let tx = store.conn_mut().transaction()?;
        for (i, result) in &parsed {
            let (f, w) = &work[*i];
            let Work::Parse { hash, .. } = w else { continue };
            match result {
                Ok(facts) => {
                    store::upsert_file(&tx, &f.path, f.size, f.mtime_ns, hash, is_test_path(&f.path, f.lang), facts)?;
                    n_parsed += 1;
                }
                Err(e) => failed.push(format!("{}: {e}", f.path)),
            }
        }
        for (f, w) in &work {
            match w {
                Work::Unchanged => n_unchanged += 1,
                Work::Rehashed { id } => {
                    store::touch_file(&tx, *id, f.size, f.mtime_ns)?;
                    n_rehashed += 1;
                }
                Work::Unreadable(e) => failed.push(format!("{}: could not be read: {e}", f.path)),
                Work::Parse { .. } => {}
            }
        }
        for (path, st) in &states {
            if !seen.contains(path.as_str()) {
                store::delete_file(&tx, st.id)?;
                n_removed += 1;
            }
        }
        tx.commit()?;
    }
    t.lap("store facts");

    let files = store.load_files()?;
    t.lap("load facts");

    let list: Vec<(&str, crate::lang::Lang, &FileFacts)> =
        files.iter().map(|f| (f.path.as_str(), f.lang, &f.facts)).collect();
    let layout = Layout::build(&repo, &list, &found.configs);
    let facts: Vec<&FileFacts> = files.iter().map(|f| &f.facts).collect();
    let linked = link::link(&layout, &facts);
    t.lap("resolve and link");

    let analysis = analysis::analyse(&layout, &facts, &linked);
    t.lap("analyse");

    let ids: Vec<i64> = files.iter().map(|f| f.id).collect();
    write_derived(&mut store, &ids, &facts, &linked, &analysis)?;
    t.lap("write graph");

    let git_report = if opts.git {
        let indexed: HashSet<String> = files.iter().map(|f| f.path.clone()).collect();
        Some(git::update(&repo, &mut store, opts.max_commits, &indexed)?)
    } else {
        None
    };
    t.lap("git history");

    store.set_meta("repo_root", &repo.display().to_string())?;
    store.set_meta("repo_name", &repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())?;
    store.set_meta("indexed_at", &unix_now().to_string())?;
    store.set_meta("atlas_version", env!("CARGO_PKG_VERSION"))?;
    store.set_meta("skipped_files", &found.skipped.len().to_string())?;

    let mut by_language = BTreeMap::new();
    for f in &files {
        *by_language.entry(f.lang.as_str().to_string()).or_insert(0) += 1;
    }
    let all_res = linked.resolutions.iter().flatten();
    let (mut resolved, mut external, mut unresolved, mut imports) = (0, 0, 0, 0);
    for r in all_res {
        imports += 1;
        match r {
            Resolution::Files(_) => resolved += 1,
            Resolution::External(_) => external += 1,
            Resolution::Unresolved(_) => unresolved += 1,
            Resolution::Asset => {}
        }
    }
    let total_ms = t.start.elapsed().as_secs_f64() * 1000.0;
    Ok(IndexReport {
        repo: repo.display().to_string(),
        database: db.display().to_string(),
        files: files.len(),
        parsed: n_parsed,
        unchanged: n_unchanged,
        rehashed: n_rehashed,
        removed: n_removed,
        skipped: found.skipped.len(),
        failed,
        by_language,
        lines: facts.iter().map(|f| f.lines as u64).sum(),
        symbols: facts.iter().map(|f| f.symbols.len()).sum(),
        imports,
        imports_resolved: resolved,
        imports_external: external,
        imports_unresolved: unresolved,
        file_edges: linked.file_edges.len(),
        symbol_edges: linked.symbol_edges.len(),
        runtime_cycles: analysis.cycles.iter().filter(|c| c.runtime).count(),
        cycles_with_type_imports: analysis.cycles.iter().filter(|c| !c.runtime).count(),
        dead_candidates: analysis.dead.len(),
        orphan_files: analysis.orphans.len(),
        git: git_report,
        timings: t.phases,
        total_ms,
    })
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn write_derived(
    store: &mut Store,
    ids: &[i64],
    facts: &[&FileFacts],
    linked: &Linked,
    a: &Analysis,
) -> Result<(), IndexError> {
    let id = |i: u32| ids[i as usize];
    let tx = store.conn_mut().transaction()?;
    tx.execute_batch(
        "DELETE FROM imports; DELETE FROM file_edges; DELETE FROM symbol_edges; DELETE FROM file_metrics;
         DELETE FROM cycles; DELETE FROM dead_symbols;",
    )?;
    {
        let mut st = tx.prepare(
            "INSERT INTO imports(file_id, ord, line, spec, kind, type_only, elided, deferred, reexport, status, detail, targets) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?;
        for (fi, f) in facts.iter().enumerate() {
            for (k, imp) in f.imports.iter().enumerate() {
                let r = &linked.resolutions[fi][k];
                let (detail, targets) = match r {
                    Resolution::Files(t) => (
                        None,
                        Some(serde_json::to_string(&t.iter().map(|&x| id(x)).collect::<Vec<_>>()).unwrap_or_default()),
                    ),
                    Resolution::External(name) => (Some(name.clone()), None),
                    Resolution::Unresolved(why) => (Some(why.clone()), None),
                    Resolution::Asset => (None, None),
                };
                let erased = linked.erased[fi][k];
                let elided = erased && !imp.type_only;
                st.execute(params![
                    id(fi as u32),
                    k as i64,
                    imp.line,
                    imp.spec,
                    imp.kind.as_str(),
                    erased,
                    elided,
                    imp.deferred,
                    imp.reexport,
                    r.status(),
                    detail,
                    targets
                ])?;
            }
        }
        let mut st = tx.prepare(
            "INSERT INTO file_edges(src, dst, imports, type_only, deferred, calls) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for e in &linked.file_edges {
            st.execute(params![id(e.src), id(e.dst), e.imports, e.type_only, e.deferred, e.calls])?;
        }
        let mut st = tx.prepare(
            "INSERT INTO symbol_edges(src_file, src_ord, dst_file, dst_ord, kind, confidence, count) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT DO UPDATE SET count = count + excluded.count",
        )?;
        for e in &linked.symbol_edges {
            let kind =
                serde_json::to_value(e.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            st.execute(params![
                id(e.src_file),
                e.src_ord.map(i64::from).unwrap_or(-1),
                id(e.dst.0),
                e.dst.1,
                kind,
                e.confidence.as_str(),
                e.count
            ])?;
        }
        let mut dead_per_file: HashMap<u32, i64> = HashMap::new();
        let mut st =
            tx.prepare("INSERT INTO dead_symbols(file_id, ord, confidence, reason) VALUES (?1, ?2, ?3, ?4)")?;
        for d in &a.dead {
            let conf = match d.confidence {
                analysis::DeadConfidence::High => "high",
                analysis::DeadConfidence::Medium => "medium",
            };
            st.execute(params![id(d.file), d.ord, conf, d.reason])?;
            *dead_per_file.entry(d.file).or_default() += 1;
        }
        let orphans: HashMap<u32, &str> = a.orphans.iter().map(|o| (o.file, o.reason)).collect();
        let mut st = tx.prepare(
            "INSERT INTO file_metrics(file_id, fan_in, fan_out, cycle_runtime, cycle_all, dead_symbols, orphan) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for i in 0..facts.len() {
            let i32_ = i as u32;
            st.execute(params![
                id(i32_),
                a.fan_in[i],
                a.fan_out[i],
                a.cycle_runtime[i],
                a.cycle_all[i],
                dead_per_file.get(&i32_).copied().unwrap_or(0),
                orphans.get(&i32_).copied()
            ])?;
        }
        let mut st =
            tx.prepare("INSERT INTO cycles(id, runtime, size, edges, files, sample) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        for c in &a.cycles {
            let files: Vec<i64> = c.files.iter().map(|&f| id(f)).collect();
            let sample: Vec<i64> = c.sample.iter().map(|&f| id(f)).collect();
            st.execute(params![
                c.id,
                c.runtime,
                c.files.len() as i64,
                c.edges as i64,
                serde_json::to_string(&files).unwrap_or_default(),
                serde_json::to_string(&sample).unwrap_or_default()
            ])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    #[test]
    fn verbatim_prefix_is_dropped() {
        assert_eq!(super::plain_path(PathBuf::from(r"\\?\C:\work\repo")), PathBuf::from(r"C:\work\repo"));
        assert_eq!(super::plain_path(PathBuf::from(r"\\?\UNC\server\share")), PathBuf::from(r"\\?\UNC\server\share"));
        assert_eq!(super::plain_path(PathBuf::from("/home/me/repo")), PathBuf::from("/home/me/repo"));
    }
}
