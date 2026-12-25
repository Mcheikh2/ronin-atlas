//! Local HTTP server for Ronin Atlas: a read-only JSON API over one index, plus the map UI.
//!
//! Boundaries (see SECURITY.md): binds to 127.0.0.1 unless told otherwise, refuses requests whose
//! `Host` header is a name other than `localhost` (DNS rebinding), sends no CORS headers, opens the
//! database read-only, answers only GET and HEAD, and serves files only from the UI bundle.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Component, Path as FsPath, PathBuf};
use std::sync::Arc;

use atlas_core::query::{self, ImpactTarget};
use atlas_core::store::{Store, StoreError};
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

pub const DEFAULT_PORT: u16 = 47120;

#[derive(rust_embed::Embed)]
#[folder = "../../ui/dist"]
#[allow_missing = true]
struct Assets;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub db: PathBuf,
    pub host: IpAddr,
    pub port: u16,
    /// Serve the UI from this folder instead of the copy built into the binary.
    pub ui_dir: Option<PathBuf>,
}

impl ServerConfig {
    pub fn new(db: PathBuf) -> Self {
        ServerConfig { db, host: IpAddr::V4(Ipv4Addr::LOCALHOST), port: DEFAULT_PORT, ui_dir: None }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("could not listen on {addr}: {source}{hint}")]
    Bind { addr: SocketAddr, source: std::io::Error, hint: &'static str },
    #[error("server stopped: {0}")]
    Io(#[from] std::io::Error),
    #[error("--ui-dir {0} has no index.html")]
    UiDir(String),
}

struct Inner {
    db: PathBuf,
    ui_dir: Option<PathBuf>,
}

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

impl AppState {
    pub fn new(db: PathBuf, ui_dir: Option<PathBuf>) -> Self {
        AppState(Arc::new(Inner { db, ui_dir }))
    }
}

// ---- errors ----------------------------------------------------------------------------------------

#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    NotFound(String),
    Unavailable(String),
    Internal(String),
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Missing(_) | StoreError::Version(..) => ApiError::Unavailable(e.to_string()),
            other => ApiError::Internal(other.to_string()),
        }
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            ApiError::NotFound(m) => (StatusCode::NOT_FOUND, m),
            ApiError::Unavailable(m) => (StatusCode::SERVICE_UNAVAILABLE, m),
            ApiError::Internal(m) => (StatusCode::INTERNAL_SERVER_ERROR, m),
        };
        (status, Json(ErrorBody { error: msg })).into_response()
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

/// Runs a query on a fresh read-only connection on the blocking pool. SQLite connections are cheap
/// to open, and one per request lets requests run in parallel and see a re-index as soon as it ends.
async fn with_store<T, F>(st: &AppState, f: F) -> ApiResult<T>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Store) -> Result<T, ApiError> + Send + 'static,
{
    let db = st.0.db.clone();
    tokio::task::spawn_blocking(move || {
        let store = Store::open_read_only(&db)?;
        f(&store)
    })
    .await
    .map_err(|e| ApiError::Internal(format!("query task failed: {e}")))?
    .map(Json)
}

/// A query string that does not parse (`limit=abc`) gets the same JSON error as other bad input,
/// instead of axum's plain-text rejection.
fn params<T>(q: Result<Query<T>, QueryRejection>) -> Result<T, ApiError> {
    q.map(|Query(p)| p).map_err(|e| ApiError::BadRequest(e.body_text()))
}

fn parse_id(s: &str, what: &str) -> Result<i64, ApiError> {
    s.parse::<i64>().map_err(|_| ApiError::BadRequest(format!("{what} must be a number, got {s:?}")))
}

fn flag(v: &Option<String>) -> bool {
    matches!(v.as_deref(), Some("1" | "true" | "yes" | "on"))
}

fn limit(v: Option<usize>, default: usize) -> usize {
    v.unwrap_or(default).clamp(1, 10_000)
}

// ---- handlers --------------------------------------------------------------------------------------

#[derive(Serialize)]
struct Health {
    ok: bool,
    version: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health { ok: true, version: env!("CARGO_PKG_VERSION") })
}

async fn overview(State(st): State<AppState>) -> ApiResult<query::Overview> {
    with_store(&st, |s| Ok(query::overview(s)?)).await
}

async fn files(State(st): State<AppState>) -> ApiResult<query::FileGraph> {
    with_store(&st, |s| Ok(query::file_graph(s)?)).await
}

#[derive(Deserialize)]
struct TypesParam {
    types: Option<String>,
}

/// All cycles by default; `types=0` lists only runtime cycles.
async fn cycles(
    State(st): State<AppState>,
    q: Result<Query<TypesParam>, QueryRejection>,
) -> ApiResult<Vec<query::CycleOut>> {
    let p = params(q)?;
    let types = p.types.is_none() || flag(&p.types);
    with_store(&st, move |s| Ok(query::cycles(s, types)?)).await
}

async fn file_detail(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<query::FileDetail> {
    let id = parse_id(&id, "file id")?;
    with_store(&st, move |s| {
        query::file_detail(s, id)?.ok_or_else(|| ApiError::NotFound(format!("no file with id {id}")))
    })
    .await
}

async fn file_symbols(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<query::SymbolGraph> {
    let id = parse_id(&id, "file id")?;
    with_store(&st, move |s| {
        query::symbol_graph(s, id)?.ok_or_else(|| ApiError::NotFound(format!("no file with id {id}")))
    })
    .await
}

#[derive(Deserialize)]
struct LimitParam {
    limit: Option<usize>,
}

async fn hotspots(
    State(st): State<AppState>,
    q: Result<Query<LimitParam>, QueryRejection>,
) -> ApiResult<query::Hotspots> {
    let n = limit(params(q)?.limit, 60);
    with_store(&st, move |s| Ok(query::hotspots(s, n)?)).await
}

#[derive(Deserialize)]
struct BucketParam {
    bucket: Option<String>,
}

async fn timeline(
    State(st): State<AppState>,
    q: Result<Query<BucketParam>, QueryRejection>,
) -> ApiResult<query::Timeline> {
    let p = params(q)?;
    let bucket = match p.bucket.as_deref() {
        None | Some("month") => "month",
        Some("week") => "week",
        Some(other) => return Err(ApiError::BadRequest(format!("bucket must be month or week, got {other:?}"))),
    };
    with_store(&st, move |s| Ok(query::timeline(s, bucket)?)).await
}

#[derive(Deserialize)]
struct ImpactParams {
    file: Option<String>,
    path: Option<String>,
    symbol: Option<String>,
    types: Option<String>,
}

async fn impact(
    State(st): State<AppState>,
    q: Result<Query<ImpactParams>, QueryRejection>,
) -> ApiResult<query::Impact> {
    let p = params(q)?;
    let file = p.file.as_deref().map(|f| parse_id(f, "file")).transpose()?;
    let symbol = p.symbol.as_deref().map(|o| parse_id(o, "symbol")).transpose()?;
    let types = flag(&p.types);
    let path = p.path.clone();
    if file.is_none() && path.is_none() {
        return Err(ApiError::BadRequest("pass file=<id> or path=<repository path>".into()));
    }
    with_store(&st, move |s| {
        let id = match (file, path) {
            (Some(id), _) => id,
            (None, Some(path)) => {
                query::file_by_path(s, &path)?
                    .ok_or_else(|| ApiError::NotFound(format!("{path} is not in the index")))?
                    .id
            }
            (None, None) => return Err(ApiError::BadRequest("pass file=<id> or path=<repository path>".into())),
        };
        let target = match symbol {
            Some(ord) => ImpactTarget::Symbol(id, ord),
            None => ImpactTarget::File(id),
        };
        query::impact(s, target, types)?.ok_or_else(|| ApiError::NotFound("no such file or symbol".into()))
    })
    .await
}

#[derive(Deserialize)]
struct SearchParams {
    q: Option<String>,
    limit: Option<usize>,
}

async fn search(
    State(st): State<AppState>,
    q: Result<Query<SearchParams>, QueryRejection>,
) -> ApiResult<query::SearchResult> {
    let p = params(q)?;
    let q = p.q.unwrap_or_default();
    if q.chars().count() > 200 {
        return Err(ApiError::BadRequest("search text is longer than 200 characters".into()));
    }
    let n = limit(p.limit, 20);
    with_store(&st, move |s| Ok(query::search(s, &q, n)?)).await
}

async fn dead(State(st): State<AppState>, q: Result<Query<LimitParam>, QueryRejection>) -> ApiResult<query::DeadCode> {
    let n = limit(params(q)?.limit, 500);
    with_store(&st, move |s| Ok(query::dead_code(s, n)?)).await
}

async fn unresolved(
    State(st): State<AppState>,
    q: Result<Query<LimitParam>, QueryRejection>,
) -> ApiResult<Vec<query::UnresolvedImport>> {
    let n = limit(params(q)?.limit, 500);
    with_store(&st, move |s| Ok(query::unresolved(s, n)?)).await
}

async fn api_not_found(uri: Uri) -> ApiError {
    ApiError::NotFound(format!("no API route {}", uri.path()))
}

// ---- static UI -------------------------------------------------------------------------------------

const NO_UI: &str = "<!doctype html><meta charset=utf-8><title>Ronin Atlas</title>\
<body style=\"font:16px/1.5 Georgia,serif;background:#f3ecdc;color:#1d1a16;max-width:40em;margin:4em auto\">\
<h1>Ronin Atlas</h1><p>This build has no map UI bundled. Build it with <code>npm run build</code> in <code>ui/</code> \
and rebuild the binary, or start the server with <code>--ui-dir ui/dist</code>.</p>\
<p>The JSON API works: <a href=\"/api/overview\">/api/overview</a>.</p>";

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    ([(header::CONTENT_TYPE, content_type(path)), (header::CACHE_CONTROL, cache)], bytes).into_response()
}

/// A request path made safe: no `..`, no drive or root components, no backslashes.
fn clean_path(raw: &str) -> Option<String> {
    let p = raw.trim_start_matches('/');
    if p.contains('\\') || p.contains('\0') || p.contains(':') {
        return None;
    }
    let mut out = Vec::new();
    for c in FsPath::new(p).components() {
        match c {
            Component::Normal(s) => out.push(s.to_str()?.to_string()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out.join("/"))
}

fn read_ui_file(st: &AppState, path: &str) -> Option<Vec<u8>> {
    match &st.0.ui_dir {
        Some(dir) => {
            let full = dir.join(path);
            if full.is_file() { std::fs::read(full).ok() } else { None }
        }
        None => Assets::get(path).map(|f| f.data.into_owned()),
    }
}

async fn ui(State(st): State<AppState>, uri: Uri) -> Response {
    let Some(path) = clean_path(uri.path()) else {
        return (StatusCode::BAD_REQUEST, "bad path").into_response();
    };
    let path = if path.is_empty() { "index.html".to_string() } else { path };
    if let Some(bytes) = read_ui_file(&st, &path) {
        return asset_response(&path, bytes);
    }
    // The UI routes with the URL hash, so any other path without an extension gets the app.
    let last = path.rsplit('/').next().unwrap_or("");
    if !last.contains('.') || path == "index.html" {
        return match read_ui_file(&st, "index.html") {
            Some(bytes) => asset_response("index.html", bytes),
            None => ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], NO_UI).into_response(),
        };
    }
    (StatusCode::NOT_FOUND, "not found").into_response()
}

// ---- guards ----------------------------------------------------------------------------------------

fn host_name(host: &str) -> String {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split_once(']').map(|(h, _)| format!("[{h}]")).unwrap_or_default();
    }
    host.split(':').next().unwrap_or("").to_ascii_lowercase()
}

/// The names a request may address: `localhost` and any IP address. DNS rebinding needs a host
/// name that an attacker's DNS points at this machine, so an address written out is safe to
/// accept. Accepting every address is what lets `--host 127.0.0.2` work, and `--host 0.0.0.0`
/// answer at the machine's LAN address, which the server cannot know in advance.
fn host_allowed(name: &str) -> bool {
    name == "localhost"
        || name.parse::<Ipv4Addr>().is_ok()
        || name.strip_prefix('[').and_then(|s| s.strip_suffix(']')).is_some_and(|s| s.parse::<Ipv6Addr>().is_ok())
}

/// Refuses requests addressed to another host name: a web page on another origin cannot reach the
/// API through DNS rebinding, because its requests carry that origin's host name. Also refuses
/// anything but GET and HEAD, and adds security headers to every response.
async fn host_guard(req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if !host_allowed(&host_name(host)) {
        return (StatusCode::FORBIDDEN, Json(ErrorBody { error: format!("host {host:?} is not served here") }))
            .into_response();
    }
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return (StatusCode::METHOD_NOT_ALLOWED, Json(ErrorBody { error: "the API is read-only".into() }))
            .into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    res
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/overview", get(overview))
        .route("/files", get(files))
        .route("/cycles", get(cycles))
        .route("/file/{id}", get(file_detail))
        .route("/file/{id}/symbols", get(file_symbols))
        .route("/hotspots", get(hotspots))
        .route("/timeline", get(timeline))
        .route("/impact", get(impact))
        .route("/search", get(search))
        .route("/dead", get(dead))
        .route("/unresolved", get(unresolved))
        .fallback(api_not_found);
    Router::new().nest("/api", api).fallback(ui).layer(middleware::from_fn(host_guard)).with_state(state)
}

/// Checks the index, binds, and serves until `shutdown` resolves. `on_ready` receives the address
/// once the socket is listening.
pub async fn serve<S, R>(cfg: ServerConfig, shutdown: S, on_ready: R) -> Result<(), ServerError>
where
    S: Future<Output = ()> + Send + 'static,
    R: FnOnce(SocketAddr),
{
    // Fail before binding if the index is missing or stale, with the store's explanation.
    drop(Store::open_read_only(&cfg.db)?);
    if let Some(dir) = &cfg.ui_dir {
        if !dir.join("index.html").is_file() {
            return Err(ServerError::UiDir(dir.display().to_string()));
        }
    }
    let addr = SocketAddr::new(cfg.host, cfg.port);
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|source| {
        let hint =
            if source.kind() == std::io::ErrorKind::AddrInUse { " (the port is taken; pass --port)" } else { "" };
        ServerError::Bind { addr, source, hint }
    })?;
    let state = AppState::new(cfg.db.clone(), cfg.ui_dir.clone());
    on_ready(listener.local_addr()?);
    axum::serve(listener, router(state)).with_graceful_shutdown(shutdown).await?;
    Ok(())
}

/// True when the UI bundle was compiled into this binary.
pub fn ui_embedded() -> bool {
    Assets::get("index.html").is_some()
}

#[cfg(test)]
mod tests {
    use super::{clean_path, host_allowed, host_name};

    #[test]
    fn paths_are_cleaned() {
        assert_eq!(clean_path("/").as_deref(), Some(""));
        assert_eq!(clean_path("/assets/app.js").as_deref(), Some("assets/app.js"));
        assert_eq!(clean_path("/./a/./b.css").as_deref(), Some("a/b.css"));
        assert_eq!(clean_path("/../secret"), None);
        assert_eq!(clean_path("/a/../../b"), None);
        assert_eq!(clean_path("/a\\..\\b"), None);
        assert_eq!(clean_path("/C:/Windows/win.ini"), None);
    }

    #[test]
    fn host_names() {
        assert_eq!(host_name("127.0.0.1:47120"), "127.0.0.1");
        assert_eq!(host_name("LOCALHOST:47120"), "localhost");
        assert_eq!(host_name("[::1]:47120"), "[::1]");
        assert_eq!(host_name("evil.example:47120"), "evil.example");
        assert_eq!(host_name(""), "");
    }

    #[test]
    fn hosts_allowed() {
        for ok in [
            "localhost:47120",
            "LOCALHOST",
            "127.0.0.1:47120",
            "127.0.0.2:47125",
            "192.168.1.20:47120",
            "[::1]:47120",
            "[FE80::1]",
        ] {
            assert!(host_allowed(&host_name(ok)), "{ok} should be served");
        }
        for bad in
            ["", "evil.example:47120", "127.0.0.1.nip.io", "localhost.evil.example", "1.2.3", "[::1", "[evil]:80"]
        {
            assert!(!host_allowed(&host_name(bad)), "{bad} should be refused");
        }
    }
}
