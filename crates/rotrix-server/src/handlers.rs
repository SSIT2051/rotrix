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
    pub window: Arc<dyn rotrix_core::window::WindowController>,
    pub update: tokio::sync::Mutex<rotrix_core::update::UpdateState>,
    pub trackers: tokio::sync::Mutex<rotrix_core::trackers::TrackerCache>,
    pub renderer: tokio::sync::Mutex<crate::renderer_rpc::RendererRuntime>,
    pub plugins: std::sync::Mutex<rotrix_core::plugins::PluginHost>,
    pub legacy: std::sync::Mutex<crate::legacy_rpc::LegacyRuntime>,
    pub creator: std::sync::Mutex<crate::torrents_rpc::CreatorState>,
    pub nat: tokio::sync::Mutex<crate::nat_rpc::NatRuntime>,
    pub nas: crate::nas_rpc::NasRuntime,
    pub platform: tokio::sync::Mutex<crate::platform_rpc::PlatformRuntime>,
}

impl AppState {
    pub fn new(rotrix: Arc<Rotrix>, token: Option<String>) -> Self {
        let trackers =
            rotrix_core::trackers::TrackerCache::load(&rotrix.data_dir.join("trackers.json"));
        let renderer = crate::renderer_rpc::RendererRuntime::new(&rotrix.data_dir, true);
        Self {
            window: Arc::new(rotrix_core::window::HeadlessWindow),
            update: tokio::sync::Mutex::new(rotrix_core::update::UpdateState::idle(
                Rotrix::version(),
            )),
            trackers: tokio::sync::Mutex::new(trackers),
            renderer: tokio::sync::Mutex::new(renderer),
            plugins: std::sync::Mutex::new(rotrix_core::plugins::PluginHost::load(
                &rotrix.data_dir,
            )),
            legacy: std::sync::Mutex::new(crate::legacy_rpc::LegacyRuntime::new(&rotrix.data_dir)),
            creator: std::sync::Mutex::new(crate::torrents_rpc::CreatorState::new()),
            nat: tokio::sync::Mutex::new(crate::nat_rpc::NatRuntime::new(
                rotrix_core::settings::DEFAULT_LISTEN_PORT,
            )),
            nas: crate::nas_rpc::NasRuntime::new(&rotrix.data_dir),
            platform: tokio::sync::Mutex::new(crate::platform_rpc::PlatformRuntime::new()),
            rotrix,
            token,
        }
    }

    pub fn with_window(self, window: Arc<dyn rotrix_core::window::WindowController>) -> Self {
        Self { window, ..self }
    }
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
        cmd::OPEN_EXTERNAL => {
            let target = args
                .get("url")
                .or_else(|| args.get("target"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| string_arg(&args, 0))
                .ok_or_else(|| ApiError::bad_request("url required"))?;
            rotrix_core::platform::open_target(&target)
                .map_err(|error| ApiError::internal(error.to_string()))?;
            Ok(json!({ "ok": true }))
        }
        cmd::REVEAL_IN_FOLDER => {
            let path = task_path_arg(state, &args).await?;
            rotrix_core::platform::reveal_in_folder(std::path::Path::new(&path))
                .map_err(|error| ApiError::internal(error.to_string()))?;
            Ok(json!({ "ok": true, "path": path }))
        }
        cmd::OPEN_TASK_FILE => {
            let path = task_path_arg(state, &args).await?;
            rotrix_core::platform::open_task_file(std::path::Path::new(&path))
                .map_err(|error| ApiError::internal(error.to_string()))?;
            Ok(json!({ "ok": true, "path": path }))
        }
        cmd::OPEN_SETTINGS_DIRECTORY => {
            let path = state.rotrix.data_dir.to_string_lossy().to_string();
            rotrix_core::platform::open_target(&path)
                .map_err(|error| ApiError::internal(error.to_string()))?;
            Ok(json!({ "ok": true, "path": path }))
        }
        cmd::CREATE_SERVER_DIRECTORY => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| string_arg(&args, 0))
                .ok_or_else(|| ApiError::bad_request("path required"))?;
            match std::fs::create_dir_all(&path) {
                Ok(()) => Ok(json!({ "ok": true, "path": path })),
                Err(error) => Ok(json!({ "ok": false, "error": { "code": error_code(&error) } })),
            }
        }
        cmd::MUTATE_DIRECTORY_PREFERENCES => {
            let action: rotrix_core::dirs::DirectoryAction =
                serde_json::from_value(args.clone())
                    .map_err(|error| ApiError::bad_request(error.to_string()))?;
            let mut prefs = rotrix_core::dirs::DirectoryPreferences {
                favorites: settings.app.directory_favorites.clone(),
                recent: settings.app.directory_recent.clone(),
            };
            let result = rotrix_core::dirs::apply(&mut prefs, &action);
            if result.is_ok() {
                settings.app.directory_favorites = prefs.favorites.clone();
                settings.app.directory_recent = prefs.recent.clone();
                state
                    .rotrix
                    .manager
                    .replace_settings(settings.clone())
                    .await
                    .map_err(|error| ApiError::internal(error.to_string()))?;
            }
            Ok(serde_json::to_value(result).unwrap_or(Value::Null))
        }
        cmd::RETRY_TASKS => {
            let mut retried = Vec::new();
            for id in id_list(&args) {
                if state.rotrix.manager.resume(&id).await.is_ok() {
                    retried.push(id);
                }
            }
            Ok(json!({ "retried": retried }))
        }
        cmd::MOVE_TASKS => {
            let save_dir = args
                .get("saveDir")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .ok_or_else(|| ApiError::bad_request("saveDir required"))?
                .to_string();
            let mut moved = Vec::new();
            for id in id_list(&args) {
                let directory = save_dir.clone();
                if let Ok(task) = state
                    .rotrix
                    .manager
                    .mutate(&id, |task| {
                        task.save_dir = directory.clone();
                        task.disk_path = std::path::Path::new(&directory)
                            .join(&task.filename)
                            .to_string_lossy()
                            .into_owned();
                    })
                    .await
                {
                    moved.push(task.id);
                }
            }
            Ok(json!({ "moved": moved, "saveDir": save_dir }))
        }
        cmd::SET_COMPLETION_SHUTDOWN => {
            let enabled = args
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            settings.app.completion_shutdown_enabled = enabled;
            state
                .rotrix
                .manager
                .replace_settings(settings.clone())
                .await
                .map_err(|error| ApiError::internal(error.to_string()))?;
            Ok(completion_shutdown_state(&settings))
        }
        cmd::ACCEPT_DISCLAIMER | cmd::DECLINE_DISCLAIMER => {
            settings.app.disclaimer_accepted = channel == cmd::ACCEPT_DISCLAIMER;
            state
                .rotrix
                .manager
                .replace_settings(settings.clone())
                .await
                .map_err(|error| ApiError::internal(error.to_string()))?;
            Ok(json!({ "disclaimerAccepted": settings.app.disclaimer_accepted }))
        }
        cmd::SET_DISCLAIMER_LANGUAGE => {
            if let Some(language) = args.get("language").and_then(Value::as_str) {
                settings.app.language = language.to_string();
                state
                    .rotrix
                    .manager
                    .replace_settings(settings.clone())
                    .await
                    .map_err(|error| ApiError::internal(error.to_string()))?;
            }
            Ok(json!({ "language": settings.app.language }))
        }
        cmd::CHECK_FOR_UPDATES => {
            let checked = rotrix_core::update::check(Rotrix::version(), std::env::consts::OS).await;
            let reply = serde_json::to_value(&checked).unwrap_or(Value::Null);
            *state.update.lock().await = checked;
            Ok(reply)
        }
        cmd::DOWNLOAD_UPDATE => {
            let url = state
                .update
                .lock()
                .await
                .asset_url
                .clone()
                .ok_or_else(|| ApiError::bad_request("no update asset for this platform"))?;
            let dir = state.rotrix.data_dir.join("updates");
            std::fs::create_dir_all(&dir).map_err(|error| ApiError::internal(error.to_string()))?;
            let path = rotrix_core::update::download(&url, &dir)
                .await
                .map_err(|error| ApiError::internal(error.to_string()))?;
            let mut current = state.update.lock().await.clone();
            current.phase = "ready".into();
            *state.update.lock().await = current.clone();
            Ok(json!({ "phase": current.phase, "path": path.to_string_lossy() }))
        }
        cmd::SYNC_TRACKERS | cmd::RETRY_TRACKER_SOURCES => {
            let cache = rotrix_core::trackers::sync(&settings.tracker.sources).await;
            let status = cache.status();
            let path = state.rotrix.data_dir.join("trackers.json");
            let _ = cache.save(&path);
            *state.trackers.lock().await = cache;
            Ok(serde_json::to_value(status).unwrap_or(Value::Null))
        }
        cmd::CLOSE_CURRENT_WINDOW => Ok(json!(state.window.close())),
        cmd::MINIMIZE_CURRENT_WINDOW => Ok(json!(state.window.minimize())),
        cmd::TOGGLE_MAXIMIZE_CURRENT_WINDOW => Ok(json!(state.window.toggle_maximize())),
        cmd::SHOW_MAIN_WINDOW => Ok(json!(state.window.show_main())),
        cmd::SHOW_ADD_TASK_WINDOW => Ok(json!(state.window.show_add_task())),
        cmd::RESIZE_WINDOW => {
            let width = args.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
            let height = args.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
            Ok(json!(state.window.resize(width, height)))
        }
        other => {
            if let Some(result) = crate::plugins_rpc::handle_command(state, other, &args).await {
                return result;
            }
            if let Some(result) = crate::legacy_rpc::handle_command(state, other, &args).await {
                return result;
            }
            if let Some(result) = crate::torrents_rpc::handle_command(state, other, &args).await {
                return result;
            }
            if let Some(result) = crate::nat_rpc::handle_command(state, other, &args).await {
                return Ok(result);
            }
            if let Some(result) = crate::trackers_rpc::handle_command(state, other, &args).await {
                return Ok(result);
            }
            if let Some(result) = crate::nas_rpc::handle_command(state, other, &args).await {
                return Ok(result);
            }
            if let Some(result) = crate::platform_rpc::handle_command(state, other, &args).await {
                return Ok(result);
            }
            match crate::renderer_rpc::handle_command(state, other, &args).await {
                Some(result) => result,
                None if protocol::is_known_command(other) => Err(ApiError::not_ported(other)),
                None => Err(ApiError::unknown_channel(other)),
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
    let settings = state.rotrix.manager.settings().await;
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
        qry::GET_DIRECTORY_PREFERENCES => Ok(json!({
            "ok": true,
            "value": {
                "favorites": settings.app.directory_favorites,
                "recent": settings.app.directory_recent
            }
        })),
        qry::LIST_ALLOWED_SAVE_DIRS => {
            let default_dir = if settings.app.default_save_dir.is_empty() {
                rotrix_core::settings::default_download_dir()
                    .to_string_lossy()
                    .into_owned()
            } else {
                settings.app.default_save_dir.clone()
            };
            Ok(json!(rotrix_core::dirs::allowed_save_dirs(
                &default_dir,
                &settings.app.directory_favorites
            )))
        }
        qry::LIST_SERVER_DIRECTORIES => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| string_arg(&args, 0));
            let root = path.as_deref().unwrap_or("/");
            match list_directories(root) {
                Ok(entries) => Ok(json!({ "ok": true, "path": root, "entries": entries })),
                Err(error) => Ok(json!({ "ok": false, "error": { "code": error_code(&error) } })),
            }
        }
        qry::LIST_SERVER_DIRECTORY_LOCATIONS => {
            let mut roots: Vec<String> = Vec::new();
            for candidate in [
                dirs_home(),
                Some(
                    rotrix_core::settings::default_download_dir()
                        .to_string_lossy()
                        .into_owned(),
                ),
                Some(settings.app.default_save_dir.clone()),
            ]
            .into_iter()
            .flatten()
            {
                if !roots.contains(&candidate) {
                    roots.push(candidate);
                }
            }
            Ok(json!(roots))
        }
        qry::VALIDATE_SERVER_DIRECTORY => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| string_arg(&args, 0))
                .ok_or_else(|| ApiError::bad_request("path required"))?;
            match rotrix_core::dirs::validate_saved_path(&path) {
                Ok(resolved) => Ok(json!({ "ok": true, "value": resolved })),
                Err(code) => Ok(json!({ "ok": false, "error": { "code": code.as_str() } })),
            }
        }
        qry::VALIDATE_SERVER_FILE => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| string_arg(&args, 0))
                .ok_or_else(|| ApiError::bad_request("path required"))?;
            let file = std::path::Path::new(&path);
            Ok(json!({ "ok": file.is_file(), "exists": file.exists(), "isFile": file.is_file() }))
        }
        qry::GET_FFMPEG_DETECTION => Ok(binary_status("ffmpeg")),
        qry::GET_YTDLP_DETECTION => Ok(binary_status("yt-dlp")),
        qry::GET_CLI_TOOL_STATUS => Ok(binary_status("rotrix")),
        qry::GET_FFMPEG_INSTALL_STATUS => Ok(binary_status("ffmpeg")),
        qry::GET_YTDLP_INSTALL_STATUS => Ok(binary_status("yt-dlp")),
        qry::GET_SYSTEM_ACCENT_COLOR => {
            Ok(json!({ "color": rotrix_core::platform::system_accent_color() }))
        }
        qry::GET_COMPLETION_SHUTDOWN => Ok(completion_shutdown_state(&settings)),
        qry::GET_DISCLAIMER_STATE => Ok(json!({
            "disclaimerAccepted": settings.app.disclaimer_accepted,
            "language": settings.app.language,
        })),
        qry::GET_UPDATE_STATE => {
            Ok(serde_json::to_value(state.update.lock().await.clone()).unwrap_or(Value::Null))
        }
        qry::GET_TRACKER_SYNC_STATUS => {
            let cache = state.trackers.lock().await;
            Ok(serde_json::to_value(cache.status()).unwrap_or(Value::Null))
        }
        qry::GET_ENGINE_TASK_OPTIONS => Ok(json!({
            "split": settings.engine.split,
            "maxConnectionPerServer": settings.engine.max_connection_per_server,
            "maxConcurrentDownloads": settings.engine.max_concurrent_downloads,
            "minSplitSize": settings.engine.min_split_size,
            "backends": ["native", "aria2"],
            "backend": settings.engine.backend,
        })),
        qry::GET_TUNING_RECOMMENDATION => {
            let stats = state.rotrix.manager.stats().await;
            let active = stats.active_tasks;
            let recommendation = if active as u32 >= settings.engine.max_concurrent_downloads {
                "raiseConcurrency"
            } else if settings.engine.split < 8 {
                "raiseSplit"
            } else {
                "keep"
            };
            Ok(json!({
                "recommendation": recommendation,
                "activeTasks": active,
                "maxConcurrentDownloads": settings.engine.max_concurrent_downloads,
                "split": settings.engine.split,
            }))
        }
        qry::GET_TASK_HTTP_RETRY_AVAILABILITY => {
            let id = string_arg(&args, 0)
                .or_else(|| args.get("id").and_then(Value::as_str).map(str::to_string))
                .ok_or_else(|| ApiError::bad_request("task id required"))?;
            let task = state
                .rotrix
                .manager
                .task(&id)
                .await
                .ok_or_else(|| ApiError::not_found(format!("task not found: {id}")))?;
            Ok(json!({
                "available": matches!(
                    task.task_type,
                    rotrix_core::TaskType::Http | rotrix_core::TaskType::Ftp
                ) && matches!(
                    task.status,
                    rotrix_core::TaskStatus::Error | rotrix_core::TaskStatus::Paused
                ),
                "status": task.status,
            }))
        }
        qry::GET_TASK_ACTIVITY | qry::GET_TASK_INSPECTOR_ACTIVITY => {
            let id = string_arg(&args, 0)
                .or_else(|| args.get("id").and_then(Value::as_str).map(str::to_string))
                .ok_or_else(|| ApiError::bad_request("task id required"))?;
            let task = state
                .rotrix
                .manager
                .task(&id)
                .await
                .ok_or_else(|| ApiError::not_found(format!("task not found: {id}")))?;
            let progress = rotrix_core::progress::ProgressTask::from_task(&task);
            Ok(json!({
                "id": task.id,
                "status": task.status,
                "connections": task.connections,
                "downloadSpeed": task.download_speed,
                "uploadSpeed": task.upload_speed,
                "stage": rotrix_core::progress::stage_progress(&progress),
                "phaseLabel": rotrix_core::progress::media_phase_label(&progress),
                "metrics": rotrix_core::progress::transfer_metrics(&progress),
            }))
        }
        other => {
            if let Some(result) = crate::plugins_rpc::handle_query(state, other, &args).await {
                return result;
            }
            if let Some(result) = crate::legacy_rpc::handle_query(state, other, &args).await {
                return result;
            }
            if let Some(result) = crate::nat_rpc::handle_query(state, other).await {
                return Ok(result);
            }
            if let Some(result) = crate::trackers_rpc::handle_query(state, other).await {
                return Ok(result);
            }
            if let Some(result) = crate::nas_rpc::handle_query(state, other).await {
                return Ok(result);
            }
            if let Some(result) = crate::platform_rpc::handle_query(state, other).await {
                return Ok(result);
            }
            match crate::renderer_rpc::handle_query(state, other, &args).await {
                Some(result) => result,
                None if protocol::is_known_query(other) => Err(ApiError::not_ported(other)),
                None => Err(ApiError::unknown_channel(other)),
            }
        }
    }
}

async fn task_path_arg(state: &AppState, args: &Value) -> Result<String, ApiError> {
    if let Some(path) = args.get("path").and_then(Value::as_str) {
        return Ok(path.to_string());
    }
    let id = string_arg(args, 0)
        .or_else(|| args.get("id").and_then(Value::as_str).map(str::to_string))
        .ok_or_else(|| ApiError::bad_request("task id or path required"))?;
    let task = state
        .rotrix
        .manager
        .task(&id)
        .await
        .ok_or_else(|| ApiError::not_found(format!("task not found: {id}")))?;
    if task.disk_path.is_empty() {
        return Err(ApiError::bad_request("task has no downloaded file yet"));
    }
    Ok(task.disk_path)
}

fn id_list(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["ids", "tasks", "taskIds"] {
        if let Some(list) = args.get(key).and_then(Value::as_array) {
            out.extend(list.iter().filter_map(|value| match value {
                Value::String(id) => Some(id.clone()),
                Value::Object(map) => map.get("id").and_then(Value::as_str).map(str::to_string),
                _ => None,
            }));
        }
    }
    if let Some(id) = args.get("id").and_then(Value::as_str) {
        out.push(id.to_string());
    }
    if out.is_empty() {
        if let Some(id) = string_arg(args, 0) {
            out.push(id);
        }
    }
    out
}

fn error_code(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::NotFound => "notFound",
        std::io::ErrorKind::PermissionDenied => "permissionDenied",
        std::io::ErrorKind::AlreadyExists => "alreadyExists",
        _ => "unavailable",
    }
}

fn dirs_home() -> Option<String> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|value| value.to_string_lossy().into_owned())
}

fn list_directories(root: &str) -> std::io::Result<Vec<Value>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        entries.push(json!({
            "name": entry.file_name().to_string_lossy(),
            "path": path.to_string_lossy(),
        }));
    }
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(entries)
}

fn binary_status(name: &str) -> Value {
    match rotrix_core::platform::detect_binary(name) {
        Some(path) => json!({
            "available": true,
            "installed": true,
            "path": path.to_string_lossy(),
            "version": null,
        }),
        None => json!({ "available": false, "installed": false, "path": null, "version": null }),
    }
}

fn completion_shutdown_state(settings: &Settings) -> Value {
    json!({
        "supported": true,
        "phase": if settings.app.completion_shutdown_enabled { "waiting" } else { "off" },
        "deadline": Value::Null,
        "error": Value::Null,
    })
}

/// Boxed command entry point: renderer submissions dispatch a nested channel,
/// so the async recursion needs an explicit heap boundary.
pub fn dispatch_boxed<'a>(
    state: &'a AppState,
    channel: &'a str,
    args: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ApiResult> + Send + 'a>> {
    Box::pin(async move {
        let channel = channel.to_string();
        handle_command(state, &channel, args).await
    })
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
        let state = AppState::new(rotrix, None);
        assert_eq!(
            handle_command(&state, "command:definitelyNotReal", json!([]))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        let ffmpeg = handle_command(
            &state,
            cmd::INSTALL_FFMPEG,
            json!({ "url": "http://127.0.0.1:1/ffmpeg" }),
        )
        .await
        .expect("installFfmpeg is handled");
        assert_eq!(ffmpeg["tool"], "ffmpeg");
        assert_eq!(ffmpeg["ok"], false);
    }

    #[tokio::test]
    async fn completion_shutdown_and_disclaimer_persist_through_settings() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState::new(rotrix, None);

        let before = handle_query(&state, qry::GET_COMPLETION_SHUTDOWN, json!([]))
            .await
            .unwrap();
        assert_eq!(before["phase"], "off");

        handle_command(
            &state,
            cmd::SET_COMPLETION_SHUTDOWN,
            json!([{ "enabled": true }]),
        )
        .await
        .unwrap();
        let after = handle_query(&state, qry::GET_COMPLETION_SHUTDOWN, json!([]))
            .await
            .unwrap();
        assert_eq!(after["phase"], "waiting");

        handle_command(&state, cmd::ACCEPT_DISCLAIMER, json!([]))
            .await
            .unwrap();
        let accepted = handle_query(&state, qry::GET_DISCLAIMER_STATE, json!([]))
            .await
            .unwrap();
        assert_eq!(accepted["disclaimerAccepted"], true);

        handle_command(&state, cmd::DECLINE_DISCLAIMER, json!([]))
            .await
            .unwrap();
        let declined = handle_query(&state, qry::GET_DISCLAIMER_STATE, json!([]))
            .await
            .unwrap();
        assert_eq!(declined["disclaimerAccepted"], false);

        let stored = rotrix_core::SettingsStore::in_data_dir(dir.path()).load();
        assert!(!stored.app.disclaimer_accepted);
        assert!(stored.app.completion_shutdown_enabled);
    }

    #[tokio::test]
    async fn directory_preferences_accept_real_directories_only() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState::new(rotrix, None);
        let real = dir.path().join("downloads");
        std::fs::create_dir_all(&real).unwrap();

        let added = handle_command(
            &state,
            cmd::MUTATE_DIRECTORY_PREFERENCES,
            json!([{ "action": "addFavorite", "path": real.to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(added["ok"], true);

        let missing = handle_command(
            &state,
            cmd::MUTATE_DIRECTORY_PREFERENCES,
            json!([{ "action": "addFavorite", "path": dir.path().join("nope").to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(missing["ok"], false);
        assert_eq!(missing["error"]["code"], "notFound");

        let prefs = handle_query(&state, qry::GET_DIRECTORY_PREFERENCES, json!([]))
            .await
            .unwrap();
        assert_eq!(prefs["ok"], true);
        assert_eq!(prefs["value"]["favorites"].as_array().unwrap().len(), 1);

        let recent = handle_command(
            &state,
            cmd::MUTATE_DIRECTORY_PREFERENCES,
            json!([{ "action": "recordRecent", "path": real.to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(recent["value"]["recent"].as_array().unwrap().len(), 1);

        let cleared = handle_command(
            &state,
            cmd::MUTATE_DIRECTORY_PREFERENCES,
            json!([{ "action": "clearRecent" }]),
        )
        .await
        .unwrap();
        assert_eq!(cleared["value"]["recent"].as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn filesystem_queries_answer_for_real_paths() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState::new(rotrix, None);
        let nested = dir.path().join("alpha");
        std::fs::create_dir_all(&nested).unwrap();
        let file = nested.join("payload.txt");
        std::fs::write(&file, b"x").unwrap();

        let listing = handle_query(
            &state,
            qry::LIST_SERVER_DIRECTORIES,
            json!([{ "path": dir.path().to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(listing["ok"], true);
        assert_eq!(listing["entries"][0]["name"], "alpha");

        let bad = handle_query(
            &state,
            qry::LIST_SERVER_DIRECTORIES,
            json!([{ "path": dir.path().join("missing").to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(bad["ok"], false);

        let valid = handle_query(
            &state,
            qry::VALIDATE_SERVER_DIRECTORY,
            json!([{ "path": nested.to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(valid["ok"], true);

        let file_ok = handle_query(
            &state,
            qry::VALIDATE_SERVER_FILE,
            json!([{ "path": file.to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(file_ok["ok"], true);

        let created = handle_command(
            &state,
            cmd::CREATE_SERVER_DIRECTORY,
            json!([{ "path": dir.path().join("made").to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(created["ok"], true);
        assert!(dir.path().join("made").is_dir());
    }

    #[tokio::test]
    async fn window_commands_report_the_headless_target() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState::new(rotrix, None);
        for channel in [
            cmd::CLOSE_CURRENT_WINDOW,
            cmd::MINIMIZE_CURRENT_WINDOW,
            cmd::TOGGLE_MAXIMIZE_CURRENT_WINDOW,
            cmd::SHOW_MAIN_WINDOW,
            cmd::SHOW_ADD_TASK_WINDOW,
        ] {
            let reply = handle_command(&state, channel, json!([])).await.unwrap();
            assert_eq!(reply["target"], "headless");
            assert_eq!(reply["ok"], false);
        }
        let resized = handle_command(
            &state,
            cmd::RESIZE_WINDOW,
            json!([{ "width": 800, "height": 600 }]),
        )
        .await
        .unwrap();
        assert_eq!(resized["target"], "headless");
    }

    #[tokio::test]
    async fn move_tasks_rewrites_the_save_directory() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState::new(rotrix, None);
        let task = handle_command(
            &state,
            cmd::CREATE_TASK,
            json!([{ "uris": ["https://example.test/file.zip"], "saveDir": "/tmp", "filename": "file.zip" }]),
        )
        .await
        .unwrap();
        let id = task["id"].as_str().unwrap().to_string();
        let target = dir.path().join("moved");
        std::fs::create_dir_all(&target).unwrap();
        let moved = handle_command(
            &state,
            cmd::MOVE_TASKS,
            json!([{ "ids": [id], "saveDir": target.to_string_lossy() }]),
        )
        .await
        .unwrap();
        assert_eq!(moved["moved"].as_array().unwrap().len(), 1);
        let stored = state
            .rotrix
            .manager
            .task(moved["moved"][0].as_str().unwrap())
            .await
            .unwrap();
        assert_eq!(stored.save_dir, target.to_string_lossy());
        assert!(stored.disk_path.ends_with("file.zip"));
    }

    #[tokio::test]
    async fn task_activity_uses_the_ported_progress_maths() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState::new(rotrix, None);
        let task = handle_command(
            &state,
            cmd::CREATE_TASK,
            json!([{ "uris": ["https://example.test/a.bin"], "saveDir": "/tmp", "filename": "a.bin" }]),
        )
        .await
        .unwrap();
        let id = task["id"].as_str().unwrap().to_string();
        let activity = handle_query(
            &state,
            qry::GET_TASK_ACTIVITY,
            json!([{ "id": id.clone() }]),
        )
        .await
        .unwrap();
        assert_eq!(activity["id"], id);
        assert!(activity["stage"].is_null() || activity["stage"].is_number());
        let missing = handle_query(&state, qry::GET_TASK_ACTIVITY, json!([{ "id": "nope" }])).await;
        assert_eq!(missing.unwrap_err().status, StatusCode::NOT_FOUND);
    }
    #[tokio::test]
    async fn create_list_pause_flow_over_rpc() {
        let dir = tempfile::tempdir().unwrap();
        let rotrix = Arc::new(Rotrix::boot(Some(dir.path().to_path_buf())).unwrap());
        let state = AppState::new(rotrix, None);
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
        let state = AppState::new(rotrix, None);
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
