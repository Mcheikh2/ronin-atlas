//! Git history from `git log --numstat`: churn and authors per file, first and last change, renames
//! followed back in time, co-change coupling. Shallow-clone boundary commits (whose diff is the whole
//! tree) are kept as markers but their changes are not counted.
//!
//! Updates are incremental: when the stored head is an ancestor of the current HEAD only the new
//! commits are read; a rewritten history, or a rename among the new commits, triggers a full rebuild.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use rusqlite::params;
use serde::Serialize;

use crate::store::{Store, StoreError};

/// Commits touching more files than this are left out of coupling (Code Maat's default is 30):
/// bulk formatting or rename commits would couple everything with everything.
pub const MAX_FILES_FOR_COUPLING: usize = 30;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("could not run git: {0}")]
    Spawn(std::io::Error),
    #[error("git {0} failed: {1}")]
    Failed(String, String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
}

#[derive(Debug, Clone, Serialize)]
pub struct GitReport {
    /// `full`, `incremental`, `unchanged` or `not a git repository`.
    pub mode: String,
    pub head: Option<String>,
    pub commits_read: usize,
    pub commits_total: usize,
    pub shallow: bool,
    pub ms: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    /// Set when the line records a rename: the path before it.
    pub renamed_from: Option<String>,
    pub added: i64,
    pub deleted: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub ts: i64,
    pub author: String,
    pub email: String,
    pub subject: String,
    pub changes: Vec<Change>,
}

fn git(root: &Path, args: &[&str]) -> Result<String, GitError> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(GitError::Spawn)?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(GitError::Failed(args.first().copied().unwrap_or("").to_string(), err));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Splits a numstat path that records a rename: `a => b` or `dir/{old => new}/file`.
pub fn parse_rename(path: &str) -> Option<(String, String)> {
    if !path.contains(" => ") {
        return None;
    }
    let clean = |s: String| s.replace("//", "/").trim_start_matches('/').to_string();
    if let (Some(open), Some(close)) = (path.find('{'), path.rfind('}')) {
        let (prefix, inner, suffix) = (&path[..open], &path[open + 1..close], &path[close + 1..]);
        let (a, b) = inner.split_once(" => ")?;
        return Some((clean(format!("{prefix}{a}{suffix}")), clean(format!("{prefix}{b}{suffix}"))));
    }
    let (a, b) = path.split_once(" => ")?;
    Some((a.to_string(), b.to_string()))
}

/// Parses `git log --numstat --format=%x1e%H%x1f%at%x1f%an%x1f%ae%x1f%s` output.
pub fn parse_log(out: &str) -> Vec<Commit> {
    let mut commits = Vec::new();
    for record in out.split('\x1e').skip(1) {
        let mut lines = record.lines();
        let Some(header) = lines.next() else { continue };
        let f: Vec<&str> = header.split('\x1f').collect();
        if f.len() < 5 {
            continue;
        }
        let mut changes = Vec::new();
        for line in lines {
            let mut parts = line.splitn(3, '\t');
            let (Some(a), Some(d), Some(p)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let (Ok(added), Ok(deleted)) = (a.parse::<i64>(), d.parse::<i64>()) else { continue }; // binary: "-"
            match parse_rename(p) {
                Some((old, new)) => changes.push(Change { path: new, renamed_from: Some(old), added, deleted }),
                None => changes.push(Change { path: p.to_string(), renamed_from: None, added, deleted }),
            }
        }
        commits.push(Commit {
            hash: f[0].to_string(),
            ts: f[1].parse().unwrap_or(0),
            author: f[2].to_string(),
            email: f[3].to_string(),
            subject: f.get(4).map(|s| s.to_string()).unwrap_or_default(),
            changes,
        });
    }
    commits
}

/// Attributes every change to the path the file has at the newest commit, following renames.
/// `commits` must be ordered newest first.
pub fn follow_renames(commits: &mut [Commit]) {
    let mut alias: HashMap<String, String> = HashMap::new();
    let resolve = |alias: &HashMap<String, String>, p: &str| -> String {
        let mut cur = p.to_string();
        for _ in 0..64 {
            match alias.get(&cur) {
                Some(next) if *next != cur => cur = next.clone(),
                _ => break,
            }
        }
        cur
    };
    for c in commits.iter_mut() {
        let mut renames = Vec::new();
        for ch in c.changes.iter_mut() {
            let current = resolve(&alias, &ch.path);
            if let Some(old) = &ch.renamed_from {
                renames.push((old.clone(), current.clone()));
            }
            ch.path = current;
        }
        // Applied after the commit itself: they concern older commits only.
        for (old, current) in renames {
            if old != current {
                alias.insert(old, current);
            }
        }
    }
}

/// Commits at the edge of a shallow clone: their parents were not fetched, so their diffs would
/// count the whole tree as added. `shallow_file` is what `git rev-parse --git-path shallow` printed.
fn boundary_commits(root: &Path, is_shallow: bool, shallow_file: &str) -> HashSet<String> {
    if !is_shallow {
        return HashSet::new();
    }
    let path = root.join(shallow_file.trim());
    std::fs::read_to_string(path)
        .map(|s| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

/// Brings the history tables up to date with `HEAD`. `indexed` are the paths of indexed code files
/// (coupling is kept only between them).
pub fn update(
    root: &Path,
    store: &mut Store,
    max_commits: usize,
    indexed: &HashSet<String>,
) -> Result<GitReport, GitError> {
    let start = Instant::now();
    let not_git = |store: &mut Store, why: &str| -> Result<GitReport, GitError> {
        let tx = store.conn_mut().transaction()?;
        tx.execute_batch("DELETE FROM changes; DELETE FROM commits; DELETE FROM file_history; DELETE FROM cochange; DELETE FROM meta WHERE key = 'git_head';")?;
        tx.commit()?;
        Ok(GitReport { mode: why.into(), head: None, commits_read: 0, commits_total: 0, shallow: false, ms: 0.0 })
    };
    // One process for four answers: starting git costs 100-250 ms on some Windows machines.
    let probe = match git(
        root,
        &["rev-parse", "--is-inside-work-tree", "--is-shallow-repository", "--git-path", "shallow", "HEAD"],
    ) {
        Ok(out) => out,
        Err(GitError::Spawn(_)) => return not_git(store, "git not found"),
        Err(GitError::Failed(_, err)) if err.contains("not a git repository") => {
            return not_git(store, "not a git repository");
        }
        Err(GitError::Failed(_, err))
            if err.contains("ambiguous argument 'HEAD'") || err.contains("unknown revision") =>
        {
            return not_git(store, "no commits yet");
        }
        Err(e) => {
            let first = e.to_string().lines().next().unwrap_or("").to_string();
            return not_git(store, &format!("history not read: {first}"));
        }
    };
    let lines: Vec<&str> = probe.lines().map(str::trim).collect();
    let [inside, shallow, shallow_file, head] = lines[..] else {
        return not_git(store, "not a git repository");
    };
    if inside != "true" {
        return not_git(store, "not a git repository");
    }
    let head = head.to_string();
    let boundary = boundary_commits(root, shallow == "true", shallow_file);
    let stored = store.meta("git_head")?;
    let stored_max = store.meta("git_max_commits")?;
    let same_limit = stored_max.as_deref() == Some(max_commits.to_string().as_str());
    if stored.as_deref() == Some(head.as_str()) && same_limit {
        let total: i64 = store.conn().query_row("SELECT COUNT(*) FROM commits", [], |r| r.get(0))?;
        return Ok(GitReport {
            mode: "unchanged".into(),
            head: Some(head),
            commits_read: 0,
            commits_total: total as usize,
            shallow: !boundary.is_empty(),
            ms: start.elapsed().as_secs_f64() * 1000.0,
        });
    }
    let ancestor = stored
        .as_deref()
        .is_some_and(|old| same_limit && git(root, &["merge-base", "--is-ancestor", old, &head]).is_ok());
    let max = format!("--max-count={max_commits}");
    let format = "--format=%x1e%H%x1f%at%x1f%an%x1f%ae%x1f%s";
    let base_args = ["log", "--numstat", "--no-merges", "-M", "--relative", "--color=never", format, max.as_str()];
    let mut incremental = false;
    let mut commits = if ancestor {
        let range = format!("{}..{}", stored.as_deref().unwrap_or_default(), head);
        let mut args: Vec<&str> = base_args.to_vec();
        args.extend([range.as_str(), "--", "."]);
        let new = parse_log(&git(root, &args)?);
        if new.iter().all(|c| c.changes.iter().all(|ch| ch.renamed_from.is_none())) {
            incremental = true;
            new
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    if !incremental {
        let mut args: Vec<&str> = base_args.to_vec();
        args.extend([head.as_str(), "--", "."]);
        commits = parse_log(&git(root, &args)?);
    }
    follow_renames(&mut commits);
    let read = commits.len();

    let tx = store.conn_mut().transaction()?;
    if !incremental {
        tx.execute_batch("DELETE FROM changes; DELETE FROM commits;")?;
    }
    {
        let mut ins_commit = tx.prepare_cached(
            "INSERT OR IGNORE INTO commits(hash, ts, author, email, subject, files, added, deleted, boundary) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        let mut ins_change =
            tx.prepare_cached("INSERT INTO changes(commit_id, path, added, deleted) VALUES (?1, ?2, ?3, ?4)")?;
        for c in commits.iter().rev() {
            let is_boundary = boundary.contains(&c.hash);
            let added: i64 = c.changes.iter().map(|x| x.added).sum();
            let deleted: i64 = c.changes.iter().map(|x| x.deleted).sum();
            let n = ins_commit.execute(params![
                c.hash,
                c.ts,
                c.author,
                c.email,
                c.subject,
                c.changes.len() as i64,
                added,
                deleted,
                is_boundary
            ])?;
            if n == 0 || is_boundary {
                continue;
            }
            let id = tx.last_insert_rowid();
            for ch in &c.changes {
                ins_change.execute(params![id, ch.path, ch.added, ch.deleted])?;
            }
        }
    }
    rebuild_aggregates(&tx, indexed)?;
    tx.execute(
        "INSERT INTO meta(key, value) VALUES ('git_head', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [&head],
    )?;
    tx.execute(
        "INSERT INTO meta(key, value) VALUES ('git_max_commits', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [max_commits.to_string()],
    )?;
    tx.commit()?;
    let total: i64 = store.conn().query_row("SELECT COUNT(*) FROM commits", [], |r| r.get(0))?;
    Ok(GitReport {
        mode: if incremental { "incremental".into() } else { "full".into() },
        head: Some(head),
        commits_read: read,
        commits_total: total as usize,
        shallow: !boundary.is_empty(),
        ms: start.elapsed().as_secs_f64() * 1000.0,
    })
}

/// Recomputes per-file history and co-change coupling from the `changes` table.
fn rebuild_aggregates(tx: &rusqlite::Transaction<'_>, indexed: &HashSet<String>) -> Result<(), GitError> {
    tx.execute_batch("DELETE FROM file_history; DELETE FROM cochange;")?;
    struct Agg {
        commits: i64,
        added: i64,
        deleted: i64,
        first: i64,
        last: i64,
        authors: HashMap<String, i64>,
    }
    let mut per_path: HashMap<String, Agg> = HashMap::new();
    let mut by_commit: HashMap<i64, Vec<String>> = HashMap::new();
    {
        let mut stmt = tx.prepare(
            "SELECT c.commit_id, c.path, c.added, c.deleted, m.ts, m.author FROM changes c JOIN commits m ON m.id = c.commit_id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let (cid, path, added, deleted, ts, author): (i64, String, i64, i64, i64, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
            let a = per_path.entry(path.clone()).or_insert(Agg {
                commits: 0,
                added: 0,
                deleted: 0,
                first: ts,
                last: ts,
                authors: HashMap::new(),
            });
            a.commits += 1;
            a.added += added;
            a.deleted += deleted;
            a.first = a.first.min(ts);
            a.last = a.last.max(ts);
            *a.authors.entry(author).or_default() += 1;
            by_commit.entry(cid).or_default().push(path);
        }
    }
    {
        let mut ins = tx.prepare(
            "INSERT INTO file_history(path, commits, added, deleted, authors, first_ts, last_ts, top_author, top_author_share) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for (path, a) in &per_path {
            let (top, n) = a
                .authors
                .iter()
                .max_by(|x, y| x.1.cmp(y.1).then_with(|| y.0.cmp(x.0)))
                .map(|(k, v)| (k.clone(), *v))
                .unwrap_or_default();
            let share = if a.commits > 0 { n as f64 / a.commits as f64 } else { 0.0 };
            ins.execute(params![
                path,
                a.commits,
                a.added,
                a.deleted,
                a.authors.len() as i64,
                a.first,
                a.last,
                top,
                share
            ])?;
        }
    }
    let mut pairs: HashMap<(String, String), i64> = HashMap::new();
    for paths in by_commit.values() {
        let mut list: Vec<&String> = paths.iter().filter(|p| indexed.contains(*p)).collect();
        list.sort();
        list.dedup();
        if list.len() < 2 || paths.len() > MAX_FILES_FOR_COUPLING {
            continue;
        }
        for i in 0..list.len() {
            for j in i + 1..list.len() {
                *pairs.entry((list[i].clone(), list[j].clone())).or_default() += 1;
            }
        }
    }
    let mut ins = tx.prepare("INSERT INTO cochange(a, b, shared, degree) VALUES (?1, ?2, ?3, ?4)")?;
    for ((a, b), shared) in pairs {
        if shared < 2 {
            continue;
        }
        let ra = per_path.get(&a).map(|x| x.commits).unwrap_or(1) as f64;
        let rb = per_path.get(&b).map(|x| x.commits).unwrap_or(1) as f64;
        let degree = shared as f64 / ((ra + rb) / 2.0);
        ins.execute(params![a, b, shared, degree])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_renames() {
        assert_eq!(parse_rename("src/{a => b}/x.ts"), Some(("src/a/x.ts".into(), "src/b/x.ts".into())));
        assert_eq!(parse_rename("src/{ => lib}/x.ts"), Some(("src/x.ts".into(), "src/lib/x.ts".into())));
        assert_eq!(parse_rename("old.py => new.py"), Some(("old.py".into(), "new.py".into())));
        assert_eq!(parse_rename("plain/path.rs"), None);
    }

    #[test]
    fn parses_log_and_follows_renames() {
        let out = "\x1eh3\x1f300\x1fAda\x1fada@x\x1fedit b\n\n2\t1\tsrc/b.ts\n-\t-\timg.png\n\
                   \x1eh2\x1f200\x1fBo\x1fbo@x\x1frename\n\n0\t0\tsrc/{a.ts => b.ts}\n\
                   \x1eh1\x1f100\x1fAda\x1fada@x\x1fcreate\n\n10\t0\tsrc/a.ts\n5\t0\tsrc/c.ts\n";
        let mut commits = parse_log(out);
        assert_eq!(commits.len(), 3);
        assert_eq!(commits[0].changes.len(), 1, "binary changes are skipped");
        assert_eq!(commits[1].changes[0].renamed_from.as_deref(), Some("src/a.ts"));
        follow_renames(&mut commits);
        assert_eq!(commits[2].changes[0].path, "src/b.ts", "the creation of a.ts is credited to b.ts");
        assert_eq!(commits[2].changes[1].path, "src/c.ts");
    }
}
