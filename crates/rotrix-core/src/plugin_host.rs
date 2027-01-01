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

use rquickjs::promise::{Promise, PromiseState};
use rquickjs::{Context, Ctx, Function, Object, Runtime, Value as JsValue};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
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

/// Capability methods that need a granted permission, from `EFFECTFUL`.
const EFFECTFUL: [(&str, &[&str]); 12] = [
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
        &["stat", "exists", "openReader", "computeHash", "rename"],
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
}

impl PluginError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Thrown(_) => FATAL_CODE,
            Self::Denied { .. } => DENIED_CODE,
            Self::Timeout { .. } => HOOK_TIMEOUT_CODE,
            Self::LaneClosed => FATAL_CODE,
            Self::UnknownCommand(_) => UNKNOWN_COMMAND_CODE,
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
        let (requests, inbox) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let id = plugin_id.to_string();
        let source = bundle.to_string();
        let granted = permissions.to_vec();
        let lane_limits = limits.clone();
        let lane = thread::Builder::new()
            .name(format!("plugin-{plugin_id}"))
            .spawn(move || run_lane(source, granted, lane_limits, inbox, ready_tx))
            .map_err(|error| PluginError::Thrown(error.to_string()))?;
        match ready_rx.recv_timeout(limits.hook_timeout) {
            Ok(Ok(())) => Ok(Self {
                plugin_id: id,
                permissions: permissions.to_vec(),
                requests,
                lane: Some(lane),
                timeout: limits.hook_timeout,
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(PluginError::Timeout {
                hook: "activate".into(),
                millis: limits.hook_timeout.as_millis() as u64,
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
    storage: BTreeMap<String, Value>,
    logs: Vec<PluginLogLine>,
    hook_metadata: Map<String, Value>,
    metadata_ops: Vec<MetadataOp>,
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
        // `metadata` and `log` are host-scoped: a hook always gets its own
        // metadata view and its own log stream, as Motrix auto-injects them.
        matches!(capability, "metadata" | "log")
            || self.permissions.iter().any(|granted| granted == capability)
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
    bundle: String,
    permissions: Vec<String>,
    limits: PluginLimits,
    inbox: Receiver<LaneRequest>,
    ready: Sender<Result<(), PluginError>>,
) {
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
        storage: BTreeMap::new(),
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
                        if let Ok(state) = state.try_borrow() {
                            outcome.metadata = state.metadata_ops.clone();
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
    let key = args.get("key").and_then(Value::as_str).unwrap_or_default();
    match (capability, method) {
        ("storage", "get") => Ok(state.storage.get(key).cloned().unwrap_or(Value::Null)),
        ("storage", "set") => {
            let value = args.get("value").cloned().unwrap_or(Value::Null);
            state.storage.insert(key.to_string(), value);
            Ok(Value::Null)
        }
        ("storage", "delete") => {
            state.storage.remove(key);
            Ok(Value::Null)
        }
        ("storage", "keys") => Ok(Value::Array(
            state
                .storage
                .keys()
                .map(|key| Value::String(key.clone()))
                .collect(),
        )),
        ("storage", "compareAndSet") => {
            let expected = args.get("expected").cloned().unwrap_or(Value::Null);
            let next = args.get("value").cloned().unwrap_or(Value::Null);
            let current = state.storage.get(key).cloned().unwrap_or(Value::Null);
            if current != expected {
                return Ok(json!({ "swapped": false, "current": current }));
            }
            state.storage.insert(key.to_string(), next);
            Ok(json!({ "swapped": true, "current": current }))
        }
        ("commands", "execute") => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            Err(PluginError::UnknownCommand(id.to_string()))
        }
        ("log", level) => {
            let message = args
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            state.logs.push(PluginLogLine {
                level: level.to_string(),
                message: message.chars().take(16 * 1024).collect(),
            });
            Ok(Value::Null)
        }
        _ => Err(PluginError::Denied {
            capability: capability.to_string(),
            method: method.to_string(),
        }),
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
    }
  };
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

  function makeContext(payload) {
    const patch = {};
    const context = Object.assign({}, payload);
    context.update = function (next) {
      if (next && typeof next === 'object') Object.assign(patch, next);
      return context;
    };
    context.metadata = makeMetadata(payload && payload.metadata);
    return { context: context, patch: patch };
  }

  globalThis.__rotrix_start_hook = function (name, payload) {
    const handler = hooks[name];
    if (typeof handler !== 'function') return JSON.stringify({ patch: {}, handled: false });
    const built = makeContext(payload);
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
    fn the_api_import_is_rewritten_to_the_injected_object() {
        let prepared = prepare_bundle(
            "import type { JsonValue } from 'motrix:plugin-api'\nimport { hooks } from 'motrix:plugin-api'\nhooks.beforeCreate(() => {})\n",
        );
        assert!(prepared.contains("const { hooks } = globalThis.__motrix_plugin_api__;"));
        assert!(!prepared.contains("motrix:plugin-api"));
        assert!(!prepared.contains("import type"));
    }
}
