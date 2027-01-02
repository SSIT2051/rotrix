//! NAS package settings channels (`query:getNasSettings`, `command:saveNasSettings`).

use crate::handlers::AppState;
use rotrix_core::nas::{NasError, NasSettingsStore};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct NasRuntime {
    store: Arc<Mutex<NasSettingsStore>>,
}

impl NasRuntime {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            store: Arc::new(Mutex::new(NasSettingsStore::load(data_dir))),
        }
    }
}

pub async fn handle_command(state: &AppState, channel: &str, args: &Value) -> Option<Value> {
    match channel {
        "command:saveNasSettings" => {
            let mut store = match state.nas.store.lock() {
                Ok(store) => store,
                Err(poisoned) => poisoned.into_inner(),
            };
            Some(store.save(args))
        }
        "command:reloadNasSettings" => {
            let mut store = match state.nas.store.lock() {
                Ok(store) => store,
                Err(poisoned) => poisoned.into_inner(),
            };
            *store = NasSettingsStore::load(&state.rotrix.data_dir);
            Some(match store.view() {
                Ok(view) => json!({ "ok": true, "value": view }),
                Err(error) => error.result(),
            })
        }
        _ => None,
    }
}

pub async fn handle_query(state: &AppState, channel: &str) -> Option<Value> {
    match channel {
        "query:getNasSettings" => {
            let store = match state.nas.store.lock() {
                Ok(store) => store,
                Err(poisoned) => poisoned.into_inner(),
            };
            Some(match store.view() {
                Ok(view) => view,
                Err(NasError::Unavailable) => json!({
                    "platform": Value::Null,
                    "available": false,
                    "settings": Value::Null,
                }),
                Err(error) => error.result(),
            })
        }
        _ => None,
    }
}
