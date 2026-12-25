//! End to end: the real `atlas` binary indexes a fixture, serves it on 127.0.0.1:47121, and the API is
//! called over TCP, including invalid requests. Also: CLI exit codes and refusal paths.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const SERVE_PORT: u16 = 47121;
const TAKEN_PORT: u16 = 47122;

/// The binary under test: the one cargo built for this run, or `ATLAS_BIN` (a release check of a
/// packaged binary: `ATLAS_BIN=path/to/atlas.exe cargo test -p atlas-cli --tests`).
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

/// Kills the server even when an assertion fails.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.body))
    }
}

fn request(method: &str, path: &str, host: &str) -> Reply {
    let mut s = TcpStream::connect(("127.0.0.1", SERVE_PORT)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Reply { status, head: head.to_ascii_lowercase(), body: body.to_string() }
}

fn get(path: &str) -> Reply {
    request("GET", path, &format!("127.0.0.1:{SERVE_PORT}"))
}

fn start_server(repo: &Path, db: &Path) -> Server {
    let mut child = atlas()
        .args(["serve"])
        .arg(repo)
        .arg("--db")
        .arg(db)
        .args(["--port", &SERVE_PORT.to_string()])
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

#[test]
fn serve_and_query_the_api() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("ts-app");
    copy_dir(&fixture("ts-app"), &repo);
    let db = tmp.path().join("atlas.db");
    let out = atlas().arg("index").arg(&repo).arg("--db").arg(&db).args(["--no-git", "--json"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["files"], 13);
    assert_eq!(report["runtime_cycles"], 1);

    let started = Instant::now();
    let _server = start_server(&repo, &db);
    eprintln!("server ready in {:?}", started.elapsed());

    let h = get("/api/health");
    assert_eq!(h.status, 200);
    assert_eq!(h.json()["ok"], true);
    assert!(h.head.contains("content-security-policy"), "{}", h.head);
    assert!(h.head.contains("x-content-type-options: nosniff"));
    assert!(!h.head.contains("access-control-allow-origin"));

    let o = get("/api/overview").json();
    assert_eq!(
        (o["files"].as_i64(), o["runtime_cycles"].as_i64(), o["repo_name"].as_str()),
        (Some(13), Some(1), Some("ts-app"))
    );

    let g = get("/api/files").json();
    assert_eq!(g["nodes"].as_array().unwrap().len(), 13);
    assert_eq!(g["edges"].as_array().unwrap().len(), 15);
    let cycle_edges = g["edges"].as_array().unwrap().iter().filter(|e| e["cycle"] == true).count();
    assert_eq!(cycle_edges, 3);

    let cycles = get("/api/cycles").json();
    assert_eq!(cycles.as_array().unwrap().len(), 2);
    assert_eq!(get("/api/cycles?types=0").json().as_array().unwrap().len(), 1);

    let c_id =
        g["nodes"].as_array().unwrap().iter().find(|n| n["path"] == "src/cycle/c.ts").unwrap()["id"].as_i64().unwrap();
    let detail = get(&format!("/api/file/{c_id}")).json();
    assert_eq!(detail["file"]["path"], "src/cycle/c.ts");
    assert!(
        detail["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "deadHelper" && s["dead"]["confidence"] == "high")
    );
    let sym = get(&format!("/api/file/{c_id}/symbols")).json();
    assert!(sym["edges"].as_array().unwrap().len() >= 2);

    let imp = get("/api/impact?path=src/cycle/c.ts").json();
    assert_eq!(imp["affected"].as_array().unwrap().len(), 3);
    let imp = get(&format!("/api/impact?file={c_id}&types=1")).json();
    assert_eq!(imp["include_type_imports"], true);

    let s = get("/api/search?q=Button").json();
    assert_eq!(s["symbols"][0]["name"], "Button");
    assert_eq!(get("/api/dead").json()["symbols"].as_array().unwrap().len(), 3);
    assert_eq!(get("/api/unresolved").json().as_array().unwrap().len(), 1);
    assert!(get("/api/hotspots?limit=3").json()["files"].as_array().unwrap().len() == 3);
    assert!(get("/api/timeline?bucket=week").json()["periods"].as_array().unwrap().is_empty());

    // Invalid input gets a JSON error with the right status, never a crash.
    let bad = get("/api/file/abc");
    assert_eq!(bad.status, 400);
    assert!(bad.json()["error"].as_str().unwrap().contains("number"));
    assert_eq!(get("/api/file/99999").status, 404);
    assert_eq!(get("/api/file/99999/symbols").status, 404);
    assert_eq!(get("/api/impact").status, 400);
    assert_eq!(get("/api/impact?path=src/none.ts").status, 404);
    assert_eq!(get("/api/impact?file=1&symbol=x").status, 400);
    assert_eq!(get("/api/timeline?bucket=year").status, 400);
    assert_eq!(get(&format!("/api/search?q={}", "a".repeat(300))).status, 400);
    assert_eq!(get("/api/search?q=%25").json()["files"].as_array().unwrap().len(), 0);
    assert_eq!(get("/api/nothing-here").status, 404);
    let bad_limit = get("/api/hotspots?limit=-4");
    assert_eq!(bad_limit.status, 400);
    assert!(bad_limit.json()["error"].as_str().unwrap().contains("limit"), "{}", bad_limit.body);
    assert_eq!(get("/api/dead?limit=abc").json()["error"].as_str().map(|e| !e.is_empty()), Some(true));

    // Boundaries: other host names, writes and path traversal are refused. IP addresses are
    // served (rebinding needs a name), so --host 0.0.0.0 answers at a LAN address.
    assert_eq!(request("GET", "/api/overview", "evil.example:47121").status, 403);
    assert_eq!(request("GET", "/api/overview", "127.0.0.1.nip.io:47121").status, 403);
    assert_eq!(request("GET", "/api/overview", "").status, 403);
    assert_eq!(request("GET", "/api/overview", "localhost:47121").status, 200);
    assert_eq!(request("GET", "/api/overview", "192.168.1.20:47121").status, 200);
    assert_eq!(request("POST", "/api/overview", "127.0.0.1:47121").status, 405);
    assert_eq!(request("DELETE", "/", "127.0.0.1:47121").status, 405);
    let trav = get("/../Cargo.toml");
    assert!(trav.status == 400 || trav.status == 404, "{}", trav.status);
    assert!(!trav.body.contains("[package]"));
    assert_eq!(get("/assets/does-not-exist.js").status, 404);

    // The UI (or the note that it is not bundled) is served at /.
    let root = get("/");
    assert_eq!(root.status, 200);
    assert!(root.head.contains("text/html"));
    assert!(root.body.contains("Ronin Atlas"));

    // The server keeps answering after all of the above.
    assert_eq!(get("/api/health").status, 200);
}

#[test]
fn cli_refusals_and_exit_codes() {
    let tmp = tempfile::tempdir().unwrap();

    // Serving without an index explains what to run, before binding.
    let out = atlas().arg("serve").arg(tmp.path()).args(["--port", &TAKEN_PORT.to_string()]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("atlas index"));

    // A taken port is reported as such.
    let repo = tmp.path().join("go-mod");
    copy_dir(&fixture("go-mod"), &repo);
    let db = tmp.path().join("go.db");
    assert!(atlas().arg("index").arg(&repo).arg("--db").arg(&db).arg("--no-git").output().unwrap().status.success());
    let _hold = TcpListener::bind(("127.0.0.1", TAKEN_PORT)).unwrap();
    let out = atlas()
        .arg("serve")
        .arg(&repo)
        .arg("--db")
        .arg(&db)
        .args(["--port", &TAKEN_PORT.to_string()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("port is taken"), "{}", String::from_utf8_lossy(&out.stderr));

    // `query cycles --check` is a CI gate: 0 without runtime cycles, 3 with.
    let out = atlas().args(["query", "cycles", "--check", "--db"]).arg(&db).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let ts = tmp.path().join("ts-app");
    copy_dir(&fixture("ts-app"), &ts);
    let ts_db = tmp.path().join("ts.db");
    assert!(atlas().arg("index").arg(&ts).arg("--db").arg(&ts_db).arg("--no-git").output().unwrap().status.success());
    let out = atlas().args(["query", "cycles", "--check", "--db"]).arg(&ts_db).output().unwrap();
    assert_eq!(out.status.code(), Some(3));

    // Symbol lookup errors name the alternatives.
    let out =
        atlas().args(["query", "impact", "src/cycle/c.ts", "--symbol", "nope", "--db"]).arg(&ts_db).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("deadHelper"));
    let out = atlas()
        .args(["query", "impact", "src/types/format.ts", "--symbol", "formatUser", "--compact", "--db"])
        .arg(&ts_db)
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["symbols"][0]["name"], "describe");

    // Bad arguments are usage errors (clap exits with 2).
    assert_eq!(atlas().args(["index", "x", "--jobs", "0"]).output().unwrap().status.code(), Some(2));
    assert_eq!(atlas().args(["query", "timeline", "--bucket", "year"]).output().unwrap().status.code(), Some(2));
    assert_eq!(atlas().arg("bogus").output().unwrap().status.code(), Some(2));

    // Indexing with the default location keeps the index out of git.
    let out = atlas().arg("index").arg(&repo).arg("--no-git").output().unwrap();
    assert!(out.status.success());
    assert!(repo.join(".atlas/atlas.db").is_file());
    assert_eq!(std::fs::read_to_string(repo.join(".atlas/.gitignore")).unwrap().lines().last(), Some("*"));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("4 indexed"), "{text}");
}
