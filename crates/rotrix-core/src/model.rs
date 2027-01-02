//! Core data model, ported from Motrix `src/shared/types/*`.
//!
//! Field names and wire values follow the TypeScript sources so the RPC
//! surface of the Rust server is a drop-in replacement for Motrix's.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    FetchingMetadata,
    MetadataReady,
    Downloading,
    Finalizing,
    Seeding,
    Paused,
    Completed,
    Error,
    Removed,
}

impl TaskStatus {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            TaskStatus::Downloading | TaskStatus::Seeding | TaskStatus::Finalizing
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, TaskStatus::Completed | TaskStatus::Error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskType {
    Http,
    Ftp,
    Bt,
    Magnet,
    Metalink,
}

impl TaskType {
    pub fn from_uri(uri: &str) -> Self {
        let lower = uri.trim().to_ascii_lowercase();
        if lower.starts_with("magnet:") {
            TaskType::Magnet
        } else if lower.starts_with("ftp://") || lower.starts_with("ftps://") {
            TaskType::Ftp
        } else {
            TaskType::Http
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskKind {
    Direct,
    Bt,
    Hls,
    Mux,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskFile {
    pub index: usize,
    pub path: String,
    pub length: u64,
    pub completed_length: u64,
    pub selected: bool,
}

impl TaskFile {
    pub fn progress(&self) -> f64 {
        if self.length == 0 {
            0.0
        } else {
            self.completed_length as f64 / self.length as f64
        }
    }
}

/// A download task. Mirrors Motrix `DownloadTask` for the fields the Rust
/// engine owns; plugin/bridge provenance fields are carried in `source_meta`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub engine_task_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub task_type: TaskType,
    pub kind: TaskKind,
    pub status: TaskStatus,
    /// 0.0 - 1.0
    pub progress: f64,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub download_speed: u64,
    pub upload_speed: u64,
    pub eta_seconds: u64,
    pub connections: u32,
    pub save_dir: String,
    pub filename: String,
    pub disk_path: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
    pub error_message: Option<String>,
    pub uris: Vec<String>,
    pub file_count: usize,
    pub info_hash: Option<String>,
    pub piece_length: u64,
    pub priority: i32,
    pub category: Option<String>,
    pub dl_limit: u64,
    pub ul_limit: u64,
    pub files: Vec<TaskFile>,
    /// Published size for a finished media task; `totalBytes` is the summed
    /// input size there, so the UI reads this instead.
    #[serde(default)]
    pub size_when_done: u64,
    /// HLS/mux phase snapshot, `null` for plain transfers.
    #[serde(default)]
    pub media_progress: Option<crate::progress::MediaProgress>,
}

impl Task {
    pub fn new(
        id: String,
        engine_task_id: String,
        uris: Vec<String>,
        save_dir: String,
        name: String,
    ) -> Self {
        let task_type = uris
            .first()
            .map(|u| TaskType::from_uri(u))
            .unwrap_or(TaskType::Http);
        let kind = match task_type {
            TaskType::Bt | TaskType::Magnet | TaskType::Metalink => TaskKind::Bt,
            _ => TaskKind::Direct,
        };
        let now = chrono::Utc::now().timestamp_millis();
        Self {
            id,
            engine_task_id,
            name: name.clone(),
            task_type,
            kind,
            status: TaskStatus::Queued,
            progress: 0.0,
            total_bytes: 0,
            downloaded_bytes: 0,
            uploaded_bytes: 0,
            download_speed: 0,
            upload_speed: 0,
            eta_seconds: 0,
            connections: 0,
            save_dir,
            filename: name,
            disk_path: String::new(),
            created_at: now,
            updated_at: now,
            finished_at: None,
            error_message: None,
            uris,
            file_count: 1,
            info_hash: None,
            piece_length: 0,
            priority: 0,
            category: None,
            dl_limit: 0,
            ul_limit: 0,
            files: Vec::new(),
            size_when_done: 0,
            media_progress: None,
        }
    }

    /// Recompute progress and ETA from byte counters. Keeps the derived
    /// fields consistent no matter which engine reported the update.
    pub fn recompute(&mut self) {
        if self.total_bytes > 0 {
            self.progress =
                (self.downloaded_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0);
        } else {
            self.progress = 0.0;
        }
        self.eta_seconds = if self.download_speed > 0 && self.total_bytes > self.downloaded_bytes {
            (self.total_bytes - self.downloaded_bytes) / self.download_speed
        } else {
            0
        };
        if self.status == TaskStatus::Completed {
            self.progress = 1.0;
            self.eta_seconds = 0;
        }
    }

    pub fn touch(&mut self) {
        self.updated_at = chrono::Utc::now().timestamp_millis();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineState {
    Stopped,
    Starting,
    Ready,
    Restarting,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineBackend {
    Aria2,
    Native,
    /// Pure-Rust BitTorrent engine (librqbit); the aria2-free path for BT and
    /// magnet tasks.
    Rqbit,
}

impl EngineBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            EngineBackend::Aria2 => "aria2",
            EngineBackend::Native => "native",
            EngineBackend::Rqbit => "rqbit",
        }
    }
}

impl std::str::FromStr for EngineBackend {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "aria2" => Ok(EngineBackend::Aria2),
            "native" | "rotrix" | "builtin" => Ok(EngineBackend::Native),
            "rqbit" | "librqbit" | "rust" => Ok(EngineBackend::Rqbit),
            other => Err(format!("unknown engine backend: {other}")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub state: EngineState,
    pub backend: EngineBackend,
    pub version: Option<String>,
    pub rpc_port: u16,
    pub listen_port: u16,
    pub pid: Option<u32>,
    pub failure_reason: Option<String>,
    pub technical_message: Option<String>,
    pub started_at: Option<i64>,
}

impl EngineStatus {
    pub fn state_string(&self) -> &'static str {
        match self.state {
            EngineState::Stopped => "stopped",
            EngineState::Starting => "starting",
            EngineState::Ready => "ready",
            EngineState::Restarting => "restarting",
            EngineState::Failed => "failed",
        }
    }

    /// CSS class suffix for the status dot (`ready`/`starting`/`failed`).
    pub fn state_class(&self) -> &'static str {
        match self.state {
            EngineState::Ready => "ready",
            EngineState::Starting | EngineState::Restarting => "starting",
            EngineState::Failed => "failed",
            EngineState::Stopped => "idle",
        }
    }

    pub fn stopped(backend: EngineBackend, rpc_port: u16, listen_port: u16) -> Self {
        Self {
            state: EngineState::Stopped,
            backend,
            version: None,
            rpc_port,
            listen_port,
            pid: None,
            failure_reason: None,
            technical_message: None,
            started_at: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GlobalStats {
    pub total_download_speed: u64,
    pub total_upload_speed: u64,
    pub active_tasks: usize,
    pub waiting_tasks: usize,
    pub stopped_tasks: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct SpeedPoint {
    /// Unix milliseconds.
    pub t: i64,
    pub down: u64,
    pub up: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    pub id: String,
    pub kind: String,
    pub level: NotificationLevel,
    pub title: String,
    pub body: String,
    pub task_id: Option<String>,
    pub created_at: i64,
    pub read: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackerList {
    pub id: String,
    pub name: String,
    pub source: String,
    pub trackers: Vec<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskSpeedHistory {
    pub task_id: String,
    pub points: Vec<SpeedPoint>,
}

#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error("task not found: {0}")]
    NotFound(String),
    #[error("invalid task: {0}")]
    Invalid(String),
    #[error("engine error: {0}")]
    Engine(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type TaskResult<T> = Result<T, TaskError>;

/// Expand `~` and make a path absolute without requiring it to exist.
pub fn resolve_user_path(input: &str, fallback: &std::path::Path) -> PathBuf {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return fallback.to_path_buf();
    }
    if trimmed == "~" || trimmed.starts_with("~/") {
        if let Some(home) = dirs::home_dir() {
            let rest = trimmed.trim_start_matches('~').trim_start_matches('/');
            return if rest.is_empty() {
                home
            } else {
                home.join(rest)
            };
        }
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        path
    } else {
        fallback.join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_type_detection_matches_motrix() {
        assert_eq!(
            TaskType::from_uri("magnet:?xt=urn:btih:abc"),
            TaskType::Magnet
        );
        assert_eq!(
            TaskType::from_uri("https://example.com/a.zip"),
            TaskType::Http
        );
        assert_eq!(TaskType::from_uri("FTP://example.com/a.iso"), TaskType::Ftp);
    }

    #[test]
    fn progress_and_eta_are_derived() {
        let mut task = Task::new(
            "t1".into(),
            "g1".into(),
            vec!["https://example.com/a.bin".into()],
            "/tmp".into(),
            "a.bin".into(),
        );
        task.total_bytes = 1000;
        task.downloaded_bytes = 250;
        task.download_speed = 125;
        task.recompute();
        assert!((task.progress - 0.25).abs() < f64::EPSILON);
        assert_eq!(task.eta_seconds, 6);
    }
}
