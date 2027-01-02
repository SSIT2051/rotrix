//! Tracker-plan channels (`command:applyTaskTrackerPlan`, `command:setTaskBtTracker`,
//! `command:syncTaskBtTracker`, `query:getTaskTrackerPlan`, `query:getTaskBtTracker`).
//!
//! Motrix pushes the merged tracker list into the BitTorrent engine's
//! `bt-tracker` option. Rotrix keeps the plan per task on disk and applies it to
//! aria2 when that backend is active; the pure-Rust engine takes the same plan
//! when a task is (re)added.

use crate::handlers::AppState;
use rotrix_core::trackers::{normalize_tracker, TrackerPlans};
use serde_json::{json, Value};

fn load_plans(state: &AppState) -> TrackerPlans {
    TrackerPlans::load(&state.rotrix.data_dir)
}

fn save_plans(state: &AppState, plans: &TrackerPlans) -> Result<(), String> {
    plans
        .save(&state.rotrix.data_dir)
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
            plans.set_task(&id, trackers.clone());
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
            plans.set_task(&id, trackers.clone());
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
            plans.default = cached.clone();
            plans.set_task(&id, cached.clone());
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
                "default": if plans.default.is_empty() { cached } else { plans.default.clone() },
                "tasks": plans.tasks,
                "taskCount": plans.tasks.len(),
            }))
        }
        "query:getTaskBtTracker" => {
            let plans = load_plans(state);
            let cached = state.trackers.lock().await.trackers.clone();
            Some(json!({ "trackers": cached, "plans": plans.tasks, "default": plans.default }))
        }
        _ => None,
    }
}
