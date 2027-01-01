//! Axum application: RPC endpoints, event WebSocket, static assets and the
//! server-rendered pages.

use crate::handlers::{handle_command, handle_query, ApiError, AppState};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rotrix_core::model::{EngineStatus, TaskStatus};
use rotrix_core::protocol::{query as qry, rpc_success};
use rotrix_core::Rotrix;
use rotrix_ui::{assets, boot_script, client_labels, render, Page, ViewData};
use serde_json::{json, Value};
use std::sync::Arc;

pub fn router(rotrix: Arc<Rotrix>, token: Option<String>) -> Router {
    let state = Arc::new(AppState::new(rotrix, token));
    Router::new()
        .route("/", get(index))
        .route("/healthz", get(healthz))
        .route("/api/version", get(version))
        .route("/api/locales/{locale}", get(locale_catalog))
        .route("/assets/app.css", get(css))
        .route("/assets/app.js", get(js))
        .route("/assets/favicon.svg", get(favicon))
        .route("/assets/motrix/{*path}", get(motrix_asset))
        .route("/next", get(next_index))
        .route("/next/{page}", get(next_page))
        .route("/rpc/auth/status", get(auth_status))
        .route("/rpc/command/{channel}", post(command))
        .route("/rpc/query/{channel}", post(query))
        .route("/rpc/events", get(events))
        .route("/{page}", get(named_page))
        .fallback(not_found)
        .with_state(state)
}

fn platform_hint(headers: &HeaderMap) -> String {
    headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or(std::env::consts::OS)
        .to_string()
}

async fn view_data(
    state: &AppState,
    page: Page,
    filter: String,
    search: String,
    headers: &HeaderMap,
) -> ViewData {
    let manager = &state.rotrix.manager;
    let settings = manager.settings().await;
    let stats = manager.stats().await;
    let engine: EngineStatus = manager.engine_status().await;
    let notifications = manager.notifications().await;
    let unread = manager.unread_notifications().await;
    let platform = platform_hint(headers);
    let locale =
        rotrix_core::i18n::resolve_locale(&settings.app.language, &accept_language(headers));
    let tasks = manager.list_tasks(Some(&filter), None).await;
    let unit = rotrix_core::format::UnitSystem::resolve(&settings.app.byte_unit_system, &platform);
    let dashboard = dashboard_data(state).await;
    let boot = json!({
        "theme": settings.app.theme,
        "locale": locale,
        "unitSystem": match unit {
            rotrix_core::format::UnitSystem::Decimal => "decimal",
            rotrix_core::format::UnitSystem::Binary => "binary",
        },
        "labels": client_labels(&locale),
        "stats": stats,
        "engine": engine,
        "version": Rotrix::version(),
        "platform": platform,
        "contact": "rotrix",
    });
    ViewData {
        page,
        locale,
        version: Rotrix::version().to_string(),
        settings,
        tasks,
        stats,
        engine,
        notifications,
        unread,
        filter,
        search,
        boot_json: boot_script(&boot),
        platform,
        dashboard,
    }
}

/// Everything the dashboard tiles read, gathered from the same handlers the
/// renderer's RPC uses so the page and the live client can never disagree.
async fn dashboard_data(state: &AppState) -> Value {
    let call = |channel: &'static str, args: Value| async move {
        match handle_query(state, channel, args).await {
            Ok(value) => value,
            Err(_) => Value::Null,
        }
    };
    let stats = call(qry::GET_STATS, json!({})).await;
    let transfer = call(qry::GET_TRANSFER_STATS, json!({})).await;
    let limit = call(qry::GET_SPEED_LIMIT_STATE, json!({})).await;
    let engine = call(qry::GET_ENGINE_STATUS, json!({})).await;
    let history = call(qry::GET_SPEED_HISTORY, json!([{ "limit": 200 }])).await;
    let tasks = state.rotrix.manager.list_tasks(None, None).await;
    let count = |status: rotrix_core::model::TaskStatus| {
        tasks.iter().filter(|task| task.status == status).count()
    };
    json!({
        "stats": stats,
        "transfer": transfer,
        "speedLimit": limit,
        "engine": engine,
        "history": history,
        "seeding": count(rotrix_core::model::TaskStatus::Seeding),
        "paused": count(rotrix_core::model::TaskStatus::Paused),
    })
}

fn accept_language(headers: &HeaderMap) -> String {
    headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(|value| value.split(';').next().unwrap_or(value).trim().to_string())
        .unwrap_or_else(|| "en-US".into())
}

async fn index(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    // Keep the loading-opening-view preference from Motrix: `remember` opens
    // the last tab, otherwise the configured tab.
    let settings = state.rotrix.manager.settings().await;
    let filter = match settings.app.downloads_opening_view.as_str() {
        "active" | "completed" | "error" | "all" => settings.app.downloads_opening_view.clone(),
        _ => "all".into(),
    };
    let data = view_data(&state, Page::Dashboard, filter, String::new(), &headers).await;
    Html(render(&data)).into_response()
}

async fn named_page(
    State(state): State<Arc<AppState>>,
    Path(page): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(page) = Page::from_slug(&page) else {
        return not_found().await;
    };
    let settings = state.rotrix.manager.settings().await;
    let filter = match settings.app.downloads_opening_view.as_str() {
        "active" | "completed" | "error" | "all" => settings.app.downloads_opening_view.clone(),
        _ => "all".into(),
    };
    let data = view_data(&state, page, filter, String::new(), &headers).await;
    Html(render(&data)).into_response()
}

async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Html(
            "<!DOCTYPE html><html><head><title>404 · Rotrix</title>\
             <link rel=\"stylesheet\" href=\"/assets/app.css\"></head>\
             <body><div class=\"empty\" style=\"padding:80px\"><div>Page not found</div>\
             <div class=\"hint\"><a href=\"/\">Back to dashboard</a></div></div></body></html>"
                .to_string(),
        ),
    )
        .into_response()
}

async fn healthz(State(state): State<Arc<AppState>>) -> Json<Value> {
    let engine = state.rotrix.manager.engine_status().await;
    Json(json!({
        "ok": true,
        "version": Rotrix::version(),
        "backend": engine.backend.as_str(),
        "engine": engine.state_string(),
        "tasks": state.rotrix.manager.list_tasks(None, None).await.len(),
    }))
}

async fn version() -> Json<Value> {
    Json(json!({
        "name": "rotrix",
        "version": Rotrix::version(),
        "motrix": "2.7.3",
        "runtime": "rust",
    }))
}

async fn locale_catalog(Path(locale): Path<String>) -> Json<Value> {
    Json(rotrix_core::i18n::locale_catalog(&locale))
}

/// The ported renderer, served beside the legacy one until every route has
/// been moved over (`scripts/ui-port/README.md`).
async fn next_index(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let data = view_data(
        &state,
        Page::Dashboard,
        "all".into(),
        String::new(),
        &headers,
    )
    .await;
    Html(rotrix_ui::motrix::render(&data)).into_response()
}

async fn next_page(
    State(state): State<Arc<AppState>>,
    Path(page): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(page) = Page::from_slug(&page) else {
        return not_found().await;
    };
    let data = view_data(&state, page, "all".into(), String::new(), &headers).await;
    Html(rotrix_ui::motrix::render(&data)).into_response()
}

async fn motrix_asset(Path(path): Path<String>) -> Response {
    match assets::motrix(&path) {
        Some((mime, bytes)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "public, max-age=3600"),
            ],
            bytes,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn css() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        assets::APP_CSS,
    )
        .into_response()
}

async fn js() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        assets::APP_JS,
    )
        .into_response()
}

async fn favicon() -> Response {
    ([(header::CONTENT_TYPE, "image/svg+xml")], assets::FAVICON).into_response()
}

async fn auth_status() -> Json<Value> {
    Json(json!({
        "authed": true,
        "mode": "unrestricted",
        "canLogout": false,
    }))
}

/// Accept any content type (curl, fetch, Motrix's undici all send JSON) and an
/// empty body, which means "no arguments".
fn parse_body(body: &axum::body::Bytes) -> Value {
    if body.is_empty() {
        return Value::Null;
    }
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return Value::Null;
    };
    value.get("args").cloned().unwrap_or(value)
}

fn authorized(state: &AppState, headers: &HeaderMap) -> bool {
    let header = headers
        .get(header::AUTHORIZATION)
        .or_else(|| headers.get("x-rotrix-token"))
        .and_then(|value| value.to_str().ok());
    state.authorize(header)
}

fn api_error(error: ApiError) -> Response {
    (
        error.status,
        Json(json!({
            "ok": false,
            "error": { "code": error.code, "message": error.message },
        })),
    )
        .into_response()
}

async fn command(
    State(state): State<Arc<AppState>>,
    Path(channel): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if !authorized(&state, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        )
            .into_response();
    }
    let args = parse_body(&body);
    match handle_command(&state, &channel, args).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => api_error(error),
    }
}

async fn query(
    State(state): State<Arc<AppState>>,
    Path(channel): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if !authorized(&state, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        )
            .into_response();
    }
    let args = parse_body(&body);
    match handle_query(&state, &channel, args).await {
        Ok(value) => {
            // `getTaskInspectorActivity` uses the shared envelope in Motrix.
            if channel == qry::GET_TASK_INSPECTOR_ACTIVITY {
                return Json(rpc_success(value)).into_response();
            }
            Json(value).into_response()
        }
        Err(error) => api_error(error),
    }
}

async fn events(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !authorized(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut receiver = state.rotrix.events.subscribe();
    ws.on_upgrade(move |socket| async move {
        pump(socket, &mut receiver).await;
    })
}

async fn pump(
    socket: WebSocket,
    receiver: &mut tokio::sync::broadcast::Receiver<rotrix_core::EventMessage>,
) {
    let (mut sender, mut inbound) = socket.split();
    use futures_util::{SinkExt, StreamExt};

    let hello = json!({ "channel": "event:connected", "payload": { "ok": true } }).to_string();
    if sender.send(Message::Text(hello.into())).await.is_err() {
        return;
    }
    let mut heartbeat = tokio::time::interval(std::time::Duration::from_secs(20));
    loop {
        tokio::select! {
            message = receiver.recv() => {
                match message {
                    Ok(message) => {
                        let payload = json!({ "channel": message.channel, "payload": message.payload }).to_string();
                        if sender.send(Message::Text(payload.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
            _ = heartbeat.tick() => {
                if sender.send(Message::Text(json!({ "channel": "event:heartbeat" }).to_string().into())).await.is_err() {
                    break;
                }
            }
            incoming = inbound.next() => {
                match incoming {
                    Some(Ok(Message::Close(frame))) => {
                        let _ = sender.send(Message::Close(frame)).await;
                        break;
                    }
                    Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
    }
}

#[allow(dead_code)]
fn status_is_active(status: TaskStatus) -> bool {
    status.is_active()
}
