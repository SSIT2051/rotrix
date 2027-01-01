//! Task manager: owns the task table, schedules native transfers, mirrors an
//! aria2 daemon when that backend is selected, and publishes events.
//!
//! Corresponds to Motrix `src/core/task/task-manager.ts` plus
//! `src/core/speed-limit/speed-limit-controller.ts`.

use crate::events::EventBus;
pub const RQBIT_VERSION: &str = "9.1.0";

use crate::model::{
    EngineBackend, EngineState, EngineStatus, GlobalStats, Notification, NotificationLevel,
    SpeedPoint, Task, TaskError, TaskResult, TaskStatus,
};
use crate::native::{DownloadSpec, NativeDownload, NativeSnapshot};
use crate::protocol::event as events;
use crate::rpc::Aria2Client;
use crate::settings::{default_download_dir, Settings, SettingsStore};
use crate::speed_limit::{compute_effective_limits, local_now, LimitContext};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock};

#[derive(Debug, Clone, Default)]
pub struct AddTaskOptions {
    pub save_dir: Option<String>,
    pub filename: Option<String>,
    pub category: Option<String>,
}

/// Persisted task table (`tasks.json` in the data directory), the Rust
/// equivalent of Motrix's session + aria2 session reload on startup.
#[derive(Debug, Clone)]
pub struct TaskStore {
    path: PathBuf,
}

impl TaskStore {
    pub fn in_data_dir(dir: &Path) -> Self {
        Self {
            path: dir.join("tasks.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Vec<Task> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        let Ok(value): Result<Value, _> = serde_json::from_str(&text) else {
            return Vec::new();
        };
        let list = value.get("tasks").cloned().unwrap_or(value);
        serde_json::from_value(list).unwrap_or_default()
    }

    pub fn save(&self, tasks: &[Task]) -> std::io::Result<()> {
        let payload = serde_json::json!({ "version": 1, "tasks": tasks });
        let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into());
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temp = self.path.with_extension("json.tmp");
        std::fs::write(&temp, text)?;
        std::fs::rename(&temp, &self.path)
    }
}

/// Anything that was mid-flight when the process stopped comes back paused, so
/// the user can resume it instead of losing the task.
fn restore_tasks(tasks: Vec<Task>) -> Vec<Task> {
    tasks
        .into_iter()
        .filter(|task| task.status != TaskStatus::Removed)
        .map(|mut task| {
            if matches!(
                task.status,
                TaskStatus::Downloading
                    | TaskStatus::Queued
                    | TaskStatus::Finalizing
                    | TaskStatus::FetchingMetadata
                    | TaskStatus::Seeding
            ) {
                task.status = TaskStatus::Paused;
                task.download_speed = 0;
                task.upload_speed = 0;
                task.connections = 0;
            }
            task
        })
        .collect()
}

fn is_bt_task(task: &Task) -> bool {
    matches!(
        task.task_type,
        crate::model::TaskType::Magnet
            | crate::model::TaskType::Bt
            | crate::model::TaskType::Metalink
    )
}

fn base64_decode(value: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(value.trim())
        .ok()
}

fn selected_indexes(task: &Task) -> Option<Vec<usize>> {
    if task.files.is_empty() || task.files.iter().all(|file| file.selected) {
        return None;
    }
    Some(
        task.files
            .iter()
            .filter(|file| file.selected)
            .map(|file| file.index)
            .collect(),
    )
}

fn restored_notifications(dir: &Path) -> Vec<Notification> {
    let path = dir.join("notifications.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

struct ManagerState {
    tasks: HashMap<String, Task>,
    jobs: HashMap<String, NativeDownload>,
    notifications: Vec<Notification>,
    last_bytes: HashMap<String, u64>,
    speed_history: HashMap<String, Vec<SpeedPoint>>,
    order: Vec<String>,
    last_tick: Instant,
}

pub struct TaskManager {
    state: Mutex<ManagerState>,
    settings: RwLock<Settings>,
    store: SettingsStore,
    events: EventBus,
    backend: EngineBackend,
    status: RwLock<EngineStatus>,
    aria2: Option<Aria2Client>,
    bt: tokio::sync::OnceCell<Arc<crate::bt_engine::BtEngine>>,
    global_limit: Arc<AtomicU64>,
    data_dir: PathBuf,
    task_store: TaskStore,
}

impl TaskManager {
    pub fn new(
        store: SettingsStore,
        settings: Settings,
        data_dir: PathBuf,
        events: EventBus,
    ) -> Arc<Self> {
        let backend = settings
            .engine
            .backend
            .parse()
            .unwrap_or(EngineBackend::Native);
        let global_limit = Arc::new(AtomicU64::new(settings.speed_limit.base.download));
        let mut status = EngineStatus::stopped(
            backend,
            settings.engine.rpc_port,
            settings.engine.listen_port,
        );
        if backend == EngineBackend::Native {
            status.state = EngineState::Ready;
            status.version = Some(format!("rotrix-native {}", env!("CARGO_PKG_VERSION")));
            status.started_at = Some(chrono::Utc::now().timestamp_millis());
        }
        if backend == EngineBackend::Rqbit {
            status.state = EngineState::Ready;
            status.version = Some(format!("librqbit {}", RQBIT_VERSION));
            status.started_at = Some(chrono::Utc::now().timestamp_millis());
        }
        let aria2 = if backend == EngineBackend::Aria2 {
            Some(Aria2Client::new(
                "127.0.0.1",
                settings.engine.rpc_port,
                settings.engine.rpc_secret.clone(),
            ))
        } else {
            None
        };
        let task_store = TaskStore::in_data_dir(&data_dir);
        let restored = restore_tasks(task_store.load());
        let order: Vec<String> = restored.iter().map(|task| task.id.clone()).collect();
        let tasks: HashMap<String, Task> = restored
            .into_iter()
            .map(|task| (task.id.clone(), task))
            .collect();
        Arc::new(Self {
            state: Mutex::new(ManagerState {
                tasks,
                jobs: HashMap::new(),
                notifications: restored_notifications(&data_dir),
                last_bytes: HashMap::new(),
                speed_history: HashMap::new(),
                order,
                last_tick: Instant::now(),
            }),
            settings: RwLock::new(settings),
            store,
            events,
            backend,
            status: RwLock::new(status),
            aria2,
            bt: tokio::sync::OnceCell::new(),
            global_limit,
            data_dir,
            task_store,
        })
    }

    pub fn events(&self) -> &EventBus {
        &self.events
    }

    pub fn backend(&self) -> EngineBackend {
        self.backend
    }

    /// Lazily start the pure-Rust BitTorrent engine. Only BT/magnet paths need
    /// it, so ordinary HTTP downloads never pay for a DHT session.
    pub async fn bt_engine(&self) -> TaskResult<Arc<crate::bt_engine::BtEngine>> {
        let dir = {
            let settings = self.settings.read().await;
            let configured = PathBuf::from(&settings.app.default_save_dir);
            if settings.app.default_save_dir.trim().is_empty() {
                default_download_dir()
            } else {
                configured
            }
        };
        self.bt
            .get_or_try_init(|| async move {
                crate::bt_engine::BtEngine::start(&dir)
                    .await
                    .map_err(TaskError::Invalid)
            })
            .await
            .cloned()
    }

    pub fn data_dir(&self) -> &PathBuf {
        &self.data_dir
    }

    pub async fn settings(&self) -> Settings {
        self.settings.read().await.clone()
    }

    pub async fn settings_store(&self) -> &SettingsStore {
        &self.store
    }

    pub fn task_store(&self) -> &TaskStore {
        &self.task_store
    }

    /// Write the task table and notifications to disk.
    pub async fn persist(&self) {
        let (tasks, notifications) = {
            let state = self.state.lock().await;
            let tasks: Vec<Task> = state
                .order
                .iter()
                .filter_map(|id| state.tasks.get(id))
                .cloned()
                .collect();
            (tasks, state.notifications.clone())
        };
        if let Err(error) = self.task_store.save(&tasks) {
            tracing::warn!(%error, "could not persist tasks");
        }
        let path = self.data_dir.join("notifications.json");
        if let Ok(text) = serde_json::to_string(&notifications) {
            let _ = std::fs::write(path, text);
        }
    }

    pub async fn engine_status(&self) -> EngineStatus {
        self.status.read().await.clone()
    }

    pub async fn replace_settings(&self, settings: Settings) -> std::io::Result<()> {
        let settings = settings.normalized();
        self.store.save(&settings)?;
        self.global_limit
            .store(self.effective_download_limit(&settings), Ordering::Relaxed);
        *self.settings.write().await = settings.clone();
        self.events.publish(
            events::SETTINGS_CHANGED,
            serde_json::json!({ "settings": settings }),
        );
        Ok(())
    }

    fn effective_download_limit(&self, settings: &Settings) -> u64 {
        compute_effective_limits(
            &settings.speed_limit,
            LimitContext {
                now: local_now(),
                video_app_running: false,
            },
        )
        .download
    }

    /// Apply the speed-limit profile. Called by the scheduler and on settings
    /// changes; publishes `event:speedLimitChanged` when the cap moves.
    pub async fn apply_speed_limit(&self) -> u64 {
        let settings = self.settings.read().await.clone();
        let limit = self.effective_download_limit(&settings);
        let previous = self.global_limit.swap(limit, Ordering::Relaxed);
        if previous != limit {
            let profile = compute_effective_limits(
                &settings.speed_limit,
                LimitContext {
                    now: local_now(),
                    video_app_running: false,
                },
            );
            self.events.publish(
                events::SPEED_LIMIT_CHANGED,
                serde_json::json!({
                    "turtle": settings.speed_limit.turtle,
                    "effective": profile,
                    "activeReason": "base",
                }),
            );
        }
        limit
    }

    pub async fn add_task(&self, uris: Vec<String>, options: AddTaskOptions) -> TaskResult<Task> {
        let uris: Vec<String> = uris
            .into_iter()
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty())
            .collect();
        if uris.is_empty() {
            return Err(TaskError::Invalid("no uri".into()));
        }
        // Motrix admits the source list before any engine or save-directory work
        // and then downloads the admitted `requestUrl`, never the raw input.
        let admitted = crate::download_source::admit_download_sources(
            &uris,
            "input",
            &crate::download_source::ALL_PROTOCOLS,
        )
        .map_err(|failure| {
            TaskError::Invalid(format!(
                "task.add.sourceErrors.{} (stage {}, source {})",
                failure.diagnostic.reason.as_str(),
                failure.stage,
                failure.index
            ))
        })?;
        let mut uris: Vec<String> = admitted
            .into_iter()
            .map(|source| source.request_url)
            .collect();
        let settings = self.settings.read().await.clone();
        let mut options = options;
        // A video page is not a file: hand it to the extractor, which answers
        // with the stream URL and a title to save it under.
        if let Some(first) = uris.first().cloned() {
            if crate::media::wants_extraction(&first, &settings.media) {
                let proxy = crate::media::proxy_url_for_download(&settings.proxy);
                let stream = crate::media::resolve(&first, &settings.media, proxy.as_deref())
                    .await
                    .map_err(|error| match error {
                        crate::media::MediaError::Disabled => {
                            TaskError::Invalid("media extraction is disabled".into())
                        }
                        other => TaskError::Invalid(other.to_string()),
                    })?;
                // The resolved stream is admitted again, the way Motrix's
                // `admitHttpSource(..., 'resolution')` does.
                let stream_url =
                    crate::download_source::admit_http_source(&stream.url, "resolution").map_err(
                        |failure| {
                            TaskError::Invalid(format!(
                                "task.add.sourceErrors.{} (stage {}, source {})",
                                failure.diagnostic.reason.as_str(),
                                failure.stage,
                                failure.index
                            ))
                        },
                    )?;
                uris = vec![stream_url];
                if options.filename.is_none() {
                    options.filename = Some(stream.filename);
                }
            }
        }
        let save_dir = options
            .save_dir
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| settings.app.default_save_dir.clone());
        let save_dir = if save_dir.trim().is_empty() {
            default_download_dir().to_string_lossy().into_owned()
        } else {
            save_dir
        };
        let task_type = crate::model::TaskType::from_uri(&uris[0]);
        if matches!(
            task_type,
            crate::model::TaskType::Magnet
                | crate::model::TaskType::Bt
                | crate::model::TaskType::Metalink
        ) && !matches!(self.backend, EngineBackend::Aria2 | EngineBackend::Rqbit)
        {
            return Err(TaskError::Invalid(
                "BitTorrent/magnet tasks need the aria2 or rqbit backend (Settings → Engine)"
                    .into(),
            ));
        }

        let id = uuid::Uuid::new_v4().to_string();
        let name = options
            .filename
            .clone()
            .or_else(|| {
                uris.first()
                    .and_then(|u| u.rsplit('/').next())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| id.clone());
        let mut task = Task::new(id.clone(), id.clone(), uris, save_dir, name);
        task.category = options.category;
        task.filename = options.filename.unwrap_or_else(|| task.name.clone());

        {
            let mut state = self.state.lock().await;
            state.order.push(id.clone());
            state.tasks.insert(id.clone(), task.clone());
        }
        self.events
            .publish(events::TASK_UPDATED, serde_json::json!({ "task": task }));
        if self.backend == EngineBackend::Rqbit
            && matches!(
                task.task_type,
                crate::model::TaskType::Magnet
                    | crate::model::TaskType::Bt
                    | crate::model::TaskType::Metalink
            )
        {
            let engine = self.bt_engine().await?;
            let uri = task.uris.first().cloned().unwrap_or_default();
            let only_files = selected_indexes(&task);
            let trackers = crate::trackers::TrackerPlans::load(&self.data_dir).plan_for(&task.id);
            let outcome = if uri.starts_with("magnet:") || uri.starts_with("http") {
                engine
                    .add_url_with_trackers(
                        &task.id,
                        &uri,
                        Some(&task.save_dir),
                        only_files,
                        false,
                        &trackers,
                    )
                    .await
            } else {
                match std::fs::read(&uri) {
                    Ok(bytes) => {
                        engine
                            .add_bytes_with_trackers(
                                &task.id,
                                bytes,
                                Some(&task.save_dir),
                                only_files,
                                false,
                                &trackers,
                            )
                            .await
                    }
                    Err(error) => Err(error.to_string()),
                }
            };
            match outcome {
                Ok(snapshot) => {
                    let mut updated = task.clone();
                    snapshot.apply(&mut updated);
                    if !snapshot.name.is_empty() {
                        updated.name = snapshot.name.clone();
                        updated.filename = snapshot.name;
                    }
                    updated.touch();
                    self.replace_task(updated.clone()).await;
                    task = updated;
                }
                Err(message) => {
                    let mut updated = task.clone();
                    updated.status = TaskStatus::Error;
                    updated.error_message = Some(message);
                    updated.touch();
                    self.replace_task(updated.clone()).await;
                    task = updated;
                }
            }
        }
        self.scheduler_tick().await;
        Ok(task)
    }

    async fn replace_task(&self, task: Task) {
        {
            let mut state = self.state.lock().await;
            state.tasks.insert(task.id.clone(), task.clone());
        }
        self.events
            .publish(events::TASK_UPDATED, serde_json::json!({ "task": task }));
        self.persist().await;
    }

    /// The already-started engine, if a BT task has run in this session.
    pub fn started_bt_engine(&self) -> Option<Arc<crate::bt_engine::BtEngine>> {
        self.bt.get().cloned()
    }

    /// Add a BitTorrent task from a base64 `.torrent` payload (aria2 backend).
    pub async fn add_torrent_base64(
        &self,
        base64: &str,
        options: AddTaskOptions,
    ) -> TaskResult<Task> {
        if self.backend == EngineBackend::Rqbit {
            let bytes = base64_decode(base64)
                .ok_or_else(|| TaskError::Invalid("invalid base64 payload".into()))?;
            let meta = crate::torrent::parse_torrent(&bytes)
                .map_err(|error| TaskError::Invalid(error.to_string()))?;
            let name = meta
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or("torrent")
                .to_string();
            let save_dir = match options.save_dir {
                Some(dir) => dir,
                None => self.settings.read().await.app.default_save_dir.clone(),
            };
            let id = uuid::Uuid::new_v4().to_string();
            let mut task = Task::new(
                id.clone(),
                id.clone(),
                vec![format!("torrent://{name}")],
                save_dir.clone(),
                name.clone(),
            );
            task.task_type = crate::model::TaskType::Bt;
            task.kind = crate::model::TaskKind::Bt;
            task.filename = options.filename.clone().unwrap_or(name);
            task.category = options.category;
            task.status = TaskStatus::Queued;
            {
                let mut state = self.state.lock().await;
                state.order.push(id.clone());
                state.tasks.insert(id.clone(), task.clone());
            }
            self.events
                .publish(events::TASK_UPDATED, serde_json::json!({ "task": task }));
            let engine = self.bt_engine().await?;
            let trackers = crate::trackers::TrackerPlans::load(&self.data_dir).plan_for(&task.id);
            let mut updated = task.clone();
            match engine
                .add_bytes_with_trackers(&task.id, bytes, Some(&save_dir), None, false, &trackers)
                .await
            {
                Ok(snapshot) => snapshot.apply(&mut updated),
                Err(message) => {
                    updated.status = TaskStatus::Error;
                    updated.error_message = Some(message);
                }
            }
            updated.touch();
            self.replace_task(updated.clone()).await;
            return Ok(updated);
        }
        if self.backend != EngineBackend::Aria2 {
            return Err(TaskError::Invalid(
                "torrent tasks need the aria2 or rqbit backend".into(),
            ));
        }
        let settings = self.settings.read().await.clone();
        let save_dir = options
            .save_dir
            .unwrap_or_else(|| settings.app.default_save_dir.clone());
        let client = self.aria2.as_ref().expect("aria2 client");
        let gid = client
            .add_torrent(base64, serde_json::json!({ "dir": save_dir }))
            .await
            .map_err(|e| TaskError::Engine(e.to_string()))?;
        let id = uuid::Uuid::new_v4().to_string();
        let mut task = Task::new(
            id.clone(),
            gid,
            vec!["torrent://".into()],
            save_dir,
            "torrent".into(),
        );
        task.task_type = crate::model::TaskType::Bt;
        task.kind = crate::model::TaskKind::Bt;
        task.status = TaskStatus::Downloading;
        {
            let mut state = self.state.lock().await;
            state.order.push(id.clone());
            state.tasks.insert(id.clone(), task.clone());
        }
        self.events
            .publish(events::TASK_UPDATED, serde_json::json!({ "task": task }));
        self.persist().await;
        Ok(task)
    }

    pub async fn task(&self, id: &str) -> Option<Task> {
        self.state.lock().await.tasks.get(id).cloned()
    }

    pub async fn list_tasks(&self, filter: Option<&str>, search: Option<&str>) -> Vec<Task> {
        let state = self.state.lock().await;
        let mut tasks: Vec<Task> = state
            .order
            .iter()
            .filter_map(|id| state.tasks.get(id))
            .filter(|task| match filter.unwrap_or("all") {
                "active" => matches!(
                    task.status,
                    TaskStatus::Downloading
                        | TaskStatus::Seeding
                        | TaskStatus::Queued
                        | TaskStatus::Finalizing
                        | TaskStatus::FetchingMetadata
                ),
                "completed" => task.status == TaskStatus::Completed,
                "error" => task.status == TaskStatus::Error,
                "stopped" => matches!(
                    task.status,
                    TaskStatus::Paused | TaskStatus::Completed | TaskStatus::Error
                ),
                _ => true,
            })
            .filter(|task| match search {
                Some(query) if !query.is_empty() => {
                    let q = query.to_ascii_lowercase();
                    task.name.to_ascii_lowercase().contains(&q)
                        || task.filename.to_ascii_lowercase().contains(&q)
                        || task
                            .uris
                            .iter()
                            .any(|u| u.to_ascii_lowercase().contains(&q))
                }
                _ => true,
            })
            .cloned()
            .collect();
        tasks.sort_by_key(|task| std::cmp::Reverse(task.created_at));
        tasks
    }

    pub async fn task_speed_history(&self, id: &str) -> Vec<SpeedPoint> {
        let state = self.state.lock().await;
        state.speed_history.get(id).cloned().unwrap_or_default()
    }

    pub async fn set_selected_files(&self, id: &str, indexes: &[usize]) -> TaskResult<Task> {
        if let Some(engine) = self.started_bt_engine() {
            let _ = engine.set_only_files(id, indexes).await;
        }
        let mut state = self.state.lock().await;
        let task = state
            .tasks
            .get_mut(id)
            .ok_or_else(|| TaskError::NotFound(id.to_string()))?;
        for (index, file) in task.files.iter_mut().enumerate() {
            file.selected = indexes.contains(&index);
        }
        task.touch();
        Ok(task.clone())
    }

    pub async fn pause(&self, id: &str) -> TaskResult<Task> {
        {
            let state = self.state.lock().await;
            if let Some(job) = state.jobs.get(id) {
                job.pause();
            }
        }
        if let Some(client) = &self.aria2 {
            let gid = self.gid_for(id).await;
            if let Some(gid) = gid {
                let _ = client.pause(&gid).await;
            }
        }
        if let Some(engine) = self.started_bt_engine() {
            let _ = engine.pause(id).await;
        }
        self.mutate(id, |task| {
            if !task.status.is_terminal() {
                task.status = TaskStatus::Paused;
                task.download_speed = 0;
                task.upload_speed = 0;
                task.connections = 0;
            }
        })
        .await
    }

    pub async fn resume(&self, id: &str) -> TaskResult<Task> {
        {
            let state = self.state.lock().await;
            if let Some(job) = state.jobs.get(id) {
                job.resume();
            }
        }
        if let Some(client) = &self.aria2 {
            if let Some(gid) = self.gid_for(id).await {
                let _ = client.unpause(&gid).await;
            }
        }
        if let Some(engine) = self.started_bt_engine() {
            let _ = engine.resume(id).await;
        }
        let updated = self
            .mutate(id, |task| {
                if task.status == TaskStatus::Paused {
                    task.status = TaskStatus::Queued;
                }
            })
            .await?;
        self.scheduler_tick().await;
        Ok(updated)
    }

    pub async fn pause_all(&self) -> Vec<Task> {
        let ids = self.all_ids().await;
        let mut out = Vec::new();
        for id in ids {
            if let Ok(task) = self.pause(&id).await {
                out.push(task);
            }
        }
        out
    }

    pub async fn resume_all(&self) -> Vec<Task> {
        let ids = self.all_ids().await;
        let mut out = Vec::new();
        for id in ids {
            if let Ok(task) = self.resume(&id).await {
                out.push(task);
            }
        }
        out
    }

    pub async fn remove(&self, id: &str, delete_file: bool) -> TaskResult<Task> {
        let job = {
            let state = self.state.lock().await;
            state.jobs.get(id).cloned()
        };
        if let Some(report) = job {
            report.remove();
        }
        if let Some(client) = &self.aria2 {
            if let Some(gid) = self.gid_for(id).await {
                let _ = client.remove(&gid).await;
            }
        }
        if let Some(engine) = self.started_bt_engine() {
            let _ = engine.remove(id, delete_file).await;
        }
        let mut state = self.state.lock().await;
        let task = state
            .tasks
            .remove(id)
            .ok_or_else(|| TaskError::NotFound(id.to_string()))?;
        state.jobs.remove(id);
        state.last_bytes.remove(id);
        state.speed_history.remove(id);
        state.order.retain(|existing| existing != id);
        drop(state);
        if delete_file && !task.disk_path.is_empty() {
            let _ = tokio::fs::remove_file(&task.disk_path).await;
            let _ = crate::native::remove_partial(std::path::Path::new(&task.disk_path)).await;
        }
        let mut removed = task.clone();
        removed.status = TaskStatus::Removed;
        self.events
            .publish(events::TASK_UPDATED, serde_json::json!({ "task": removed }));
        self.persist().await;
        Ok(removed)
    }

    pub async fn clear_stopped(&self) -> usize {
        let ids = {
            let state = self.state.lock().await;
            state
                .tasks
                .values()
                .filter(|task| task.status.is_terminal() || task.status == TaskStatus::Paused)
                .map(|task| task.id.clone())
                .collect::<Vec<_>>()
        };
        let mut count = 0;
        for id in ids {
            if self.remove(&id, false).await.is_ok() {
                count += 1;
            }
        }
        count
    }

    pub async fn stats(&self) -> GlobalStats {
        let state = self.state.lock().await;
        let mut stats = GlobalStats::default();
        for task in state.tasks.values() {
            stats.total_download_speed += task.download_speed;
            stats.total_upload_speed += task.upload_speed;
            match task.status {
                TaskStatus::Downloading | TaskStatus::Seeding | TaskStatus::Finalizing => {
                    stats.active_tasks += 1
                }
                TaskStatus::Queued | TaskStatus::FetchingMetadata | TaskStatus::MetadataReady => {
                    stats.waiting_tasks += 1
                }
                _ => stats.stopped_tasks += 1,
            }
        }
        stats
    }

    pub async fn notifications(&self) -> Vec<Notification> {
        let state = self.state.lock().await;
        state.notifications.iter().rev().cloned().collect()
    }

    pub async fn unread_notifications(&self) -> usize {
        let state = self.state.lock().await;
        state.notifications.iter().filter(|n| !n.read).count()
    }

    pub async fn mark_notification_read(&self, id: Option<&str>) -> usize {
        let mut state = self.state.lock().await;
        let mut count = 0;
        for notification in state.notifications.iter_mut() {
            if id.map(|wanted| wanted == notification.id).unwrap_or(true) && !notification.read {
                notification.read = true;
                count += 1;
            }
        }
        if count > 0 {
            self.events
                .publish(events::NOTIFICATIONS_CHANGED, serde_json::json!({}));
        }
        count
    }

    pub async fn clear_notifications(&self) -> usize {
        let mut state = self.state.lock().await;
        let count = state.notifications.len();
        state.notifications.clear();
        drop(state);
        if count > 0 {
            self.events
                .publish(events::NOTIFICATIONS_CHANGED, serde_json::json!({}));
        }
        count
    }

    async fn push_notification(
        &self,
        kind: &str,
        level: NotificationLevel,
        title: String,
        body: String,
        task_id: Option<String>,
    ) {
        let notification = Notification {
            id: uuid::Uuid::new_v4().to_string(),
            kind: kind.to_string(),
            level,
            title,
            body,
            task_id,
            created_at: chrono::Utc::now().timestamp_millis(),
            read: false,
        };
        {
            let mut state = self.state.lock().await;
            state.notifications.push(notification.clone());
            if state.notifications.len() > 500 {
                let overflow = state.notifications.len() - 500;
                state.notifications.drain(0..overflow);
            }
        }
        self.events.publish(
            events::NOTIFICATION_ADDED,
            serde_json::json!({ "notification": notification }),
        );
        self.events
            .publish(events::NOTIFICATIONS_CHANGED, serde_json::json!({}));
    }

    async fn all_ids(&self) -> Vec<String> {
        self.state.lock().await.order.clone()
    }

    async fn gid_for(&self, id: &str) -> Option<String> {
        self.state
            .lock()
            .await
            .tasks
            .get(id)
            .map(|task| task.engine_task_id.clone())
    }

    pub async fn mutate<F>(&self, id: &str, change: F) -> TaskResult<Task>
    where
        F: FnOnce(&mut Task),
    {
        let task = {
            let mut state = self.state.lock().await;
            let task = state
                .tasks
                .get_mut(id)
                .ok_or_else(|| TaskError::NotFound(id.to_string()))?;
            change(task);
            task.touch();
            task.clone()
        };
        self.events
            .publish(events::TASK_UPDATED, serde_json::json!({ "task": task }));
        self.persist().await;
        Ok(task)
    }

    /// One scheduler pass: start queued work, mirror native job state, sample
    /// speeds and publish `event:taskUpdated` / `event:statsUpdated`.
    pub async fn scheduler_tick(&self) {
        let settings = self.settings.read().await.clone();
        let limit = settings.engine.max_concurrent_downloads as usize;
        let global_limit = self.global_limit.load(Ordering::Relaxed);

        let (snapshots, queued, active_count) = {
            let state = self.state.lock().await;
            let snapshots: Vec<(String, NativeSnapshot)> = state
                .jobs
                .iter()
                .map(|(id, job)| (id.clone(), job.snapshot()))
                .collect();
            let queued: Vec<String> = state
                .order
                .iter()
                .filter(|id| {
                    state
                        .tasks
                        .get(*id)
                        .map(|task| task.status == TaskStatus::Queued)
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            let active = state
                .tasks
                .values()
                .filter(|task| task.status == TaskStatus::Downloading)
                .count();
            (snapshots, queued, active)
        };

        if let Some(engine) = self.started_bt_engine() {
            let bt_ids: Vec<String> = {
                let state = self.state.lock().await;
                state
                    .order
                    .iter()
                    .filter(|id| state.tasks.get(*id).map(is_bt_task).unwrap_or(false))
                    .cloned()
                    .collect()
            };
            for id in bt_ids {
                let Some(snapshot) = engine.snapshot(&id).await else {
                    continue;
                };
                let (updated, changed) = {
                    let mut state = self.state.lock().await;
                    let Some(task) = state.tasks.get_mut(&id) else {
                        continue;
                    };
                    let before = task.status;
                    snapshot.apply(task);
                    if task.progress >= 1.0 && task.finished_at.is_none() {
                        task.finished_at = Some(chrono::Utc::now().timestamp_millis());
                    }
                    task.touch();
                    (task.clone(), before != task.status)
                };
                if changed {
                    self.events
                        .publish(events::TASK_UPDATED, serde_json::json!({ "task": updated }));
                }
            }
        }

        // Start queued tasks up to the concurrency cap.
        if self.backend == EngineBackend::Native {
            let mut slots = limit.saturating_sub(active_count);
            for id in queued {
                if slots == 0 {
                    break;
                }
                let Some(task) = self.task(&id).await else {
                    continue;
                };
                if task.status != TaskStatus::Queued {
                    continue;
                }
                let spec = DownloadSpec {
                    id: id.clone(),
                    uris: task.uris.clone(),
                    save_dir: PathBuf::from(&task.save_dir),
                    filename: Some(task.filename.clone()),
                    connections: settings.engine.max_connection_per_server as usize,
                    min_split_size: settings.engine.min_split_size,
                    user_agent: settings.engine.user_agent.clone(),
                    max_tries: settings.engine.max_tries,
                    retry_wait: settings.engine.retry_wait,
                    global_limit: self.global_limit.clone(),
                };
                let job = NativeDownload::start(spec);
                {
                    let mut state = self.state.lock().await;
                    state.jobs.insert(id.clone(), job);
                    if let Some(task) = state.tasks.get_mut(&id) {
                        task.status = TaskStatus::Downloading;
                        task.touch();
                    }
                }
                slots -= 1;
            }
        }

        // Mirror native job snapshots into tasks.
        enum Notify {
            Complete { id: String, name: String },
            Failed { id: String, message: String },
        }
        let mut notifications: Vec<Notify> = Vec::new();
        let mut updates: Vec<Task> = Vec::new();

        for (id, snapshot) in snapshots {
            let mut state = self.state.lock().await;
            let elapsed_ms = state.last_tick.elapsed().as_millis().max(1) as f64;
            state.last_tick = Instant::now();
            let previous = *state.last_bytes.get(&id).unwrap_or(&0);
            let delta = snapshot.downloaded_bytes.saturating_sub(previous);
            state
                .last_bytes
                .insert(id.clone(), snapshot.downloaded_bytes);

            let Some(previous_status) = state.tasks.get(&id).map(|task| task.status) else {
                continue;
            };
            let (updated, point) = {
                let task = state.tasks.get_mut(&id).expect("checked above");
                task.total_bytes = snapshot.total_bytes;
                task.downloaded_bytes = snapshot.downloaded_bytes;
                task.connections = snapshot.connections;
                task.download_speed = (delta as f64 * 1000.0 / elapsed_ms) as u64;
                if !snapshot.filename.is_empty() {
                    task.filename = snapshot.filename.clone();
                    task.name = snapshot.filename.clone();
                }
                if !snapshot.disk_path.is_empty() {
                    task.disk_path = snapshot.disk_path.clone();
                }
                task.status = match snapshot.state.as_str() {
                    "active" => TaskStatus::Downloading,
                    "paused" => TaskStatus::Paused,
                    "complete" => TaskStatus::Completed,
                    "error" => TaskStatus::Error,
                    "removed" => TaskStatus::Removed,
                    _ => TaskStatus::Queued,
                };
                if task.status == TaskStatus::Error {
                    task.error_message = snapshot.error.clone();
                }
                if task.status == TaskStatus::Completed && task.finished_at.is_none() {
                    task.finished_at = Some(chrono::Utc::now().timestamp_millis());
                }
                task.recompute();
                task.touch();
                let point = SpeedPoint {
                    t: chrono::Utc::now().timestamp_millis(),
                    down: task.download_speed,
                    up: task.upload_speed,
                };
                (task.clone(), point)
            };

            let history = state.speed_history.entry(id.clone()).or_default();
            history.push(point);
            if history.len() > 120 {
                let overflow = history.len() - 120;
                history.drain(0..overflow);
            }
            updates.push(updated.clone());
            if updated.status == TaskStatus::Completed && previous_status != TaskStatus::Completed {
                notifications.push(Notify::Complete {
                    id: id.clone(),
                    name: updated.filename.clone(),
                });
            } else if updated.status == TaskStatus::Error && previous_status != TaskStatus::Error {
                notifications.push(Notify::Failed {
                    id: id.clone(),
                    message: updated
                        .error_message
                        .clone()
                        .unwrap_or_else(|| "download failed".into()),
                });
            }
            drop(state);
        }

        for notification in notifications {
            match notification {
                Notify::Complete { id, name } => {
                    self.push_notification(
                        "taskComplete",
                        NotificationLevel::Success,
                        "Download complete".into(),
                        name,
                        Some(id),
                    )
                    .await;
                }
                Notify::Failed { id, message } => {
                    self.push_notification(
                        "taskError",
                        NotificationLevel::Error,
                        "Download failed".into(),
                        message,
                        Some(id),
                    )
                    .await;
                }
            }
        }

        for task in updates {
            self.events
                .publish(events::TASK_UPDATED, serde_json::json!({ "task": task }));
        }

        let stats = self.stats().await;
        self.events
            .publish(events::STATS_UPDATED, serde_json::json!({ "stats": stats }));

        if let Some(client) = &self.aria2 {
            self.poll_aria2(client, &settings).await;
        }
        let _ = global_limit;
    }

    async fn poll_aria2(&self, client: &Aria2Client, _settings: &Settings) {
        let ids: Vec<(String, String)> = {
            let state = self.state.lock().await;
            state
                .tasks
                .values()
                .filter(|task| {
                    task.status == TaskStatus::Downloading || task.status == TaskStatus::Queued
                })
                .map(|task| (task.id.clone(), task.engine_task_id.clone()))
                .collect()
        };
        for (id, gid) in ids {
            let Ok(status) = client.tell_status(&gid).await else {
                continue;
            };
            let mut state = self.state.lock().await;
            let Some(task) = state.tasks.get_mut(&id) else {
                continue;
            };
            task.total_bytes = status.total_length;
            task.downloaded_bytes = status.completed_length;
            task.uploaded_bytes = status.upload_length;
            task.download_speed = status.download_speed;
            task.upload_speed = status.upload_speed;
            task.connections = status.connections as u32;
            task.status = match status.status.as_str() {
                "active" => TaskStatus::Downloading,
                "waiting" => TaskStatus::Queued,
                "paused" => TaskStatus::Paused,
                "complete" => TaskStatus::Completed,
                "error" => TaskStatus::Error,
                "removed" => TaskStatus::Removed,
                _ => task.status,
            };
            if let Some(name) = status.first_file_name() {
                task.filename = name;
            }
            if let Some(dir) = status.dir {
                task.disk_path = format!("{dir}/{}", task.filename);
            }
            task.error_message = status.error_message.clone();
            task.recompute();
            task.touch();
            let update = task.clone();
            drop(state);
            self.events
                .publish(events::TASK_UPDATED, serde_json::json!({ "task": update }));
        }
    }

    /// Background loop: scheduler + speed-limit schedule. Returns a handle that
    /// stops the loop when dropped/aborted.
    pub fn start_background(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let manager = self.clone();
        tokio::spawn(async move {
            let mut ticks: u64 = 0;
            loop {
                manager.scheduler_tick().await;
                if ticks % 60 == 0 {
                    manager.apply_speed_limit().await;
                }
                if ticks % 5 == 0 {
                    manager.persist().await;
                }
                ticks = ticks.wrapping_add(1);
                tokio::time::sleep(Duration::from_millis(1000)).await;
            }
        })
    }

    /// Publish the engine status when the engine transitions.
    pub async fn set_engine_status(&self, status: EngineStatus) {
        let previous = {
            let mut guard = self.status.write().await;
            let previous = guard.state;
            *guard = status.clone();
            previous
        };
        if previous != status.state {
            self.events.publish(
                events::ENGINE_STATE_CHANGED,
                serde_json::json!({ "status": status }),
            );
        }
    }

    pub fn event_bus(&self) -> &EventBus {
        &self.events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn manager() -> (Arc<TaskManager>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::in_data_dir(dir.path());
        let mut settings = Settings::default();
        settings.app.default_save_dir = dir.path().to_string_lossy().into_owned();
        (
            TaskManager::new(store, settings, dir.path().to_path_buf(), EventBus::new()),
            dir,
        )
    }

    /// A stand-in yt-dlp that answers with a fixed dump, so the extractor path
    /// is exercised without the network.
    #[cfg(unix)]
    fn stub_ytdlp(dir: &std::path::Path, body: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("yt-dlp-stub.sh");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn a_video_page_is_resolved_into_its_stream() {
        let dir = tempfile::tempdir().unwrap();
        let dump = r#"{"id":"abc","title":"A Video","ext":"mp4","formats":[
            {"format_id":"22","ext":"mp4","height":720,"vcodec":"avc1","acodec":"mp4a","tbr":1500.0,"url":"https://cdn.example/stream/22.mp4"}],
            "http_headers":{"User-Agent":"UA","Referer":"https://www.youtube.com/"}}"#;
        let binary = stub_ytdlp(
            dir.path(),
            &format!("#!/bin/sh\ncat <<'JSON'\n{dump}\nJSON\n"),
        );

        let store = SettingsStore::in_data_dir(dir.path());
        let mut settings = Settings::default();
        settings.app.default_save_dir = dir.path().to_string_lossy().into_owned();
        settings.media.ytdlp_enabled = true;
        settings.media.ytdlp_binary_path = binary;
        let manager = TaskManager::new(store, settings, dir.path().to_path_buf(), EventBus::new());

        let task = manager
            .add_task(
                vec!["https://www.youtube.com/watch?v=abc".into()],
                AddTaskOptions::default(),
            )
            .await
            .expect("the page resolves");
        assert_eq!(
            task.uris,
            vec!["https://cdn.example/stream/22.mp4".to_string()]
        );
        assert_eq!(task.filename, "A Video.mp4");
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn a_failing_extractor_reports_why() {
        let dir = tempfile::tempdir().unwrap();
        let binary = stub_ytdlp(
            dir.path(),
            "#!/bin/sh\necho 'ERROR: Unsupported URL' >&2\nexit 1\n",
        );

        let store = SettingsStore::in_data_dir(dir.path());
        let mut settings = Settings::default();
        settings.app.default_save_dir = dir.path().to_string_lossy().into_owned();
        settings.media.ytdlp_enabled = true;
        settings.media.ytdlp_binary_path = binary;
        let manager = TaskManager::new(store, settings, dir.path().to_path_buf(), EventBus::new());

        let error = manager
            .add_task(
                vec!["https://www.youtube.com/watch?v=abc".into()],
                AddTaskOptions::default(),
            )
            .await
            .expect_err("the extractor fails");
        assert!(error.to_string().contains("Unsupported URL"), "{error}");
        assert!(manager.list_tasks(None, None).await.is_empty());
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn extraction_off_keeps_the_link_as_a_plain_download() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::in_data_dir(dir.path());
        let mut settings = Settings::default();
        settings.app.default_save_dir = dir.path().to_string_lossy().into_owned();
        let manager = TaskManager::new(store, settings, dir.path().to_path_buf(), EventBus::new());
        let task = manager
            .add_task(
                vec!["https://www.youtube.com/watch?v=abc".into()],
                AddTaskOptions::default(),
            )
            .await
            .expect("a task is still created");
        assert_eq!(
            task.uris,
            vec!["https://www.youtube.com/watch?v=abc".to_string()]
        );
    }

    async fn rqbit_manager() -> (Arc<TaskManager>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::in_data_dir(dir.path());
        let mut settings = Settings::default();
        settings.app.default_save_dir = dir.path().to_string_lossy().into_owned();
        settings.engine.backend = "rqbit".into();
        (
            TaskManager::new(store, settings, dir.path().to_path_buf(), EventBus::new()),
            dir,
        )
    }

    #[tokio::test]
    async fn rqbit_backend_adds_and_tracks_a_torrent() {
        let (manager, dir) = rqbit_manager().await;
        let payload = dir.path().join("payload.bin");
        std::fs::write(&payload, vec![7u8; 24 * 1024]).unwrap();
        let created = crate::torrent::create_torrent(
            &payload,
            &crate::torrent::CreateTorrentOptions::default(),
        )
        .unwrap();
        use base64::Engine;
        let base64 = base64::engine::general_purpose::STANDARD.encode(&created.bytes);

        let task = manager
            .add_torrent_base64(
                &base64,
                AddTaskOptions {
                    save_dir: Some(dir.path().to_string_lossy().into_owned()),
                    filename: None,
                    category: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(task.task_type, crate::model::TaskType::Bt);
        assert_eq!(manager.backend(), EngineBackend::Rqbit);
        let engine = manager.started_bt_engine().expect("engine started");
        let snapshot = engine.snapshot(&task.id).await.expect("managed torrent");
        assert!(!snapshot.info_hash.is_empty());
        assert_eq!(snapshot.files.len(), 1);
        assert!(snapshot.total_bytes >= 24 * 1024);

        let paused = manager.pause(&task.id).await.unwrap();
        assert_eq!(paused.status, TaskStatus::Paused);
        let resumed = manager.resume(&task.id).await.unwrap();
        assert_ne!(resumed.status, TaskStatus::Error);
        let removed = manager.remove(&task.id, false).await.unwrap();
        assert_eq!(removed.id, task.id);
    }

    #[tokio::test]
    async fn add_pause_resume_remove_lifecycle() {
        let (manager, _dir) = manager().await;
        let task = manager
            .add_task(
                vec!["https://example.com/a.bin".into()],
                AddTaskOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(task.status, TaskStatus::Queued);
        let paused = manager.pause(&task.id).await.unwrap();
        assert_eq!(paused.status, TaskStatus::Paused);
        let resumed = manager.resume(&task.id).await.unwrap();
        assert!(matches!(
            resumed.status,
            TaskStatus::Queued | TaskStatus::Downloading
        ));
        assert_eq!(manager.list_tasks(None, None).await.len(), 1);
        manager.remove(&task.id, false).await.unwrap();
        assert!(manager.list_tasks(None, None).await.is_empty());
    }

    #[tokio::test]
    async fn filters_and_search() {
        let (manager, _dir) = manager().await;
        manager
            .add_task(
                vec!["https://a.test/ubuntu.iso".into()],
                AddTaskOptions::default(),
            )
            .await
            .unwrap();
        manager
            .add_task(
                vec!["https://a.test/debian.iso".into()],
                AddTaskOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(manager.list_tasks(None, Some("ubuntu")).await.len(), 1);
        assert_eq!(manager.list_tasks(Some("completed"), None).await.len(), 0);
        assert_eq!(manager.list_tasks(Some("active"), None).await.len(), 2);
    }

    #[tokio::test]
    async fn tasks_and_notifications_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::in_data_dir(dir.path());
        let settings = store.load();
        let events = EventBus::new();
        let manager = TaskManager::new(
            store.clone(),
            settings.clone(),
            dir.path().to_path_buf(),
            events.clone(),
        );
        let task = manager
            .add_task(
                vec!["https://a.test/restart.iso".into()],
                AddTaskOptions::default(),
            )
            .await
            .unwrap();
        manager.pause(&task.id).await.unwrap();
        manager.persist().await;

        let reopened = TaskManager::new(store, settings, dir.path().to_path_buf(), events);
        let restored = reopened
            .task(&task.id)
            .await
            .expect("task restored after restart");
        assert_eq!(restored.filename, task.filename);
        assert_eq!(restored.status, TaskStatus::Paused);
    }

    #[tokio::test]
    async fn add_task_downloads_the_admitted_request_url() {
        let (manager, _dir) = manager().await;
        let task = manager
            .add_task(
                vec!["HTTPS://EXAMPLE.COM:443/a?b=%2f".into()],
                AddTaskOptions::default(),
            )
            .await
            .expect("a canonical web URL is admitted");
        assert_eq!(task.uris, vec!["https://example.com/a?b=%2f".to_string()]);
    }

    #[tokio::test]
    async fn add_task_refuses_sources_motrix_refuses() {
        let (manager, _dir) = manager().await;
        for (uri, reason) in [
            ("javascript:alert(1)", "unsupportedProtocol"),
            ("https://user:pass@a/f", "credentialsInUrl"),
            ("https://a/a/../b", "ambiguousStructure"),
            ("magnet:?xt=urn:btih:bad", "invalidMagnet"),
            ("https://a:70000/f", "invalidPort"),
        ] {
            let error = manager
                .add_task(vec![uri.into()], AddTaskOptions::default())
                .await
                .expect_err("admission refuses it");
            assert!(
                error.to_string().contains(reason),
                "{uri} -> {error} (want {reason})"
            );
        }
        assert!(manager.list_tasks(None, None).await.is_empty());
    }

    #[tokio::test]
    async fn add_task_refuses_mixed_protocol_mirrors() {
        let (manager, _dir) = manager().await;
        let error = manager
            .add_task(
                vec!["https://a/f.bin".into(), "ftp://b/f.bin".into()],
                AddTaskOptions::default(),
            )
            .await
            .expect_err("families cannot mix");
        assert!(error.to_string().contains("mixedProtocols"), "{error}");
    }

    #[tokio::test]
    async fn rejects_empty_uri_and_bt_on_native() {
        let (manager, _dir) = manager().await;
        assert!(manager
            .add_task(vec!["  ".into()], AddTaskOptions::default())
            .await
            .is_err());
        assert!(manager
            .add_task(
                vec!["magnet:?xt=urn:btih:abc".into()],
                AddTaskOptions::default()
            )
            .await
            .is_err());
    }
}
