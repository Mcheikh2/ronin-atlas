//! Regression tests at the level of the `atlas` program: one for each defect fixed since 0.1.0 that a
//! command can show. The library tests check the same fixes from the inside; these run the real
//! binary, so they can also check a packaged build:
//!
//! ```text
//! ATLAS_BIN=path/to/atlas.exe cargo test -p atlas-cli --test regressions
//! ```
//!
//! Each test names the version that had the defect. Results against the 0.1.0 binary and the
//! packaged 0.1.1 binary are recorded in VERIFICATION.md ("Wave 2 fixes").

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// This file's ports; the other end-to-end tests use 47121 to 47123.
const HOSTS_PORT: u16 = 47127;
const JOURNAL_PORT: u16 = 47128;

fn atlas() -> Command {
    Command::new(std::env::var_os("ATLAS_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_atlas").into()))
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.path().is_dir() { copy_dir(&e.path(), &t) } else { std::fs::copy(e.path(), t).map(|_| ()).unwrap() }
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// `atlas index <repo> --db <db> --no-git --json`, parsed.
fn index_json(repo: &Path, db: &Path) -> serde_json::Value {
    let out = atlas().arg("index").arg(repo).arg("--db").arg(db).args(["--no-git", "--json"]).output().unwrap();
    assert!(out.status.success(), "atlas index failed: {}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// Symbol names of one file, through `atlas query file`.
fn symbols_of(db: &Path, file: &str) -> Vec<String> {
    let out = atlas().args(["query", "file", file, "--compact", "--db"]).arg(db).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    v["symbols"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_string()).collect()
}

/// Kills the server even when an assertion fails.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_server(repo: &Path, db: &Path, port: u16) -> Server {
    let mut child = atlas()
        .arg("serve")
        .arg(repo)
        .arg("--db")
        .arg(db)
        .args(["--port", &port.to_string()])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let server = Server(child);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) if line.contains("is serving") => return server,
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
            Err(e) => panic!("server did not start: {e}"),
        }
    }
}

struct Reply {
    status: u16,
    head: String,
    body: String,
}

fn request(port: u16, path: &str, host: &str) -> Reply {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let all = text(&buf);
    let (head, body) = all.split_once("\r\n\r\n").unwrap_or((&all, ""));
    let status = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Reply { status, head: head.to_ascii_lowercase(), body: body.to_string() }
}

/// Fixed after 0.1.0: `atlas index --db` dropped the `files` and `meta` tables of an SQLite file that
/// another program wrote, and exited 0.
#[test]
fn a_database_of_another_program_is_left_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("go-mod");
    copy_dir(&fixture("go-mod"), &repo);
    let app = tmp.path().join("app.db");
    let conn = rusqlite::Connection::open(&app).unwrap();
    conn.execute_batch(
        "CREATE TABLE files (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE meta (k TEXT, v TEXT);
         CREATE TABLE invoices (n INTEGER);
         INSERT INTO files(name) VALUES ('contract.pdf'), ('photo.jpg');
         INSERT INTO meta VALUES ('owner', 'someone');
         INSERT INTO invoices VALUES (7);",
    )
    .unwrap();
    drop(conn);
    let before = std::fs::read(&app).unwrap();

    let out = atlas().arg("index").arg(&repo).arg("--db").arg(&app).arg("--no-git").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {} stderr: {}", text(&out.stdout), text(&out.stderr));
    assert!(text(&out.stderr).contains("did not write"), "{}", text(&out.stderr));
    assert!(std::fs::read(&app).unwrap() == before, "app.db was changed");
    for ext in ["-wal", "-shm", "-journal"] {
        assert!(!tmp.path().join(format!("app.db{ext}")).exists(), "app.db{ext} was created");
    }
}

struct Unreadable {
    #[cfg(windows)]
    _held: std::fs::File,
    #[cfg(unix)]
    path: PathBuf,
}

#[cfg(windows)]
fn hold_unreadable(path: &Path) -> Option<Unreadable> {
    use std::os::windows::fs::OpenOptionsExt;
    // No sharing: every other open for reading, the indexer's included, fails until this closes.
    let held = Unreadable { _held: std::fs::File::options().read(true).share_mode(0).open(path).ok()? };
    std::fs::read(path).is_err().then_some(held)
}

#[cfg(unix)]
fn hold_unreadable(path: &Path) -> Option<Unreadable> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).ok()?;
    let held = Unreadable { path: path.to_path_buf() };
    std::fs::read(path).is_err().then_some(held)
}

#[cfg(not(any(windows, unix)))]
fn hold_unreadable(_: &Path) -> Option<Unreadable> {
    None
}

#[cfg(unix)]
impl Drop for Unreadable {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o644));
    }
}

/// Fixed after 0.1.0: a source file that could not be read was indexed as an empty file with its
/// real size and time, so later runs kept the empty facts until the file changed again.
#[test]
fn an_unreadable_file_is_reported_and_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("ts-app");
    copy_dir(&fixture("ts-app"), &repo);
    let db = tmp.path().join("atlas.db");
    index_json(&repo, &db);
    assert_eq!(symbols_of(&db, "src/lazy.ts"), ["lazyThing"]);

    let lazy = repo.join("src/lazy.ts");
    std::fs::write(&lazy, "export default function lazyThing() {\n  return 42;\n}\nexport const later = 1;\n").unwrap();
    {
        let Some(_held) = hold_unreadable(&lazy) else {
            eprintln!("skipped: a file held unreadable can still be read here");
            return;
        };
        let r = index_json(&repo, &db);
        let failed: Vec<&str> = r["failed"].as_array().unwrap().iter().filter_map(|f| f.as_str()).collect();
        assert_eq!(r["parsed"], 0, "the unreadable file was parsed: {r}");
        assert!(failed.len() == 1 && failed[0].starts_with("src/lazy.ts: could not be read"), "failed: {failed:?}");
        assert_eq!(symbols_of(&db, "src/lazy.ts"), ["lazyThing"], "the facts from before must stay");
    }
    // Readable again: the next run parses the edit.
    let r = index_json(&repo, &db);
    assert_eq!((r["parsed"].as_i64(), r["failed"].as_array().map(Vec::len)), (Some(1), Some(0)), "{r}");
    assert_eq!(symbols_of(&db, "src/lazy.ts"), ["lazyThing", "later"]);
}

/// Fixed after 0.1.0: the `Host` check refused every IP address but the loopback ones it named, so
/// `serve --host 127.0.0.2` answered 403 to everything, and a query string that did not parse got a
/// plain-text error. Fixed after the review: `q=%00` matched every file and symbol.
#[test]
fn the_server_answers_ip_hosts_and_bad_queries_in_json() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("ts-app");
    copy_dir(&fixture("ts-app"), &repo);
    let db = tmp.path().join("atlas.db");
    index_json(&repo, &db);
    let _server = start_server(&repo, &db, HOSTS_PORT);
    let local = format!("127.0.0.1:{HOSTS_PORT}");
    let mut wrong = Vec::new();

    for (host, want) in [
        ("192.168.1.20", 200),
        ("127.0.0.2", 200),
        ("[::1]", 200),
        ("localhost", 200),
        ("evil.example", 403),
        ("127.0.0.1.nip.io", 403),
    ] {
        let r = request(HOSTS_PORT, "/api/overview", &format!("{host}:{HOSTS_PORT}"));
        if r.status != want {
            wrong.push(format!("Host {host}: {} (expected {want})", r.status));
        }
    }
    for path in ["/api/hotspots?limit=abc", "/api/dead?limit=-1", "/api/hotspots?limit=99999999999999999999999"] {
        let r = request(HOSTS_PORT, path, &local);
        let error = serde_json::from_str::<serde_json::Value>(&r.body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .filter(|e| !e.is_empty());
        if r.status != 400 || !r.head.contains("application/json") || error.is_none() {
            wrong.push(format!("{path}: {} {:?} (expected 400 with a JSON error)", r.status, r.body));
        }
    }
    let r = request(HOSTS_PORT, "/api/search?q=%00", &local);
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap_or_default();
    let hits = |k: &str| v[k].as_array().map(Vec::len);
    if r.status != 200 || hits("files") != Some(0) || hits("symbols") != Some(0) {
        wrong.push(format!(
            "/api/search?q=%00: {} with {:?} files and {:?} symbols (expected none)",
            r.status,
            hits("files"),
            hits("symbols")
        ));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Fixed in 0.1.1: a bad `--exclude` pattern failed after the index file had been created, leaving an
/// empty index at `--db`, or `<repo>/.atlas/` with the default path.
#[test]
fn a_failed_index_leaves_no_files() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("go-mod");
    copy_dir(&fixture("go-mod"), &repo);

    let db = tmp.path().join("out/atlas.db");
    let out =
        atlas().arg("index").arg(&repo).arg("--db").arg(&db).args(["--no-git", "--exclude", "a["]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("invalid exclude pattern"), "{}", text(&out.stderr));
    assert!(!tmp.path().join("out").exists(), "out/ (with an empty index) was created");

    let out = atlas().arg("index").arg(&repo).args(["--no-git", "--exclude", "a["]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(!repo.join(".atlas").exists(), "<repo>/.atlas was created");
}

/// Fixed in 0.1.1: every read of an index (the report printed by `atlas index`, `atlas query`, each
/// request to `atlas serve`) left `atlas.db-wal` and `atlas.db-shm` next to it.
#[test]
fn index_query_and_serve_leave_no_journal_files() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("go-mod");
    copy_dir(&fixture("go-mod"), &repo);
    let db = tmp.path().join("idx/atlas.db");
    let others = || -> Vec<String> {
        let names = std::fs::read_dir(db.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name());
        names.map(|n| n.to_string_lossy().into_owned()).filter(|n| n != "atlas.db").collect()
    };

    // The text report reads the index again after writing it.
    let out = atlas().arg("index").arg(&repo).arg("--db").arg(&db).arg("--no-git").output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(others(), Vec::<String>::new(), "left by atlas index");

    let out = atlas().args(["query", "stats", "--db"]).arg(&db).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(others(), Vec::<String>::new(), "left by atlas query");

    let server = start_server(&repo, &db, JOURNAL_PORT);
    assert_eq!(request(JOURNAL_PORT, "/api/overview", &format!("127.0.0.1:{JOURNAL_PORT}")).status, 200);
    drop(server);
    assert_eq!(others(), Vec::<String>::new(), "left by atlas serve");
}
