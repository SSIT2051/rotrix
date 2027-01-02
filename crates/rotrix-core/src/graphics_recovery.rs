//! Port of Motrix `src/main/platform/graphics-recovery.ts`.
//!
//! Durable desktop-only policy for repeated GPU process failures. Writes are
//! synchronous because the host can die immediately after another GPU crash.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const GPU_FAILURE_LIMIT: u32 = 3;
pub const GPU_FAILURE_WINDOW_MS: i64 = 5 * 60 * 1_000;
pub const GPU_HEALTHY_INTERVAL_MS: i64 = 60 * 1_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuFailure {
    pub at: i64,
    #[serde(default)]
    pub reason: String,
    #[serde(default, rename = "exitCode")]
    pub exit_code: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryState {
    pub version: u32,
    #[serde(rename = "consecutiveFailures")]
    pub consecutive_failures: u32,
    #[serde(rename = "lastFailureAt")]
    pub last_failure_at: Option<i64>,
    #[serde(rename = "recoveryPending")]
    pub recovery_pending: bool,
    #[serde(rename = "noticeId")]
    pub notice_id: Option<String>,
    #[serde(default)]
    pub failures: Vec<GpuFailure>,
}

impl Default for RecoveryState {
    fn default() -> Self {
        Self {
            version: 1,
            consecutive_failures: 0,
            last_failure_at: None,
            recovery_pending: false,
            notice_id: None,
            failures: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoveryNotice {
    pub id: String,
}

/// Failures that may count towards conservative recovery. `clean-exit` and
/// `killed` are logged but never escalate, exactly like Motrix.
fn counts_towards_recovery(reason: &str) -> bool {
    matches!(reason, "crashed" | "abnormal-exit" | "launch-failed")
}

pub struct GraphicsRecovery {
    state_path: PathBuf,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
    state: RecoveryState,
    preference_enabled: bool,
    pub hardware_acceleration: bool,
    pub recovered_at_startup: bool,
}

impl GraphicsRecovery {
    pub fn load(state_path: impl Into<PathBuf>, hardware_acceleration: bool) -> Self {
        Self::with_clock(state_path, hardware_acceleration, Box::new(now_ms))
    }

    pub fn with_clock(
        state_path: impl Into<PathBuf>,
        hardware_acceleration: bool,
        now: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        let state_path = state_path.into();
        let state = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<RecoveryState>(&raw).ok())
            .unwrap_or_default();
        let recovered_at_startup = state.recovery_pending;
        let mut recovery = Self {
            state_path,
            now,
            state,
            preference_enabled: hardware_acceleration,
            hardware_acceleration: hardware_acceleration && !recovered_at_startup,
            recovered_at_startup,
        };
        if recovered_at_startup && recovery.state.notice_id.is_none() {
            recovery.state.notice_id = Some(Uuid::new_v4().to_string());
            recovery.persist();
        }
        recovery
    }

    pub fn record_failure(&mut self, reason: &str, exit_code: i64) -> &RecoveryState {
        let at = (self.now)();
        self.state.failures.push(GpuFailure {
            at,
            reason: reason.to_string(),
            exit_code,
        });
        if self.state.failures.len() > 10 {
            let drop = self.state.failures.len() - 10;
            self.state.failures.drain(0..drop);
        }
        if self.hardware_acceleration && self.preference_enabled && counts_towards_recovery(reason)
        {
            let previous = self.state.last_failure_at;
            let consecutive = previous
                .map(|previous| at >= previous && at - previous <= GPU_FAILURE_WINDOW_MS)
                .unwrap_or(false);
            self.state.consecutive_failures = if consecutive {
                (self.state.consecutive_failures + 1).min(GPU_FAILURE_LIMIT)
            } else {
                1
            };
            self.state.last_failure_at = Some(at);
            if self.state.consecutive_failures == GPU_FAILURE_LIMIT {
                self.state.recovery_pending = true;
            }
        }
        self.persist();
        &self.state
    }

    /// Once repeated failures schedule recovery, a later fallback must not
    /// silently cancel it before the next launch.
    pub fn mark_healthy(&mut self) {
        if self.state.recovery_pending || self.state.consecutive_failures == 0 {
            return;
        }
        self.state.consecutive_failures = 0;
        self.state.last_failure_at = None;
        self.persist();
    }

    pub fn preference_changed(&mut self, enabled: bool) {
        self.preference_enabled = enabled;
        self.state.consecutive_failures = 0;
        self.state.last_failure_at = None;
        self.state.recovery_pending = false;
        if enabled {
            self.state.notice_id = None;
        }
        self.persist();
    }

    /// Called only after the settings store durably stores the disabled switch.
    pub fn complete_recovery(&mut self) {
        if !self.recovered_at_startup {
            return;
        }
        self.preference_enabled = false;
        self.state.recovery_pending = false;
        self.state.consecutive_failures = 0;
        self.state.last_failure_at = None;
        self.persist();
    }

    pub fn notice(&self) -> Option<RecoveryNotice> {
        if self.hardware_acceleration {
            return None;
        }
        self.state.notice_id.clone().map(|id| RecoveryNotice { id })
    }

    pub fn acknowledge_notice(&mut self, id: &str) {
        if self.state.notice_id.as_deref() != Some(id) {
            return;
        }
        self.state.notice_id = None;
        self.persist();
    }

    pub fn state(&self) -> &RecoveryState {
        &self.state
    }

    pub fn state_path(&self) -> &Path {
        &self.state_path
    }

    fn persist(&self) {
        if let Some(parent) = self.state_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_vec(&self.state) {
            let _ = std::fs::write(&self.state_path, raw);
            restrict_permissions(&self.state_path);
        }
    }
}

fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::sync::Arc;

    fn clock() -> (Box<dyn Fn() -> i64 + Send + Sync>, Arc<AtomicI64>) {
        let value = Arc::new(AtomicI64::new(1_000));
        let read = value.clone();
        (Box::new(move || read.load(Ordering::SeqCst)), value)
    }

    #[test]
    fn three_failures_inside_the_window_schedule_recovery() {
        let dir = tempdir();
        let (now, clock) = clock();
        let mut recovery = GraphicsRecovery::with_clock(dir.join("graphics.json"), true, now);
        for _ in 0..3 {
            recovery.record_failure("crashed", 1);
            clock.fetch_add(10_000, Ordering::SeqCst);
        }
        assert_eq!(recovery.state().consecutive_failures, GPU_FAILURE_LIMIT);
        assert!(recovery.state().recovery_pending);
    }

    #[test]
    fn failures_outside_the_window_restart_the_count() {
        let dir = tempdir();
        let (now, clock) = clock();
        let mut recovery = GraphicsRecovery::with_clock(dir.join("graphics.json"), true, now);
        recovery.record_failure("crashed", 1);
        clock.fetch_add(GPU_FAILURE_WINDOW_MS + 1, Ordering::SeqCst);
        recovery.record_failure("crashed", 1);
        assert_eq!(recovery.state().consecutive_failures, 1);
    }

    #[test]
    fn clean_exits_never_escalate() {
        let dir = tempdir();
        let (now, _clock) = clock();
        let mut recovery = GraphicsRecovery::with_clock(dir.join("graphics.json"), true, now);
        for _ in 0..5 {
            recovery.record_failure("clean-exit", 0);
        }
        assert_eq!(recovery.state().consecutive_failures, 0);
        assert!(!recovery.state().recovery_pending);
    }

    #[test]
    fn recovery_pending_disables_acceleration_and_raises_notice() {
        let dir = tempdir();
        let path = dir.join("graphics.json");
        std::fs::write(
            &path,
            r#"{"version":1,"consecutiveFailures":3,"lastFailureAt":10,"recoveryPending":true,"noticeId":null,"failures":[]}"#,
        )
        .unwrap();
        let mut recovery = GraphicsRecovery::load(&path, true);
        assert!(!recovery.hardware_acceleration);
        assert!(recovery.recovered_at_startup);
        let notice = recovery.notice().expect("notice after recovery");
        recovery.acknowledge_notice(&notice.id);
        assert!(recovery.notice().is_none());
    }

    #[test]
    fn notice_only_appears_when_acceleration_is_off() {
        let dir = tempdir();
        let recovery = GraphicsRecovery::load(dir.join("graphics.json"), false);
        assert!(recovery.notice().is_none());
    }

    fn tempdir() -> PathBuf {
        let path = std::env::temp_dir().join(format!("rotrix-graphics-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}
