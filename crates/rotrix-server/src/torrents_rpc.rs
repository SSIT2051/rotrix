//! Torrent channels: creator sessions, `.torrent` ingestion queue, seeding
//! controls, storage moves and the folder pickers.
//!
//! Port of `src/main/ipc/commands/create-torrent.ts`,
//! `src/main/platform/protocol-manager.ts` and
//! `src/core/task/actions/stop-seeding-task.ts`.

use crate::handlers::{ApiError, ApiResult, AppState};
use base64::Engine;
use rotrix_core::model::TaskStatus;
use rotrix_core::protocol::command as cmd;
use rotrix_core::torrent::{self, CreateTorrentOptions, CreatedTorrent};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
struct CreatorSession {
    path: PathBuf,
    created: Option<(String, CreatedTorrent)>,
}

#[derive(Debug, Clone)]
pub struct QueuedTorrent {
    pub name: String,
    pub data_base64: String,
    pub meta: Value,
}

#[derive(Default)]
pub struct CreatorState {
    session: Option<CreatorSession>,
    queue: Vec<QueuedTorrent>,
    delivery: usize,
}

impl CreatorState {
    pub fn new() -> Self {
        Self::default()
    }
}

fn field<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn string_arg(args: &Value, key: &str) -> Option<String> {
    field(args, key)
        .map(str::to_string)
        .or_else(|| args.as_str().map(str::to_string))
}

fn base64_decode(value: &str) -> Result<Vec<u8>, ApiError> {
    base64::engine::general_purpose::STANDARD
        .decode(value.trim())
        .map_err(|_| ApiError::bad_request("invalid base64 payload"))
}

fn encode_base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub async fn handle_command(state: &AppState, channel: &str, args: &Value) -> Option<ApiResult> {
    match channel {
        cmd::PICK_TORRENT_SOURCE => Some(pick_torrent_source(state, args)),
        cmd::CREATE_TORRENT => Some(create_torrent(state, args)),
        cmd::SAVE_TORRENT_FILE => Some(save_torrent_file(state, args).await),
        cmd::PARSE_TORRENT => Some(parse_torrent(args)),
        cmd::HANDLE_DROPPED_TORRENT => Some(queue_torrent(state, args)),
        cmd::NEXT_TORRENT => Some(next_torrent(state)),
        cmd::DOWNLOAD_ALL_TORRENTS => Some(download_all_torrents(state)),
        cmd::STOP_SEEDING_TASK => Some(stop_seeding_task(state, args).await),
        cmd::STOP_SEEDING_TASKS => Some(stop_seeding_tasks(state, args).await),
        cmd::CHANGE_BT_STORAGE | cmd::CANCEL_BT_STORAGE => {
            Some(change_bt_storage(state, args).await)
        }
        cmd::REOPEN_MAGNET_FILE_SELECTION => Some(reopen_magnet_selection(state, args).await),
        cmd::PREVIEW_BATCH_RENAME => Some(Ok(json!({ "error": "unavailable" }))),
        cmd::PICK_FILE => Some(Ok(pick_file(args))),
        cmd::PICK_SAVE_DIR => Some(pick_save_dir(state, args).await),
        cmd::REQUEST_DEFAULT_TORRENT_HANDLER => Some(Ok(json!({ "default": false }))),
        _ => None,
    }
}

pub async fn handle_query(_state: &AppState, _channel: &str, _args: &Value) -> Option<ApiResult> {
    None
}

fn with_creator<F>(state: &AppState, run: F) -> ApiResult
where
    F: FnOnce(&mut CreatorState) -> ApiResult,
{
    let mut creator = state
        .creator
        .lock()
        .map_err(|_| ApiError::internal("torrent creator poisoned"))?;
    run(&mut creator)
}

fn pick_torrent_source(state: &AppState, args: &Value) -> ApiResult {
    let Some(path) = string_arg(args, "path") else {
        return Ok(Value::Null);
    };
    let kind = field(args, "kind").unwrap_or("file");
    let candidate = std::fs::canonicalize(&path)
        .map_err(|_| ApiError::bad_request("Torrent creator request is no longer available"))?;
    let metadata = std::fs::symlink_metadata(&candidate)
        .map_err(|_| ApiError::bad_request("Torrent creator request is no longer available"))?;
    let matches_kind = if kind == "file" {
        metadata.is_file()
    } else {
        metadata.is_dir()
    };
    if !matches_kind {
        return Err(ApiError::bad_request(
            "Torrent creator request is no longer available",
        ));
    }
    with_creator(state, |creator| {
        creator.session = Some(CreatorSession {
            path: candidate.clone(),
            created: None,
        });
        Ok(json!({ "path": candidate.to_string_lossy() }))
    })
}

fn create_torrent(state: &AppState, args: &Value) -> ApiResult {
    let options = CreateTorrentOptions::from_json(args).map_err(ApiError::bad_request)?;
    let mut creator = state
        .creator
        .lock()
        .map_err(|_| ApiError::internal("torrent creator poisoned"))?;
    let session = creator
        .session
        .as_mut()
        .ok_or_else(|| ApiError::bad_request("Torrent creator request is no longer available"))?;
    session.created = None;
    let created =
        torrent::create_torrent(&session.path, &options).map_err(ApiError::bad_request)?;
    let id = rotrix_core::Rotrix::uuid_v4();
    let mut summary = created.summary();
    if let Some(map) = summary.as_object_mut() {
        map.insert("id".into(), json!(id));
    }
    session.created = Some((id, created));
    Ok(summary)
}

async fn save_torrent_file(state: &AppState, args: &Value) -> ApiResult {
    let id = field(args, "id")
        .ok_or_else(|| ApiError::bad_request("Torrent creator request is no longer available"))?
        .to_string();
    let seed = args.get("seed").and_then(Value::as_bool).unwrap_or(false);
    let (source_path, created) = {
        let creator = state
            .creator
            .lock()
            .map_err(|_| ApiError::internal("torrent creator poisoned"))?;
        let session = creator.session.as_ref().ok_or_else(|| {
            ApiError::bad_request("Torrent creator request is no longer available")
        })?;
        match &session.created {
            Some((created_id, created)) if *created_id == id => {
                (session.path.clone(), created.clone())
            }
            _ => {
                return Err(ApiError::bad_request(
                    "Torrent creator request is no longer available",
                ))
            }
        }
    };
    let target = match string_arg(args, "path") {
        Some(path) => PathBuf::from(path),
        None => source_path
            .parent()
            .unwrap_or(Path::new("."))
            .join(format!("{}.torrent", created.name)),
    };
    if target.exists() {
        return Err(ApiError::bad_request(
            "Torrent creator request is no longer available",
        ));
    }
    let mut handle = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    use std::io::Write;
    handle
        .write_all(&created.bytes)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    {
        let mut creator = state
            .creator
            .lock()
            .map_err(|_| ApiError::internal("torrent creator poisoned"))?;
        if let Some(session) = creator.session.as_mut() {
            session.created = None;
        }
    }
    let seeding = if !seed {
        "not-requested"
    } else {
        match state
            .rotrix
            .manager
            .add_torrent_base64(
                &encode_base64(&created.bytes),
                rotrix_core::tasks::AddTaskOptions::default(),
            )
            .await
        {
            Ok(_) => "submitted",
            Err(_) => "failed",
        }
    };
    Ok(json!({
        "path": target.to_string_lossy(),
        "seeding": seeding,
    }))
}

fn parse_torrent(args: &Value) -> ApiResult {
    let bytes = if let Some(path) = string_arg(args, "path") {
        std::fs::read(&path).map_err(|error| ApiError::bad_request(error.to_string()))?
    } else if let Some(base64) = field(args, "base64")
        .or_else(|| field(args, "dataBase64"))
        .map(str::to_string)
    {
        base64_decode(&base64)?
    } else {
        return Err(ApiError::bad_request("path or base64 required"));
    };
    torrent::parse_torrent(&bytes).map_err(ApiError::bad_request)
}

fn deliver(creator: &CreatorState, torrent: &QueuedTorrent) -> Value {
    json!({
        "payload": { "name": torrent.name, "dataBase64": torrent.data_base64 },
        "meta": torrent.meta,
        "queuePosition": creator.delivery,
        "queueTotal": creator.queue.len(),
    })
}

fn queue_torrent(state: &AppState, args: &Value) -> ApiResult {
    let (name, data) = if let Some(base64) = field(args, "base64").map(str::to_string) {
        let bytes = base64_decode(&base64)?;
        let name = string_arg(args, "name").unwrap_or_else(|| "torrent".into());
        (name, bytes)
    } else if let Some(path) = string_arg(args, "path") {
        let bytes =
            std::fs::read(&path).map_err(|error| ApiError::bad_request(error.to_string()))?;
        let name = Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "torrent".into());
        (name, bytes)
    } else {
        return Err(ApiError::bad_request("path or base64 required"));
    };
    let meta = torrent::parse_torrent(&data).map_err(ApiError::bad_request)?;
    with_creator(state, |creator| {
        creator.queue.push(QueuedTorrent {
            name,
            data_base64: encode_base64(&data),
            meta,
        });
        Ok(json!({ "ok": true, "queueTotal": creator.queue.len() }))
    })
}

fn next_torrent(state: &AppState) -> ApiResult {
    with_creator(state, |creator| {
        if creator.queue.is_empty() {
            creator.delivery = 0;
            return Ok(Value::Null);
        }
        let torrent = creator.queue.remove(0);
        creator.delivery += 1;
        Ok(deliver(creator, &torrent))
    })
}

fn download_all_torrents(state: &AppState) -> ApiResult {
    with_creator(state, |creator| {
        let torrents: Vec<QueuedTorrent> = std::mem::take(&mut creator.queue);
        creator.delivery = 0;
        Ok(Value::Array(
            torrents
                .iter()
                .map(|torrent| deliver(creator, torrent))
                .collect(),
        ))
    })
}

async fn stop_seeding_task(state: &AppState, args: &Value) -> ApiResult {
    let task_id = string_arg(args, "taskId").ok_or_else(|| ApiError::bad_request("taskId"))?;
    let Some(task) = state.rotrix.manager.task(&task_id).await else {
        return Err(ApiError::not_found(format!("task not found: {task_id}")));
    };
    if task.status != TaskStatus::Seeding {
        return Ok(json!({ "ok": false, "status": task.status }));
    }
    state.rotrix.manager.pause(&task_id).await?;
    Ok(json!({ "ok": true, "taskId": task_id }))
}

async fn stop_seeding_tasks(state: &AppState, args: &Value) -> ApiResult {
    let ids: Vec<String> = args
        .get("taskIds")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut stopped = Vec::new();
    for id in ids {
        if let Some(task) = state.rotrix.manager.task(&id).await {
            if task.status == TaskStatus::Seeding && state.rotrix.manager.pause(&id).await.is_ok() {
                stopped.push(id);
            }
        }
    }
    Ok(json!({ "stopped": stopped }))
}

async fn change_bt_storage(state: &AppState, args: &Value) -> ApiResult {
    let task_id = string_arg(args, "taskId").ok_or_else(|| ApiError::bad_request("taskId"))?;
    let Some(task) = state.rotrix.manager.task(&task_id).await else {
        return Err(ApiError::not_found(format!("task not found: {task_id}")));
    };
    // A storage move is a re-add against the new directory: the host reports
    // the same failure the engine gives when it cannot resume the payload.
    if task.status.is_active() || task.status == TaskStatus::Paused {
        return Ok(json!({ "ok": false, "reason": "busy" }));
    }
    Ok(json!({ "ok": false, "reason": "unsupported" }))
}

async fn reopen_magnet_selection(state: &AppState, args: &Value) -> ApiResult {
    let task_id = string_arg(args, "taskId").ok_or_else(|| ApiError::bad_request("taskId"))?;
    let Some(task) = state.rotrix.manager.task(&task_id).await else {
        return Err(ApiError::not_found(format!("task not found: {task_id}")));
    };
    if task.task_type != rotrix_core::model::TaskType::Magnet {
        return Ok(json!({ "ok": false, "reason": "not-magnet" }));
    }
    let selected: Vec<usize> = task
        .files
        .iter()
        .filter(|file| file.selected)
        .map(|file| file.index)
        .collect();
    Ok(json!({ "ok": true, "files": task.files, "selected": selected }))
}

fn pick_file(args: &Value) -> Value {
    let Some(path) = string_arg(args, "path") else {
        return Value::Null;
    };
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(_) => return Value::Null,
    };
    if !metadata.is_file() {
        return Value::Null;
    }
    json!({ "path": path })
}

async fn pick_save_dir(state: &AppState, args: &Value) -> ApiResult {
    if let Some(path) = string_arg(args, "path") {
        let metadata =
            std::fs::metadata(&path).map_err(|_| ApiError::bad_request("directory unavailable"))?;
        if !metadata.is_dir() {
            return Err(ApiError::bad_request("directory unavailable"));
        }
        return Ok(json!({ "path": path }));
    }
    let settings = state.rotrix.manager.settings().await;
    Ok(json!({ "path": settings.app.default_save_dir }))
}
