//! RPC dispatch. Channel names, argument shapes and envelopes follow Motrix
//! `src/server/http/app.ts` + `src/shared/protocol/*` so the same renderer (or
//! an existing Motrix client) can talk to the Rust server unchanged.

use axum::http::StatusCode;
use rotrix_core::model::{EngineStatus, Task};
use rotrix_core::protocol::{self, command as cmd, query as qry};
use rotrix_core::settings::Settings;
use rotrix_core::Rotrix;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn unknown_channel(channel: &str) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "unknownChannel",
            message: format!("unknown channel: {channel}"),
        }
    }

    pub fn not_ported(channel: &str) -> Self {
        Self {
            status: StatusCode::NOT_IMPLEMENTED,
            code: "notPorted",
            message: format!("channel is known to Motrix but not ported yet: {channel}"),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "invalidArguments",
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "notFound",
            message: message.into(),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal",
            message: message.into(),
        }
    }
}

impl From<rotrix_core::model::TaskError> for ApiError {
    fn from(value: rotrix_core::model::TaskError) -> Self {
        match value {
            rotrix_core::model::TaskError::NotFound(id) => {
                ApiError::not_found(format!("task not found: {id}"))
            }
            other => ApiError::bad_request(other.to_string()),
        }
    }
}

pub type ApiResult = Result<Value, ApiError>;

fn string_arg(args: &Value, index: usize) -> Option<String> {
    let list = args.as_array()?;
    match list.get(index)? {
        Value::String(value) => Some(value.clone()),
        Value::Object(map) => map
            .get("id")
            .or_else(|| map.get("taskId"))
            .and_then(Value::as_str)
            .map(str::to_string),
        _ => None,
    }
}

fn task_json(task: Task) -> Value {
    serde_json::to_value(task).unwrap_or(Value::Null)
}

/// Deep-merge a settings patch into the persisted object, then let
/// `Settings::normalized` repair anything out of range.
fn merge(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(base_map), Value::Object(patch_map)) => {
            for (key, value) in patch_map {
                merge(base_map.entry(key).or_insert(Value::Null), value);
            }
        }
        (base_slot, patch_value) => *base_slot = patch_value,
    }
}

pub struct AppState {
    pub rotrix: Arc<Rotrix>,
    pub token: Option<String>,
}

impl AppState {
    pub fn authorize(&self, header: Option<&str>) -> bool {
        match &self.token {
            None => true,
            Some(expected) => {
                let Some(value) = header else { return false };
                let presented = value.trim().strip_prefix("Bearer ").unwrap_or(value.trim());
                constant_time_eq(presented.as_bytes(), expected.as_bytes())
            }
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left, right) in a.iter().zip(b) {
        diff |= left ^ right;
    }
    diff == 0
}

/// Motrix sends `{ "args": [...] }` and its handlers receive the positional
/// arguments. Most Rotrix channels take one object, so a single object *or*
/// a single array argument is unwrapped for the handler.
fn normalize_args(args: Value) -> Value {
    if let Value::Array(list) = &args {
        if list.len() == 1 {
            if let Some(first) = list.first() {
                if first.is_object() || first.is_array() {
                    return first.clone();
                }
            }
        }
    }
    args
}

pub async fn handle_command(state: &AppState, channel: &str, args: Value) -> ApiResult {
    let args = normalize_args(args);
    let mut settings = state.rotrix.manager.settings().await;
    match channel {
        cmd::CREATE_TASK => {
            let (uris, options) = parse_create_task(&args)?;
            let task = state
                .rotrix
                .manager
                .add_task(uris, options)
                .await
                .map_err(ApiError::from)?;
            Ok(task_json(task))
        }
        cmd::ADD_MAGNET_TASK => {
            let uri = if let Some(value) = args.get("magnet").and_then(Value::as_str) {
                value.to_string()
            } else {
                string_arg(&args, 0).ok_or_else(|| ApiError::bad_request("magnet uri required"))?
            };
            let task = state
                .rotrix
                .manager
                .add_task(vec![uri], Default::default())
                .await
                .map_err(ApiError::from)?;
            Ok(task_json(task))
        }
        cmd::ADD_TORRENT_TASK => {
            let base64 = if let Some(value) = args.get("base64").and_then(Value::as_str) {
                value.to_string()
            } else {
                string_arg(&args, 0)
                    .ok_or_else(|| ApiError::bad_request("torrent base64 required"))?
            };
            let task = state
                .rotrix
                .manager
                .add_torrent_base64(&base64, Default::default())
                .await
                .map_err(ApiError::from)?;
            Ok(task_json(task))
        }
        cmd::PAUSE_TASK | cmd::RESUME_TASK | cmd::REMOVE_TASK | cmd::RE_ADD_TASK => {
            let id =
                string_arg(&args, 0).ok_or_else(|| ApiError::bad_request("task id required"))?;
            let result = match channel {
                cmd::PAUSE_TASK => state.rotrix.manager.pause(&id).await?,
                cmd::RESUME_TASK | cmd::RE_ADD_TASK => state.rotrix.manager.resume(&id).await?,
                _ => {
                    let delete = args
                        .get("deleteFile")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    state.rotrix.manager.remove(&id, delete).await?
                }
            };
            Ok(task_json(result))
        }
        cmd::PAUSE_ALL_TASKS => {
            let tasks = state.rotrix.manager.pause_all().await;
            Ok(json!(tasks.into_iter().map(task_json).collect::<Vec<_>>()))
        }
        cmd::RESUME_ALL_TASKS => {
            let tasks = state.rotrix.manager.resume_all().await;
            Ok(json!(tasks.into_iter().map(task_json).collect::<Vec<_>>()))
        }
        cmd::CLEAR_STOPPED_TASKS => {
            Ok(json!({ "removed": state.rotrix.manager.clear_stopped().await }))
        }
        cmd::PAUSE_TASKS | cmd::RESUME_TASKS | cmd::REMOVE_TASKS | cmd::RE_ADD_TASKS => {
            let ids: Vec<String> = args
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|value| match value {
                            Value::String(id) => Some(id.clone()),
                            Value::Object(map) => {
                                map.get("id").and_then(Value::as_str).map(str::to_string)
                            }
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut out = Vec::new();
            for id in ids {
                let task = match channel {
                    cmd::PAUSE_TASKS => state.rotrix.manager.pause(&id).await,
                    cmd::RESUME_TASKS | cmd::RE_ADD_TASKS => state.rotrix.manager.resume(&id).await,
                    _ => state.rotrix.manager.remove(&id, false).await,
                };
                if let Ok(task) = task {
                    out.push(task_json(task));
                }
            }
            Ok(json!(out))
        }
        cmd::SET_SELECTED_FILES => {
            let id =
                string_arg(&args, 0).ok_or_else(|| ApiError::bad_request("task id required"))?;
            let indexes: Vec<usize> = args
                .get("indexes")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_u64)
                        .map(|value| value as usize)
                        .collect()
                })
                .unwrap_or_default();
            let task = state
                .rotrix
                .manager
                .set_selected_files(&id, &indexes)
                .await?;
            Ok(task_json(task))
        }
        cmd::UPDATE_SETTINGS | cmd::SAVE_GENERAL_SETTINGS | cmd::SAVE_DOWNLOADS_SETTINGS => {
            let patch = args.get("settings").cloned().unwrap_or(args.clone());
            let mut current =
                serde_json::to_value(&settings).map_err(|e| ApiError::internal(e.to_string()))?;
            merge(&mut current, patch);
            let mut next: Settings = serde_json::from_value::<Settings>(current)
                .map_err(|e| ApiError::bad_request(e.to_string()))?
                .normalized();
            next.version = settings.version;
            if next.app.default_save_dir.trim().is_empty() {
                next.app.default_save_dir = settings.app.default_save_dir.clone();
            }
            next.bind_global_speed_to_base();
            state
                .rotrix
                .manager
                .replace_settings(next.clone())
                .await
                .map_err(|e| ApiError::internal(e.to_string()))?;
            settings = next;
            Ok(serde_json::to_value(settings).unwrap_or(Value::Null))
        }
        cmd::MARK_NOTIFICATION_READ => {
            let id = string_arg(&args, 0);
            let count = state
                .rotrix
                .manager
                .mark_notification_read(id.as_deref())
                .await;
            Ok(json!({ "updated": count }))
        }
        cmd::MARK_ALL_NOTIFICATIONS_READ => {
            let count = state.rotrix.manager.mark_notification_read(None).await;
            Ok(json!({ "updated": count }))
        }
        cmd::CLEAR_NOTIFICATIONS | cmd::DELETE_NOTIFICATION => {
            Ok(json!({ "removed": state.rotrix.manager.clear_notifications().await }))
        }
        cmd::RESTART_ENGINE | cmd::RECOVER_ENGINE => {
            let status = state.rotrix.manager.engine_status().await;
            state.rotrix.manager.set_engine_status(status.clone()).await;
            Ok(serde_json::to_value(status).unwrap_or(Value::Null))
        }
        other => {
            if protocol::is_known_command(other) {
                Err(ApiError::not_ported(other))
            } else {
                Err(ApiError::unknown_channel(other))
            }
        }
    }
}

fn parse_create_task(args: &Value) -> Result<(Vec<String>, rotrix_core::AddTaskOptions), ApiError> {
    let mut options = rotrix_core::AddTaskOptions::default();
    let mut uris = Vec::new();
    let mut consume = |value: &Value| {
        if let Some(uri) = value.as_str() {
            uris.push(uri.to_string());
            return;
        }
        if let Some(list) = value.get("uris").and_then(Value::as_array) {
            for uri in list {
                if let Some(uri) = uri.as_str() {
                    uris.push(uri.to_string());
                }
            }
        }
        if let Some(single) = value.get("uri").and_then(Value::as_str) {
            uris.push(single.to_string());
        }
        if let Some(dir) = value.get("saveDir").and_then(Value::as_str) {
            options.save_dir = Some(dir.to_string());
        }
        if let Some(name) = value.get("filename").and_then(Value::as_str) {
            options.filename = Some(name.to_string());
        }
        if let Some(category) = value.get("category").and_then(Value::as_str) {
            options.category = Some(category.to_string());
        }
    };
    match args {
        Value::Array(list) => {
            for value in list {
                consume(value);
            }
        }
        other => consume(other),
    }
    if uris.is_empty() {
        return Err(ApiError::bad_request("no uri supplied"));
    }
    Ok((uris, options))
}

pub async fn handle_query(state: &AppState, channel: &str, args: Value) -> ApiResult {
    let args = normalize_args(args);
    match channel {
        qry::LIST_TASKS => {
            let filter = args.get("filter").and_then(Value::as_str).or_else(|| {
                args.as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
            });
            let search = args.get("search").and_then(Value::as_str).or_else(|| {
                args.as_array()
                    .and_then(|a| a.get(1))
                    .and_then(Value::as_str)
            });
            let tasks = state.rotrix.manager.list_tasks(filter, search).await;
            Ok(json!(tasks.into_iter().map(task_json).collect::<Vec<_>>()))
        }
        qry::GET_TASK_DETAIL | qry::GET_TASK_FILES | qry::GET_TASK_PIECES | qry::GET_TASK_PEERS => {
            let id =
                string_arg(&args, 0).ok_or_else(|| ApiError::bad_request("task id required"))?;
            let task = state
                .rotrix
                .manager
                .task(&id)
                .await
                .ok_or_else(|| ApiError::not_found(format!("task not found: {id}")))?;
            match channel {
                qry::GET_TASK_FILES => Ok(json!(task.files)),
                qry::GET_TASK_PIECES => Ok(json!([])),
                qry::GET_TASK_PEERS => Ok(json!([])),
                _ => Ok(task_json(task)),
            }
        }
        qry::GET_STATS => {
            let stats = state.rotrix.manager.stats().await;
            Ok(serde_json::to_value(stats).unwrap_or(Value::Null))
        }
        qry::GET_ENGINE_STATUS => {
            let status: EngineStatus = state.rotrix.manager.engine_status().await;
            Ok(serde_json::to_value(status).unwrap_or(Value::Null))
        }
        qry::GET_ENGINE_DIAGNOSTICS => {
            let status = state.rotrix.manager.engine_status().await;
            let settings = state.rotrix.manager.settings().await;
            Ok(json!({
                "state": status.state_string(),
                "backend": status.backend.as_str(),
                "version": status.version,
                "rpcPort": settings.engine.rpc_port,
                "listenPort": settings.engine.listen_port,
                "binary": if status.backend == rotrix_core::EngineBackend::Aria2 {
                    rotrix_core::aria2::locate_aria2c(None)
                        .map(|p| json!({ "available": true, "path": p.to_string_lossy() }))
                        .unwrap_or_else(|| json!({ "available": false }))
                } else {
                    json!({ "available": true, "path": "builtin" })
                },
                "checks": [
                    { "name": "engine", "ok": matches!(status.state, rotrix_core::EngineState::Ready) },
                    { "name": "backend", "ok": true }
                ]
            }))
        }
        qry::GET_SETTINGS | qry::GET_GENERAL_SETTINGS_DRAFT | qry::GET_DOWNLOADS_SETTINGS_DRAFT => {
            let settings = state.rotrix.manager.settings().await;
            match channel {
                qry::GET_GENERAL_SETTINGS_DRAFT => {
                    Ok(json!({ "ok": true, "value": { "app": settings.app } }))
                }
                qry::GET_DOWNLOADS_SETTINGS_DRAFT => Ok(
                    json!({ "ok": true, "value": { "engine": settings.engine, "speedLimit": settings.speed_limit } }),
                ),
                _ => Ok(serde_json::to_value(settings).unwrap_or(Value::Null)),
            }
        }
        qry::GET_SETTINGS_FILE_LOCATION => Ok(json!({
            "path": state.rotrix.manager.settings_store().await.path().to_string_lossy(),
        })),
        qry::GET_SPEED_LIMIT_STATE => {
            let settings = state.rotrix.manager.settings().await;
            let now = rotrix_core::speed_limit::local_now();
            let effective = rotrix_core::speed_limit::compute_effective_limits(
                &settings.speed_limit,
                rotrix_core::speed_limit::LimitContext {
                    now,
                    video_app_running: false,
                },
            );
            Ok(json!({
                "turtle": settings.speed_limit.turtle,
                "effective": effective,
                "activeReason": "base",
            }))
        }
        qry::GET_SPEED_HISTORY => {
            let stats = state.rotrix.manager.stats().await;
            Ok(
                json!([{ "t": chrono::Utc::now().timestamp_millis(), "down": stats.total_download_speed, "up": stats.total_upload_speed }]),
            )
        }
        qry::GET_TASK_SPEED_HISTORY => {
            let id =
                string_arg(&args, 0).ok_or_else(|| ApiError::bad_request("task id required"))?;
            Ok(json!(state.rotrix.manager.task_speed_history(&id).await))
        }
        qry::LIST_NOTIFICATIONS => Ok(json!(state.rotrix.manager.notifications().await)),
        qry::GET_UNREAD_NOTIFICATION_COUNT => {
            Ok(json!(state.rotrix.manager.unread_notifications().await))
        }
        qry::GET_TRANSFER_STATS => {
            let stats = state.rotrix.manager.stats().await;
            let tasks = state.rotrix.manager.list_tasks(None, None).await;
            let total: u64 = tasks.iter().map(|task| task.downloaded_bytes).sum();
            let upload: u64 = tasks.iter().map(|task| task.uploaded_bytes).sum();
            Ok(json!({
                "today": { "downloadBytes": total.to_string(), "uploadBytes": upload.to_string(), "totalBytes": total.to_string(), "startedAt": 0, "endsAt": 0, "coverageStartedAt": 0 },
                "allTime": { "downloadBytes": total.to_string(), "uploadBytes": upload.to_string(), "totalBytes": total.to_string(), "startedAt": 0, "coverageStartedAt": 0 },
                "updatedAt": chrono::Utc::now().timestamp_millis(),
                "accuracy": "estimated",
                "totalDownloadSpeed": stats.total_download_speed,
            }))
        }
        qry::GET_TRACKER_LIST | qry::GET_TRACKER_SOURCES => {
            let settings = state.rotrix.manager.settings().await;
            if channel == qry::GET_TRACKER_SOURCES {
                Ok(json!(settings.tracker.sources))
            } else {
                Ok(json!([]))
            }
        }
        qry::GET_APPLICATION_MENU => Ok(json!({ "items": [
            { "id": "newTask", "label": "New Task" },
            { "id": "preferences", "label": "Preferences" },
            { "id": "quit", "label": "Quit" }
        ] })),
        qry::CHECK_TASK_FILE_EXISTS => {
            let id =
                string_arg(&args, 0).ok_or_else(|| ApiError::bad_request("task id required"))?;
            let task = state.rotrix.manager.task(&id).await;
            Ok(json!({
                "exists": task
                    .map(|task| !task.disk_path.is_empty() && std::path::Path::new(&task.disk_path).exists())
                    .unwrap_or(false)
            }))
        }
        qry::GET_SYSTEM_PROXY => Ok(json!({ "mode": "none" })),
        qry::GET_PORTABLE_MODE => Ok(json!(false)),
        other => {
            if protocol::is_known_query(other) {
                Err(ApiError::not_ported(other))
            } else {
                Err(ApiError::unknown_channel(other))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_merge_overrides_only_present_keys() {
        let mut base = json!({ "engine": { "split": 16, "userAgent": "Motrix/2.0" }, "app": { "theme": "system" } });
        merge(&mut base, json!({ "engine": { "split": 32 } }));
        assert_eq!(base["engine"]["split"], 32);
        assert_eq!(base["engine"]["userAgent"], "Motrix/2.0");
        assert_eq!(base["app"]["theme"], "system");
    }

    #[test]
    fn create_task_accepts_object_and_positional_shapes() {
        let (uris, options) = parse_create_task(
            &json!([{ "uris": ["https://a/b"], "saveDir": "/tmp", "filename": "b" }]),
        )
        .unwrap();
        assert_eq!(uris, vec!["https://a/b".to_string()]);
        assert_eq!(options.save_dir.as_deref(), Some("/tmp"));
        assert_eq!(options.filename.as_deref(), Some("b"));

        let (uris, _) = parse_create_task(&json!(["https://c/d"])).unwrap();
        assert_eq!(uris, vec!["https://c/d".to_string()]);
        assert!(parse_create_task(&json!([])).is_err());
    }

    #[test]
    fn constant_time_eq_is_exact() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }

    #[tokio::test]
    async fn unknown_and_known_channels_are_distinguished() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState {
            rotrix,
            token: None,
        };
        assert_eq!(
            handle_command(&state, "command:definitelyNotReal", json!([]))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            handle_command(&state, cmd::INSTALL_FFMPEG, json!([]))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_IMPLEMENTED
        );
    }

    #[tokio::test]
    async fn create_list_pause_flow_over_rpc() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState {
            rotrix,
            token: None,
        };
        let task = handle_command(
            &state,
            cmd::CREATE_TASK,
            json!([{ "uris": [format!("https://127.0.0.1:{}/x", 9)], "filename": "x.bin" }]),
        )
        .await
        .unwrap();
        let id = task["id"].as_str().unwrap().to_string();
        let list = handle_query(&state, qry::LIST_TASKS, json!([{}]))
            .await
            .unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
        let paused = handle_command(&state, cmd::PAUSE_TASK, json!([id]))
            .await
            .unwrap();
        assert_eq!(paused["status"], "paused");
        let stats = handle_query(&state, qry::GET_STATS, json!([]))
            .await
            .unwrap();
        assert_eq!(stats["stoppedTasks"], 1);
        assert_eq!(
            handle_command(&state, cmd::CREATE_TASK, json!([{}]))
                .await
                .unwrap_err()
                .status,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn update_settings_repairs_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState {
            rotrix,
            token: None,
        };
        let next = handle_command(
            &state,
            cmd::UPDATE_SETTINGS,
            json!([{ "settings": { "engine": { "split": 999 }, "app": { "theme": "dark" } } }]),
        )
        .await
        .unwrap();
        assert_eq!(next["engine"]["split"], 128);
        assert_eq!(next["app"]["theme"], "dark");
        let stored = rotrix_core::SettingsStore::in_data_dir(dir.path()).load();
        assert_eq!(stored.app.theme, "dark");
    }

    #[test]
    fn task_status_roundtrip_json() {
        use rotrix_core::model::TaskStatus;
        let mut task = Task::new("a".into(), "a".into(), vec![], "/d".into(), "n".into());
        task.status = TaskStatus::Completed;
        assert_eq!(serde_json::to_value(&task).unwrap()["status"], "completed");
    }
}
