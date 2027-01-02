//! HTTP-level tests: pages, assets, RPC, auth and the event socket. These boot
//! the real router on an ephemeral port and talk to it over TCP.

use futures_util::StreamExt;
use rotrix_core::Rotrix;
use serde_json::{json, Value};
use std::sync::Arc;

struct Server {
    base: String,
    _dir: tempfile::TempDir,
}

async fn spawn(token: Option<&str>) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
    rotrix.manager.start_background();
    let router = rotrix_server::app::router(rotrix, token.map(str::to_string));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Server {
        base: format!("http://{addr}"),
        _dir: dir,
    }
}

async fn post(server: &Server, path: &str, body: Value) -> (u16, Value) {
    let response = reqwest::Client::new()
        .post(format!("{}{}", server.base, path))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status().as_u16();
    let text = response.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

#[tokio::test]
async fn health_and_version_report_the_engine() {
    let server = spawn(None).await;
    let health: Value = reqwest::get(format!("{}/healthz", server.base))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["ok"], true);
    assert_eq!(health["backend"], "native");
    let version: Value = reqwest::get(format!("{}/api/version", server.base))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(version["runtime"], "rust");
}

#[tokio::test]
async fn pages_render_with_navigation_and_assets_load() {
    let server = spawn(None).await;
    for page in [
        "/",
        "/downloads",
        "/settings",
        "/trackers",
        "/notifications",
    ] {
        let response = reqwest::get(format!("{}{}", server.base, page))
            .await
            .unwrap();
        assert_eq!(response.status(), 200, "page {page}");
        let html = response.text().await.unwrap();
        assert!(html.starts_with("<!DOCTYPE html>"), "page {page}");
        assert!(html.contains("data-nav=\"settings\""), "page {page}");
    }
    let css = reqwest::get(format!("{}/assets/app.css", server.base))
        .await
        .unwrap();
    assert_eq!(css.status(), 200);
    assert!(css.text().await.unwrap().contains("--accent"));
    let js = reqwest::get(format!("{}/assets/app.js", server.base))
        .await
        .unwrap();
    assert!(js.text().await.unwrap().contains("query:listTasks"));
    let missing = reqwest::get(format!("{}/nope", server.base)).await.unwrap();
    assert_eq!(missing.status(), 404);
}

#[tokio::test]
async fn rpc_download_roundtrip_and_unknown_channel() {
    let server = spawn(None).await;
    let (status, task) = post(
        &server,
        "/rpc/command/command:createTask",
        json!({ "args": [{ "uris": ["http://127.0.0.1:1/never"], "filename": "never.bin" }] }),
    )
    .await;
    assert_eq!(status, 200);
    let id = task["id"].as_str().unwrap().to_string();

    let (status, list) = post(
        &server,
        "/rpc/query/query:listTasks",
        json!({ "args": [{}] }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(list.as_array().unwrap().len(), 1);

    let (status, unknown) = post(&server, "/rpc/query/query:nope", json!({})).await;
    assert_eq!(status, 404);
    assert_eq!(unknown["error"]["code"], "unknownChannel");

    let (status, install) = post(
        &server,
        "/rpc/command/command:installFfmpeg",
        json!({ "args": [{ "url": "http://127.0.0.1:1/ffmpeg" }] }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(install["tool"], "ffmpeg");
    assert_eq!(install["ok"], false);

    let (status, removed) = post(
        &server,
        "/rpc/command/command:removeTask",
        json!({ "args": [id] }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(removed["status"], "removed");

    // Empty body means "no arguments" rather than a 415.
    let response = reqwest::Client::new()
        .post(format!("{}/rpc/query/query:getStats", server.base))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
}

#[tokio::test]
async fn the_plugin_free_build_still_answers_the_registry_channels() {
    let server = spawn(None).await;
    let (status, registry) = post(
        &server,
        "/rpc/query/query:getRegistryStatus",
        json!({ "args": [{}] }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(registry["cached"], false);
    assert!(registry["lastSuccessAt"].is_null());
    assert!(registry["error"].is_null());

    let (status, index) = post(
        &server,
        "/rpc/query/query:getContributionIndex",
        json!({ "args": [{}] }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(index["commands"].as_array().unwrap().len(), 0);
    assert_eq!(index["hooks"].as_array().unwrap().len(), 0);
    assert_eq!(index["configurations"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn token_guards_rpc_but_not_the_ui() {
    let server = spawn(Some("s3cret")).await;
    let anon = reqwest::Client::new()
        .post(format!("{}/rpc/query/query:getStats", server.base))
        .send()
        .await
        .unwrap();
    assert_eq!(anon.status(), 401);

    let authed = reqwest::Client::new()
        .post(format!("{}/rpc/query/query:getStats", server.base))
        .bearer_auth("s3cret")
        .send()
        .await
        .unwrap();
    assert_eq!(authed.status(), 200);

    let page = reqwest::get(format!("{}/", server.base)).await.unwrap();
    assert_eq!(page.status(), 200);
}

#[tokio::test]
async fn event_socket_emits_task_updates() {
    let server = spawn(None).await;
    let ws_url = server.base.replace("http", "ws") + "/rpc/events";
    let (mut socket, _) = tokio_tungstenite::connect_async(ws_url).await.unwrap();

    let hello = socket.next().await.unwrap().unwrap();
    let hello: Value = serde_json::from_str(hello.to_text().unwrap()).unwrap();
    assert_eq!(hello["channel"], "event:connected");

    let (status, _) = post(
        &server,
        "/rpc/command/command:createTask",
        json!({ "args": [{ "uris": ["http://127.0.0.1:1/never"] }] }),
    )
    .await;
    assert_eq!(status, 200);

    let mut seen_task_update = false;
    for _ in 0..30 {
        let Ok(Some(Ok(message))) =
            tokio::time::timeout(std::time::Duration::from_secs(2), socket.next()).await
        else {
            break;
        };
        let text = message.to_text().unwrap_or_default().to_string();
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if value["channel"] == "event:taskUpdated" {
            seen_task_update = true;
            break;
        }
    }
    assert!(seen_task_update, "no event:taskUpdated on the socket");
}
