//! Rotrix core: the engine, task manager, settings and protocol that the
//! Motrix Electron main process provided.
//!
//! Layering:
//! - [`model`] — task/engine/stats types (Motrix `src/shared/types`).
//! - [`settings`] — persisted settings with Zod-equivalent repair.
//! - [`native`] — built-in ranged HTTP downloader (no aria2 required).
//! - [`rpc`] / [`aria2`] — optional aria2 backend, protocol-compatible.
//! - [`tasks`] — task manager, scheduler, notifications, events.
//! - [`format`] / [`speed_limit`] — pure helpers ported 1:1.
//! - [`i18n`] — 27 locale catalogs from Motrix.
//! - [`protocol`] — the RPC channel catalogue.
//! - [`progress`] — media/HLS progress maths (Motrix `media-progress.ts`).
//! - [`dirs`] — directory preferences and their validation.
//! - [`platform`] / [`update`] / [`window`] / [`secret`] — the non-GUI halves
//!   of Motrix's OS integration.

pub mod aria2;
pub mod bt_engine;
pub mod dirs;
pub mod events;
pub mod ffmpeg;
pub mod format;
pub mod graphics_recovery;
pub mod http;
pub mod i18n;
pub mod legacy_import;
pub mod model;
pub mod nas;
pub mod nat;
pub mod native;
pub mod platform;
pub mod plugin_capabilities;
pub mod plugin_host;
pub mod plugin_runtime;
pub mod plugins;
pub mod progress;
pub mod protocol;
pub mod renderer;
pub mod rpc;
pub mod secret;
pub mod settings;
pub mod speed_limit;
pub mod tasks;
pub mod torrent;
pub mod trackers;
pub mod update;
pub mod window;

pub use events::{EventBus, EventMessage};
pub use model::{EngineBackend, EngineState, EngineStatus, Task, TaskStatus, TaskType};
pub use settings::{AppSettings, EngineSettings, Settings, SettingsStore, SpeedLimitSettings};
pub use tasks::{AddTaskOptions, TaskManager};

use std::sync::Arc;

/// Everything the server and CLI need, wired once.
pub struct Rotrix {
    pub manager: Arc<TaskManager>,
    pub events: EventBus,
    pub data_dir: std::path::PathBuf,
}

impl Rotrix {
    pub fn boot(data_dir: Option<std::path::PathBuf>) -> std::io::Result<Self> {
        let data_dir = data_dir.unwrap_or_else(settings::default_data_dir);
        std::fs::create_dir_all(&data_dir)?;
        let store = SettingsStore::in_data_dir(&data_dir);
        let settings = store.load();
        if !store.path().exists() {
            store.save(&settings)?;
        }
        let events = EventBus::new();
        let manager = TaskManager::new(store, settings, data_dir.clone(), events.clone());
        Ok(Self {
            manager,
            events,
            data_dir,
        })
    }

    pub fn version() -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    pub fn uuid_v4() -> String {
        uuid::Uuid::new_v4().to_string()
    }
}
