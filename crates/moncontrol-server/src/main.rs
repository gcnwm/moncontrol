//! Local HTTP API + web UI for the MSI X24.
//!
//! Security model:
//! * Binds to 127.0.0.1 by default. Non-loopback binding requires `--allow-remote`, and the
//!   API is plain HTTP (no TLS) — put it behind a TLS reverse proxy if you expose it.
//! * Every `/api` request needs `Authorization: Bearer <token>`. The token comes from
//!   `MONCONTROL_TOKEN` or is generated at start and printed once.
//! * `Host` must be a loopback name/the bound address and cross-origin requests are rejected,
//!   which blocks DNS-rebinding and drive-by browser requests.
//! * Writes go through `x24_protocol::plan`, so the HTTP layer cannot send raw bytes.
//!
//! Usage: moncontrol-server [--bind 127.0.0.1:8724] [--allow-remote]

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use x24_hid::Monitor;
use x24_protocol::plan::{self, Context, Refusal};
use x24_protocol::settings::SETTINGS;

struct AppState {
    token: String,
    allowed_hosts: Vec<String>,
    /// HID access is blocking and must be serialized; open lazily so the server survives
    /// unplug/replug.
    monitor: Mutex<Option<Monitor>>,
}

type Shared = Arc<AppState>;

#[derive(Debug)]
enum ApiError {
    Device(String),
    Refused(Refusal),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (code, body) = match self {
            ApiError::Device(m) => (StatusCode::SERVICE_UNAVAILABLE, json!({ "error": "device", "message": m })),
            ApiError::Refused(r) => {
                let code = match r {
                    Refusal::UnknownSetting { .. } => StatusCode::NOT_FOUND,
                    Refusal::NeedsConfirmation { .. } => StatusCode::PRECONDITION_REQUIRED,
                    _ => StatusCode::UNPROCESSABLE_ENTITY,
                };
                (code, json!({ "error": "refused", "message": r.to_string(), "detail": r }))
            }
        };
        (code, Json(body)).into_response()
    }
}

/// Run a blocking device operation with the (re)opened monitor.
async fn with_monitor<T: Send + 'static>(
    st: &Shared,
    f: impl FnOnce(&Monitor) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let st = st.clone();
    tokio::task::spawn_blocking(move || {
        let mut guard = st.monitor.lock().map_err(|_| ApiError::Device("lock poisoned".into()))?;
        if guard.is_none() {
            *guard = Some(Monitor::open(None).map_err(|e| ApiError::Device(e.to_string()))?);
        }
        let r = f(guard.as_ref().expect("opened"));
        if let Err(ApiError::Device(_)) = &r {
            *guard = None; // force reopen next time (unplug, sleep, ...)
        }
        r
    })
    .await
    .map_err(|e| ApiError::Device(e.to_string()))?
}

fn dev<E: std::fmt::Display>(e: E) -> ApiError {
    ApiError::Device(e.to_string())
}

async fn api_catalog() -> Json<Value> {
    Json(json!({ "settings": SETTINGS }))
}

async fn api_devices() -> Result<Json<Value>, ApiError> {
    let list = tokio::task::spawn_blocking(x24_hid::list).await.map_err(dev)?.map_err(dev)?;
    Ok(Json(json!({ "devices": list.iter().map(|d| json!({ "product": d.product, "serial": d.serial })).collect::<Vec<_>>() })))
}

async fn api_state(State(st): State<Shared>) -> Result<Json<Value>, ApiError> {
    with_monitor(&st, |m| {
        let (v, s) = m.read_stable().map_err(dev)?;
        let hdr = m.read_hdr().map_err(dev)?;
        let snap = plan::snapshot(&v, &s).map_err(dev)?;
        Ok(Json(json!({ "hdr_active": hdr, "settings": snap })))
    })
    .await
}

#[derive(Deserialize)]
struct SetBody {
    value: i32,
    /// Accept listed side effects (other settings changed by interlock rules).
    #[serde(default)]
    confirm: bool,
    /// Return the plan without sending.
    #[serde(default)]
    dry_run: bool,
}

async fn api_set(State(st): State<Shared>, Path(id): Path<String>, Json(b): Json<SetBody>) -> Result<Json<Value>, ApiError> {
    with_monitor(&st, move |m| {
        let (v, s) = m.read_stable().map_err(dev)?;
        let ctx = Context { hdr_active: Some(m.read_hdr().map_err(dev)?) };
        let p = plan::plan_set(&v, &s, ctx, &id, b.value, b.confirm).map_err(ApiError::Refused)?;
        if b.dry_run || p.wire_changes.is_empty() {
            return Ok(Json(json!({ "applied": false, "plan": p })));
        }
        m.write_values(&p.payload).map_err(dev)?;
        std::thread::sleep(std::time::Duration::from_millis(500));
        let (after, _) = m.read_stable().map_err(dev)?;
        let mismatch = plan::verify(&p, &after);
        Ok(Json(json!({ "applied": true, "verified": mismatch.is_empty(), "mismatched_offsets": mismatch, "plan": p })))
    })
    .await
}

/// Constant-time token comparison.
fn token_ok(given: &str, want: &str) -> bool {
    let (a, b) = (given.as_bytes(), want.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn guard(State(st): State<Shared>, req: Request<axum::body::Body>, next: Next) -> Response {
    let h: &HeaderMap = req.headers();
    // DNS rebinding: only accept requests addressed to us by loopback name / bound address.
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !st.allowed_hosts.iter().any(|a| a == host) {
        return (StatusCode::MISDIRECTED_REQUEST, "unexpected Host header").into_response();
    }
    // Cross-origin browser requests are never needed (UI is same-origin).
    if let Some(origin) = h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !st.allowed_hosts.iter().any(|a| origin == format!("http://{a}")) {
            return (StatusCode::FORBIDDEN, "cross-origin request rejected").into_response();
        }
    }
    if req.uri().path().starts_with("/api/") {
        let ok = h
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| token_ok(t, &st.token));
        if !ok {
            return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer")], "missing or invalid token").into_response();
        }
    }
    let mut resp = next.run(req).await;
    let hs = resp.headers_mut();
    hs.insert("x-content-type-options", "nosniff".parse().unwrap());
    hs.insert("x-frame-options", "DENY".parse().unwrap());
    hs.insert("referrer-policy", "no-referrer".parse().unwrap());
    hs.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    hs.insert(
        "content-security-policy",
        "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'".parse().unwrap(),
    );
    resp
}

async fn index() -> Html<&'static str> {
    Html(include_str!("index.html"))
}

fn random_token() -> String {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).expect("OS randomness");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bind: SocketAddr = args
        .windows(2)
        .find(|w| w[0] == "--bind")
        .map(|w| w[1].parse().expect("--bind HOST:PORT"))
        .unwrap_or_else(|| "127.0.0.1:8724".parse().unwrap());
    let allow_remote = args.iter().any(|a| a == "--allow-remote");
    if !bind.ip().is_loopback() && !allow_remote {
        eprintln!("refusing to bind {bind}: not loopback. Pass --allow-remote (plain HTTP; use a TLS proxy).");
        std::process::exit(2);
    }

    let token = std::env::var("MONCONTROL_TOKEN").ok().filter(|t| t.len() >= 16).unwrap_or_else(|| {
        let t = random_token();
        eprintln!("API token (set MONCONTROL_TOKEN to fix it): {t}");
        t
    });
    let port = bind.port();
    let mut allowed_hosts = vec![format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")];
    if !bind.ip().is_loopback() {
        allowed_hosts.push(bind.to_string());
    }

    let st: Shared = Arc::new(AppState { token, allowed_hosts, monitor: Mutex::new(None) });
    let app = Router::new()
        .route("/", get(index))
        .route("/api/v1/catalog", get(api_catalog))
        .route("/api/v1/devices", get(api_devices))
        .route("/api/v1/state", get(api_state))
        .route("/api/v1/settings/{id}", post(api_set))
        .layer(middleware::from_fn_with_state(st.clone(), guard))
        .with_state(st);

    let listener = tokio::net::TcpListener::bind(bind).await.expect("bind");
    eprintln!("moncontrol listening on http://{bind}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("server");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use tower::ServiceExt;

    fn app() -> Router {
        let st: Shared = Arc::new(AppState {
            token: "t0k3n-for-tests-only".into(),
            allowed_hosts: vec!["127.0.0.1:8724".into()],
            monitor: Mutex::new(None),
        });
        Router::new()
            .route("/api/v1/catalog", get(api_catalog))
            .layer(middleware::from_fn_with_state(st.clone(), guard))
            .with_state(st)
    }

    async fn status(req: Request<Body>) -> StatusCode {
        app().oneshot(req).await.unwrap().status()
    }

    fn req(host: &str, auth: Option<&str>, origin: Option<&str>) -> Request<Body> {
        let mut b = Request::get("/api/v1/catalog").header(header::HOST, host);
        if let Some(a) = auth {
            b = b.header(header::AUTHORIZATION, a);
        }
        if let Some(o) = origin {
            b = b.header(header::ORIGIN, o);
        }
        b.body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn requires_token() {
        assert_eq!(status(req("127.0.0.1:8724", None, None)).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(req("127.0.0.1:8724", Some("Bearer wrong"), None)).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(req("127.0.0.1:8724", Some("Bearer t0k3n-for-tests-only"), None)).await, StatusCode::OK);
    }

    #[tokio::test]
    async fn rejects_rebinding_and_cross_origin() {
        let tok = Some("Bearer t0k3n-for-tests-only");
        assert_eq!(status(req("evil.example:8724", tok, None)).await, StatusCode::MISDIRECTED_REQUEST);
        assert_eq!(status(req("127.0.0.1:8724", tok, Some("http://evil.example"))).await, StatusCode::FORBIDDEN);
        assert_eq!(status(req("127.0.0.1:8724", tok, Some("http://127.0.0.1:8724"))).await, StatusCode::OK);
    }
}
