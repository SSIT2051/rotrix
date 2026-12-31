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

pub mod aria2;
pub mod events;
pub mod format;
pub mod i18n;
pub mod model;
pub mod native;
pub mod protocol;
pub mod rpc;
pub mod settings;
pub mod speed_limit;
pub mod tasks;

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
}
