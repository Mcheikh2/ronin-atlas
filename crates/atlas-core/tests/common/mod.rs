#![allow(dead_code)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use atlas_core::index::{IndexOptions, IndexReport, index_repository};
use atlas_core::query;
use atlas_core::store::Store;

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name)
}

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let p = entry.path();
        let t = to.join(entry.file_name());
        if p.is_dir() {
            copy_dir(&p, &t);
        } else {
            std::fs::copy(&p, &t).unwrap();
        }
    }
}

pub struct Indexed {
    pub dir: tempfile::TempDir,
    pub repo: PathBuf,
    pub db: PathBuf,
    pub report: IndexReport,
}

impl Indexed {
    pub fn store(&self) -> Store {
        Store::open_read_only(&self.db).unwrap()
    }

    pub fn reindex(&mut self) -> &IndexReport {
        self.report = index_repository(&self.repo, &self.db, &no_git()).unwrap();
        &self.report
    }
}

pub fn no_git() -> IndexOptions {
    IndexOptions { git: false, jobs: 2, ..IndexOptions::default() }
}

/// Copies a fixture into a temporary folder (so tests never write into the source tree) and indexes it.
pub fn index_fixture(name: &str) -> Indexed {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join(name);
    copy_dir(&fixture(name), &repo);
    let db = dir.path().join("atlas.db");
    let report = index_repository(&repo, &db, &no_git()).unwrap();
    assert!(report.failed.is_empty(), "files failed to parse: {:?}", report.failed);
    Indexed { dir, repo, db, report }
}

pub fn path_of(store: &Store, id: i64) -> String {
    store.conn().query_row("SELECT path FROM files WHERE id = ?1", [id], |r| r.get(0)).unwrap()
}

pub fn id_of(store: &Store, path: &str) -> i64 {
    query::file_by_path(store, path).unwrap().unwrap_or_else(|| panic!("{path} not indexed")).id
}

/// (importer, imported, type-only) for every file edge.
pub fn edges(store: &Store) -> BTreeSet<(String, String, bool)> {
    let g = query::file_graph(store).unwrap();
    g.edges.iter().map(|e| (path_of(store, e.s), path_of(store, e.t), e.type_only)).collect()
}

pub fn edge(a: &str, b: &str) -> (String, String, bool) {
    (a.to_string(), b.to_string(), false)
}

pub fn type_edge(a: &str, b: &str) -> (String, String, bool) {
    (a.to_string(), b.to_string(), true)
}

/// (runtime, files) per cycle.
pub fn cycles(store: &Store) -> BTreeSet<(bool, Vec<String>)> {
    query::cycles(store, true)
        .unwrap()
        .into_iter()
        .map(|c| {
            let mut files: Vec<String> = c.files.into_iter().map(|f| f.path).collect();
            files.sort();
            (c.runtime, files)
        })
        .collect()
}

pub fn cycle(runtime: bool, files: &[&str]) -> (bool, Vec<String>) {
    let mut v: Vec<String> = files.iter().map(|s| s.to_string()).collect();
    v.sort();
    (runtime, v)
}

/// (file, symbol, confidence) for every dead-code candidate.
pub fn dead(store: &Store) -> BTreeSet<(String, String, String)> {
    query::dead_code(store, 10_000).unwrap().symbols.into_iter().map(|d| (d.file.path, d.name, d.confidence)).collect()
}

pub fn d(file: &str, name: &str, confidence: &str) -> (String, String, String) {
    (file.to_string(), name.to_string(), confidence.to_string())
}

pub fn orphans(store: &Store) -> BTreeSet<String> {
    query::dead_code(store, 10_000).unwrap().orphans.into_iter().map(|o| o.file.path).collect()
}

/// (file, spec, status, detail) for every import that does not resolve to a file in the repository.
pub fn outside_imports(store: &Store) -> BTreeSet<(String, String, String, String)> {
    let mut stmt = store
        .conn()
        .prepare("SELECT f.path, i.spec, i.status, COALESCE(i.detail, '') FROM imports i JOIN files f ON f.id = i.file_id WHERE i.status != 'file'")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().map(|r| r.unwrap()).collect()
}

pub fn statuses(store: &Store) -> BTreeSet<(String, String, String)> {
    outside_imports(store).into_iter().map(|(f, s, st, _)| (f, s, st)).collect()
}

pub fn st(file: &str, spec: &str, status: &str) -> (String, String, String) {
    (file.to_string(), spec.to_string(), status.to_string())
}

pub fn set<T: Ord + Clone>(items: &[T]) -> BTreeSet<T> {
    items.iter().cloned().collect()
}
