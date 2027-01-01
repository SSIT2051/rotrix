//! Plugin code execution: the QuickJS lane Motrix runs each plugin bundle in.
//!
//! Motrix boots every plugin bundle in a QuickJS VM on its own worker thread
//! (`src/core/plugin/host/quick-js-worker.ts` + `plugin-lane.ts`) and routes
//! capability calls back to the host, which checks the manifest permissions and
//! stages hook effects. This module is the same shape in Rust: one lane thread
//! owns a `rquickjs` runtime, the bundle sees the `motrix:plugin-api` surface
//! through `globalThis.__motrix_plugin_api__`, and every capability call is a
//! host function that answers with a JSON envelope the guest turns into a value
//! or a coded `Error`.
//!
//! Capability names and methods follow `capabilities/classification.ts`; a
//! capability the manifest does not grant fails with
//! `plugin.capability.unavailable` / `reason: "permission_denied"`, the code
//! Motrix's capability bridge uses.

use crate::plugin_capabilities::{
    AesParams, CapabilityError, ConfigHost, CryptoHost, FsStorage, I18nHost, NotifyHost, NotifyShow,
};
use rquickjs::promise::{Promise, PromiseState};
use rquickjs::{Context, Ctx, Function, Object, Runtime, Value as JsValue};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// The four task-lifecycle hooks a plugin can tap, in registration order.
pub const HOOK_NAMES: [&str; 4] = ["beforeCreate", "beforeFinalize", "afterComplete", "onError"];

/// Capability methods that only register handlers, so they are allowed while the
/// bundle is still evaluating, exactly like Motrix's `REGISTRATION_ONLY` table.
const REGISTRATION_ONLY: [(&str, &[&str]); 3] = [
    (
        "hooks",
        &["beforeCreate", "beforeFinalize", "afterComplete", "onError"],
    ),
    ("commands", &["register", "registerOperation"]),
    ("lifecycle", &["onActivate", "onDeactivate"]),
];

/// Motrix's `CAPABILITY_PERMISSIONS`: the capability and the permissions any one
/// of which grants it. A capability missing here is auto-injected.
fn required_permissions(capability: &str) -> Option<&'static [&'static str]> {
    match capability {
        "http" => Some(&["http"]),
        "notify" => Some(&["notify"]),
        "ffmpeg" => Some(&["ffmpeg"]),
        "fs.task" => Some(&["fs.task.read", "fs.task.write"]),
        "fs.storage" => Some(&["fs.storage"]),
        "storage" => Some(&["storage"]),
        "metadata" => Some(&["metadata"]),
        _ => None,
    }
}

/// Capability methods that need a granted permission, from `EFFECTFUL`.
const EFFECTFUL: [(&str, &[&str]); 13] = [
    (
        "storage",
        &["get", "set", "compareAndSet", "delete", "keys"],
    ),
    (
        "metadata",
        &["get", "has", "getAll", "keys", "set", "delete"],
    ),
    ("commands", &["execute"]),
    ("notify", &["show"]),
    ("http", &["request", "get", "post"]),
    (
        "ffmpeg",
        &["available", "probe", "run", "transcode", "extractAudio"],
    ),
    ("crypto", &["hash", "hmac", "randomBytes", "aes"]),
    ("config", &["get", "getRaw", "getAll", "onChange"]),
    ("i18n", &["t", "on"]),
    ("log", &["trace", "debug", "info", "warn", "error", "fatal"]),
    (
        "fs.storage",
        &[
            "read", "write", "delete", "rename", "exists", "stat", "mkdir",
        ],
    ),
    (
        "fs.task",
        // `read` and `closeReader` are not in Motrix's table because its readers
        // live inside the worker; here they round-trip through the host.
        &[
            "stat",
            "exists",
            "openReader",
            "read",
            "closeReader",
            "computeHash",
            "rename",
        ],
    ),
    (
        "ffmpeg",
        &[
            "probe",
            "transcode",
            "extractAudio",
            "mergeStreams",
            "generateThumbnail",
            "run",
        ],
    ),
];

/// What a capability call is allowed to do in the hook phase that is running,
/// from `hooks/phase-matrix.ts`. Anything not listed is `immediate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseVerdict {
    Immediate,
    /// Allowed, but a pre-hook's write is merged into the task rather than
    /// applied straight away.
    Staged,
    Disallowed,
}

/// `(capability, method, phase)` rows that are not `immediate`. `ctx.update`
/// is the `ctx` capability the guest exposes on its hook argument.
const PHASE_MATRIX: &[(&str, &str, &str, PhaseVerdict)] = &[
    ("fs.task", "stat", "beforeCreate", PhaseVerdict::Disallowed),
    (
        "fs.task",
        "exists",
        "beforeCreate",
        PhaseVerdict::Disallowed,
    ),
    (
        "fs.task",
        "openReader",
        "beforeCreate",
        PhaseVerdict::Disallowed,
    ),
    (
        "fs.task",
        "computeHash",
        "beforeCreate",
        PhaseVerdict::Disallowed,
    ),
    (
        "fs.task",
        "rename",
        "beforeCreate",
        PhaseVerdict::Disallowed,
    ),
    (
        "fs.task",
        "rename",
        "beforeFinalize",
        PhaseVerdict::Disallowed,
    ),
    (
        "fs.task",
        "rename",
        "afterComplete",
        PhaseVerdict::Disallowed,
    ),
    ("metadata", "set", "beforeCreate", PhaseVerdict::Staged),
    ("metadata", "set", "beforeFinalize", PhaseVerdict::Staged),
    ("metadata", "set", "afterComplete", PhaseVerdict::Disallowed),
    ("metadata", "set", "onError", PhaseVerdict::Disallowed),
    ("metadata", "delete", "beforeCreate", PhaseVerdict::Staged),
    ("metadata", "delete", "beforeFinalize", PhaseVerdict::Staged),
    (
        "metadata",
        "delete",
        "afterComplete",
        PhaseVerdict::Disallowed,
    ),
    ("metadata", "delete", "onError", PhaseVerdict::Disallowed),
    ("ctx", "update", "beforeCreate", PhaseVerdict::Staged),
    ("ctx", "update", "beforeFinalize", PhaseVerdict::Staged),
    ("ctx", "update", "afterComplete", PhaseVerdict::Disallowed),
    ("ctx", "update", "onError", PhaseVerdict::Disallowed),
    // The reader methods Rotrix adds round-trip through the host, so they keep
    // the phase rule of `openReader`, the method that creates them.
    ("fs.task", "read", "beforeCreate", PhaseVerdict::Disallowed),
    (
        "fs.task",
        "closeReader",
        "beforeCreate",
        PhaseVerdict::Disallowed,
    ),
];

pub fn phase_verdict(capability: &str, method: &str, phase: Option<&str>) -> PhaseVerdict {
    let Some(phase) = phase else {
        return PhaseVerdict::Immediate;
    };
    PHASE_MATRIX
        .iter()
        .find(|(cap, name, hook, _)| *cap == capability && *name == method && *hook == phase)
        .map(|(_, _, _, verdict)| *verdict)
        .unwrap_or(PhaseVerdict::Immediate)
}

pub const DISALLOWED_IN_PHASE_CODE: &str = "plugin.capability.disallowed_in_phase";
pub const DENIED_CODE: &str = "plugin.capability.unavailable";
pub const HOOK_TIMEOUT_CODE: &str = "plugin.hook.timeout";
pub const UNKNOWN_COMMAND_CODE: &str = "plugin.command.unknown";
pub const FATAL_CODE: &str = "plugin.lifecycle.fatal";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginError {
    /// The bundle threw while it was evaluated or ran.
    Thrown(String),
    /// The capability is not granted by the manifest.
    Denied { capability: String, method: String },
    /// The hook or command did not settle inside its budget.
    Timeout { hook: String, millis: u64 },
    /// The lane thread is gone (crashed, or the host was dropped).
    LaneClosed,
    /// The plugin asked for a command it never registered.
    UnknownCommand(String),
    /// A capability failed with one of Motrix's own error codes, such as
    /// `plugin.fs.not_found`, which the plugin can branch on.
    Guest { code: String, message: String },
}

impl PluginError {
    pub fn code(&self) -> &str {
        match self {
            Self::Thrown(_) => FATAL_CODE,
            Self::Denied { .. } => DENIED_CODE,
            Self::Timeout { .. } => HOOK_TIMEOUT_CODE,
            Self::LaneClosed => FATAL_CODE,
            Self::UnknownCommand(_) => UNKNOWN_COMMAND_CODE,
            Self::Guest { code, .. } => code,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Thrown(message) => message.clone(),
            Self::Denied { capability, method } => {
                format!("permission_denied: {capability}.{method}")
            }
            Self::Timeout { hook, millis } => format!("{hook} did not settle in {millis} ms"),
            Self::LaneClosed => "plugin lane closed".into(),
            Self::UnknownCommand(id) => format!("unknown command: {id}"),
            Self::Guest { message, .. } => message.clone(),
        }
    }
}

/// Limits Motrix gives each plugin VM: `heapMB` 32..64 and a 256 KB stack.
#[derive(Debug, Clone)]
pub struct PluginLimits {
    pub heap_mb: usize,
    pub stack_kb: usize,
    pub hook_timeout: Duration,
    pub max_timer_delay_ms: u64,
    pub max_pending_timers: usize,
}

impl Default for PluginLimits {
    fn default() -> Self {
        Self {
            heap_mb: 64,
            stack_kb: 256,
            hook_timeout: Duration::from_secs(5),
            max_timer_delay_ms: 1_000,
            max_pending_timers: 256,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HookName {
    #[serde(rename = "beforeCreate")]
    BeforeCreate,
    #[serde(rename = "beforeFinalize")]
    BeforeFinalize,
    #[serde(rename = "afterComplete")]
    AfterComplete,
    #[serde(rename = "onError")]
    OnError,
}

impl HookName {
    /// The name the phase matrix keys on.
    pub fn phase(self) -> Option<&'static str> {
        Some(self.as_str())
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::BeforeCreate => "beforeCreate",
            Self::BeforeFinalize => "beforeFinalize",
            Self::AfterComplete => "afterComplete",
            Self::OnError => "onError",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "beforeCreate" => Some(Self::BeforeCreate),
            "beforeFinalize" => Some(Self::BeforeFinalize),
            "afterComplete" => Some(Self::AfterComplete),
            "onError" => Some(Self::OnError),
            _ => None,
        }
    }
}

/// One metadata write a pre-hook staged, in the order the plugin made it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum MetadataOp {
    Set { key: String, value: Value },
    Delete { key: String },
}

/// What one hook invocation produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HookOutcome {
    /// `ctx.update({...})` calls merged in order.
    #[serde(default)]
    pub patch: Map<String, Value>,
    /// Metadata writes the pre-hooks staged.
    #[serde(default)]
    pub metadata: Vec<MetadataOp>,
    /// Whether the plugin registered a handler for this hook at all.
    #[serde(default)]
    pub handled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginLogLine {
    pub level: String,
    pub message: String,
}

/// Everything a lane needs besides the bundle: where its storage lives, the
/// config its manifest declares, the locale it runs under, and whether desktop
/// notifications exist in this runtime.
pub struct PluginLaunch {
    pub plugin_id: String,
    pub bundle: String,
    pub permissions: Vec<String>,
    pub limits: PluginLimits,
    pub storage_root: PathBuf,
    pub config: ConfigHost,
    pub i18n: I18nHost,
    pub notify: Arc<NotifyHost>,
    /// Outbound HTTP, confined to the manifest's host permissions.
    pub http: crate::http::HttpHost,
    /// The ffmpeg binary the runtime detected.
    pub ffmpeg: Arc<crate::ffmpeg::FfmpegHost>,
}

impl PluginLaunch {
    /// A lane with an isolated storage directory and no config, locale or
    /// notifications: what the lane's own tests need.
    pub fn bare(
        plugin_id: &str,
        bundle: &str,
        permissions: &[String],
        limits: PluginLimits,
    ) -> Self {
        Self {
            plugin_id: plugin_id.to_string(),
            bundle: bundle.to_string(),
            permissions: permissions.to_vec(),
            limits: limits.clone(),
            storage_root: std::env::temp_dir()
                .join("rotrix-plugin-storage")
                .join(plugin_id),
            config: ConfigHost::new(Default::default(), Default::default(), Vec::new()),
            i18n: I18nHost::new("en-US", Default::default(), Default::default()),
            notify: Arc::new(NotifyHost::unavailable()),
            http: crate::http::HttpHost::default(),
            ffmpeg: crate::ffmpeg::FfmpegHost::default().into(),
        }
    }
}

/// The host side of a running plugin: one thread, one VM, one bundle.
pub struct PluginHost {
    plugin_id: String,
    permissions: Vec<String>,
    requests: Sender<LaneRequest>,
    lane: Option<thread::JoinHandle<()>>,
    timeout: Duration,
}

enum LaneRequest {
    Hook {
        hook: HookName,
        payload: Value,
        metadata: Map<String, Value>,
        reply: Sender<Result<HookOutcome, PluginError>>,
    },
    Command {
        id: String,
        args: Value,
        reply: Sender<Result<Value, PluginError>>,
    },
    Deactivate {
        reply: Sender<Result<(), PluginError>>,
    },
    Shutdown,
}

impl PluginHost {
    /// Boot the lane: evaluate `bundle` with the manifest's permissions granted.
    pub fn start(
        plugin_id: &str,
        bundle: &str,
        permissions: &[String],
        limits: PluginLimits,
    ) -> Result<Self, PluginError> {
        Self::start_with(PluginLaunch::bare(plugin_id, bundle, permissions, limits))
    }

    pub fn start_with(launch: PluginLaunch) -> Result<Self, PluginError> {
        let limits = launch.limits.clone();
        let timeout = limits.hook_timeout;
        let (requests, inbox) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let id = launch.plugin_id.clone();
        let permissions = launch.permissions.clone();
        let lane = thread::Builder::new()
            .name(format!("plugin-{}", launch.plugin_id))
            .spawn(move || run_lane(launch, inbox, ready_tx))
            .map_err(|error| PluginError::Thrown(error.to_string()))?;
        match ready_rx.recv_timeout(timeout) {
            Ok(Ok(())) => Ok(Self {
                plugin_id: id,
                permissions,
                requests,
                lane: Some(lane),
                timeout,
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(PluginError::Timeout {
                hook: "activate".into(),
                millis: timeout.as_millis() as u64,
            }),
        }
    }

    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn permissions(&self) -> &[String] {
        &self.permissions
    }

    pub fn invoke_hook(
        &self,
        hook: HookName,
        payload: Value,
        metadata: Map<String, Value>,
    ) -> Result<HookOutcome, PluginError> {
        let (reply, answer) = mpsc::channel();
        self.requests
            .send(LaneRequest::Hook {
                hook,
                payload,
                metadata,
                reply,
            })
            .map_err(|_| PluginError::LaneClosed)?;
        answer.recv_timeout(self.timeout).map_err(|error| {
            if matches!(error, RecvTimeoutError::Timeout) {
                PluginError::Timeout {
                    hook: hook.as_str().into(),
                    millis: self.timeout.as_millis() as u64,
                }
            } else {
                PluginError::LaneClosed
            }
        })?
    }

    pub fn execute_command(&self, id: &str, args: Value) -> Result<Value, PluginError> {
        let (reply, answer) = mpsc::channel();
        self.requests
            .send(LaneRequest::Command {
                id: id.to_string(),
                args,
                reply,
            })
            .map_err(|_| PluginError::LaneClosed)?;
        answer.recv_timeout(self.timeout).map_err(|error| {
            if matches!(error, RecvTimeoutError::Timeout) {
                PluginError::Timeout {
                    hook: id.into(),
                    millis: self.timeout.as_millis() as u64,
                }
            } else {
                PluginError::LaneClosed
            }
        })?
    }

    /// Run the plugin's `onDeactivate` handlers and stop the lane.
    pub fn deactivate(&mut self) -> Result<(), PluginError> {
        let (reply, answer) = mpsc::channel();
        let result = match self.requests.send(LaneRequest::Deactivate { reply }) {
            Ok(()) => answer
                .recv_timeout(self.timeout)
                .map_err(|_| PluginError::Timeout {
                    hook: "onDeactivate".into(),
                    millis: self.timeout.as_millis() as u64,
                })?,
            Err(_) => Err(PluginError::LaneClosed),
        };
        let _ = self.requests.send(LaneRequest::Shutdown);
        if let Some(lane) = self.lane.take() {
            let _ = lane.join();
        }
        result
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        // The lane may still be inside a bundle that ignored its budget; detach
        // rather than block the caller forever, as Motrix terminates the worker.
        let _ = self.requests.send(LaneRequest::Shutdown);
        drop(self.lane.take());
    }
}

/// The wall clock a runaway bundle is stopped by: the interrupt handler aborts
/// the VM once the current call's budget has passed, which is what Motrix's
/// worker does by terminating the thread.
#[derive(Clone)]
struct LaneClock {
    deadline_ms: Arc<AtomicU64>,
}

impl LaneClock {
    fn new() -> Self {
        Self {
            deadline_ms: Arc::new(AtomicU64::new(u64::MAX)),
        }
    }

    fn arm(&self, budget: Duration) {
        self.deadline_ms
            .store(now_millis() + budget.as_millis() as u64, Ordering::Relaxed);
    }

    fn disarm(&self) {
        self.deadline_ms.store(u64::MAX, Ordering::Relaxed);
    }

    fn expired(&self) -> bool {
        now_millis() > self.deadline_ms.load(Ordering::Relaxed)
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// State the guest sees through `__rotrix_host`, owned by the lane thread.
struct LaneState {
    permissions: Vec<String>,
    /// The `storage` capability: a JSON key/value store.
    values: BTreeMap<String, Value>,
    /// The `fs.storage` capability: a sandboxed directory.
    fs: FsStorage,
    config: ConfigHost,
    i18n: I18nHost,
    notify: Arc<NotifyHost>,
    http: crate::http::HttpHost,
    ffmpeg: Arc<crate::ffmpeg::FfmpegHost>,
    /// The file scope for the hook that is running, when the payload names one.
    task: Option<crate::plugin_capabilities::FsTaskHost>,
    logs: Vec<PluginLogLine>,
    hook_metadata: Map<String, Value>,
    metadata_ops: Vec<MetadataOp>,
    /// The hook whose handler is running, for the phase matrix.
    phase: Option<&'static str>,
}

impl LaneState {
    fn allows(&self, capability: &str, method: &str) -> bool {
        if let Some((_, methods)) = REGISTRATION_ONLY
            .iter()
            .find(|(name, _)| *name == capability)
        {
            if methods.contains(&method) {
                return true;
            }
        }
        let Some((_, methods)) = EFFECTFUL.iter().find(|(name, _)| *name == capability) else {
            return false;
        };
        if !methods.contains(&method) {
            return false;
        }
        // Motrix's CAPABILITY_PERMISSIONS is the gate; everything else is
        // auto-injected, so log, crypto, config and i18n always answer.
        match required_permissions(capability) {
            None => true,
            Some(required) => required
                .iter()
                .any(|permission| self.permissions.iter().any(|granted| granted == permission)),
        }
    }
}

fn envelope_error(error: PluginError) -> String {
    json!({
        "ok": false,
        "code": error.code(),
        "message": error.message(),
    })
    .to_string()
}

fn run_lane(
    launch: PluginLaunch,
    inbox: Receiver<LaneRequest>,
    ready: Sender<Result<(), PluginError>>,
) {
    let bundle = launch.bundle;
    let permissions = launch.permissions;
    let limits = launch.limits;
    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = ready.send(Err(PluginError::Thrown(error.to_string())));
            return;
        }
    };
    runtime.set_memory_limit(limits.heap_mb * 1024 * 1024);
    runtime.set_max_stack_size(limits.stack_kb * 1024);
    let clock = LaneClock::new();
    let handler_clock = clock.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || handler_clock.expired())));
    let context = match Context::full(&runtime) {
        Ok(context) => context,
        Err(error) => {
            let _ = ready.send(Err(PluginError::Thrown(error.to_string())));
            return;
        }
    };

    let state = std::rc::Rc::new(std::cell::RefCell::new(LaneState {
        permissions,
        values: BTreeMap::new(),
        fs: FsStorage::new(launch.storage_root),
        config: launch.config,
        i18n: launch.i18n,
        notify: launch.notify,
        http: launch.http,
        ffmpeg: launch.ffmpeg,
        phase: None,
        task: None,
        logs: Vec::new(),
        hook_metadata: Map::new(),
        metadata_ops: Vec::new(),
    }));

    let booted = context.with(|ctx| {
        if let Err(error) = install_host_functions(&ctx, state.clone(), &limits) {
            return Err(PluginError::Thrown(error));
        }
        let prepared = prepare_bundle(&bundle);
        if let Err(error) = ctx.eval::<(), _>(prelude()) {
            return Err(PluginError::Thrown(error.to_string()));
        }
        clock.arm(limits.hook_timeout);
        let evaluated = ctx.eval::<(), _>(prepared.as_bytes());
        let expired = clock.expired();
        clock.disarm();
        match evaluated {
            Ok(()) => Ok(()),
            Err(_) if expired => Err(PluginError::Timeout {
                hook: "activate".into(),
                millis: limits.hook_timeout.as_millis() as u64,
            }),
            Err(error) => Err(exception_error(&ctx, error)),
        }
    });
    if let Err(error) = booted {
        let _ = ready.send(Err(error));
        return;
    }
    if ready.send(Ok(())).is_err() {
        return;
    }

    loop {
        let request = match inbox.recv() {
            Ok(request) => request,
            Err(_) => return,
        };
        match request {
            LaneRequest::Hook {
                hook,
                payload,
                metadata,
                reply,
            } => {
                let result = context.with(|ctx| {
                    if let Ok(mut state) = state.try_borrow_mut() {
                        state.hook_metadata = metadata;
                        state.metadata_ops.clear();
                        state.task = task_scope(&payload);
                        state.phase = hook.phase();
                    }
                    // The guest reads the metadata chain the host carries, so a
                    // later plugin sees what an earlier one staged.
                    let mut payload = payload.clone();
                    if let Some(object) = payload.as_object_mut() {
                        object.insert(
                            "metadata".into(),
                            Value::Object(
                                state
                                    .try_borrow()
                                    .map(|state| state.hook_metadata.clone())
                                    .unwrap_or_default(),
                            ),
                        );
                    }
                    run_guest_call(&ctx, &limits, &clock, || {
                        let name = serde_json::to_string(hook.as_str()).unwrap_or_default();
                        format!("__rotrix_start_hook({name}, {payload})")
                    })
                    .and_then(|value| {
                        let mut outcome: HookOutcome = serde_json::from_str(&value)
                            .map_err(|error| PluginError::Thrown(error.to_string()))?;
                        if let Ok(mut state) = state.try_borrow_mut() {
                            outcome.metadata = state.metadata_ops.clone();
                            // Hook exit disposes every reader, as Plan C does.
                            state.task = None;
                            state.phase = None;
                        }
                        Ok(outcome)
                    })
                });
                let _ = reply.send(result);
            }
            LaneRequest::Command { id, args, reply } => {
                let result = context.with(|ctx| {
                    run_guest_call(&ctx, &limits, &clock, || {
                        let id = serde_json::to_string(&id).unwrap_or_default();
                        format!("__rotrix_start_command({id}, {args})")
                    })
                    .and_then(|value| {
                        serde_json::from_str(&value)
                            .map_err(|error| PluginError::Thrown(error.to_string()))
                    })
                });
                let _ = reply.send(result);
            }
            LaneRequest::Deactivate { reply } => {
                let result = context.with(|ctx| {
                    run_guest_call(&ctx, &limits, &clock, || {
                        "__rotrix_deactivate()".to_string()
                    })
                    .map(|_| ())
                });
                let _ = reply.send(result);
            }
            LaneRequest::Shutdown => return,
        }
    }
}

/// Start a guest call and pump its promise until it settles or the budget runs out.
fn run_guest_call(
    ctx: &Ctx<'_>,
    limits: &PluginLimits,
    clock: &LaneClock,
    start: impl FnOnce() -> String,
) -> Result<String, PluginError> {
    let code = start();
    clock.arm(limits.hook_timeout);
    let started = ctx.eval::<JsValue<'_>, _>(code.as_bytes());
    let expired = clock.expired();
    clock.disarm();
    let value = started.map_err(|error| {
        if expired {
            PluginError::Timeout {
                hook: "guest".into(),
                millis: limits.hook_timeout.as_millis() as u64,
            }
        } else {
            exception_error(ctx, error)
        }
    })?;
    let Some(promise) = Promise::from_value(value.clone()).ok() else {
        // A synchronous guest call returns its JSON string directly.
        return value
            .get::<String>()
            .map_err(|error| PluginError::Thrown(error.to_string()));
    };
    let deadline = Instant::now() + limits.hook_timeout;
    loop {
        match promise.state() {
            PromiseState::Resolved => {
                return match promise.result::<String>() {
                    Some(Ok(value)) => Ok(value),
                    Some(Err(error)) => Err(PluginError::Thrown(error.to_string())),
                    None => Ok("{}".into()),
                };
            }
            PromiseState::Rejected => {
                // A rejected promise leaves its reason in the context, so the
                // code the capability bridge set on the error survives.
                return Err(match promise.result::<JsValue>() {
                    Some(Ok(value)) => classify_guest_error(value),
                    Some(Err(_)) => classify_guest_error(ctx.catch()),
                    None => PluginError::Thrown("rejected".into()),
                });
            }
            PromiseState::Pending => {}
        }
        if Instant::now() >= deadline {
            return Err(PluginError::Timeout {
                hook: "guest".into(),
                millis: limits.hook_timeout.as_millis() as u64,
            });
        }
        // Drain the microtask queue, then fire the timers that are due.
        ctx.drain_jobs()
            .map_err(|error| PluginError::Thrown(format!("{error:?}")))?;
        let ran: i32 = ctx
            .eval::<i32, _>("__rotrix_run_due_timers(Date.now())")
            .unwrap_or(0);
        if ran == 0 && promise.state() == PromiseState::Pending {
            thread::sleep(Duration::from_millis(2));
        }
    }
}

/// The `code` and `message` a guest error carries, as Motrix's capability errors do.
fn describe(value: JsValue<'_>) -> (Option<String>, String) {
    let object = value.as_object();
    let code = object.and_then(|object| object.get::<_, String>("code").ok());
    let message = object
        .and_then(|object| object.get::<_, String>("message").ok())
        .or_else(|| value.get::<String>().ok())
        .unwrap_or_else(|| "guest error".to_string());
    (code, message)
}

/// Turn a guest error into the coded error the host reports, keeping the code
/// the capability bridge put on it.
fn classify_guest_error(value: JsValue<'_>) -> PluginError {
    let (code, message) = describe(value);
    match code.as_deref() {
        Some(DENIED_CODE) => {
            let detail = message
                .strip_prefix("permission_denied: ")
                .unwrap_or(message.as_str());
            let (capability, method) = detail
                .split_once('.')
                .map(|(capability, method)| (capability.to_string(), method.to_string()))
                .unwrap_or_else(|| (detail.to_string(), String::new()));
            PluginError::Denied { capability, method }
        }
        Some(UNKNOWN_COMMAND_CODE) => PluginError::UnknownCommand(message),
        // Capability failures keep their own code, so a plugin can branch on
        // `plugin.fs.not_found` and friends instead of reading a message.
        Some(other) if other != FATAL_CODE => PluginError::Guest {
            code: other.to_string(),
            message,
        },
        _ => PluginError::Thrown(message),
    }
}

/// The exception a failed evaluation left in the context.
fn exception_error(ctx: &Ctx<'_>, error: rquickjs::Error) -> PluginError {
    if matches!(error, rquickjs::Error::Exception) {
        return classify_guest_error(ctx.catch());
    }
    PluginError::Thrown(error.to_string())
}

/// Turn the ESM bundle into a script the VM can evaluate: the `motrix:plugin-api`
/// import becomes a destructuring of the injected API object, which is the same
/// rewrite Motrix's capability bridge does before `vm.evalCode`.
fn prepare_bundle(bundle: &str) -> String {
    let mut out = String::with_capacity(bundle.len());
    for line in bundle.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("import type ") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("import ") {
            if let Some((bindings, source)) = rest.split_once(" from ") {
                let source = source.trim().trim_end_matches(';').trim();
                if source == "'motrix:plugin-api'" || source == "\"motrix:plugin-api\"" {
                    out.push_str(&format!(
                        "const {bindings} = globalThis.__motrix_plugin_api__;\n"
                    ));
                    continue;
                }
            }
        }
        if trimmed.starts_with("export ") {
            out.push_str(trimmed.trim_start_matches("export "));
            out.push('\n');
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn install_host_functions(
    ctx: &Ctx<'_>,
    state: std::rc::Rc<std::cell::RefCell<LaneState>>,
    limits: &PluginLimits,
) -> Result<(), String> {
    let host = Object::new(ctx.clone()).map_err(|error| error.to_string())?;

    let call_state = state.clone();
    let call = Function::new(
        ctx.clone(),
        move |capability: String, method: String, args: String| -> String {
            let mut state = call_state.borrow_mut();
            if !state.allows(&capability, &method) {
                return envelope_error(PluginError::Denied {
                    capability: capability.clone(),
                    method: method.clone(),
                });
            }
            let args: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
            match capability_call(&mut state, &capability, &method, args) {
                Ok(value) => json!({ "ok": true, "value": value }).to_string(),
                Err(error) => envelope_error(error),
            }
        },
    )
    .map_err(|error| error.to_string())?;
    host.set("call", call).map_err(|error| error.to_string())?;

    let log_state = state.clone();
    let log = Function::new(ctx.clone(), move |level: String, message: String| {
        if let Ok(mut state) = log_state.try_borrow_mut() {
            state.logs.push(PluginLogLine {
                level,
                message: message.chars().take(16 * 1024).collect(),
            });
        }
    })
    .map_err(|error| error.to_string())?;
    host.set("log", log).map_err(|error| error.to_string())?;

    let i18n_state = state.clone();
    let i18n_info = Function::new(ctx.clone(), move || -> String {
        let state = i18n_state.borrow();
        json!({
            "language": state.i18n.language,
            "dir": state.i18n.direction,
        })
        .to_string()
    })
    .map_err(|error| error.to_string())?;
    host.set("i18nInfo", i18n_info)
        .map_err(|error| error.to_string())?;

    let metadata_state = state.clone();
    let metadata = Function::new(ctx.clone(), move |method: String, args: String| -> String {
        let mut state = metadata_state.borrow_mut();
        let args: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
        let key = args.get("key").and_then(Value::as_str).unwrap_or_default();
        match method.as_str() {
            "getAll" => json!({ "ok": true, "value": state.hook_metadata }).to_string(),
            "keys" => {
                let keys: Vec<&String> = state.hook_metadata.keys().collect();
                json!({ "ok": true, "value": keys }).to_string()
            }
            "has" | "get" => {
                json!({ "ok": true, "value": state.hook_metadata.get(key) }).to_string()
            }
            "set" => {
                let value = args.get("value").cloned().unwrap_or(Value::Null);
                state.hook_metadata.insert(key.to_string(), value.clone());
                state.metadata_ops.push(MetadataOp::Set {
                    key: key.to_string(),
                    value,
                });
                json!({ "ok": true, "value": null }).to_string()
            }
            "delete" => {
                state.hook_metadata.remove(key);
                state.metadata_ops.push(MetadataOp::Delete {
                    key: key.to_string(),
                });
                json!({ "ok": true, "value": null }).to_string()
            }
            other => envelope_error(PluginError::Denied {
                capability: "metadata".into(),
                method: other.into(),
            }),
        }
    })
    .map_err(|error| error.to_string())?;
    host.set("metadata", metadata)
        .map_err(|error| error.to_string())?;

    let info = Object::new(ctx.clone()).map_err(|error| error.to_string())?;
    info.set("maxTimerDelayMs", limits.max_timer_delay_ms)
        .map_err(|error| error.to_string())?;
    info.set("maxPendingTimers", limits.max_pending_timers)
        .map_err(|error| error.to_string())?;
    host.set("info", info).map_err(|error| error.to_string())?;

    ctx.globals()
        .set("__rotrix_host", host)
        .map_err(|error| error.to_string())
}

fn capability_call(
    state: &mut LaneState,
    capability: &str,
    method: &str,
    args: Value,
) -> Result<Value, PluginError> {
    if phase_verdict(capability, method, state.phase) == PhaseVerdict::Disallowed {
        return Err(PluginError::Guest {
            code: DISALLOWED_IN_PHASE_CODE.into(),
            message: format!(
                "{capability}.{method} not allowed in {}",
                state.phase.unwrap_or("idle")
            ),
        });
    }
    let text = |name: &str| args.get(name).and_then(Value::as_str).unwrap_or_default();
    let key = text("key");
    match (capability, method) {
        ("storage", "get") => Ok(state.values.get(key).cloned().unwrap_or(Value::Null)),
        ("storage", "set") => {
            let value = args.get("value").cloned().unwrap_or(Value::Null);
            state.values.insert(key.to_string(), value);
            Ok(Value::Null)
        }
        ("storage", "delete") => {
            state.values.remove(key);
            Ok(Value::Null)
        }
        ("storage", "keys") => Ok(Value::Array(
            state
                .values
                .keys()
                .map(|key| Value::String(key.clone()))
                .collect(),
        )),
        ("storage", "compareAndSet") => {
            let expected = args.get("expected").cloned().unwrap_or(Value::Null);
            let next = args.get("value").cloned().unwrap_or(Value::Null);
            let current = state.values.get(key).cloned().unwrap_or(Value::Null);
            if current != expected {
                return Ok(json!({ "swapped": false, "current": current }));
            }
            state.values.insert(key.to_string(), next);
            Ok(json!({ "swapped": true, "current": current }))
        }
        ("commands", "execute") => Err(PluginError::UnknownCommand(text("id").to_string())),
        ("log", level) => {
            let message = text("message");
            state.logs.push(PluginLogLine {
                level: level.to_string(),
                message: message.chars().take(16 * 1024).collect(),
            });
            Ok(Value::Null)
        }
        ("crypto", "hash") => {
            let input = bytes_arg(&args, "input")?;
            let digest = CryptoHost::hash(text("alg"), &input).map_err(capability_error)?;
            Ok(bytes_value(digest))
        }
        ("crypto", "hmac") => {
            let key = bytes_arg(&args, "key")?;
            let input = bytes_arg(&args, "input")?;
            let digest = CryptoHost::hmac(text("alg"), &key, &input).map_err(capability_error)?;
            Ok(bytes_value(digest))
        }
        ("crypto", "randomBytes") => {
            let n = args.get("n").and_then(Value::as_u64).unwrap_or(0) as usize;
            Ok(bytes_value(
                CryptoHost::random_bytes(n).map_err(capability_error)?,
            ))
        }
        ("crypto", "aes") => {
            let params: AesParams = serde_json::from_value(args.clone())
                .map_err(|error| PluginError::Thrown(error.to_string()))?;
            Ok(bytes_value(
                CryptoHost::aes(&params).map_err(capability_error)?,
            ))
        }
        ("fs.storage", method) => {
            let path = text("path");
            match method {
                "exists" => Ok(json!(state.fs.exists(path).map_err(capability_error)?)),
                "stat" => {
                    let stat = state.fs.stat(path).map_err(capability_error)?;
                    Ok(json!({
                        "size": stat.size,
                        "isFile": stat.is_file,
                        "isDirectory": stat.is_directory,
                        "mtimeMs": stat.mtime_ms,
                    }))
                }
                "read" => {
                    let binary = text("encoding") == "binary";
                    match state.fs.read(path, binary).map_err(capability_error)? {
                        Ok(text) => Ok(Value::String(text)),
                        Err(bytes) => Ok(bytes_value(bytes)),
                    }
                }
                "write" => {
                    let data = if args.get("data").and_then(Value::as_str).is_some() {
                        text("data").as_bytes().to_vec()
                    } else {
                        bytes_arg(&args, "data")?
                    };
                    let overwrite = args
                        .get("overwrite")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    state
                        .fs
                        .write(path, &data, overwrite)
                        .map_err(capability_error)?;
                    Ok(Value::Null)
                }
                "delete" => {
                    let deleted = state.fs.delete(path).map_err(capability_error)?;
                    Ok(json!({ "deleted": deleted }))
                }
                "rename" => {
                    state
                        .fs
                        .rename(path, text("to"))
                        .map_err(capability_error)?;
                    Ok(Value::Null)
                }
                "mkdir" => {
                    state.fs.mkdir(path).map_err(capability_error)?;
                    Ok(Value::Null)
                }
                other => Err(PluginError::Denied {
                    capability: capability.to_string(),
                    method: other.to_string(),
                }),
            }
        }
        ("fs.task", method) => {
            let task = state.task.as_mut().ok_or_else(|| PluginError::Denied {
                capability: "fs.task".into(),
                method: method.into(),
            })?;
            match method {
                "stat" => {
                    let (size, mtime) = task.stat().map_err(capability_error)?;
                    Ok(json!({ "size": size, "mtime": mtime }))
                }
                "exists" => Ok(json!(task.exists())),
                "openReader" => {
                    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
                    let length = args.get("length").and_then(Value::as_u64);
                    let id = task.open_reader(offset, length).map_err(capability_error)?;
                    Ok(json!({ "reader": id }))
                }
                "read" => {
                    let reader = args
                        .get("reader")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| PluginError::Thrown("read: reader is required".into()))?;
                    let max = args
                        .get("maxChunkSize")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    match task.read(reader, max).map_err(capability_error)? {
                        Some(bytes) => Ok(bytes_value(bytes)),
                        None => Ok(Value::Null),
                    }
                }
                "closeReader" => {
                    if let Some(reader) = args.get("reader").and_then(Value::as_u64) {
                        task.close_reader(reader);
                    }
                    Ok(Value::Null)
                }
                "computeHash" => Ok(Value::String(
                    task.compute_hash(text("alg")).map_err(capability_error)?,
                )),
                "rename" => {
                    task.rename(text("filename")).map_err(capability_error)?;
                    Ok(Value::Null)
                }
                other => Err(PluginError::Denied {
                    capability: "fs.task".into(),
                    method: other.to_string(),
                }),
            }
        }
        ("http", "request") => {
            let request = crate::http::request_from_json(&args).map_err(capability_error)?;
            let response_type = request
                .response_type
                .unwrap_or(crate::http::ResponseType::Text);
            let response = state.http.request(&request).map_err(capability_error)?;
            Ok(crate::http::response_to_json(&response, response_type))
        }
        ("http", "get") => {
            let url = text("url");
            let opts = args.get("opts").and_then(Value::as_object);
            let shaped = crate::http::shorthand("GET", url, None, opts);
            let request = crate::http::request_from_json(&shaped).map_err(capability_error)?;
            let response = state.http.request(&request).map_err(capability_error)?;
            Ok(crate::http::response_to_json(
                &response,
                crate::http::ResponseType::Text,
            ))
        }
        ("http", "post") => {
            let url = text("url");
            let opts = args.get("opts").and_then(Value::as_object);
            let body = args.get("body").cloned();
            let shaped = crate::http::shorthand("POST", url, body, opts);
            let request = crate::http::request_from_json(&shaped).map_err(capability_error)?;
            let response = state.http.request(&request).map_err(capability_error)?;
            Ok(crate::http::response_to_json(
                &response,
                crate::http::ResponseType::Text,
            ))
        }
        ("ffmpeg", "available") => Ok(Value::Bool(state.ffmpeg.detection().available)),
        ("ffmpeg", "probe") => {
            let path = text("path");
            let info = state
                .ffmpeg
                .probe(Path::new(&path))
                .map_err(capability_error)?;
            Ok(json!({
                "durationMs": info.duration_ms,
                "format": info.format,
                "streams": info
                    .streams
                    .iter()
                    .map(|stream| json!({ "type": stream.kind, "codec": stream.codec }))
                    .collect::<Vec<_>>(),
            }))
        }
        ("ffmpeg", "run") => {
            let argv: Vec<String> = args
                .get("argv")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let output = text("outputPath");
            let run = state
                .ffmpeg
                .run(
                    &argv,
                    Path::new(&output),
                    args.get("timeoutMs").and_then(Value::as_u64),
                    args.get("expectedDurationMs")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                )
                .map_err(capability_error)?;
            Ok(ffmpeg_run_json(&run))
        }
        ("ffmpeg", "transcode") => {
            let input = text("input");
            let output = text("output");
            let run = state
                .ffmpeg
                .transcode(
                    Path::new(&input),
                    Path::new(&output),
                    args.get("videoCodec").and_then(Value::as_str),
                    args.get("audioCodec").and_then(Value::as_str),
                    args.get("timeoutMs").and_then(Value::as_u64),
                    args.get("expectedDurationMs")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                )
                .map_err(capability_error)?;
            Ok(ffmpeg_run_json(&run))
        }
        ("ffmpeg", "extractAudio") => {
            let input = text("input");
            let output = text("output");
            let run = state
                .ffmpeg
                .extract_audio(
                    Path::new(&input),
                    Path::new(&output),
                    args.get("codec").and_then(Value::as_str),
                    args.get("timeoutMs").and_then(Value::as_u64),
                    args.get("expectedDurationMs")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                )
                .map_err(capability_error)?;
            Ok(ffmpeg_run_json(&run))
        }
        ("config", "get") => Ok(state.config.get(key).map_err(capability_error)?),
        ("config", "getRaw") => Ok(state.config.get_raw(key)),
        ("config", "getAll") => Ok(Value::Object(
            state.config.get_all().map_err(capability_error)?,
        )),
        ("i18n", "t") => {
            let params = args.get("params").and_then(Value::as_object);
            Ok(Value::String(state.i18n.t(key, params)))
        }
        ("i18n", "info") => Ok(json!({
            "language": state.i18n.language,
            "dir": state.i18n.direction,
        })),
        ("notify", "show") => {
            let request: NotifyShow = serde_json::from_value(args.clone())
                .map_err(|error| PluginError::Thrown(error.to_string()))?;
            state.notify.show(request).map_err(capability_error)?;
            Ok(Value::Null)
        }
        _ => Err(PluginError::Denied {
            capability: capability.to_string(),
            method: method.to_string(),
        }),
    }
}

/// The file a hook's payload points at, when it names both halves of the path.
fn task_scope(payload: &Value) -> Option<crate::plugin_capabilities::FsTaskHost> {
    let save_dir = payload.get("saveDir").and_then(Value::as_str)?;
    let filename = payload.get("filename").and_then(Value::as_str)?;
    if save_dir.trim().is_empty() || filename.trim().is_empty() {
        return None;
    }
    Some(crate::plugin_capabilities::FsTaskHost::new(
        save_dir,
        std::path::Path::new(save_dir).join(filename),
    ))
}

/// Bytes cross the lane as base64 so a binary result survives JSON.
fn bytes_value(bytes: Vec<u8>) -> Value {
    use base64::Engine as _;
    json!({ "base64": base64::engine::general_purpose::STANDARD.encode(bytes) })
}

fn bytes_arg(args: &Value, name: &str) -> Result<Vec<u8>, PluginError> {
    use base64::Engine as _;
    match args.get(name) {
        Some(Value::String(text)) => base64::engine::general_purpose::STANDARD
            .decode(text)
            .map_err(|error| PluginError::Thrown(format!("{name}: {error}"))),
        Some(Value::Object(map)) => {
            let encoded = map
                .get("base64")
                .and_then(Value::as_str)
                .ok_or_else(|| PluginError::Thrown(format!("{name}: expected base64")))?;
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|error| PluginError::Thrown(format!("{name}: {error}")))
        }
        Some(Value::Array(items)) => Ok(items
            .iter()
            .map(|item| item.as_u64().unwrap_or(0) as u8)
            .collect()),
        _ => Ok(Vec::new()),
    }
}

/// A capability's coded failure keeps its Motrix code; a plain one is a throw.
fn ffmpeg_run_json(run: &crate::ffmpeg::FfmpegRun) -> Value {
    json!({
        "id": run.id,
        "outputPath": run.output_path.to_string_lossy(),
        "progress": run
            .progress
            .iter()
            .map(|progress| json!({
                "percent": progress.percent,
                "speed": progress.speed,
                "timeMs": progress.time_ms,
            }))
            .collect::<Vec<_>>(),
    })
}

fn capability_error(error: CapabilityError) -> PluginError {
    match error.code {
        Some(code) => PluginError::Guest {
            code,
            message: error.message,
        },
        None => PluginError::Thrown(error.message),
    }
}

/// The guest half of the API: `motrix:plugin-api` on the global object, the
/// timer caps, and the hook/command drivers the host calls.
fn prelude() -> &'static str {
    r#"
(function () {
  const host = globalThis.__rotrix_host;
  const info = host.info;
  const hooks = Object.create(null);
  const commands = new Map();
  const lifecycle = Object.create(null);
  const timers = [];
  let timerSeq = 1;

  function codedError(code, message) {
    const error = new Error(message || code);
    error.code = code;
    return error;
  }
  function unwrap(envelope) {
    const parsed = JSON.parse(envelope);
    if (parsed.ok) return parsed.value;
    throw codedError(parsed.code, parsed.message);
  }
  function call(capability, method, args) {
    return unwrap(host.call(capability, method, JSON.stringify(args === undefined ? null : args)));
  }

  // Binary values cross the lane as base64, but plugins still see Uint8Array.
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  function encodeBase64(bytes) {
    let out = '';
    for (let i = 0; i < bytes.length; i += 3) {
      const a = bytes[i];
      const b = i + 1 < bytes.length ? bytes[i + 1] : 0;
      const c = i + 2 < bytes.length ? bytes[i + 2] : 0;
      out += B64[a >> 2];
      out += B64[((a & 3) << 4) | (b >> 4)];
      out += i + 1 < bytes.length ? B64[((b & 15) << 2) | (c >> 6)] : '=';
      out += i + 2 < bytes.length ? B64[c & 63] : '=';
    }
    return out;
  }
  function decodeBase64(text) {
    const clean = String(text).replace(/[^A-Za-z0-9+/=]/g, '');
    const bytes = [];
    for (let i = 0; i < clean.length; i += 4) {
      const chunk = [0, 0, 0, 0];
      let padding = 0;
      for (let j = 0; j < 4; j += 1) {
        const symbol = clean[i + j];
        if (symbol === undefined || symbol === '=') { padding += 1; chunk[j] = 0; }
        else chunk[j] = B64.indexOf(symbol);
      }
      bytes.push((chunk[0] << 2) | (chunk[1] >> 4));
      if (padding < 2) bytes.push(((chunk[1] & 15) << 4) | (chunk[2] >> 2));
      if (padding < 1) bytes.push(((chunk[2] & 3) << 6) | chunk[3]);
    }
    return new Uint8Array(bytes);
  }
  function toBytes(value) {
    if (value && typeof value === 'object' && typeof value.base64 === 'string') {
      return decodeBase64(value.base64);
    }
    return value;
  }
  function fromBytes(value) {
    if (value instanceof Uint8Array || Array.isArray(value)) {
      return { base64: encodeBase64(Array.prototype.slice.call(value)) };
    }
    if (typeof value === 'string') return { base64: encodeBase64(
      Array.prototype.slice.call(new TextEncoderShim().encode(value))) };
    return { base64: '' };
  }
  // QuickJS has no TextEncoder; UTF-8 encoding by hand keeps strings usable
  // wherever Motrix accepts `string | Uint8Array`.
  function TextEncoderShim() {}
  TextEncoderShim.prototype.encode = function (text) {
    const out = [];
    for (let i = 0; i < text.length; i += 1) {
      let code = text.charCodeAt(i);
      if (code >= 0xd800 && code <= 0xdbff && i + 1 < text.length) {
        const next = text.charCodeAt(i + 1);
        code = 0x10000 + ((code - 0xd800) << 10) + (next - 0xdc00);
        i += 1;
      }
      if (code < 0x80) out.push(code);
      else if (code < 0x800) out.push(0xc0 | (code >> 6), 0x80 | (code & 63));
      else if (code < 0x10000) out.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
      else out.push(0xf0 | (code >> 18), 0x80 | ((code >> 12) & 63), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
    }
    return out;
  };

  const configListeners = [];
  const localeListeners = [];

  globalThis.setTimeout = function (fn, ms) {
    if (timers.length >= info.maxPendingTimers) throw codedError('plugin.capability.unavailable', 'timer limit');
    const delay = Math.min(Math.max(Number(ms) || 0, 0), info.maxTimerDelayMs);
    const id = timerSeq++;
    timers.push({ id: id, fn: fn, due: Date.now() + delay });
    return id;
  };
  globalThis.clearTimeout = function (id) {
    const index = timers.findIndex(function (timer) { return timer.id === id; });
    if (index >= 0) timers.splice(index, 1);
  };
  globalThis.__rotrix_run_due_timers = function (now) {
    let ran = 0;
    for (let index = 0; index < timers.length && ran < 64; ) {
      if (timers[index].due <= now) {
        const timer = timers.splice(index, 1)[0];
        ran += 1;
        try { timer.fn(); } catch (error) { host.log('error', String(error && error.message)); }
      } else {
        index += 1;
      }
    }
    return ran;
  };

  const fsStorage = {
    exists: function (path) { return call('fs.storage', 'exists', { path: String(path) }); },
    stat: function (path) { return call('fs.storage', 'stat', { path: String(path) }); },
    read: function (path, opts) {
      const encoding = (opts && opts.encoding) || 'utf8';
      const value = call('fs.storage', 'read', { path: String(path), encoding: encoding });
      return encoding === 'binary' ? toBytes(value) : value;
    },
    write: function (path, data, opts) {
      return call('fs.storage', 'write', {
        path: String(path),
        data: typeof data === 'string' ? data : fromBytes(data),
        overwrite: opts && opts.overwrite !== undefined ? opts.overwrite : true
      });
    },
    delete: function (path) { return call('fs.storage', 'delete', { path: String(path) }); },
    rename: function (from, to) {
      return call('fs.storage', 'rename', { path: String(from), to: String(to) });
    },
    mkdir: function (path) { return call('fs.storage', 'mkdir', { path: String(path) }); }
  };

  const fsTask = {
    stat: function () { return call('fs.task', 'stat', null); },
    exists: function () { return call('fs.task', 'exists', null); },
    openReader: function (opts) {
      const options = opts || {};
      const opened = call('fs.task', 'openReader', {
        offset: options.offset === undefined ? 0 : Number(options.offset),
        length: options.length === undefined ? null : Number(options.length)
      });
      const id = opened.reader;
      return {
        read: function (maxChunkSize) {
          const value = call('fs.task', 'read', { reader: id, maxChunkSize: Number(maxChunkSize) });
          return value === null ? null : toBytes(value);
        },
        close: function () { call('fs.task', 'closeReader', { reader: id }); }
      };
    },
    computeHash: function (alg) { return call('fs.task', 'computeHash', { alg: String(alg) }); },
    rename: function (filename) { return call('fs.task', 'rename', { filename: String(filename) }); }
  };

  function requestBody(body) {
    if (!body) return null;
    if (body.type === 'bytes') return { type: 'bytes', data: fromBytes(body.data) };
    return body;
  }
  function responseBody(response) {
    if (response && response.body && typeof response.body === 'object'
        && typeof response.body.base64 === 'string') {
      response.body = decodeBase64(response.body.base64);
    }
    return response;
  }
  const httpApi = {
    request: function (opts) {
      const options = Object.assign({}, opts || {});
      if (options.body) options.body = requestBody(options.body);
      return responseBody(call('http', 'request', options));
    },
    get: function (url, opts) {
      return responseBody(call('http', 'get', { url: String(url), opts: opts || null }));
    },
    post: function (url, body, opts) {
      return responseBody(call('http', 'post', {
        url: String(url), body: requestBody(body), opts: opts || null
      }));
    }
  };

  const ffmpegApi = {
    available: function () {
      return call('ffmpeg', 'available', {});
    },
    probe: function (path) {
      return call('ffmpeg', 'probe', { path: String(path) });
    },
    run: function (opts) {
      const options = Object.assign({}, opts || {});
      options.argv = (options.argv || []).map(String);
      return call('ffmpeg', 'run', options);
    },
    transcode: function (opts) {
      return call('ffmpeg', 'transcode', Object.assign({}, opts || {}));
    },
    extractAudio: function (opts) {
      return call('ffmpeg', 'extractAudio', Object.assign({}, opts || {}));
    }
  };

  const api = {
    hooks: {
      beforeCreate: function (fn) { hooks.beforeCreate = fn; },
      beforeFinalize: function (fn) { hooks.beforeFinalize = fn; },
      afterComplete: function (fn) { hooks.afterComplete = fn; },
      onError: function (fn) { hooks.onError = fn; }
    },
    lifecycle: {
      onActivate: function (fn) { lifecycle.onActivate = fn; },
      onDeactivate: function (fn) { lifecycle.onDeactivate = fn; }
    },
    commands: {
      register: function (id, fn) { commands.set(String(id), fn); },
      execute: function (id, args) {
        const handler = commands.get(String(id));
        if (!handler) throw codedError('plugin.command.unknown', String(id));
        return handler(args);
      }
    },
    storage: {
      get: function (key) { return call('storage', 'get', { key: String(key) }); },
      set: function (key, value) { return call('storage', 'set', { key: String(key), value: value }); },
      delete: function (key) { return call('storage', 'delete', { key: String(key) }); },
      keys: function () { return call('storage', 'keys', null); },
      compareAndSet: function (key, expected, value) {
        return call('storage', 'compareAndSet', { key: String(key), expected: expected, value: value });
      }
    },
    log: {
      trace: function (m) { host.log('trace', String(m)); },
      debug: function (m) { host.log('debug', String(m)); },
      info: function (m) { host.log('info', String(m)); },
      warn: function (m) { host.log('warn', String(m)); },
      error: function (m) { host.log('error', String(m)); },
      fatal: function (m) { host.log('fatal', String(m)); }
    },
    crypto: {
      hash: function (alg, input) {
        return toBytes(call('crypto', 'hash', { alg: String(alg), input: fromBytes(input) }));
      },
      hmac: function (alg, key, input) {
        return toBytes(call('crypto', 'hmac', {
          alg: String(alg), key: fromBytes(key), input: fromBytes(input)
        }));
      },
      randomBytes: function (n) {
        return toBytes(call('crypto', 'randomBytes', { n: Number(n) }));
      },
      aes: function (params) {
        return toBytes(call('crypto', 'aes', {
          mode: params.mode,
          op: params.op,
          key: fromBytes(params.key),
          iv: fromBytes(params.iv),
          data: fromBytes(params.data)
        }));
      }
    },
    fs: { storage: fsStorage, task: fsTask },
    http: httpApi,
    ffmpeg: ffmpegApi,
    config: {
      get: function (key) { return call('config', 'get', { key: String(key) }); },
      getRaw: function (key) { return call('config', 'getRaw', { key: String(key) }); },
      getAll: function () { return call('config', 'getAll', null); },
      onChange: function (handler) {
        configListeners.push(handler);
        return { dispose: function () {
          const index = configListeners.indexOf(handler);
          if (index >= 0) configListeners.splice(index, 1);
        } };
      }
    },
    i18n: {
      t: function (key, params) {
        return call('i18n', 't', { key: String(key), params: params === undefined ? null : params });
      },
      on: function (handler) {
        localeListeners.push(handler);
        return function () {
          const index = localeListeners.indexOf(handler);
          if (index >= 0) localeListeners.splice(index, 1);
        };
      }
    },
    notify: {
      show: function (opts) {
        const request = opts || {};
        return call('notify', 'show', {
          id: request.id === undefined ? null : String(request.id),
          title: String(request.title),
          body: String(request.body),
          icon: request.icon === undefined ? null : String(request.icon),
          urgency: request.urgency === undefined ? null : String(request.urgency)
        });
      }
    }
  };
  const locale = JSON.parse(host.i18nInfo());
  api.i18n.language = locale.language;
  api.i18n.dir = locale.dir;
  globalThis.__motrix_plugin_api__ = api;
  globalThis.console = api.log;

  function makeMetadata(seed) {
    const view = Object.assign(Object.create(null), seed || {});
    return {
      getAll: function () { return Object.assign({}, view); },
      keys: function () { return Object.keys(view); },
      has: function (key) { return Object.prototype.hasOwnProperty.call(view, key); },
      get: function (key) {
        const value = host.metadata('get', JSON.stringify({ key: String(key) }));
        return JSON.parse(value).value;
      },
      set: function (key, value) {
        host.metadata('set', JSON.stringify({ key: String(key), value: value }));
        view[String(key)] = value;
      },
      delete: function (key) {
        host.metadata('delete', JSON.stringify({ key: String(key) }));
        delete view[String(key)];
      }
    };
  }

  function makeContext(payload, phase) {
    const patch = {};
    const context = Object.assign({}, payload);
    context.update = function (next) {
      if (phase === 'afterComplete' || phase === 'onError') {
        throw codedError(
          'plugin.capability.disallowed_in_phase',
          'ctx.update not allowed in ' + phase
        );
      }
      if (next && typeof next === 'object') Object.assign(patch, next);
      return context;
    };
    context.metadata = makeMetadata(payload && payload.metadata);
    return { context: context, patch: patch };
  }

  globalThis.__rotrix_start_hook = function (name, payload) {
    const handler = hooks[name];
    if (typeof handler !== 'function') return JSON.stringify({ patch: {}, handled: false });
    const built = makeContext(payload, name);
    return Promise.resolve(handler(built.context)).then(function () {
      return JSON.stringify({ patch: built.patch, handled: true });
    });
  };

  globalThis.__rotrix_start_command = function (id, args) {
    const handler = commands.get(String(id));
    if (typeof handler !== 'function') throw codedError('plugin.command.unknown', String(id));
    return Promise.resolve(handler(args)).then(function (value) {
      return JSON.stringify(value === undefined ? null : value);
    });
  };

  globalThis.__rotrix_deactivate = function () {
    const handler = lifecycle.onDeactivate;
    if (typeof handler !== 'function') return Promise.resolve('null');
    return Promise.resolve(handler()).then(function () { return 'null'; });
  };
})();
"#
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNDLE: &str = r#"
import { hooks, commands, storage, log } from 'motrix:plugin-api'

hooks.beforeCreate(async (ctx) => {
  log.info('before ' + ctx.filename)
  const previous = await storage.get('seen')
  await storage.set('seen', ctx.filename)
  ctx.metadata.set('previous', previous)
  ctx.update({ filename: ctx.filename + '.renamed' })
  return ctx
})

hooks.onError(async (ctx) => {
  log.error('failed ' + ctx.error.code)
})

commands.register('demo.read', async () => storage.get('seen'))
"#;

    fn host(permissions: &[&str]) -> PluginHost {
        PluginHost::start(
            "test.demo",
            BUNDLE,
            &permissions
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>(),
            PluginLimits::default(),
        )
        .expect("plugin boots")
    }

    #[test]
    fn a_bundle_boots_and_registers_its_hooks() {
        let host = host(&["storage"]);
        assert_eq!(host.plugin_id(), "test.demo");
        let outcome = host
            .invoke_hook(
                HookName::BeforeCreate,
                json!({ "filename": "late" }),
                Map::new(),
            )
            .expect("hook runs");
        assert!(outcome.handled);
        assert_eq!(outcome.patch.get("filename"), Some(&json!("late.renamed")));
        assert_eq!(
            outcome.metadata,
            vec![MetadataOp::Set {
                key: "previous".into(),
                value: Value::Null
            }]
        );
    }

    #[test]
    fn a_capability_the_manifest_does_not_grant_is_denied() {
        let host = host(&[]);
        let error = host
            .invoke_hook(
                HookName::BeforeCreate,
                json!({ "filename": "late" }),
                Map::new(),
            )
            .expect_err("storage is not granted");
        assert_eq!(error.code(), DENIED_CODE);
        assert!(error.message().contains("storage.get"), "{error:?}");
    }

    #[test]
    fn commands_run_in_the_same_vm_and_see_storage() {
        let host = host(&["storage"]);
        host.invoke_hook(
            HookName::BeforeCreate,
            json!({ "filename": "first" }),
            Map::new(),
        )
        .expect("hook runs");
        let value = host
            .execute_command("demo.read", Value::Null)
            .expect("command runs");
        assert_eq!(value, json!("first"));
        let error = host
            .execute_command("demo.missing", Value::Null)
            .expect_err("unregistered command");
        assert_eq!(error.code(), UNKNOWN_COMMAND_CODE);
    }

    #[test]
    fn an_unregistered_hook_reports_that_it_was_not_handled() {
        let host = host(&["storage"]);
        let outcome = host
            .invoke_hook(HookName::AfterComplete, json!({}), Map::new())
            .expect("hook runs");
        assert!(!outcome.handled);
        assert!(outcome.patch.is_empty());
    }

    #[test]
    fn the_error_hook_sees_the_error_payload() {
        let host = host(&["storage"]);
        let outcome = host
            .invoke_hook(
                HookName::OnError,
                json!({ "error": { "code": "network" } }),
                Map::new(),
            )
            .expect("hook runs");
        assert!(outcome.handled);
    }

    #[test]
    fn a_throwing_bundle_reports_a_fatal_error() {
        let error = PluginHost::start(
            "test.broken",
            "throw new Error('boom')",
            &[],
            PluginLimits::default(),
        )
        .err()
        .expect("bundle throws");
        assert_eq!(error.code(), FATAL_CODE);
        assert!(error.message().contains("boom"), "{error:?}");
    }

    #[test]
    fn a_runaway_hook_times_out() {
        let limits = PluginLimits {
            hook_timeout: Duration::from_millis(120),
            ..PluginLimits::default()
        };
        let host = PluginHost::start(
            "test.spin",
            "import { hooks } from 'motrix:plugin-api'\nhooks.beforeCreate(() => { for (;;) {} })",
            &[],
            limits,
        )
        .expect("plugin boots");
        let error = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect_err("the hook never settles");
        assert_eq!(error.code(), HOOK_TIMEOUT_CODE);
    }

    #[test]
    fn timers_are_capped_and_run_while_the_hook_waits() {
        let host = PluginHost::start(
            "test.timers",
            r#"
import { hooks } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  await new Promise((resolve) => setTimeout(resolve, 5))
  ctx.update({ ran: true })
})
"#,
            &[],
            PluginLimits::default(),
        )
        .expect("plugin boots");
        let outcome = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect("hook runs");
        assert_eq!(outcome.patch.get("ran"), Some(&json!(true)));
    }

    #[test]
    fn deactivate_runs_the_lifecycle_handler_and_closes_the_lane() {
        let mut host = PluginHost::start(
            "test.lifecycle",
            r#"
import { lifecycle, storage } from 'motrix:plugin-api'
lifecycle.onDeactivate(async () => { await storage.set('closed', true) })
"#,
            &["storage".to_string()],
            PluginLimits::default(),
        )
        .expect("plugin boots");
        host.deactivate().expect("deactivate runs");
        let error = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect_err("the lane is closed");
        assert_eq!(error.code(), FATAL_CODE);
    }

    #[test]
    fn crypto_capability_answers_with_uint8array_values() {
        let host = PluginHost::start(
            "test.crypto",
            r#"
import { hooks, crypto } from 'motrix:plugin-api'
function hex(bytes) {
  let out = ''
  for (let i = 0; i < bytes.length; i += 1) out += ('0' + bytes[i].toString(16)).slice(-2)
  return out
}
hooks.beforeCreate((ctx) => {
  const digest = crypto.hash('sha256', 'abc')
  const random = crypto.randomBytes(8)
  ctx.update({
    sha256: hex(digest),
    isBytes: digest instanceof Uint8Array,
    randomLength: random.length,
  })
})
"#,
            &[],
            PluginLimits::default(),
        )
        .expect("plugin boots");
        let outcome = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect("hook runs");
        assert_eq!(
            outcome.patch.get("sha256"),
            Some(&json!(
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            ))
        );
        assert_eq!(outcome.patch.get("isBytes"), Some(&json!(true)));
        assert_eq!(outcome.patch.get("randomLength"), Some(&json!(8)));
    }

    #[test]
    fn fs_storage_stays_inside_the_plugin_directory() {
        let home = tempfile::tempdir().unwrap();
        let launch = PluginLaunch {
            storage_root: home.path().join("storage"),
            permissions: vec!["fs.storage".to_string()],
            ..PluginLaunch::bare(
                "test.fs",
                r#"
import { hooks, fs } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  await fs.storage.write('notes/a.txt', 'hello')
  const text = await fs.storage.read('notes/a.txt')
  const stat = await fs.storage.stat('notes/a.txt')
  ctx.update({ text: text, size: stat.size, isFile: stat.isFile })
  try {
    await fs.storage.read('../../escape.txt')
  } catch (error) {
    ctx.update({ code: error.code })
  }
})
"#,
                &["fs.storage".to_string()],
                PluginLimits::default(),
            )
        };
        let host = PluginHost::start_with(launch).expect("plugin boots");
        let outcome = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect("hook runs");
        assert_eq!(outcome.patch.get("text"), Some(&json!("hello")));
        assert_eq!(outcome.patch.get("size"), Some(&json!(5)));
        assert_eq!(outcome.patch.get("isFile"), Some(&json!(true)));
        assert_eq!(
            outcome.patch.get("code"),
            Some(&json!("plugin.fs.path_outside_sandbox"))
        );
        assert!(home.path().join("storage/notes/a.txt").is_file());
    }

    #[test]
    fn a_capability_that_needs_a_permission_is_refused_without_one() {
        let host = PluginHost::start(
            "test.denied",
            r#"
import { hooks, fs } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  try {
    await fs.storage.exists('a.txt')
  } catch (error) {
    ctx.update({ code: error.code })
  }
})
"#,
            &[],
            PluginLimits::default(),
        )
        .expect("plugin boots");
        let outcome = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect("hook runs");
        assert_eq!(outcome.patch.get("code"), Some(&json!(DENIED_CODE)));
    }

    #[test]
    fn config_and_i18n_are_auto_injected_like_motrix() {
        let mut defaults = Map::new();
        defaults.insert("quality".into(), json!("high"));
        let mut stored = Map::new();
        stored.insert("quality".into(), json!("low"));
        let mut current = BTreeMap::new();
        current.insert("greeting".into(), "Bonjour {{name}}".into());
        let mut fallback = BTreeMap::new();
        fallback.insert("only.fallback".into(), "English".into());
        let launch = PluginLaunch {
            config: ConfigHost::new(stored, defaults, Vec::new()),
            i18n: I18nHost::new("fr-FR", current, fallback),
            ..PluginLaunch::bare(
                "test.config",
                r#"
import { hooks, config, i18n } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  const all = await config.getAll()
  ctx.update({
    quality: await config.get('quality'),
    raw: await config.getRaw('quality'),
    all: all,
    greeting: i18n.t('greeting', { name: 'Ada' }),
    fallback: i18n.t('only.fallback'),
    language: i18n.language,
    dir: i18n.dir,
  })
})
"#,
                &[],
                PluginLimits::default(),
            )
        };
        let host = PluginHost::start_with(launch).expect("plugin boots");
        let outcome = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect("hook runs");
        assert_eq!(outcome.patch.get("quality"), Some(&json!("low")));
        assert_eq!(outcome.patch.get("raw"), Some(&json!("low")));
        assert_eq!(outcome.patch.get("all"), Some(&json!({ "quality": "low" })));
        assert_eq!(outcome.patch.get("greeting"), Some(&json!("Bonjour Ada")));
        assert_eq!(outcome.patch.get("fallback"), Some(&json!("English")));
        assert_eq!(outcome.patch.get("language"), Some(&json!("fr-FR")));
        assert_eq!(outcome.patch.get("dir"), Some(&json!("ltr")));
    }

    #[test]
    fn fs_task_streams_the_file_the_hook_was_given() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("movie.bin"), b"0123456789").unwrap();
        let host = PluginHost::start(
            "test.task",
            r#"
import { hooks, fs } from 'motrix:plugin-api'
hooks.beforeFinalize(async (ctx) => {
  const stat = await fs.task.stat()
  const digest = await fs.task.computeHash('sha1')
  const reader = fs.task.openReader({ offset: 4, length: 4 })
  const first = reader.read(3)
  const second = reader.read(3)
  const end = reader.read(3)
  reader.close()
  ctx.update({
    size: stat.size,
    digest: digest,
    first: Array.from(first).map((b) => String.fromCharCode(b)).join(''),
    second: Array.from(second).map((b) => String.fromCharCode(b)).join(''),
    end: end,
  })
})
"#,
            &["fs.task.read".to_string()],
            PluginLimits::default(),
        )
        .expect("plugin boots");
        let outcome = host
            .invoke_hook(
                HookName::BeforeFinalize,
                json!({ "saveDir": home.path(), "filename": "movie.bin" }),
                Map::new(),
            )
            .expect("hook runs");
        assert_eq!(outcome.patch.get("size"), Some(&json!(10)));
        assert_eq!(
            outcome.patch.get("digest"),
            Some(&json!("87acec17cd9dcd20a716cc2cf67417b71c8a7016"))
        );
        assert_eq!(outcome.patch.get("first"), Some(&json!("456")));
        assert_eq!(outcome.patch.get("second"), Some(&json!("7")));
        assert_eq!(outcome.patch.get("end"), Some(&Value::Null));
    }

    #[test]
    fn the_phase_matrix_refuses_what_motrix_refuses() {
        let bundle = r#"
import { hooks, fs } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  try {
    await fs.task.stat()
  } catch (error) {
    ctx.update({ deniedInCreate: error.code })
  }
  ctx.update({ renamed: 'not attempted' })
})
hooks.onError(async (ctx) => {
  ctx.update({ errorPhase: true })
})
"#;
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("movie.bin"), b"x").unwrap();
        let host = PluginHost::start(
            "test.phase",
            bundle,
            &["fs.task.read".to_string()],
            PluginLimits::default(),
        )
        .expect("plugin boots");
        let payload = json!({ "saveDir": home.path(), "filename": "movie.bin" });
        let created = host
            .invoke_hook(HookName::BeforeCreate, payload.clone(), Map::new())
            .expect("hook runs");
        assert_eq!(
            created.patch.get("deniedInCreate"),
            Some(&json!("plugin.capability.disallowed_in_phase"))
        );
        // `ctx.update` is itself refused once the task is complete.
        let error = host
            .invoke_hook(HookName::OnError, payload, Map::new())
            .expect_err("ctx.update is disallowed on the error path");
        assert_eq!(error.code(), "plugin.capability.disallowed_in_phase");
    }

    #[test]
    fn http_requests_reach_the_allowed_host_from_the_guest() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write};
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                        break;
                    }
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}",
                );
            }
        });
        let url = format!("http://127.0.0.1:{port}/ping");
        let launch = PluginLaunch {
            http: crate::http::HttpHost::new(None, vec!["<all_urls>".into()], None),
            ..PluginLaunch::bare(
                "test.http",
                r#"
import { hooks, http } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  const response = await http.request({ url: ctx.url, responseType: 'json' })
  let denied = null
  try {
    await http.get('https://outside.example/', { responseType: 'text' })
  } catch (error) {
    denied = error.code
  }
  ctx.update({ ok: response.body.ok, status: response.status, denied: denied })
})
"#,
                &["http".to_string()],
                PluginLimits::default(),
            )
        };
        let host = PluginHost::start_with(launch).expect("plugin boots");
        let outcome = host
            .invoke_hook(HookName::BeforeCreate, json!({ "url": url }), Map::new())
            .expect("hook runs");
        assert_eq!(outcome.patch.get("ok"), Some(&json!(true)));
        assert_eq!(outcome.patch.get("status"), Some(&json!(200)));
        // The same host, confined to one host pattern, refuses the other one.
        let confined = PluginHost::start_with(PluginLaunch {
            http: crate::http::HttpHost::new(None, vec!["http://127.0.0.1/*".to_string()], None),
            ..PluginLaunch::bare(
                "test.http.confined",
                r#"
import { hooks, http } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  try {
    await http.get('https://outside.example/', { responseType: 'text' })
  } catch (error) {
    ctx.update({ denied: error.code })
  }
  ctx.update({ port: null })
})
"#,
                &["http".to_string()],
                PluginLimits::default(),
            )
        })
        .expect("plugin boots");
        let confined_outcome = confined
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect("hook runs");
        assert_eq!(
            confined_outcome.patch.get("denied"),
            Some(&json!("plugin.http.host_not_permitted"))
        );
        // `<all_urls>` allows the host, so only DNS can fail there.
        assert_eq!(
            outcome.patch.get("denied"),
            Some(&json!("plugin.http.network"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn ffmpeg_probe_and_transcode_reach_the_guest() {
        use std::os::unix::fs::PermissionsExt;

        let home = tempfile::tempdir().unwrap();
        let binary = home.path().join("ffmpeg");
        std::fs::write(
            &binary,
            "#!/bin/sh\nfor arg in \"$@\"; do if [ \"$arg\" = \"-y\" ]; then has_output=1; fi; done\nif [ -z \"$has_output\" ]; then\n  echo \"Input #0, mov, from 'in.mp4':\" >&2\n  echo '  Duration: 00:00:02.00, start: 0.0' >&2\n  echo '  Stream #0:0: Video: h264, yuv420p' >&2\n  exit 1\nfi\nout=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-y\" ]; then shift; out=\"$1\"; fi; shift; done\necho 'time=00:00:01.00 speed=1.5x' >&2\n: > \"$out\"\n",
        )
        .unwrap();
        let mut permissions = std::fs::metadata(&binary).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&binary, permissions).unwrap();

        let input = home.path().join("in.mp4");
        std::fs::write(&input, b"input").unwrap();
        let output = home.path().join("out.mp4");
        let bundle = format!(
            r#"
import {{ hooks, ffmpeg }} from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {{
  const info = await ffmpeg.probe('{input}')
  const run = await ffmpeg.transcode({{ input: '{input}', output: '{output}' }})
  ctx.update({{
    durationMs: info.durationMs,
    format: info.format,
    stream: info.streams[0].codec,
    progress: run.progress[0].speed,
    outputPath: run.outputPath,
    available: await ffmpeg.available()
  }})
}})
"#,
            input = input.display(),
            output = output.display()
        );
        let host = PluginHost::start_with(PluginLaunch {
            ffmpeg: crate::ffmpeg::FfmpegHost::new(crate::ffmpeg::FfmpegDetection {
                available: true,
                binary_path: Some(binary),
            })
            .into(),
            ..PluginLaunch::bare(
                "test.ffmpeg",
                &bundle,
                &["ffmpeg".to_string()],
                PluginLimits::default(),
            )
        })
        .expect("plugin boots");
        let outcome = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect("hook runs");
        assert_eq!(outcome.patch.get("durationMs"), Some(&json!(2000)));
        assert_eq!(outcome.patch.get("format"), Some(&json!("mov")));
        assert_eq!(outcome.patch.get("stream"), Some(&json!("h264")));
        assert_eq!(outcome.patch.get("progress"), Some(&json!("1.5x")));
        assert_eq!(outcome.patch.get("available"), Some(&json!(true)));
        assert!(output.is_file());
    }

    #[test]
    fn notify_reports_unavailable_in_a_runtime_without_notifications() {
        let host = PluginHost::start(
            "test.notify",
            r#"
import { hooks, notify } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  try {
    await notify.show({ title: 't', body: 'b' })
  } catch (error) {
    ctx.update({ code: error.code })
  }
})
"#,
            &["notify".to_string()],
            PluginLimits::default(),
        )
        .expect("plugin boots");
        let outcome = host
            .invoke_hook(HookName::BeforeCreate, json!({}), Map::new())
            .expect("hook runs");
        assert_eq!(
            outcome.patch.get("code"),
            Some(&json!("plugin.capability.unavailable"))
        );
    }

    #[test]
    fn the_api_import_is_rewritten_to_the_injected_object() {
        let prepared = prepare_bundle(
            "import type { JsonValue } from 'motrix:plugin-api'\nimport { hooks } from 'motrix:plugin-api'\nhooks.beforeCreate(() => {})\n",
        );
        assert!(prepared.contains("const { hooks } = globalThis.__motrix_plugin_api__;"));
        assert!(!prepared.contains("motrix:plugin-api"));
        assert!(!prepared.contains("import type"));
    }
}
