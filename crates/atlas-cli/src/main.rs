//! `atlas`: index a repository, serve its map, or answer questions about it as JSON.

use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow, bail};
use atlas_core::discover::DiscoverOptions;
use atlas_core::index::{IndexOptions, IndexReport, default_db_path, index_repository};
use atlas_core::query::{self, ImpactTarget};
use atlas_core::store::Store;
use clap::{Args, Parser, Subcommand};
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "atlas",
    version,
    about = "Index a repository and explore its architecture as a map.",
    propagate_version = true
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Index a repository. Re-running parses only files whose content changed.
    Index(IndexArgs),
    /// Serve the map and the JSON API on 127.0.0.1.
    Serve(ServeArgs),
    /// Answer one question from an index, as JSON.
    Query(QueryArgs),
}

#[derive(Args)]
struct IndexArgs {
    /// Repository folder.
    repo: PathBuf,
    /// Index file [default: <repo>/.atlas/atlas.db].
    #[arg(long)]
    db: Option<PathBuf>,
    /// Parser threads [default: number of CPUs, at most 8].
    #[arg(long, short, value_parser = clap::value_parser!(u16).range(1..=256))]
    jobs: Option<u16>,
    /// Do not read git history.
    #[arg(long)]
    no_git: bool,
    /// Read at most this many commits of history.
    #[arg(long, default_value_t = 20_000)]
    max_commits: usize,
    /// Parse every file again, even unchanged ones.
    #[arg(long)]
    full: bool,
    /// Leave out paths matching this gitignore-style pattern (repeatable).
    #[arg(long, value_name = "PATTERN")]
    exclude: Vec<String>,
    /// Skip source files larger than this many KiB.
    #[arg(long, default_value_t = 1024)]
    max_file_kb: u64,
    /// Print the report as JSON instead of text.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct ServeArgs {
    /// Repository folder whose index to serve [default: current folder].
    repo: Option<PathBuf>,
    /// Index file [default: <repo>/.atlas/atlas.db].
    #[arg(long)]
    db: Option<PathBuf>,
    /// Address to listen on. Anything but a loopback address exposes your code's structure.
    #[arg(long, default_value = "127.0.0.1")]
    host: IpAddr,
    /// Port to listen on.
    #[arg(long, default_value_t = atlas_server::DEFAULT_PORT)]
    port: u16,
    /// Serve the UI from this folder instead of the copy built into the binary.
    #[arg(long)]
    ui_dir: Option<PathBuf>,
    /// Index (incrementally) before serving.
    #[arg(long)]
    index: bool,
}

#[derive(Args)]
struct QueryArgs {
    #[command(subcommand)]
    q: Q,
    /// Repository folder [default: current folder].
    #[arg(long, global = true)]
    repo: Option<PathBuf>,
    /// Index file [default: <repo>/.atlas/atlas.db].
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    /// One line of JSON instead of indented JSON.
    #[arg(long, global = true)]
    compact: bool,
}

#[derive(Subcommand)]
enum Q {
    /// Counts for the whole repository.
    Stats,
    /// Import cycles, runtime ones first.
    Cycles {
        /// Leave out cycles that exist only through type-only or deferred (inside a Python function) imports.
        #[arg(long)]
        runtime_only: bool,
        /// Exit with status 3 when there is at least one runtime cycle (for CI).
        #[arg(long)]
        check: bool,
    },
    /// What depends on a file or a symbol, directly or transitively.
    Impact {
        /// File path as indexed, relative to the repository root.
        file: String,
        /// A symbol of that file: `name` or `Container.name`.
        #[arg(long)]
        symbol: Option<String>,
        /// Follow type-only imports too.
        #[arg(long)]
        types: bool,
    },
    /// Files that are both complex and often changed.
    Hotspots {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Dead-code candidates and orphan files. Candidates: confirm before deleting.
    Dead {
        #[arg(long, default_value_t = 200)]
        limit: usize,
    },
    /// Imports that resolve to nothing.
    Unresolved {
        #[arg(long, default_value_t = 200)]
        limit: usize,
    },
    /// One file: symbols with complexity, imports, importers, history, co-change.
    File {
        /// File path as indexed, relative to the repository root.
        path: String,
    },
    /// Files and symbols whose name contains the text.
    Search {
        text: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Commits, churn and new files per month or per week (weeks are labelled by their Monday).
    Timeline {
        #[arg(long, default_value = "month", value_parser = ["month", "week"])]
        bucket: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.cmd {
        Cmd::Index(a) => cmd_index(a).map(|_| ExitCode::SUCCESS),
        Cmd::Serve(a) => cmd_serve(a).map(|_| ExitCode::SUCCESS),
        Cmd::Query(a) => cmd_query(a),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn resolve_db(repo: Option<&Path>, db: Option<PathBuf>) -> PathBuf {
    db.unwrap_or_else(|| default_db_path(repo.unwrap_or(Path::new("."))))
}

/// The default index lives inside the repository; keep it out of the user's `git status`.
fn ignore_index_folder(db: &Path) {
    if let Some(dir) = db.parent() {
        if dir.file_name().is_some_and(|n| n == ".atlas") {
            let gi = dir.join(".gitignore");
            if !gi.exists() {
                let _ = std::fs::write(gi, "# Written by Ronin Atlas: the index is a local cache.\n*\n");
            }
        }
    }
}

// ---- index -----------------------------------------------------------------------------------------

fn run_index(repo: &Path, db: &Path, a: &IndexArgs) -> Result<IndexReport> {
    let mut opts = IndexOptions {
        discover: DiscoverOptions { max_file_bytes: a.max_file_kb.saturating_mul(1024), exclude: a.exclude.clone() },
        git: !a.no_git,
        max_commits: a.max_commits,
        full: a.full,
        ..IndexOptions::default()
    };
    if let Some(j) = a.jobs {
        opts.jobs = j as usize;
    }
    let report = index_repository(repo, db, &opts).with_context(|| format!("indexing {}", repo.display()))?;
    ignore_index_folder(db);
    Ok(report)
}

fn cmd_index(a: IndexArgs) -> Result<()> {
    let db = resolve_db(Some(&a.repo), a.db.clone());
    let report = run_index(&a.repo, &db, &a)?;
    if a.json {
        print_json(&report, false)?;
        return Ok(());
    }
    let store = Store::open_read_only(&db)?;
    let o = query::overview(&store)?;
    print_report(&report, &o)?;
    Ok(())
}

fn n<T: Into<u64>>(x: T) -> String {
    let s = x.into().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{} {}", n(count as u64), if count == 1 { one } else { many })
}

fn ms(x: f64) -> String {
    if x >= 1000.0 { format!("{:.2} s", x / 1000.0) } else { format!("{x:.0} ms") }
}

fn lang_name(l: &str) -> &str {
    match l {
        "typescript" => "TypeScript",
        "tsx" => "TSX",
        "javascript" => "JavaScript",
        "python" => "Python",
        "rust" => "Rust",
        "go" => "Go",
        other => other,
    }
}

fn print_report(r: &IndexReport, o: &query::Overview) -> Result<()> {
    let mut w = std::io::stdout().lock();
    let name =
        Path::new(&r.repo).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| r.repo.clone());
    writeln!(w, "Ronin Atlas {} - index of {name}", env!("CARGO_PKG_VERSION"))?;
    writeln!(w)?;
    let row = |w: &mut std::io::StdoutLock<'_>, label: &str, text: String| writeln!(w, "  {label:<10} {text}");
    let mut files = format!(
        "{} indexed, {} parsed, {} unchanged",
        n(r.files as u64),
        n(r.parsed as u64),
        n((r.unchanged + r.rehashed) as u64)
    );
    if r.removed > 0 {
        files.push_str(&format!(", {} removed", n(r.removed as u64)));
    }
    if r.skipped > 0 {
        files.push_str(&format!(", {} skipped", n(r.skipped as u64)));
    }
    row(&mut w, "files", files)?;
    let mut langs: Vec<(&String, &usize)> = r.by_language.iter().collect();
    langs.sort_by(|a, b| b.1.cmp(a.1));
    let langs: Vec<String> = langs.iter().map(|(l, c)| format!("{} {}", lang_name(l), n(**c as u64))).collect();
    if !langs.is_empty() {
        row(&mut w, "", langs.join(", "))?;
    }
    row(
        &mut w,
        "code",
        format!("{} lines ({} code), {} symbols", n(r.lines), n(o.code_lines as u64), n(r.symbols as u64)),
    )?;
    row(
        &mut w,
        "imports",
        format!(
            "{} total: {} to files, {} external, {} unresolved",
            n(r.imports as u64),
            n(r.imports_resolved as u64),
            n(r.imports_external as u64),
            n(r.imports_unresolved as u64)
        ),
    )?;
    row(&mut w, "graph", format!("{} file edges, {} call edges", n(r.file_edges as u64), n(r.symbol_edges as u64)))?;
    let mut cyc = format!(
        "{} through {}",
        plural(r.runtime_cycles, "runtime cycle", "runtime cycles"),
        plural(o.files_in_runtime_cycles as usize, "file", "files")
    );
    if r.runtime_cycles == 0 {
        cyc = "no runtime cycles".into();
    }
    if r.cycles_with_type_imports > 0 {
        cyc.push_str(&format!("; {} more only through type-only or deferred imports", r.cycles_with_type_imports));
    }
    row(&mut w, "cycles", cyc)?;
    row(
        &mut w,
        "dead code",
        format!(
            "{} ({} high confidence), {}",
            plural(r.dead_candidates, "candidate", "candidates"),
            n(o.dead_high as u64),
            plural(r.orphan_files, "orphan file", "orphan files")
        ),
    )?;
    match &r.git {
        Some(g) if g.head.is_some() => {
            let mut h =
                format!("{} commits ({}; {} read now)", n(g.commits_total as u64), g.mode, n(g.commits_read as u64));
            if g.shallow {
                h.push_str(", shallow clone");
            }
            row(&mut w, "history", h)?;
        }
        Some(g) => row(&mut w, "history", g.mode.clone())?,
        None => row(&mut w, "history", "not read (--no-git)".into())?,
    }
    let phases: Vec<String> = r.timings.iter().map(|p| format!("{} {}", p.phase, ms(p.ms))).collect();
    for (i, chunk) in phases.chunks(5).enumerate() {
        row(&mut w, if i == 0 { "timing" } else { "" }, chunk.join(", "))?;
    }
    row(&mut w, "total", format!("{} -> {}", ms(r.total_ms), r.database))?;
    if !r.failed.is_empty() {
        writeln!(w)?;
        writeln!(w, "  {} files could not be read or parsed:", r.failed.len())?;
        for f in r.failed.iter().take(10) {
            writeln!(w, "    {f}")?;
        }
    }
    Ok(())
}

// ---- serve -----------------------------------------------------------------------------------------

fn cmd_serve(a: ServeArgs) -> Result<()> {
    let repo = a.repo.clone().unwrap_or_else(|| PathBuf::from("."));
    let db = resolve_db(Some(&repo), a.db.clone());
    if a.index {
        let ia = IndexArgs {
            repo: repo.clone(),
            db: Some(db.clone()),
            jobs: None,
            no_git: false,
            max_commits: 20_000,
            full: false,
            exclude: Vec::new(),
            max_file_kb: 1024,
            json: false,
        };
        let r = run_index(&repo, &db, &ia)?;
        eprintln!("indexed {} files ({} parsed) in {}", r.files, r.parsed, ms(r.total_ms));
    }
    if !a.host.is_loopback() {
        eprintln!("warning: listening on {} makes the map of this code reachable from other machines", a.host);
    }
    if a.ui_dir.is_none() && !atlas_server::ui_embedded() {
        eprintln!("note: this binary has no UI bundled; pass --ui-dir ui/dist or rebuild after `npm run build` in ui/");
    }
    let cfg = atlas_server::ServerConfig { db: db.clone(), host: a.host, port: a.port, ui_dir: a.ui_dir.clone() };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .context("starting the async runtime")?;
    rt.block_on(async move {
        let shutdown = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        atlas_server::serve(cfg, shutdown, |addr| {
            println!("Ronin Atlas is serving {} at http://{addr}/", db.display());
            println!("Press Ctrl+C to stop.");
            let _ = std::io::stdout().flush();
        })
        .await
    })
    .map_err(|e| anyhow!(e))
}

// ---- query -----------------------------------------------------------------------------------------

fn print_json<T: Serialize>(v: &T, compact: bool) -> Result<()> {
    let mut out = std::io::stdout().lock();
    if compact {
        serde_json::to_writer(&mut out, v)?;
    } else {
        serde_json::to_writer_pretty(&mut out, v)?;
    }
    writeln!(out)?;
    Ok(())
}

fn find_file(store: &Store, path: &str) -> Result<query::FileRef> {
    if let Some(f) = query::file_by_path(store, path)? {
        return Ok(f);
    }
    let hits = query::search(store, path, 5)?.files;
    if hits.is_empty() {
        bail!("{path} is not in the index");
    }
    let names: Vec<String> = hits.into_iter().map(|f| f.path).collect();
    bail!("{path} is not in the index; did you mean: {}", names.join(", "))
}

fn find_symbol(store: &Store, file: i64, spec: &str) -> Result<i64> {
    let detail = query::file_detail(store, file)?.ok_or_else(|| anyhow!("file disappeared from the index"))?;
    let (container, name) = match spec.rsplit_once(['.', ':']) {
        Some((c, n)) => (Some(c.trim_end_matches(':')), n),
        None => (None, spec),
    };
    let hits: Vec<&query::SymbolOut> = detail
        .symbols
        .iter()
        .filter(|s| s.name == name && container.is_none_or(|c| s.container.as_deref() == Some(c)))
        .collect();
    match hits.as_slice() {
        [one] => Ok(one.ord),
        [] => {
            let names: Vec<&str> = detail.symbols.iter().map(|s| s.name.as_str()).take(20).collect();
            bail!("no symbol {spec} in {}; symbols there: {}", detail.file.path, names.join(", "))
        }
        many => {
            let names: Vec<String> =
                many.iter().map(|s| format!("{}.{}", s.container.as_deref().unwrap_or("?"), s.name)).collect();
            bail!("{spec} is ambiguous in {}: {}", detail.file.path, names.join(", "))
        }
    }
}

fn cmd_query(a: QueryArgs) -> Result<ExitCode> {
    let db = resolve_db(a.repo.as_deref(), a.db.clone());
    let store = Store::open_read_only(&db)?;
    let c = a.compact;
    match a.q {
        Q::Stats => print_json(&query::overview(&store)?, c)?,
        Q::Cycles { runtime_only, check } => {
            let cycles = query::cycles(&store, !runtime_only)?;
            print_json(&cycles, c)?;
            if check && cycles.iter().any(|c| c.runtime) {
                return Ok(ExitCode::from(3));
            }
        }
        Q::Impact { file, symbol, types } => {
            let f = find_file(&store, &file)?;
            let target = match symbol {
                Some(s) => ImpactTarget::Symbol(f.id, find_symbol(&store, f.id, &s)?),
                None => ImpactTarget::File(f.id),
            };
            print_json(&query::impact(&store, target, types)?.ok_or_else(|| anyhow!("nothing to report"))?, c)?;
        }
        Q::Hotspots { limit } => print_json(&query::hotspots(&store, limit.max(1))?, c)?,
        Q::Dead { limit } => print_json(&query::dead_code(&store, limit.max(1))?, c)?,
        Q::Unresolved { limit } => print_json(&query::unresolved(&store, limit.max(1))?, c)?,
        Q::File { path } => {
            let f = find_file(&store, &path)?;
            print_json(&query::file_detail(&store, f.id)?, c)?;
        }
        Q::Search { text, limit } => print_json(&query::search(&store, &text, limit.max(1))?, c)?,
        Q::Timeline { bucket } => print_json(&query::timeline(&store, &bucket)?, c)?,
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::n;

    #[test]
    fn thousands() {
        assert_eq!(n(0u64), "0");
        assert_eq!(n(999u64), "999");
        assert_eq!(n(1000u64), "1,000");
        assert_eq!(n(1234567u64), "1,234,567");
    }
}
