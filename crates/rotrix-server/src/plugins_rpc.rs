//! Plugin channels: registry, manifests, config, grants, logs, contributions,
//! install/update staging and the operation pipeline.

use crate::handlers::{ApiError, ApiResult, AppState};
use rotrix_core::plugins::{PluginHost, RegistryPayload};
use rotrix_core::protocol::{command as cmd, query as qry};
use serde_json::{json, Value};

fn host_mut<'a>(state: &'a AppState) -> Result<std::sync::MutexGuard<'a, PluginHost>, ApiError> {
    state
        .plugins
        .lock()
        .map_err(|_| ApiError::internal("plugin host poisoned"))
}

fn string_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| args.as_str().map(str::to_string))
}

fn required(args: &Value, key: &str) -> Result<String, ApiError> {
    string_arg(args, key).ok_or_else(|| ApiError::bad_request(format!("{key} required")))
}

pub async fn handle_command(state: &AppState, channel: &str, args: &Value) -> Option<ApiResult> {
    match channel {
        cmd::ENABLE_PLUGIN | cmd::DISABLE_PLUGIN => {
            let enabled = channel == cmd::ENABLE_PLUGIN;
            Some(apply(state, |host| {
                let id = required(args, "id")?;
                host.enable(&id, enabled).map_err(ApiError::bad_request)
            }))
        }
        cmd::UPDATE_PLUGIN_ORDER => Some(apply(state, |host| {
            let ids: Vec<String> = args
                .get("ids")
                .or_else(|| args.get("order"))
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|value| value.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            host.reorder(&ids).map_err(ApiError::bad_request)
        })),
        cmd::UPDATE_PLUGIN_CONFIG => Some(apply(state, |host| {
            let id = required(args, "id")?;
            let patch = args
                .get("config")
                .or_else(|| args.get("configs"))
                .unwrap_or(args);
            host.set_config(&id, patch).map_err(ApiError::bad_request)
        })),
        cmd::UPDATE_PLUGIN_GRANTS => Some(apply(state, |host| {
            let id = required(args, "id")?;
            let grants: Vec<String> = args
                .get("grants")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|value| value.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            host.set_grants(&id, &grants).map_err(ApiError::bad_request)
        })),
        cmd::INSTALL_PLUGIN => Some(apply(state, |host| {
            let source = args
                .get("path")
                .or_else(|| args.get("source"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| string_arg(args, "id"))
                .ok_or_else(|| ApiError::bad_request("install path required"))?;
            let staged = host
                .prepare_install(&source)
                .map_err(ApiError::bad_request)?;
            serde_json::to_value(staged).map_err(|error| ApiError::internal(error.to_string()))
        })),
        cmd::CONFIRM_PLUGIN_INSTALL => Some(apply(state, |host| {
            let id = required(args, "id")?;
            host.confirm_install(&id).map_err(ApiError::bad_request)
        })),
        cmd::CANCEL_PLUGIN_INSTALL => Some(apply(state, |host| {
            let id = required(args, "id")?;
            Ok(json!(host.cancel_install(&id)))
        })),
        cmd::UNINSTALL_PLUGIN => Some(apply(state, |host| {
            let id = required(args, "id")?;
            host.uninstall(&id)
                .map_err(ApiError::bad_request)
                .map(Value::Bool)
        })),
        cmd::CHECK_PLUGIN_UPDATES => Some(check_updates(state, args).await),
        cmd::CLEAR_PLUGIN_LOGS => Some(apply(state, |host| {
            let id = required(args, "id")?;
            Ok(json!(host.clear_logs(&id)))
        })),
        cmd::SET_PLUGIN_LOG_VERBOSE => Some(apply(state, |host| {
            let id = required(args, "id")?;
            let verbose = args.get("verbose").and_then(Value::as_bool);
            Ok(host.log_state(&id, verbose))
        })),
        cmd::GET_PLUGIN_OPERATIONS => Some(apply(state, |host| {
            match string_arg(args, "pluginId").or_else(|| string_arg(args, "id")) {
                Some(id) => host.operations(&id).map_err(ApiError::bad_request),
                None => Ok(host.all_operations()),
            }
        })),
        cmd::PREPARE_PLUGIN_OPERATION => Some(apply(state, |host| {
            let draft = host
                .prepare_operation(args)
                .map_err(ApiError::bad_request)?;
            serde_json::to_value(draft).map_err(|error| ApiError::internal(error.to_string()))
        })),
        cmd::UPDATE_PLUGIN_OPERATION_DRAFT => Some(apply(state, |host| {
            let id = required(args, "draftId")?;
            let values = args.get("values").cloned().unwrap_or(Value::Null);
            let draft = host
                .update_draft(&id, &values)
                .map_err(ApiError::bad_request)?;
            serde_json::to_value(draft).map_err(|error| ApiError::internal(error.to_string()))
        })),
        cmd::PICK_PLUGIN_OPERATION_FILE => Some(apply(state, |host| {
            let draft_id = required(args, "draftId")?;
            let field = required(args, "field")?;
            let candidate = args
                .get("candidate")
                .or_else(|| args.get("dropCandidate"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let Some(candidate) = candidate else {
                // A headless host has no native picker: report the cancel the
                // renderer expects instead of inventing a path.
                return Ok(Value::Null);
            };
            let draft = host
                .pick_file(&draft_id, &field, &candidate)
                .map_err(ApiError::bad_request)?;
            serde_json::to_value(draft).map_err(|error| ApiError::internal(error.to_string()))
        })),
        cmd::GET_PLUGIN_OPERATION_PICKER => Some(apply(state, |host| {
            let draft_id = required(args, "draftId")?;
            let field = required(args, "field")?;
            let draft = host
                .draft(&draft_id)
                .ok_or_else(|| ApiError::bad_request("plugin.operation.draft_expired"))?;
            let definition = &draft.descriptor;
            let spec = definition
                .get("definition")
                .and_then(|definition| definition.get("ui"))
                .and_then(|ui| ui.get("layout"))
                .and_then(|layout| layout.get(&field))
                .cloned()
                .unwrap_or(Value::Null);
            Ok(json!({
                "kind": spec.get("kind").and_then(Value::as_str).unwrap_or("open"),
                "extensions": spec.get("extensions").cloned().unwrap_or(json!([])),
                "defaultPath": Value::Null,
            }))
        })),
        cmd::DISCARD_PLUGIN_OPERATION => Some(apply(state, |host| {
            let id = required(args, "draftId")?;
            Ok(json!(host.discard_draft(&id)))
        })),
        cmd::START_PLUGIN_OPERATION => Some(apply(state, |host| {
            let job = host.start_operation(args).map_err(ApiError::bad_request)?;
            host.advance_job(&job.id);
            let id = job.id.clone();
            host.job(&id)
                .map(|job| serde_json::to_value(job).unwrap_or(Value::Null))
                .ok_or_else(|| ApiError::internal("job vanished"))
        })),
        cmd::GET_PLUGIN_OPERATION_JOB => Some(apply(state, |host| {
            let id = required(args, "id")?;
            match host.job(&id) {
                Some(job) => {
                    serde_json::to_value(job).map_err(|error| ApiError::internal(error.to_string()))
                }
                None => Ok(Value::Null),
            }
        })),
        cmd::CANCEL_PLUGIN_OPERATION => Some(apply(state, |host| {
            let id = required(args, "id")?;
            let job = host.cancel_job(&id).map_err(ApiError::bad_request)?;
            serde_json::to_value(job).map_err(|error| ApiError::internal(error.to_string()))
        })),
        cmd::REVEAL_PLUGIN_OPERATION => Some(apply(state, |host| {
            let id = required(args, "id")?;
            host.reveal_job(&id).map_err(ApiError::bad_request)
        })),
        _ => None,
    }
}

pub async fn handle_query(state: &AppState, channel: &str, args: &Value) -> Option<ApiResult> {
    match channel {
        qry::LIST_PLUGINS => Some(apply(state, |host| Ok(host.list_json()))),
        qry::GET_PLUGIN_MANIFEST => Some(apply(state, |host| {
            let id = required(args, "id")?;
            match host.get(&id) {
                Some(plugin) => serde_json::to_value(&plugin.manifest)
                    .map_err(|error| ApiError::internal(error.to_string())),
                None => Ok(Value::Null),
            }
        })),
        qry::GET_PLUGIN_CONFIG => Some(apply(state, |host| {
            let id = required(args, "id")?;
            Ok(host.config(&id))
        })),
        qry::GET_PLUGIN_GRANTS => Some(apply(state, |host| {
            let id = required(args, "id")?;
            Ok(host.grants(&id))
        })),
        qry::LIST_PLUGIN_GRANTS => Some(apply(state, |host| {
            let plugins: Vec<Value> = host
                .installed()
                .iter()
                .map(|plugin| host.grants(&plugin.manifest.id))
                .collect();
            Ok(Value::Array(plugins))
        })),
        qry::GET_PLUGIN_COMMAND_GRAPH => Some(apply(state, |host| {
            let index = host.contributions();
            let commands: Vec<Value> = index["commands"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|entry| {
                    json!({
                        "id": entry["commandId"],
                        "pluginId": entry["pluginId"],
                        "title": entry["title"],
                        "public": entry["public"],
                    })
                })
                .collect();
            Ok(json!({ "commands": commands }))
        })),
        qry::GET_PLUGIN_LOGS => Some(apply(state, |host| {
            let id = required(args, "id")?;
            Ok(host.logs(&id))
        })),
        qry::GET_PLUGIN_LOG_STATE => Some(apply(state, |host| {
            let id = required(args, "id")?;
            Ok(host.log_state(&id, None))
        })),
        qry::LIST_REGISTRY_PLUGINS => Some(apply(state, |host| Ok(host.registry_plugins()))),
        qry::GET_REGISTRY_STATUS => Some(apply(state, |host| Ok(host.registry_status()))),
        qry::GET_REGISTRY_PLUGIN => Some(apply(state, |host| {
            let id = required(args, "id")?;
            Ok(host.registry_plugin(&id))
        })),
        qry::GET_CONTRIBUTION_INDEX => Some(apply(state, |host| Ok(host.contributions()))),
        qry::CHECK_PLUGIN_COMPATIBILITY => Some(apply(state, |host| {
            let id = required(args, "id")?;
            Ok(host.compatibility(&id))
        })),
        qry::GET_PLUGIN_HOOK_RANK => Some(apply(state, |host| {
            let id = required(args, "id")?;
            let hook = required(args, "hook")?;
            Ok(host.hook_rank(&id, &hook))
        })),
        _ => None,
    }
}

fn apply<F>(state: &AppState, run: F) -> ApiResult
where
    F: FnOnce(&mut PluginHost) -> ApiResult,
{
    let mut host = host_mut(state)?;
    run(&mut host)
}

async fn check_updates(state: &AppState, args: &Value) -> ApiResult {
    let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
    let registry_url = {
        let host = host_mut(state)?;
        host.registry_url()
    };
    let outcome = rotrix_core::plugins::fetch_registry(&registry_url, force).await;
    let mut host = host_mut(state)?;
    match outcome {
        Ok(payload) => {
            let updates = host.apply_registry(payload);
            Ok(json!({ "checked": true, "updates": updates }))
        }
        Err(error) => Ok(json!({ "checked": false, "error": error, "stale": true })),
    }
}

/// Registry payloads are also accepted through the settings bridge so a local
/// mirror can feed the host without network access.
pub fn ingest_registry(state: &mut AppState, payload: RegistryPayload) -> Value {
    let mut host = state
        .plugins
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    host.apply_registry(payload)
}
