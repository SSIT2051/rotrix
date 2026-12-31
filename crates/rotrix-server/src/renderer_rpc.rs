//! Renderer health channels: `src/main/window/renderer-recovery-runtime.ts`,
//! `renderer-supervisor.ts`, `platform/graphics-recovery-runtime.ts`.

use crate::handlers::{ApiError, ApiResult, AppState};
use rotrix_core::graphics_recovery::GraphicsRecovery;
use rotrix_core::i18n;
use rotrix_core::protocol::{command as cmd, query as qry};
use rotrix_core::renderer::{
    FailureReport, ProbeReply, RendererCapability, RendererSupervisor, RendererSurface,
    SubmissionJournal, SurfaceReport, WindowId,
};
use serde_json::{json, Value};
use std::path::PathBuf;

pub struct RendererRuntime {
    pub supervisor: RendererSupervisor,
    pub submissions: SubmissionJournal,
    pub graphics: GraphicsRecovery,
    pub log_dir: PathBuf,
}

impl RendererRuntime {
    pub fn new(data_dir: &std::path::Path, hardware_acceleration: bool) -> Self {
        let log_dir = data_dir.join("logs");
        Self {
            supervisor: RendererSupervisor::default(),
            submissions: SubmissionJournal::default(),
            graphics: GraphicsRecovery::load(
                data_dir.join("graphics-recovery.json"),
                hardware_acceleration,
            ),
            log_dir,
        }
    }
}

fn window_from(args: &Value) -> WindowId {
    args.get("windowId")
        .and_then(Value::as_str)
        .or_else(|| args.get("window").and_then(Value::as_str))
        .and_then(WindowId::parse)
        .unwrap_or(WindowId::Main)
}

fn string(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_string)
}

fn surface(value: &str) -> Result<RendererSurface, ApiError> {
    match value {
        "boot" => Ok(RendererSurface::Boot),
        "app" => Ok(RendererSurface::App),
        "route-error" => Ok(RendererSurface::RouteError),
        "fatal-fallback" => Ok(RendererSurface::FatalFallback),
        "missing" => Ok(RendererSurface::Missing),
        other => Err(ApiError::bad_request(format!("unknown surface: {other}"))),
    }
}

fn capability(value: &str) -> Option<RendererCapability> {
    match value {
        "navigation" => Some(RendererCapability::Navigation),
        "add-task-hydration" => Some(RendererCapability::AddTaskHydration),
        _ => None,
    }
}

fn recovery_strings() -> Value {
    let locale = "en-US";
    let mut strings = serde_json::Map::new();
    for key in [
        "title",
        "description",
        "recovering",
        "recover",
        "diagnostics",
        "downloads",
        "failed",
        "restored",
    ] {
        strings.insert(
            key.to_string(),
            Value::String(i18n::translate(locale, &format!("rendererRecovery.{key}"))),
        );
    }
    Value::Object(strings)
}

pub async fn handle_command(state: &AppState, channel: &str, args: &Value) -> Option<ApiResult> {
    let window = window_from(args);
    match channel {
        cmd::ACKNOWLEDGE_GRAPHICS_RECOVERY_NOTICE => {
            let Some(id) = string(args, "id") else {
                return Some(Err(ApiError::bad_request("notice id required")));
            };
            let mut renderer = state.renderer.lock().await;
            renderer.graphics.acknowledge_notice(&id);
            Some(Ok(Value::Null))
        }
        cmd::EXECUTE_RENDERER_SUBMISSION => {
            let Some(id) = string(args, "id") else {
                return Some(Err(ApiError::bad_request("submission id required")));
            };
            let Some(generation) = string(args, "generation") else {
                return Some(Err(ApiError::bad_request("generation required")));
            };
            let Some(inner) = string(args, "channel") else {
                return Some(Err(ApiError::bad_request("submission channel required")));
            };
            let inner_args = args.get("args").cloned().unwrap_or(Value::Null);
            {
                let mut renderer = state.renderer.lock().await;
                if let Err(error) = renderer.supervisor.validate(window, &generation) {
                    return Some(Err(ApiError::bad_request(error)));
                }
                if !renderer.submissions.begin(&id, window, &generation) {
                    return Some(Err(ApiError::bad_request("duplicate renderer submission")));
                }
            }
            let result = crate::handlers::dispatch_boxed(state, &inner, inner_args).await;
            let mut renderer = state.renderer.lock().await;
            renderer.submissions.finish(&id);
            Some(result)
        }
        cmd::ACKNOWLEDGE_RENDERER_INTENT => {
            let Some(generation) = string(args, "generation") else {
                return Some(Err(ApiError::bad_request("generation required")));
            };
            let mut renderer = state.renderer.lock().await;
            if let Err(error) = renderer.supervisor.validate(window, &generation) {
                return Some(Err(ApiError::bad_request(error)));
            }
            renderer.submissions.clear(window);
            Some(Ok(Value::Null))
        }
        cmd::REPORT_RENDERER_SURFACE => {
            let Some(generation) = string(args, "generation") else {
                return Some(Err(ApiError::bad_request("generation required")));
            };
            let Some(surface_name) = string(args, "surface") else {
                return Some(Err(ApiError::bad_request("surface required")));
            };
            let capabilities = args
                .get("capabilities")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .filter_map(capability)
                        .collect()
                })
                .unwrap_or_default();
            let report = SurfaceReport {
                surface: surface(surface_name.as_str()).ok()?,
                capabilities,
                document_visible: args
                    .get("documentVisible")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                route: string(args, "route"),
            };
            let mut renderer = state.renderer.lock().await;
            renderer.supervisor.tick();
            if let Err(error) = renderer.supervisor.validate(window, &generation) {
                return Some(Err(ApiError::bad_request(error)));
            }
            Some(
                renderer
                    .supervisor
                    .report_surface(window, &report)
                    .map(|_| Value::Null)
                    .map_err(ApiError::bad_request),
            )
        }
        cmd::ACKNOWLEDGE_RENDERER_PROBE => {
            let Some(generation) = string(args, "generation") else {
                return Some(Err(ApiError::bad_request("generation required")));
            };
            let Some(challenge) = string(args, "challengeId") else {
                return Some(Err(ApiError::bad_request("challengeId required")));
            };
            let reply = ProbeReply {
                challenge_id: challenge,
                surface: surface(
                    string(args, "surface")
                        .unwrap_or_else(|| "app".into())
                        .as_str(),
                )
                .ok()?,
                root_present: args
                    .get("rootPresent")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                document_visible: args
                    .get("documentVisible")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            };
            let mut renderer = state.renderer.lock().await;
            renderer.supervisor.tick();
            if let Err(error) = renderer.supervisor.validate(window, &generation) {
                return Some(Err(ApiError::bad_request(error)));
            }
            Some(
                renderer
                    .supervisor
                    .acknowledge(window, &reply)
                    .map(|accepted| json!({ "accepted": accepted }))
                    .map_err(ApiError::bad_request),
            )
        }
        cmd::REPORT_RENDERER_FAILURE => {
            let Some(generation) = string(args, "generation") else {
                return Some(Err(ApiError::bad_request("generation required")));
            };
            let report = FailureReport {
                scope: string(args, "scope").unwrap_or_else(|| "async".into()),
                error_code: string(args, "errorCode").unwrap_or_else(|| "unexpected-error".into()),
            };
            let mut renderer = state.renderer.lock().await;
            if let Err(error) = renderer.supervisor.validate(window, &generation) {
                return Some(Err(ApiError::bad_request(error)));
            }
            Some(
                renderer
                    .supervisor
                    .failure(window, &report)
                    .map(|_| Value::Null)
                    .map_err(ApiError::bad_request),
            )
        }
        cmd::RECOVER_CURRENT_RENDERER => {
            let Some(generation) = string(args, "generation") else {
                return Some(Err(ApiError::bad_request("generation required")));
            };
            let mut renderer = state.renderer.lock().await;
            if let Err(error) = renderer.supervisor.validate(window, &generation) {
                return Some(Err(ApiError::bad_request(error)));
            }
            let recovered = renderer.supervisor.recover_manually(window);
            Some(Ok(json!(recovered)))
        }
        cmd::OPEN_RENDERER_DIAGNOSTICS => {
            let Some(generation) = string(args, "generation") else {
                return Some(Err(ApiError::bad_request("generation required")));
            };
            let mut renderer = state.renderer.lock().await;
            if let Err(error) = renderer.supervisor.validate(window, &generation) {
                return Some(Err(ApiError::bad_request(error)));
            }
            Some(write_diagnostics(&mut renderer).map(|path| json!(path.to_string_lossy())))
        }
        _ => None,
    }
}

pub async fn handle_query(state: &AppState, channel: &str, args: &Value) -> Option<ApiResult> {
    let window = window_from(args);
    match channel {
        qry::GET_GRAPHICS_RECOVERY_NOTICE => {
            let renderer = state.renderer.lock().await;
            let notice = renderer.graphics.notice();
            Some(Ok(match notice {
                Some(notice) => json!({ "id": notice.id }),
                None => Value::Null,
            }))
        }
        qry::GET_RENDERER_SESSION => {
            let (session, needs_review) = {
                let mut renderer = state.renderer.lock().await;
                renderer.supervisor.ensure(window);
                renderer.supervisor.tick();
                let session = renderer.supervisor.session(window)?;
                let needs_review = renderer
                    .submissions
                    .needs_review(session.window_id, &session.generation);
                (session, needs_review)
            };
            Some(Ok(json!({
                "generation": session.generation,
                "windowId": session.window_id,
                "route": session.route,
                "recovered": session.recovered,
                "submissionNeedsReview": needs_review,
                "strings": recovery_strings(),
            })))
        }
        _ => None,
    }
}

fn write_diagnostics(renderer: &mut RendererRuntime) -> Result<PathBuf, ApiError> {
    std::fs::create_dir_all(&renderer.log_dir)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    let path = renderer.log_dir.join("renderer-diagnostics.json");
    let incidents = renderer.supervisor.incidents();
    let payload = json!({
        "generatedAt": rotrix_core::graphics_recovery::now_ms(),
        "hardwareAcceleration": renderer.graphics.hardware_acceleration,
        "recoveryPending": renderer.graphics.state().recovery_pending,
        "pendingSubmissions": renderer.submissions.pending(),
        "incidents": incidents,
    });
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(&payload)
            .map_err(|error| ApiError::internal(error.to_string()))?,
    )
    .map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(path)
}
