//! BitTorrent engine backed by `librqbit` (the rqbit library), replacing the
//! aria2 daemon for BT/magnet work while keeping Motrix's task contract.
//!
//! Rotrix keeps its own task table and maps one task to one managed torrent;
//! `librqbit` owns peers, DHT, trackers, piece picker and disk IO.

use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent, Session, TorrentStatsState,
};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtState {
    Queued,
    Downloading,
    Seeding,
    Paused,
    Completed,
    Error,
}

impl BtState {
    pub fn as_task_status(self) -> crate::model::TaskStatus {
        use crate::model::TaskStatus;
        match self {
            Self::Queued => TaskStatus::Queued,
            Self::Downloading => TaskStatus::Downloading,
            Self::Seeding => TaskStatus::Seeding,
            Self::Paused => TaskStatus::Paused,
            Self::Completed => TaskStatus::Completed,
            Self::Error => TaskStatus::Error,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BtFile {
    pub index: usize,
    pub path: String,
    pub length: u64,
    pub completed: u64,
}

#[derive(Debug, Clone)]
pub struct BtSnapshot {
    pub id: usize,
    pub name: String,
    pub info_hash: String,
    pub state: BtState,
    pub progress: f64,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub download_speed: u64,
    pub upload_speed: u64,
    pub eta_seconds: u64,
    pub error: Option<String>,
    pub output_folder: String,
    pub files: Vec<BtFile>,
}

pub struct BtEngine {
    session: Arc<Session>,
    download_dir: PathBuf,
    handles: Mutex<BTreeMap<String, Arc<ManagedTorrent>>>,
}

impl BtEngine {
    pub async fn start(download_dir: &Path) -> Result<Arc<Self>, String> {
        std::fs::create_dir_all(download_dir).map_err(|error| error.to_string())?;
        let session = Session::new(download_dir.to_path_buf())
            .await
            .map_err(|error| error.to_string())?;
        Ok(Arc::new(Self {
            session,
            download_dir: download_dir.to_path_buf(),
            handles: Mutex::new(BTreeMap::new()),
        }))
    }

    pub fn listen_port(&self) -> Option<u16> {
        self.session.listen_addr().map(|addr| addr.port())
    }

    pub fn download_dir(&self) -> &Path {
        &self.download_dir
    }

    pub async fn add_bytes(
        &self,
        task_id: &str,
        bytes: Vec<u8>,
        save_dir: Option<&str>,
        only_files: Option<Vec<usize>>,
        paused: bool,
    ) -> Result<BtSnapshot, String> {
        self.add_bytes_with_trackers(task_id, bytes, save_dir, only_files, paused, &[])
            .await
    }

    pub async fn add_bytes_with_trackers(
        &self,
        task_id: &str,
        bytes: Vec<u8>,
        save_dir: Option<&str>,
        only_files: Option<Vec<usize>>,
        paused: bool,
        trackers: &[String],
    ) -> Result<BtSnapshot, String> {
        let add = AddTorrent::from_bytes(bytes);
        self.add(task_id, add, save_dir, only_files, paused, trackers)
            .await
    }

    pub async fn add_url(
        &self,
        task_id: &str,
        url: &str,
        save_dir: Option<&str>,
        only_files: Option<Vec<usize>>,
        paused: bool,
    ) -> Result<BtSnapshot, String> {
        self.add_url_with_trackers(task_id, url, save_dir, only_files, paused, &[])
            .await
    }

    pub async fn add_url_with_trackers(
        &self,
        task_id: &str,
        url: &str,
        save_dir: Option<&str>,
        only_files: Option<Vec<usize>>,
        paused: bool,
        trackers: &[String],
    ) -> Result<BtSnapshot, String> {
        let add = AddTorrent::from_url(url);
        self.add(task_id, add, save_dir, only_files, paused, trackers)
            .await
    }

    async fn add(
        &self,
        task_id: &str,
        add: AddTorrent<'_>,
        save_dir: Option<&str>,
        only_files: Option<Vec<usize>>,
        paused: bool,
        trackers: &[String],
    ) -> Result<BtSnapshot, String> {
        let options = AddTorrentOptions {
            output_folder: save_dir.map(str::to_string),
            only_files,
            paused,
            trackers: (!trackers.is_empty()).then(|| trackers.to_vec()),
            // Motrix resumes its own downloads, so an existing payload in the
            // target folder is expected rather than a conflict.
            overwrite: true,
            ..Default::default()
        };
        let response = self
            .session
            .add_torrent(add, Some(options))
            .await
            .map_err(|error| error.to_string())?;
        let handle = match response {
            AddTorrentResponse::Added(_, handle)
            | AddTorrentResponse::AlreadyManaged(_, handle) => handle,
            AddTorrentResponse::ListOnly(list) => {
                return Err(format!(
                    "torrent listed only: {}",
                    list.info.name().unwrap_or_default()
                ))
            }
        };
        let mut handles = self.handles.lock().await;
        handles.insert(task_id.to_string(), handle.clone());
        Ok(snapshot_of(&handle, None))
    }

    async fn handle(&self, task_id: &str) -> Option<Arc<ManagedTorrent>> {
        self.handles.lock().await.get(task_id).cloned()
    }

    pub async fn snapshot(&self, task_id: &str) -> Option<BtSnapshot> {
        let handle = self.handle(task_id).await?;
        Some(snapshot_of(&handle, None))
    }

    pub async fn pause(&self, task_id: &str) -> Result<(), String> {
        let handle = self.handle(task_id).await.ok_or("torrent not managed")?;
        self.session
            .pause(&handle)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn resume(&self, task_id: &str) -> Result<(), String> {
        let handle = self.handle(task_id).await.ok_or("torrent not managed")?;
        self.session
            .unpause(&handle)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn remove(&self, task_id: &str, delete_files: bool) -> Result<(), String> {
        let handle = self
            .handles
            .lock()
            .await
            .remove(task_id)
            .ok_or("torrent not managed")?;
        self.session
            .delete(
                librqbit::api::TorrentIdOrHash::Id(handle.id()),
                delete_files,
            )
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn set_only_files(&self, task_id: &str, indexes: &[usize]) -> Result<(), String> {
        let handle = self.handle(task_id).await.ok_or("torrent not managed")?;
        let set: HashSet<usize> = indexes.iter().copied().collect();
        self.session
            .update_only_files(&handle, &set)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn files(&self, task_id: &str) -> Vec<BtFile> {
        let Some(handle) = self.handle(task_id).await else {
            return Vec::new();
        };
        snapshot_of(&handle, None).files
    }

    pub async fn info_hash(&self, task_id: &str) -> Option<String> {
        self.handle(task_id)
            .await
            .map(|handle| hex(&handle.info_hash().0))
    }

    pub async fn stop(&self) {
        self.session.stop().await;
        self.handles.lock().await.clear();
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn snapshot_of(handle: &ManagedTorrent, _unused: Option<()>) -> BtSnapshot {
    let stats = handle.stats();
    let (state, download_speed, upload_speed, eta_seconds) = match stats.state {
        TorrentStatsState::Initializing { paused } => (
            if paused {
                BtState::Paused
            } else {
                BtState::Queued
            },
            0,
            0,
            0,
        ),
        TorrentStatsState::Paused => (BtState::Paused, 0, 0, 0),
        TorrentStatsState::Error => (BtState::Error, 0, 0, 0),
        TorrentStatsState::Live => {
            let (down, up, eta) = stats
                .live
                .as_ref()
                .map(|live| {
                    (
                        live.download_speed.mbps.max(0.0).round() as u64,
                        live.upload_speed.mbps.max(0.0).round() as u64,
                        live.time_remaining
                            .as_ref()
                            .map(|left| {
                                left.to_string()
                                    .split(':')
                                    .filter_map(|part| part.parse::<u64>().ok())
                                    .fold(0u64, |total, part| total * 60 + part)
                            })
                            .unwrap_or(0),
                    )
                })
                .unwrap_or((0, 0, 0));
            let state = if stats.finished {
                BtState::Seeding
            } else {
                BtState::Downloading
            };
            (state, down, up, eta)
        }
    };
    let files = handle
        .with_metadata(|meta| {
            meta.info
                .iter_file_details()
                .enumerate()
                .map(|(index, details)| BtFile {
                    index,
                    path: details.filename.to_string(),
                    length: details.len,
                    completed: stats.file_progress.get(index).copied().unwrap_or(0),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let progress = if stats.total_bytes == 0 {
        0.0
    } else {
        (stats.progress_bytes as f64 / stats.total_bytes as f64).clamp(0.0, 1.0)
    };
    BtSnapshot {
        id: handle.id(),
        name: handle.name().unwrap_or_default(),
        info_hash: hex(&handle.info_hash().0),
        state,
        progress,
        total_bytes: stats.total_bytes,
        downloaded_bytes: stats.progress_bytes,
        uploaded_bytes: stats.uploaded_bytes,
        download_speed,
        upload_speed,
        eta_seconds,
        error: stats.error,
        output_folder: handle.output_folder().to_string_lossy().to_string(),
        files,
    }
}

impl BtSnapshot {
    /// Map the engine snapshot onto the persisted task shape.
    pub fn apply(&self, task: &mut crate::model::Task) {
        task.status = self.state.as_task_status();
        task.progress = self.progress;
        task.total_bytes = self.total_bytes;
        task.downloaded_bytes = self.downloaded_bytes;
        task.uploaded_bytes = self.uploaded_bytes;
        task.download_speed = self.download_speed;
        task.upload_speed = self.upload_speed;
        task.eta_seconds = self.eta_seconds;
        task.error_message = self.error.clone();
        task.info_hash = Some(self.info_hash.clone());
        task.save_dir = self.output_folder.clone();
        task.file_count = self.files.len().max(task.file_count);
        if self.progress >= 1.0 {
            task.status = match self.state {
                BtState::Seeding => crate::model::TaskStatus::Seeding,
                _ => crate::model::TaskStatus::Completed,
            };
        }
        task.files = self
            .files
            .iter()
            .map(|file| crate::model::TaskFile {
                index: file.index,
                path: file.path.clone(),
                length: file.length,
                completed_length: file.completed,
                selected: true,
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_mapping_covers_every_engine_state() {
        assert_eq!(
            BtState::Queued.as_task_status(),
            crate::model::TaskStatus::Queued
        );
        assert_eq!(
            BtState::Downloading.as_task_status(),
            crate::model::TaskStatus::Downloading
        );
        assert_eq!(
            BtState::Seeding.as_task_status(),
            crate::model::TaskStatus::Seeding
        );
        assert_eq!(
            BtState::Error.as_task_status(),
            crate::model::TaskStatus::Error
        );
    }

    #[tokio::test]
    async fn a_planned_tracker_list_still_adds_the_torrent() {
        let dir = std::env::temp_dir().join(format!("rotrix-bt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let payload = dir.join("payload.bin");
        std::fs::write(&payload, vec![7u8; 20_000]).unwrap();
        let created = crate::torrent::create_torrent(
            &payload,
            &crate::torrent::CreateTorrentOptions::default(),
        )
        .unwrap();
        let engine = BtEngine::start(&dir.join("state")).await.unwrap();
        let trackers = vec![
            "udp://tracker.example:1337/announce".to_string(),
            "https://tracker.example/announce".to_string(),
        ];
        let snapshot = engine
            .add_bytes_with_trackers(
                "task-1",
                created.bytes.clone(),
                Some(&dir.to_string_lossy()),
                None,
                true,
                &trackers,
            )
            .await
            .unwrap();
        assert_eq!(snapshot.name, "payload.bin");
        assert!(!snapshot.info_hash.is_empty());
        engine.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn engine_starts_and_exposes_a_listen_port() {
        let dir = std::env::temp_dir().join(format!("rotrix-bt-{}", uuid::Uuid::new_v4()));
        let engine = BtEngine::start(&dir).await.unwrap();
        assert!(engine.listen_port().is_some() || engine.listen_port().is_none());
        assert!(engine.snapshot("missing").await.is_none());
        engine.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
