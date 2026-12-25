//! Incremental indexing: unchanged files are not read again, touched files are re-hashed but not
//! re-parsed, edited files are re-parsed, deleted files leave the index, and derived results follow.

mod common;

use std::time::{Duration, SystemTime};

use atlas_core::index::{IndexError, IndexOptions, index_repository};
use common::*;

fn set_mtime(path: &std::path::Path, t: SystemTime) {
    std::fs::File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
}

#[test]
fn only_changed_files_are_parsed() {
    let mut ix = index_fixture("ts-app");
    assert_eq!((ix.report.parsed, ix.report.unchanged), (13, 0));

    let r = ix.reindex();
    assert_eq!((r.parsed, r.unchanged, r.rehashed, r.removed), (0, 13, 0, 0));
    assert_eq!(r.runtime_cycles, 1);

    // Same bytes, new modification time: hashed again, not parsed.
    set_mtime(&ix.repo.join("src/lazy.ts"), SystemTime::now() + Duration::from_secs(5));
    let r = ix.reindex();
    assert_eq!((r.parsed, r.unchanged, r.rehashed), (0, 12, 1));

    // Break the a -> b -> c -> a loop by editing c.ts only.
    let c = ix.repo.join("src/cycle/c.ts");
    std::fs::write(&c, "export function c(): string {\n  return \"c\";\n}\n").unwrap();
    let r = ix.reindex();
    assert_eq!((r.parsed, r.unchanged), (1, 12));
    assert_eq!(r.runtime_cycles, 0);
    let store = ix.store();
    assert!(!edges(&store).contains(&edge("src/cycle/c.ts", "src/cycle/a.ts")));
    assert!(dead(&store).iter().all(|(_, name, _)| name != "deadHelper"));
    drop(store);

    // Delete one file and add another that imports an existing one.
    std::fs::remove_file(ix.repo.join("src/orphan.ts")).unwrap();
    std::fs::write(ix.repo.join("src/extra.ts"), "import lazy from \"./lazy\";\nexport const n = lazy();\n").unwrap();
    let r = ix.reindex();
    assert_eq!((r.files, r.parsed, r.removed), (13, 1, 1));
    let store = ix.store();
    assert!(orphans(&store).iter().all(|p| p != "src/orphan.ts"));
    assert!(edges(&store).contains(&edge("src/extra.ts", "src/lazy.ts")));
    drop(store);

    // --full parses everything again.
    let opts = IndexOptions { full: true, ..no_git() };
    let r = index_repository(&ix.repo, &ix.db, &opts).unwrap();
    assert_eq!((r.parsed, r.unchanged), (13, 0));
}

/// Keeps a file unreadable while it lives, as an editor or a virus scanner holding it can.
struct Unreadable {
    #[cfg(windows)]
    _held: std::fs::File,
    #[cfg(unix)]
    path: std::path::PathBuf,
}

/// `None` where a file cannot be made unreadable (for example for a Unix root user).
#[cfg(windows)]
fn hold_unreadable(path: &std::path::Path) -> Option<Unreadable> {
    use std::os::windows::fs::OpenOptionsExt;
    // No sharing: every other open for reading fails until this handle is closed.
    let held = Unreadable { _held: std::fs::File::options().read(true).share_mode(0).open(path).ok()? };
    std::fs::read(path).is_err().then_some(held)
}

#[cfg(unix)]
fn hold_unreadable(path: &std::path::Path) -> Option<Unreadable> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).ok()?;
    let held = Unreadable { path: path.to_path_buf() };
    std::fs::read(path).is_err().then_some(held)
}

#[cfg(not(any(windows, unix)))]
fn hold_unreadable(_: &std::path::Path) -> Option<Unreadable> {
    None
}

#[cfg(unix)]
impl Drop for Unreadable {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o644));
    }
}

#[test]
fn unreadable_files_are_reported_and_retried() {
    let mut ix = index_fixture("ts-app");
    let lazy = ix.repo.join("src/lazy.ts");
    std::fs::write(&lazy, "export default function lazyThing() {\n  return 42;\n}\nexport const later = 1;\n").unwrap();
    let symbols = |ix: &Indexed| -> Vec<String> {
        let store = ix.store();
        let id = id_of(&store, "src/lazy.ts");
        atlas_core::query::file_detail(&store, id).unwrap().unwrap().symbols.into_iter().map(|s| s.name).collect()
    };
    {
        let Some(_held) = hold_unreadable(&lazy) else {
            eprintln!("skipped: a file held unreadable can still be read here");
            return;
        };
        let r = ix.reindex();
        assert_eq!((r.files, r.parsed), (13, 0));
        assert_eq!(r.failed.len(), 1, "{:?}", r.failed);
        assert!(r.failed[0].starts_with("src/lazy.ts: could not be read"), "{:?}", r.failed);
        // The facts from before stay: the file is not indexed as an empty file.
        assert_eq!(symbols(&ix), vec!["lazyThing"]);
    }
    // Readable again: the edit is picked up by the next run.
    let r = ix.reindex();
    assert_eq!((r.parsed, r.failed.len()), (1, 0));
    assert_eq!(symbols(&ix), vec!["lazyThing", "later"]);
}

#[test]
fn excluded_and_skipped_files() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let w = |p: &str, s: &str| {
        let p = repo.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    };
    w("src/a.ts", "import x from \"left-pad\";\nexport const a = x;\n");
    w("node_modules/left-pad/index.js", "module.exports = 1;\n");
    w(".atlas/old.ts", "export const hidden = 1;\n");
    w("dist/bundle.js", "var x = 1;\n");
    w("src/vendor.min.js", "var x=1;\n");
    w("src/ignored.ts", "export const i = 1;\n");
    w(".gitignore", "src/ignored.ts\n");
    // Not valid UTF-8 and not valid TypeScript: indexed with parse errors, never fatal.
    std::fs::write(repo.join("src/broken.ts"), b"export function (\xff\xfe {{{\n").unwrap();
    w("src/big.ts", &"export const x = 1;\n".repeat(80_000));

    let db = dir.path().join("atlas.db");
    let r = index_repository(&repo, &db, &no_git()).unwrap();
    let store = atlas_core::store::Store::open_read_only(&db).unwrap();
    let paths: Vec<String> = atlas_core::query::files(&store).unwrap().into_iter().map(|f| f.path).collect();
    assert_eq!(paths, vec!["src/a.ts", "src/broken.ts"]);
    assert_eq!(r.skipped, 2, "vendor.min.js and the 1.5 MB file are skipped");
    let broken = atlas_core::query::files(&store).unwrap().into_iter().find(|f| f.path == "src/broken.ts").unwrap();
    assert!(broken.lines >= 1);
    let errors: i64 = store
        .conn()
        .query_row("SELECT parse_errors FROM files WHERE path = 'src/broken.ts'", [], |r| r.get(0))
        .unwrap();
    assert!(errors > 0);
    assert_eq!(statuses(&store), set(&[st("src/a.ts", "left-pad", "external")]));
}

#[test]
fn invalid_inputs_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("does-not-exist");
    let err = index_repository(&missing, &dir.path().join("a.db"), &no_git()).unwrap_err();
    assert!(matches!(err, IndexError::Discover(_)), "{err}");
    assert!(err.to_string().contains("does-not-exist"), "{err}");

    // A file that is not a SQLite database is refused with an error, not a panic.
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("a.py"), "x = 1\n").unwrap();
    let bad_db = dir.path().join("bad.db");
    std::fs::write(&bad_db, vec![0x42u8; 4096]).unwrap();
    let err = index_repository(&repo, &bad_db, &no_git()).unwrap_err();
    assert!(matches!(err, IndexError::Store(_)), "{err}");

    // A database path below a regular file cannot be created.
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, "x").unwrap();
    assert!(index_repository(&repo, &blocker.join("atlas.db"), &no_git()).is_err());

    // A read-only open of a missing index explains what to do.
    let err = atlas_core::store::Store::open_read_only(&dir.path().join("none.db")).err().unwrap();
    assert!(err.to_string().contains("atlas index"), "{err}");

    // An empty repository indexes to an empty, valid result.
    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let r = index_repository(&empty, &dir.path().join("empty.db"), &no_git()).unwrap();
    assert_eq!((r.files, r.file_edges, r.runtime_cycles), (0, 0, 0));
    let store = atlas_core::store::Store::open_read_only(&dir.path().join("empty.db")).unwrap();
    assert_eq!(atlas_core::query::overview(&store).unwrap().files, 0);
    assert!(atlas_core::query::hotspots(&store, 10).unwrap().files.is_empty());
    assert!(atlas_core::query::timeline(&store, "month").unwrap().periods.is_empty());
}

#[test]
fn a_bad_exclude_pattern_creates_no_index() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("a.py"), "x = 1\n").unwrap();
    let mut opts = no_git();
    opts.discover.exclude = vec!["a[".into()];

    // With --db: the run fails before the file exists (0.1.0 left an empty 13-table index here).
    let db = dir.path().join("out/atlas.db");
    let err = index_repository(&repo, &db, &opts).unwrap_err();
    assert!(err.to_string().contains("invalid exclude pattern"), "{err}");
    assert!(!db.exists(), "an index file was created");
    assert!(!dir.path().join("out").exists(), "its folder was created");

    // With the default path, <repo>/.atlas/ is not created either.
    let default_db = atlas_core::index::default_db_path(&repo);
    assert!(index_repository(&repo, &default_db, &opts).is_err());
    assert!(!repo.join(".atlas").exists(), "<repo>/.atlas was created");
}
