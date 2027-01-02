//! Legacy Motrix profile import channels.
//!
//! Preview state is host-owned: a scan authorises one profile, produces a
//! preview bound to it, and the commit runs only for items the renderer
//! selected from that preview.

use crate::handlers::{ApiError, ApiResult, AppState};
use rotrix_core::legacy_import::{self, LegacyScan, LegacySource};
use rotrix_core::protocol::{command as cmd, query as qry};
use rotrix_core::tasks::AddTaskOptions;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SOURCE_TTL_MS: i64 = 60 * 60 * 1_000;
const PREVIEW_TTL_MS: i64 = 30 * 60 * 1_000;

#[derive(Debug, Clone)]
pub struct LegacySourceEntry {
    pub source: LegacySource,
    pub name: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone)]
pub struct LegacyPreview {
    pub id: String,
    pub source_handle: String,
    pub source_name: String,
    pub scan: LegacyScan,
    pub expires_at: i64,
}

pub struct LegacyRuntime {
    state_path: PathBuf,
    invitation_dismissed: bool,
    sources: BTreeMap<String, LegacySourceEntry>,
    previews: BTreeMap<String, LegacyPreview>,
    runs: BTreeMap<String, Value>,
    last_run: Option<String>,
}

impl LegacyRuntime {
    pub fn new(data_dir: &Path) -> Self {
        let state_path = data_dir.join("legacy-import.json");
        let invitation_dismissed = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|value| value.get("invitationDismissed").and_then(Value::as_bool))
            .unwrap_or(false);
        Self {
            state_path,
            invitation_dismissed,
            sources: BTreeMap::new(),
            previews: BTreeMap::new(),
            runs: BTreeMap::new(),
            last_run: None,
        }
    }

    fn persist(&self) {
        let payload = json!({ "invitationDismissed": self.invitation_dismissed });
        if let Ok(raw) = serde_json::to_vec_pretty(&payload) {
            let _ = std::fs::write(&self.state_path, raw);
        }
    }

    fn detected(&self) -> bool {
        !legacy_import::discover_sources().is_empty()
    }

    pub fn navigation(&self) -> Value {
        json!({
            "detected": self.detected(),
            "invitationPending": self.detected() && !self.invitation_dismissed,
        })
    }

    fn prune(&mut self, now: i64) {
        self.sources.retain(|_, entry| entry.expires_at > now);
        self.previews.retain(|_, preview| preview.expires_at > now);
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

fn uuid() -> String {
    rotrix_core::Rotrix::uuid_v4()
}

fn field<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

pub async fn handle_command(state: &AppState, channel: &str, args: &Value) -> Option<ApiResult> {
    match channel {
        cmd::PICK_LEGACY_IMPORT_SOURCE => Some(pick_source(state, args)),
        cmd::REVEAL_LEGACY_IMPORT_SOURCE => Some(reveal_source(state, args)),
        cmd::CANCEL_LEGACY_IMPORT => Some(cancel_import(state)),
        cmd::RELEASE_LEGACY_IMPORT_PREVIEW => Some(release_preview(state, args)),
        cmd::RETRY_LEGACY_IMPORT => Some(retry_import(state)),
        cmd::DISMISS_LEGACY_IMPORT_INVITATION => Some(dismiss_invitation(state, true)),
        cmd::FINISH_LEGACY_IMPORT_INVITATION => Some(dismiss_invitation(state, false)),
        cmd::PREPARE_LEGACY_FRESH_DOWNLOAD => Some(prepare_fresh_download(state, args)),
        cmd::EXPORT_LEGACY_IMPORT_REPORT => Some(export_report(state, args)),
        cmd::COMMIT_LEGACY_IMPORT => Some(commit_import(state, args).await),
        cmd::PICK_LEGACY_TORRENT_METADATA => {
            Some(Err(ApiError::bad_request("legacyImport.metadataMismatch")))
        }
        cmd::ACTIVATE_LEGACY_BT | cmd::ACTIVATE_LEGACY_HTTP => Some(Err(ApiError::bad_request(
            "legacyImport.activationUnavailable",
        ))),
        cmd::CANCEL_LEGACY_HTTP_ACTIVATION => Some(Ok(json!({ "cancelled": false }))),
        _ => None,
    }
}

pub async fn handle_query(state: &AppState, channel: &str, args: &Value) -> Option<ApiResult> {
    match channel {
        qry::GET_LEGACY_IMPORT_NAVIGATION => {
            Some(with_runtime(state, |runtime| Ok(runtime.navigation())))
        }
        qry::DISCOVER_LEGACY_IMPORT => Some(with_runtime(state, |_| {
            Ok(Value::Array(legacy_import::discover_sources()))
        })),
        qry::SCAN_LEGACY_IMPORT => Some(scan_source(state, args)),
        qry::GET_LEGACY_IMPORT_RUN => Some(with_runtime(state, |runtime| {
            let run_id = field(args, "runId").map(str::to_string);
            match run_id {
                Some(id) => Ok(runtime.runs.get(&id).cloned().unwrap_or(Value::Null)),
                None => Ok(runtime
                    .last_run
                    .as_ref()
                    .and_then(|id| runtime.runs.get(id))
                    .cloned()
                    .unwrap_or(Value::Null)),
            }
        })),
        qry::GET_LEGACY_BT_ACTIVATION_AVAILABILITY
        | qry::GET_LEGACY_HTTP_ACTIVATION_AVAILABILITY => Some(Ok(json!({
            "available": false,
            "reason": "legacyImport.activationUnavailable",
            "directory": Value::Null,
        }))),
        _ => None,
    }
}

fn with_runtime<F>(state: &AppState, run: F) -> ApiResult
where
    F: FnOnce(&mut LegacyRuntime) -> ApiResult,
{
    let mut runtime = state
        .legacy
        .lock()
        .map_err(|_| ApiError::internal("legacy runtime poisoned"))?;
    let now = now_ms();
    runtime.prune(now);
    run(&mut runtime)
}

fn pick_source(state: &AppState, args: &Value) -> ApiResult {
    let candidate = field(args, "dataPath")
        .or_else(|| field(args, "path"))
        .map(str::to_string);
    let Some(candidate) = candidate else {
        // No native dialog on this host: report the same cancel the renderer
        // handles when the user closes the picker.
        return Ok(Value::Null);
    };
    let path = PathBuf::from(&candidate);
    match legacy_import::authorize_source(&path) {
        Ok(source) => match legacy_import::probe_source(&source) {
            Ok(()) => {
                let handle = uuid();
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| candidate.clone());
                let mut runtime = state
                    .legacy
                    .lock()
                    .map_err(|_| ApiError::internal("legacy runtime poisoned"))?;
                runtime.prune(now_ms());
                runtime.sources.insert(
                    handle.clone(),
                    LegacySourceEntry {
                        source,
                        name: name.clone(),
                        expires_at: now_ms() + SOURCE_TTL_MS,
                    },
                );
                Ok(json!({
                    "sourceHandle": handle,
                    "name": name,
                    "dataPath": candidate,
                }))
            }
            Err(error) => Ok(json!({ "dataPath": candidate, "errorCode": error.code() })),
        },
        Err(error) => Ok(json!({ "dataPath": candidate, "errorCode": error.code() })),
    }
}

fn reveal_source(state: &AppState, args: &Value) -> ApiResult {
    let handle =
        field(args, "sourceHandle").ok_or_else(|| ApiError::bad_request("sourceHandle"))?;
    let path = {
        let runtime = state
            .legacy
            .lock()
            .map_err(|_| ApiError::internal("legacy runtime poisoned"))?;
        runtime
            .sources
            .get(handle)
            .map(|entry| entry.source.root.clone())
    };
    let Some(path) = path else {
        return Err(ApiError::bad_request("legacyImport.invalidSource"));
    };
    rotrix_core::platform::reveal_in_folder(&path)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(json!({ "revealed": true, "path": path.to_string_lossy() }))
}

fn scan_source(state: &AppState, args: &Value) -> ApiResult {
    let handle =
        field(args, "sourceHandle").ok_or_else(|| ApiError::bad_request("sourceHandle"))?;
    let mut runtime = state
        .legacy
        .lock()
        .map_err(|_| ApiError::internal("legacy runtime poisoned"))?;
    runtime.prune(now_ms());
    let entry = runtime
        .sources
        .get(handle)
        .cloned()
        .ok_or_else(|| ApiError::bad_request("legacyImport.invalidSource"))?;
    let scan = legacy_import::scan(&entry.source).map_err(|error| {
        let code = match error {
            legacy_import::LegacyError::ChangedSource => "legacyImport.changedSource",
            legacy_import::LegacyError::UnsafeSource => "legacyImport.unsafeSource",
            _ => "legacyImport.invalidSource",
        };
        ApiError::bad_request(code)
    })?;
    let preview_id = uuid();
    let preview = LegacyPreview {
        id: preview_id.clone(),
        source_handle: handle.to_string(),
        source_name: entry.name.clone(),
        scan,
        expires_at: now_ms() + PREVIEW_TTL_MS,
    };
    let payload = json!({
        "previewId": preview.id,
        "sourceHandle": handle,
        "sourceName": preview.source_name,
        "items": preview.scan.items.iter().map(|item| &item.item).collect::<Vec<_>>(),
        "running": preview.scan.running,
        "checkpointImportAvailable": false,
        "expiresAt": preview.expires_at,
    });
    runtime.previews.insert(preview_id, preview);
    Ok(payload)
}

fn release_preview(state: &AppState, args: &Value) -> ApiResult {
    let id = field(args, "previewId").ok_or_else(|| ApiError::bad_request("previewId"))?;
    with_runtime(state, |runtime| {
        Ok(json!(runtime.previews.remove(id).is_some()))
    })
}

fn cancel_import(state: &AppState) -> ApiResult {
    with_runtime(state, |runtime| {
        let cancelled = !runtime.previews.is_empty();
        runtime.previews.clear();
        Ok(json!({ "cancelled": cancelled }))
    })
}

fn retry_import(state: &AppState) -> ApiResult {
    with_runtime(state, |runtime| match runtime.last_run.clone() {
        Some(run_id) => Ok(runtime.runs.get(&run_id).cloned().unwrap_or(Value::Null)),
        None => Ok(Value::Null),
    })
}

fn dismiss_invitation(state: &AppState, dismissed: bool) -> ApiResult {
    with_runtime(state, |runtime| {
        runtime.invitation_dismissed = dismissed;
        runtime.persist();
        Ok(runtime.navigation())
    })
}

fn prepare_fresh_download(state: &AppState, args: &Value) -> ApiResult {
    let preview_id = field(args, "previewId").ok_or_else(|| ApiError::bad_request("previewId"))?;
    let item_id = field(args, "itemId").ok_or_else(|| ApiError::bad_request("itemId"))?;
    with_runtime(state, |runtime| {
        let Some(preview) = runtime.previews.get(preview_id) else {
            return Err(ApiError::bad_request("legacyImport.previewExpired"));
        };
        let Some(item) = preview
            .scan
            .items
            .iter()
            .find(|item| item.item.item_id == item_id)
        else {
            return Err(ApiError::not_found(format!(
                "unknown legacy item: {item_id}"
            )));
        };
        Ok(json!({
            "itemId": item.item.item_id,
            "name": item.item.name,
            "uris": item.uris,
            "saveDir": item.save_dir,
            "type": item.item.kind,
            "reason": item.item.reason,
        }))
    })
}

fn export_report(state: &AppState, args: &Value) -> ApiResult {
    let run_id = field(args, "runId").ok_or_else(|| ApiError::bad_request("runId"))?;
    let Some(target) = field(args, "path").or_else(|| field(args, "savePath")) else {
        return Ok(Value::Null);
    };
    let report = {
        let runtime = state
            .legacy
            .lock()
            .map_err(|_| ApiError::internal("legacy runtime poisoned"))?;
        runtime
            .runs
            .get(run_id)
            .cloned()
            .ok_or_else(|| ApiError::not_found(format!("unknown legacy run: {run_id}")))?
    };
    std::fs::write(
        target,
        serde_json::to_vec_pretty(&report).unwrap_or_default(),
    )
    .map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(json!({ "path": target }))
}

async fn commit_import(state: &AppState, args: &Value) -> ApiResult {
    let preview_id = field(args, "previewId")
        .ok_or_else(|| ApiError::bad_request("previewId"))?
        .to_string();
    let selected: Vec<String> = args
        .get("itemIds")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if selected.is_empty() {
        return Err(ApiError::bad_request("itemIds required"));
    }
    let preview = {
        let mut runtime = state
            .legacy
            .lock()
            .map_err(|_| ApiError::internal("legacy runtime poisoned"))?;
        runtime.prune(now_ms());
        runtime
            .previews
            .remove(&preview_id)
            .ok_or_else(|| ApiError::bad_request("legacyImport.previewExpired"))?
    };
    let run_id = uuid();
    let total = selected.len();
    let mut imported = 0usize;
    let mut items = Vec::new();
    for item_id in &selected {
        let Some(candidate) = preview
            .scan
            .items
            .iter()
            .find(|item| item.item.item_id == *item_id)
        else {
            items.push(json!({
                "itemId": item_id,
                "name": "",
                "type": "unknown",
                "selectable": false,
                "reason": "invalid-record",
                "outcome": "skipped",
                "taskId": Value::Null,
            }));
            continue;
        };
        if !candidate.item.selectable {
            items.push(report_item(candidate, "skipped", Value::Null));
            continue;
        }
        let options = AddTaskOptions {
            save_dir: candidate.save_dir.clone(),
            filename: Some(candidate.item.name.clone()),
            category: None,
        };
        match state
            .rotrix
            .manager
            .add_task(candidate.uris.clone(), options)
            .await
        {
            Ok(task) => {
                imported += 1;
                items.push(report_item(candidate, "imported", json!(task.id)));
            }
            Err(_) => items.push(report_item(candidate, "failed", Value::Null)),
        }
    }
    for candidate in &preview.scan.items {
        if !selected.contains(&candidate.item.item_id) {
            items.push(report_item(candidate, "unprocessed", Value::Null));
        }
    }
    let report = json!({
        "runId": run_id,
        "stage": "completed",
        "processed": total,
        "total": total,
        "imported": imported,
        "backupCreated": false,
        "items": items,
    });
    let mut runtime = state
        .legacy
        .lock()
        .map_err(|_| ApiError::internal("legacy runtime poisoned"))?;
    runtime.runs.insert(run_id.clone(), report.clone());
    runtime.last_run = Some(run_id);
    if runtime.runs.len() > 20 {
        if let Some(oldest) = runtime.runs.keys().next().cloned() {
            if runtime.last_run.as_deref() != Some(oldest.as_str()) {
                runtime.runs.remove(&oldest);
            }
        }
    }
    Ok(report)
}

fn report_item(candidate: &legacy_import::LegacyScanItem, outcome: &str, task_id: Value) -> Value {
    let mut value = serde_json::to_value(&candidate.item).unwrap_or(Value::Null);
    if let Some(map) = value.as_object_mut() {
        map.insert("outcome".into(), json!(outcome));
        map.insert("taskId".into(), task_id);
    }
    value
}
