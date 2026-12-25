//! Git history on a repository built by the test with fixed dates and authors: churn per file,
//! renames followed, co-change coupling, hidden coupling in impact, timeline buckets, and the
//! incremental and unchanged update modes.

mod common;

use std::path::Path;
use std::process::Command;

use atlas_core::index::{IndexOptions, index_repository};
use atlas_core::query::{self, ImpactTarget};
use atlas_core::store::Store;
use common::id_of;

const DAY: i64 = 86_400;
const C1: i64 = 1_704_888_000; // 2024-01-10 12:00 UTC

fn git(dir: &Path, args: &[&str], ts: i64, who: &str) {
    let date = format!("{ts} +0000");
    let email = format!("{}@example.com", who.to_lowercase());
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.hooksPath=.no-hooks",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .env("GIT_AUTHOR_NAME", who)
        .env("GIT_AUTHOR_EMAIL", &email)
        .env("GIT_COMMITTER_NAME", who)
        .env("GIT_COMMITTER_EMAIL", &email)
        .output()
        .expect("git is installed");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn write(dir: &Path, path: &str, body: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn commit(dir: &Path, ts: i64, who: &str, msg: &str) {
    git(dir, &["add", "-A"], ts, who);
    git(dir, &["commit", "-q", "-m", msg], ts, who);
}

fn b_body(extra: &str) -> String {
    format!(
        "export function b(): number {{\n  const values = [1, 2, 3, 4, 5, 6, 7, 8];\n  let total = 0;\n  for (const v of values) {{\n    total += v;\n  }}\n  return total{extra};\n}}\n"
    )
}

fn opts() -> IndexOptions {
    IndexOptions { jobs: 2, ..IndexOptions::default() }
}

#[test]
fn history_follows_renames_and_updates_incrementally() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"], C1, "Alice");

    write(&repo, "src/a.ts", "import { b } from \"./b\";\n\nexport function a(): number {\n  return b() + 1;\n}\n");
    write(&repo, "src/b.ts", &b_body(""));
    commit(&repo, C1, "Alice", "add a and b");
    write(&repo, "src/d.ts", "export const D = 1;\n");
    write(&repo, "src/e.ts", "export const E = 2;\n");
    commit(&repo, C1 + 10 * DAY, "Alice", "add d and e");
    write(&repo, "src/a.ts", "import { b } from \"./b\";\n\nexport function a(): number {\n  return b() + 2;\n}\n");
    write(&repo, "src/b.ts", &b_body(" + 1"));
    commit(&repo, C1 + 31 * DAY, "Bob", "tune a and b");
    write(&repo, "src/d.ts", "export const D = 10;\n");
    write(&repo, "src/e.ts", "export const E = 20;\n");
    commit(&repo, C1 + 41 * DAY, "Bob", "tune d and e");
    git(&repo, &["mv", "src/b.ts", "src/c.ts"], C1 + 60 * DAY, "Alice");
    write(&repo, "src/a.ts", "import { b } from \"./c\";\n\nexport function a(): number {\n  return b() + 2;\n}\n");
    commit(&repo, C1 + 60 * DAY, "Alice", "rename b to c");
    write(&repo, "src/a.ts", "import { b } from \"./c\";\n\nexport function a(): number {\n  return b() + 3;\n}\n");
    write(&repo, "src/c.ts", &b_body(" + 2"));
    commit(&repo, C1 + 91 * DAY, "Bob", "tune a and c");

    let db = tmp.path().join("atlas.db");
    let r = index_repository(&repo, &db, &opts()).unwrap();
    let g = r.git.as_ref().unwrap();
    assert_eq!((g.mode.as_str(), g.commits_read, g.shallow), ("full", 6, false));

    let store = Store::open_read_only(&db).unwrap();
    let o = query::overview(&store).unwrap();
    let gs = o.git.unwrap();
    assert_eq!((gs.commits, gs.authors, gs.first_ts, gs.last_ts), (6, 2, Some(C1), Some(C1 + 91 * DAY)));

    // c.ts was b.ts for its first three commits: the rename is followed.
    let c = query::file_detail(&store, id_of(&store, "src/c.ts")).unwrap().unwrap();
    let h = c.history.unwrap();
    assert_eq!((h.commits, h.authors, h.first_ts, h.last_ts), (4, 2, C1, C1 + 91 * DAY));
    assert_eq!(
        h.months.iter().map(|m| m.month.as_str()).collect::<Vec<_>>(),
        vec!["2024-01", "2024-02", "2024-03", "2024-04"]
    );
    assert_eq!(h.recent[0].author, "Bob");
    assert_eq!(c.file.commits, 4);

    // a.ts and c.ts always change together and are linked by an import.
    let a = query::file_detail(&store, id_of(&store, "src/a.ts")).unwrap().unwrap();
    let co = a.cochange.iter().find(|x| x.path == "src/c.ts").unwrap();
    assert_eq!((co.shared, co.degree, co.linked), (4, 1.0, true));
    // d.ts and e.ts change together without any import between them: hidden coupling.
    let imp = query::impact(&store, ImpactTarget::File(id_of(&store, "src/d.ts")), false).unwrap().unwrap();
    assert!(imp.affected.is_empty());
    assert_eq!(imp.hidden_coupling.len(), 1);
    assert_eq!((imp.hidden_coupling[0].file.path.as_str(), imp.hidden_coupling[0].shared), ("src/e.ts", 2));

    let t = query::timeline(&store, "month").unwrap();
    let labels: Vec<&str> = t.periods.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, vec!["2024-01", "2024-02", "2024-03", "2024-04"]);
    assert_eq!(t.periods[0].files_first_seen, 4);
    assert_eq!(t.periods[0].commits, 2);
    assert_eq!(t.boundary_ts, None);
    // Weeks are labelled by their Monday.
    let t = query::timeline(&store, "week").unwrap();
    let labels: Vec<&str> = t.periods.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, vec!["2024-01-08", "2024-01-15", "2024-02-05", "2024-02-19", "2024-03-04", "2024-04-08"]);
    assert_eq!(t.areas.iter().map(|a| a.churn.len()).collect::<Vec<_>>(), vec![6]);

    let hs = query::hotspots(&store, 10).unwrap();
    assert!(hs.has_history);
    assert_eq!(hs.max_commits, 4);
    drop(store);

    // One more commit: read incrementally.
    write(&repo, "src/a.ts", "import { b } from \"./c\";\n\nexport function a(): number {\n  return b() + 4;\n}\n");
    commit(&repo, C1 + 121 * DAY, "Carol", "tune a");
    let r = index_repository(&repo, &db, &opts()).unwrap();
    let g = r.git.as_ref().unwrap();
    assert_eq!((g.mode.as_str(), g.commits_read, g.commits_total), ("incremental", 1, 7));
    assert_eq!((r.parsed, r.unchanged), (1, 3));
    let store = Store::open_read_only(&db).unwrap();
    let a = query::file_detail(&store, id_of(&store, "src/a.ts")).unwrap().unwrap();
    let h = a.history.unwrap();
    assert_eq!((h.commits, h.authors), (5, 3));
    let co = a.cochange.iter().find(|x| x.path == "src/c.ts").unwrap();
    assert_eq!(co.shared, 4);
    assert!((co.degree - 4.0 / 4.5).abs() < 1e-9, "{}", co.degree);
    drop(store);

    // Nothing new: history is left as it is.
    let r = index_repository(&repo, &db, &opts()).unwrap();
    assert_eq!(r.git.as_ref().unwrap().mode, "unchanged");
}

#[test]
fn folder_without_git_has_no_history() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("plain");
    write(&repo, "main.py", "print('hi')\n");
    let inside_repo = Command::new("git")
        .current_dir(&repo)
        .args(["rev-parse", "--git-dir"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if inside_repo {
        eprintln!("temporary folder is inside a git repository; skipping");
        return;
    }
    let r = index_repository(&repo, &tmp.path().join("atlas.db"), &opts()).unwrap();
    assert_eq!(r.git.as_ref().unwrap().mode, "not a git repository");
    let store = Store::open_read_only(&tmp.path().join("atlas.db")).unwrap();
    assert!(query::overview(&store).unwrap().git.is_none());
    assert!(!query::hotspots(&store, 5).unwrap().has_history);
}
