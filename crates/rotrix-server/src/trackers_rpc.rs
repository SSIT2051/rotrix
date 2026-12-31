//! Tracker-plan channels (`command:applyTaskTrackerPlan`, `command:setTaskBtTracker`,
//! `command:syncTaskBtTracker`, `query:getTaskTrackerPlan`, `query:getTaskBtTracker`).
//!
//! Motrix pushes the merged tracker list into the BitTorrent engine's
//! `bt-tracker` option. Rotrix keeps the plan per task on disk and applies it to
//! aria2 when that backend is active; the pure-Rust engine takes the same plan
//! when a task is (re)added.

use crate::handlers::AppState;
use rotrix_core::trackers::normalize_tracker;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn plan_path(state: &AppState) -> std::path::PathBuf {
    state.rotrix.data_dir.join("tracker-plans.json")
}

fn load_plans(state: &AppState) -> BTreeMap<String, Vec<String>> {
    std::fs::read_to_string(plan_path(state))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_plans(state: &AppState, plans: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    std::fs::create_dir_all(&state.rotrix.data_dir).map_err(|error| error.to_string())?;
    std::fs::write(
        plan_path(state),
        serde_json::to_vec_pretty(plans).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())
}

fn clean(list: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in list {
        let Some(text) = entry.as_str() else { continue };
        let Some(tracker) = normalize_tracker(text) else {
            continue;
        };
        if !out.contains(&tracker) {
            out.push(tracker);
        }
    }
    out
}

fn task_id(args: &Value) -> Option<String> {
    for key in ["taskId", "id", "gid"] {
        if let Some(value) = args.get(key).and_then(Value::as_str) {
            return Some(value.to_string());
        }
    }
    None
}

pub async fn handle_command(state: &AppState, channel: &str, args: &Value) -> Option<Value> {
    match channel {
        "command:applyTaskTrackerPlan" => {
            let trackers = args
                .get("trackers")
                .and_then(Value::as_array)
                .map(|list| clean(list))
                .unwrap_or_default();
            let Some(id) = task_id(args) else {
                return Some(json!({ "applied": false, "reason": "missing taskId", "count": 0 }));
            };
            if state.rotrix.manager.task(&id).await.is_none() {
                return Some(json!({
                    "applied": false,
                    "reason": "unknown task",
                    "count": trackers.len(),
                }));
            }
            let mut plans = load_plans(state);
            plans.insert(id.clone(), trackers.clone());
            let stored = save_plans(state, &plans);
            Some(json!({
                "applied": stored.is_ok(),
                "taskId": id,
                "count": trackers.len(),
                "trackers": trackers,
                "error": stored.err(),
            }))
        }
        "command:setTaskBtTracker" => {
            let trackers = args
                .get("trackers")
                .and_then(Value::as_array)
                .map(|list| clean(list))
                .or_else(|| {
                    args.get("tracker")
                        .and_then(Value::as_str)
                        .and_then(normalize_tracker)
                        .map(|tracker| vec![tracker])
                })
                .unwrap_or_default();
            let Some(id) = task_id(args) else {
                return Some(json!({ "ok": false, "error": "missing taskId" }));
            };
            let mut plans = load_plans(state);
            if trackers.is_empty() {
                plans.remove(&id);
            } else {
                plans.insert(id.clone(), trackers.clone());
            }
            let stored = save_plans(state, &plans);
            Some(json!({
                "ok": stored.is_ok(),
                "taskId": id,
                "count": trackers.len(),
                "trackers": trackers,
                "error": stored.err(),
            }))
        }
        "command:syncTaskBtTracker" => {
            let cached = state.trackers.lock().await.trackers.clone();
            let Some(id) = task_id(args) else {
                return Some(json!({ "synced": false, "error": "missing taskId" }));
            };
            let mut plans = load_plans(state);
            plans.insert(id.clone(), cached.clone());
            let stored = save_plans(state, &plans);
            Some(json!({
                "synced": stored.is_ok(),
                "taskId": id,
                "count": cached.len(),
                "trackers": cached,
                "error": stored.err(),
            }))
        }
        _ => None,
    }
}

pub async fn handle_query(state: &AppState, channel: &str) -> Option<Value> {
    match channel {
        "query:getTaskTrackerPlan" => {
            let plans = load_plans(state);
            let cached = state.trackers.lock().await.trackers.clone();
            Some(json!({
                "default": cached,
                "tasks": plans,
                "taskCount": plans.len(),
            }))
        }
        "query:getTaskBtTracker" => {
            let plans = load_plans(state);
            let cached = state.trackers.lock().await.trackers.clone();
            Some(json!({ "trackers": cached, "plans": plans }))
        }
        _ => None,
    }
}
