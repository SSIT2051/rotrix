//! Port of Motrix `src/main/window/renderer-supervisor.ts` +
//! `renderer-recovery-policy.ts` + `renderer-submission-journal`.
//!
//! The supervisor owns renderer health only: which window slot is booting,
//! ready or blocked, which probe challenge is outstanding, and how many
//! recovery attempts the budget still allows. It has no download or engine
//! dependency, so it can be driven by the HTTP surface or by a native shell.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowId {
    Main,
    AddTask,
    Onboarding,
    CreateTorrent,
}

impl WindowId {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "main" => Some(Self::Main),
            "add-task" => Some(Self::AddTask),
            "onboarding" => Some(Self::Onboarding),
            "create-torrent" => Some(Self::CreateTorrent),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::AddTask => "add-task",
            Self::Onboarding => "onboarding",
            Self::CreateTorrent => "create-torrent",
        }
    }

    pub const ALL: [WindowId; 4] = [
        WindowId::Main,
        WindowId::AddTask,
        WindowId::Onboarding,
        WindowId::CreateTorrent,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RendererSurface {
    Boot,
    App,
    RouteError,
    FatalFallback,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RendererCapability {
    Navigation,
    AddTaskHydration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RendererPhase {
    Absent,
    Booting,
    Ready,
    Suspect,
    Recovering,
    Deferred,
    Blocked,
    Disposed,
}

#[derive(Debug, Clone, Copy)]
pub struct RendererTiming {
    pub boot: i64,
    pub probe_interval: i64,
    pub probe_deadline: i64,
    pub suspect: i64,
    pub wake_grace: i64,
    pub modal_grace: i64,
    pub scheduler_lag: i64,
    pub stable: i64,
    pub manual_debounce: i64,
    pub budget_window: i64,
    pub memory_backoff: i64,
}

pub const RENDERER_TIMING: RendererTiming = RendererTiming {
    boot: 30_000,
    probe_interval: 15_000,
    probe_deadline: 5_000,
    suspect: 30_000,
    wake_grace: 30_000,
    modal_grace: 5_000,
    scheduler_lag: 5_000,
    stable: 60_000,
    manual_debounce: 10_000,
    budget_window: 10 * 60_000,
    memory_backoff: 10_000,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererExitDecision {
    Recover,
    Memory,
    Block,
}

pub fn classify_renderer_exit(reason: &str) -> RendererExitDecision {
    match reason {
        "clean-exit" | "abnormal-exit" | "killed" | "crashed" => RendererExitDecision::Recover,
        "oom" | "memory-eviction" => RendererExitDecision::Memory,
        _ => RendererExitDecision::Block,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisionMode {
    /// Automatic recovery is gated until the cross-platform soak completes.
    Observe,
    Recover,
}

#[derive(Debug, Clone, Serialize)]
pub struct RendererIncident {
    pub generation: String,
    #[serde(rename = "incidentId")]
    pub incident_id: String,
    #[serde(rename = "windowId")]
    pub window_id: String,
    pub phase: RendererPhase,
    pub reason: String,
    pub attempt: u32,
}

#[derive(Debug, Clone)]
pub struct SurfaceReport {
    pub surface: RendererSurface,
    pub capabilities: Vec<RendererCapability>,
    pub document_visible: bool,
    pub route: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProbeReply {
    pub challenge_id: String,
    pub surface: RendererSurface,
    pub root_present: bool,
    pub document_visible: bool,
}

#[derive(Debug, Clone)]
pub struct FailureReport {
    pub scope: String,
    pub error_code: String,
}

#[derive(Debug, Clone)]
struct Probe {
    id: String,
    deadline: i64,
}

#[derive(Debug, Clone)]
pub struct Slot {
    pub id: WindowId,
    pub generation: String,
    pub phase: RendererPhase,
    pub surface: RendererSurface,
    pub capabilities: Vec<RendererCapability>,
    pub document_visible: bool,
    pub requested_show: bool,
    pub route: Option<String>,
    boot_deadline: i64,
    next_probe: i64,
    probe: Option<Probe>,
    pub misses: u32,
    suspect_since: Option<i64>,
    stable_since: Option<i64>,
    pub incident_id: String,
    pub reason: String,
    pub attempt: u32,
    pub recovered: bool,
    pub manual: bool,
}

impl Slot {
    fn current(&self, now: i64) -> bool {
        !matches!(
            self.phase,
            RendererPhase::Disposed | RendererPhase::Absent | RendererPhase::Blocked
        ) && now >= self.boot_deadline.saturating_sub(RENDERER_TIMING.boot)
    }

    pub fn probe_outstanding(&self) -> Option<&str> {
        self.probe.as_ref().map(|probe| probe.id.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub generation: String,
    pub window_id: WindowId,
    pub route: Option<String>,
    pub recovered: bool,
}

/// Application-owned recovery history; it survives document replacement.
#[derive(Default)]
struct RecoveryBudget {
    attempts: Vec<(i64, Vec<WindowId>, bool)>,
    manual: HashMap<WindowId, i64>,
}

impl RecoveryBudget {
    fn reserve_automatic(
        &mut self,
        windows: &[WindowId],
        memory: bool,
        now: i64,
    ) -> Option<(i64, u32)> {
        self.attempts
            .retain(|(at, _, _)| now - *at < RENDERER_TIMING.budget_window);
        let mut unique: Vec<WindowId> = Vec::new();
        for window in windows {
            if !unique.contains(window) {
                unique.push(*window);
            }
        }
        if unique.is_empty() || self.attempts.len() >= 4 {
            return None;
        }
        let mut previous = 0;
        for id in &unique {
            let history: Vec<&(i64, Vec<WindowId>, bool)> = self
                .attempts
                .iter()
                .filter(|(_, ids, _)| ids.contains(id))
                .collect();
            if history.len() >= 2 || (memory && history.iter().any(|(_, _, mem)| *mem)) {
                return None;
            }
            previous = previous.max(history.len());
        }
        self.attempts.push((now, unique, memory));
        let delay = if memory {
            RENDERER_TIMING.memory_backoff
        } else if previous == 0 {
            1_000
        } else {
            5_000
        };
        Some((delay, previous as u32 + 1))
    }

    fn reserve_manual(&mut self, id: WindowId, now: i64) -> bool {
        if let Some(previous) = self.manual.get(&id) {
            if now - previous < RENDERER_TIMING.manual_debounce {
                return false;
            }
        }
        self.manual.insert(id, now);
        true
    }
}

/// A renderer submission that was accepted but whose shell handler has not
/// finished. A stale entry means the previous generation died mid-submission.
#[derive(Default)]
pub struct SubmissionJournal {
    entries: HashMap<String, (WindowId, String, bool)>,
}

impl SubmissionJournal {
    pub fn begin(&mut self, id: &str, window: WindowId, generation: &str) -> bool {
        if self.entries.contains_key(id) {
            return false;
        }
        self.entries
            .insert(id.to_string(), (window, generation.to_string(), true));
        true
    }

    pub fn finish(&mut self, id: &str) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.2 = false;
        }
    }

    pub fn needs_review(&self, window: WindowId, generation: &str) -> bool {
        self.entries
            .values()
            .any(|(entry_window, entry_generation, pending)| {
                *pending && *entry_window == window && entry_generation != generation
            })
    }

    pub fn clear(&mut self, window: WindowId) {
        self.entries
            .retain(|_, (entry_window, _, _)| *entry_window != window);
    }

    pub fn pending(&self) -> usize {
        self.entries
            .values()
            .filter(|(_, _, pending)| *pending)
            .count()
    }
}

pub struct RendererSupervisor {
    slots: HashMap<WindowId, Slot>,
    budget: RecoveryBudget,
    mode: SupervisionMode,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
    suspended: bool,
    locked: bool,
    modal_depth: u32,
    grace_until: i64,
    memory_pressure: bool,
    incidents: Vec<RendererIncident>,
}

impl Default for RendererSupervisor {
    fn default() -> Self {
        Self::new(SupervisionMode::Observe)
    }
}

impl RendererSupervisor {
    pub fn new(mode: SupervisionMode) -> Self {
        Self::with_clock(mode, Box::new(super::graphics_recovery::now_ms))
    }

    pub fn with_clock(mode: SupervisionMode, now: Box<dyn Fn() -> i64 + Send + Sync>) -> Self {
        Self {
            slots: HashMap::new(),
            budget: RecoveryBudget::default(),
            mode,
            now,
            suspended: false,
            locked: false,
            modal_depth: 0,
            grace_until: 0,
            memory_pressure: false,
            incidents: Vec::new(),
        }
    }

    pub fn mode(&self) -> SupervisionMode {
        self.mode
    }

    pub fn created(&mut self, id: WindowId, show: bool) -> &Slot {
        let now = (self.now)();
        let previous = self.slots.get(&id).cloned();
        let slot = Slot {
            id,
            generation: Uuid::new_v4().to_string(),
            phase: RendererPhase::Booting,
            surface: RendererSurface::Boot,
            capabilities: Vec::new(),
            document_visible: true,
            requested_show: show,
            route: None,
            boot_deadline: now + RENDERER_TIMING.boot,
            next_probe: now + RENDERER_TIMING.probe_interval,
            probe: None,
            misses: 0,
            suspect_since: None,
            stable_since: None,
            incident_id: previous
                .as_ref()
                .map(|slot| slot.incident_id.clone())
                .unwrap_or_else(|| Uuid::new_v4().to_string()),
            reason: previous
                .as_ref()
                .map(|slot| slot.reason.clone())
                .unwrap_or_default(),
            attempt: previous.as_ref().map(|slot| slot.attempt).unwrap_or(0),
            recovered: previous
                .as_ref()
                .map(|slot| slot.recovered)
                .unwrap_or(false),
            manual: previous.as_ref().map(|slot| slot.manual).unwrap_or(false),
        };
        self.slots.insert(id, slot);
        self.slots.get(&id).expect("slot just inserted")
    }

    /// Ensures the main renderer slot exists; the HTTP server boots without a
    /// native window, so the first query creates the slot it reports on.
    pub fn ensure(&mut self, id: WindowId) -> &Slot {
        if self.slots.contains_key(&id) {
            return self.slots.get(&id).expect("checked");
        }
        self.created(id, true)
    }

    pub fn slot(&self, id: WindowId) -> Option<&Slot> {
        self.slots.get(&id)
    }

    pub fn session(&self, id: WindowId) -> Option<Session> {
        self.slots.get(&id).map(|slot| Session {
            generation: slot.generation.clone(),
            window_id: slot.id,
            route: slot.route.clone(),
            recovered: slot.recovered,
        })
    }

    pub fn validate(&self, id: WindowId, generation: &str) -> Result<(), String> {
        match self.slots.get(&id) {
            Some(slot) if slot.generation == generation => Ok(()),
            Some(_) => Err("stale renderer session".into()),
            None => Err("no renderer session".into()),
        }
    }

    pub fn report_surface(&mut self, id: WindowId, report: &SurfaceReport) -> Result<(), String> {
        let now = (self.now)();
        let slot = self
            .slots
            .get_mut(&id)
            .ok_or_else(|| "no renderer session".to_string())?;
        slot.surface = report.surface;
        slot.document_visible = report.document_visible;
        slot.capabilities = report.capabilities.clone();
        if id == WindowId::Main {
            if let Some(route) = &report.route {
                slot.route = Some(normalize_route(route));
            }
        }
        let needed = match id {
            WindowId::Main => RendererCapability::Navigation,
            _ => RendererCapability::AddTaskHydration,
        };
        let hydrated = report.surface == RendererSurface::RouteError
            || (report.surface == RendererSurface::App
                && (id != WindowId::Main || slot.capabilities.contains(&needed)));
        let mut incident = None;
        if hydrated {
            if matches!(slot.phase, RendererPhase::Booting | RendererPhase::Suspect) {
                Self::mark_ready(slot, now);
            }
        } else if report.surface == RendererSurface::FatalFallback {
            incident = Self::block(slot, "render-failed", false);
        }
        if !report.document_visible {
            slot.stable_since = None;
            slot.probe = None;
        }
        if let Some(incident) = incident {
            self.incidents.push(incident);
        }
        Ok(())
    }

    pub fn acknowledge(&mut self, id: WindowId, reply: &ProbeReply) -> Result<bool, String> {
        let now = (self.now)();
        let slot = self
            .slots
            .get_mut(&id)
            .ok_or_else(|| "no renderer session".to_string())?;
        let Some(probe) = slot.probe.clone() else {
            return Ok(false);
        };
        if probe.id != reply.challenge_id {
            return Ok(false);
        }
        // A late response cannot acknowledge a newer probe or erase its timeout.
        if now > probe.deadline {
            return Ok(false);
        }
        slot.probe = None;
        slot.document_visible = reply.document_visible;
        slot.surface = reply.surface;
        let mut incident = None;
        if !reply.document_visible {
            slot.probe = None;
        } else if reply.root_present
            && matches!(
                reply.surface,
                RendererSurface::App | RendererSurface::RouteError
            )
        {
            if !matches!(slot.phase, RendererPhase::Ready | RendererPhase::Suspect) {
                return Ok(true);
            }
            Self::mark_ready(slot, now);
        } else if reply.surface == RendererSurface::FatalFallback {
            incident = Self::block(slot, "render-failed", false);
        } else if slot.phase != RendererPhase::Booting {
            Self::suspect(slot, now);
            slot.misses += 1;
        }
        if let Some(incident) = incident {
            self.incidents.push(incident);
        }
        Ok(true)
    }

    pub fn failure(&mut self, id: WindowId, failure: &FailureReport) -> Result<(), String> {
        let slot = self
            .slots
            .get_mut(&id)
            .ok_or_else(|| "no renderer session".to_string())?;
        // Async/route errors belong to their local surfaces: never turn a
        // business rejection into an automatic document restart.
        if matches!(failure.scope.as_str(), "root" | "bootstrap") {
            let incident = Self::block(slot, &failure.error_code, false);
            if let Some(incident) = incident {
                self.incidents.push(incident);
            }
        }
        Ok(())
    }

    pub fn recover_manually(&mut self, id: WindowId) -> bool {
        let now = (self.now)();
        let Some(slot) = self.slots.get_mut(&id) else {
            return false;
        };
        if !slot.current(now)
            || self.locked
            || self.modal_depth > 0
            || slot.phase == RendererPhase::Recovering
            || !self.budget.reserve_manual(id, now)
        {
            return false;
        }
        slot.manual = true;
        slot.recovered = true;
        slot.route = if id == WindowId::Main {
            Some("/downloads/all".into())
        } else {
            None
        };
        slot.requested_show = true;
        slot.phase = RendererPhase::Recovering;
        slot.probe = None;
        true
    }

    pub fn has_capability(&self, id: WindowId, capability: RendererCapability) -> bool {
        self.slots
            .get(&id)
            .map(|slot| {
                slot.phase == RendererPhase::Ready && slot.capabilities.contains(&capability)
            })
            .unwrap_or(false)
    }

    pub fn is_current(&self, incident: &RendererIncident) -> bool {
        WindowId::parse(&incident.window_id)
            .and_then(|id| self.slots.get(&id))
            .map(|slot| slot.incident_id == incident.incident_id)
            .unwrap_or(false)
    }

    pub fn set_suspended(&mut self, value: bool) {
        self.suspended = value;
        if !value {
            self.grace_until = (self.now)() + RENDERER_TIMING.wake_grace;
        }
    }

    pub fn set_locked(&mut self, value: bool) {
        self.locked = value;
    }

    pub fn enter_modal(&mut self) {
        self.modal_depth += 1;
        self.grace_until = (self.now)() + RENDERER_TIMING.modal_grace;
    }

    pub fn leave_modal(&mut self) {
        self.modal_depth = self.modal_depth.saturating_sub(1);
    }

    pub fn set_memory_pressure(&mut self, value: bool) {
        self.memory_pressure = value;
    }

    /// A GPU process exit counts as a renderer incident for every live slot.
    pub fn gpu_exited(&mut self) {
        let now = (self.now)();
        let ids: Vec<WindowId> = self
            .slots
            .iter()
            .filter(|(_, slot)| slot.phase == RendererPhase::Ready)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(slot) = self.slots.get_mut(&id) {
                Self::suspect(slot, now);
            }
        }
    }

    /// Issues probes and enforces deadlines; the server calls this every second.
    pub fn tick(&mut self) -> Vec<RendererIncident> {
        let now = (self.now)();
        let mut fired = Vec::new();
        if self.suspended || self.locked || now < self.grace_until {
            return fired;
        }
        let ids: Vec<WindowId> = self.slots.keys().copied().collect();
        for id in ids {
            let Some(slot) = self.slots.get_mut(&id) else {
                continue;
            };
            if !slot.current(now) {
                continue;
            }
            if slot.phase == RendererPhase::Booting && now >= slot.boot_deadline {
                if let Some(incident) = Self::block(slot, "boot-timeout", false) {
                    fired.push(incident);
                }
                continue;
            }
            if let Some(probe) = slot.probe.clone() {
                if now >= probe.deadline {
                    slot.probe = None;
                    slot.misses += 1;
                    if let Some(incident) = Self::suspect(slot, now) {
                        fired.push(incident);
                    }
                }
                continue;
            }
            let suspect_expired = slot
                .suspect_since
                .map(|since| now - since >= RENDERER_TIMING.suspect)
                .unwrap_or(false);
            if suspect_expired {
                if let Some(incident) = Self::schedule_recovery(
                    &mut self.budget,
                    slot,
                    self.mode,
                    self.memory_pressure,
                    now,
                ) {
                    fired.push(incident);
                }
                continue;
            }
            if !slot.document_visible || slot.phase != RendererPhase::Ready {
                continue;
            }
            if now >= slot.next_probe {
                slot.probe = Some(Probe {
                    id: Uuid::new_v4().to_string(),
                    deadline: now + RENDERER_TIMING.probe_deadline,
                });
                slot.next_probe = now + RENDERER_TIMING.probe_interval;
            }
        }
        self.incidents.extend(fired.iter().cloned());
        fired
    }

    pub fn incidents(&self) -> &[RendererIncident] {
        &self.incidents
    }

    fn mark_ready(slot: &mut Slot, now: i64) {
        slot.phase = RendererPhase::Ready;
        slot.suspect_since = None;
        if slot.stable_since.is_none() {
            slot.stable_since = Some(now);
        }
        slot.misses = 0;
    }

    fn suspect(slot: &mut Slot, now: i64) -> Option<RendererIncident> {
        if slot.phase == RendererPhase::Ready {
            slot.phase = RendererPhase::Suspect;
            slot.suspect_since = Some(now);
            slot.stable_since = None;
        }
        None
    }

    fn block(slot: &mut Slot, reason: &str, _memory: bool) -> Option<RendererIncident> {
        slot.phase = RendererPhase::Blocked;
        slot.reason = reason.to_string();
        slot.probe = None;
        Some(RendererIncident {
            generation: slot.generation.clone(),
            incident_id: slot.incident_id.clone(),
            window_id: slot.id.as_str().to_string(),
            phase: slot.phase,
            reason: reason.to_string(),
            attempt: slot.attempt,
        })
    }

    fn schedule_recovery(
        budget: &mut RecoveryBudget,
        slot: &mut Slot,
        mode: SupervisionMode,
        memory_pressure: bool,
        now: i64,
    ) -> Option<RendererIncident> {
        if mode == SupervisionMode::Observe || memory_pressure {
            slot.phase = RendererPhase::Deferred;
            return None;
        }
        let (delay, attempt) = budget.reserve_automatic(&[slot.id], false, now)?;
        slot.attempt = attempt;
        slot.phase = RendererPhase::Recovering;
        slot.reason = format!("recovery scheduled in {delay}ms");
        slot.probe = None;
        Some(RendererIncident {
            generation: slot.generation.clone(),
            incident_id: slot.incident_id.clone(),
            window_id: slot.id.as_str().to_string(),
            phase: slot.phase,
            reason: slot.reason.clone(),
            attempt,
        })
    }
}

/// Normalises a renderer route the way Motrix's `normalizeRendererRoute` does:
/// only same-document hash routes are accepted, everything else is dropped.
pub fn normalize_route(route: &str) -> String {
    let trimmed = route.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return "/downloads/all".into();
    }
    if !trimmed.starts_with('/') {
        return "/downloads/all".into();
    }
    let without_hash = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_hash.split('?').next().unwrap_or(without_hash);
    if without_query.is_empty() {
        "/".into()
    } else {
        without_query.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::sync::Arc;

    fn clock() -> (Box<dyn Fn() -> i64 + Send + Sync>, Arc<AtomicI64>) {
        let value = Arc::new(AtomicI64::new(10_000));
        let read = value.clone();
        (Box::new(move || read.load(Ordering::SeqCst)), value)
    }

    #[test]
    fn surface_report_moves_a_capable_renderer_to_ready() {
        let (now, _clock) = clock();
        let mut supervisor = RendererSupervisor::with_clock(SupervisionMode::Observe, now);
        supervisor.created(WindowId::Main, true);
        supervisor
            .report_surface(
                WindowId::Main,
                &SurfaceReport {
                    surface: RendererSurface::App,
                    capabilities: vec![RendererCapability::Navigation],
                    document_visible: true,
                    route: Some("/downloads/all?x=1#top".into()),
                },
            )
            .unwrap();
        let slot = supervisor.slot(WindowId::Main).unwrap();
        assert_eq!(slot.phase, RendererPhase::Ready);
        assert_eq!(slot.route.as_deref(), Some("/downloads/all"));
    }

    #[test]
    fn app_surface_without_navigation_capability_stays_booting() {
        let (now, _clock) = clock();
        let mut supervisor = RendererSupervisor::with_clock(SupervisionMode::Observe, now);
        supervisor.created(WindowId::Main, true);
        supervisor
            .report_surface(
                WindowId::Main,
                &SurfaceReport {
                    surface: RendererSurface::App,
                    capabilities: vec![],
                    document_visible: true,
                    route: None,
                },
            )
            .unwrap();
        assert_eq!(
            supervisor.slot(WindowId::Main).unwrap().phase,
            RendererPhase::Booting
        );
    }

    #[test]
    fn fatal_fallback_blocks_the_slot() {
        let (now, _clock) = clock();
        let mut supervisor = RendererSupervisor::with_clock(SupervisionMode::Observe, now);
        supervisor.created(WindowId::Main, true);
        supervisor
            .report_surface(
                WindowId::Main,
                &SurfaceReport {
                    surface: RendererSurface::FatalFallback,
                    capabilities: vec![],
                    document_visible: true,
                    route: None,
                },
            )
            .unwrap();
        assert_eq!(
            supervisor.slot(WindowId::Main).unwrap().phase,
            RendererPhase::Blocked
        );
        assert_eq!(supervisor.incidents().len(), 1);
    }

    #[test]
    fn boot_timeout_blocks() {
        let (now, clock) = clock();
        let mut supervisor = RendererSupervisor::with_clock(SupervisionMode::Observe, now);
        supervisor.created(WindowId::Main, true);
        clock.store(10_000 + RENDERER_TIMING.boot + 1, Ordering::SeqCst);
        let fired = supervisor.tick();
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].reason, "boot-timeout");
    }

    #[test]
    fn probes_are_issued_and_misses_lead_to_suspect() {
        let (now, clock) = clock();
        let mut supervisor = RendererSupervisor::with_clock(SupervisionMode::Observe, now);
        supervisor.created(WindowId::Main, true);
        supervisor
            .report_surface(
                WindowId::Main,
                &SurfaceReport {
                    surface: RendererSurface::App,
                    capabilities: vec![RendererCapability::Navigation],
                    document_visible: true,
                    route: None,
                },
            )
            .unwrap();
        clock.store(
            10_000 + RENDERER_TIMING.probe_interval + 1,
            Ordering::SeqCst,
        );
        supervisor.tick();
        let challenge = supervisor
            .slot(WindowId::Main)
            .and_then(|slot| slot.probe_outstanding().map(str::to_string))
            .expect("probe issued");
        clock.store(
            10_000 + RENDERER_TIMING.probe_interval + RENDERER_TIMING.probe_deadline + 2,
            Ordering::SeqCst,
        );
        supervisor.tick();
        let slot = supervisor.slot(WindowId::Main).unwrap();
        assert_eq!(slot.phase, RendererPhase::Suspect);
        assert_eq!(slot.misses, 1);
        assert!(challenge.len() > 8);
    }

    #[test]
    fn late_probe_replies_are_ignored() {
        let (now, clock) = clock();
        let mut supervisor = RendererSupervisor::with_clock(SupervisionMode::Observe, now);
        supervisor.created(WindowId::Main, true);
        supervisor
            .report_surface(
                WindowId::Main,
                &SurfaceReport {
                    surface: RendererSurface::App,
                    capabilities: vec![RendererCapability::Navigation],
                    document_visible: true,
                    route: None,
                },
            )
            .unwrap();
        clock.store(
            10_000 + RENDERER_TIMING.probe_interval + 1,
            Ordering::SeqCst,
        );
        supervisor.tick();
        let challenge = supervisor
            .slot(WindowId::Main)
            .unwrap()
            .probe_outstanding()
            .unwrap()
            .to_string();
        clock.store(
            10_000 + RENDERER_TIMING.probe_interval + 10_000_000,
            Ordering::SeqCst,
        );
        let accepted = supervisor
            .acknowledge(
                WindowId::Main,
                &ProbeReply {
                    challenge_id: challenge,
                    surface: RendererSurface::App,
                    root_present: true,
                    document_visible: true,
                },
            )
            .unwrap();
        assert!(!accepted);
        assert!(supervisor
            .slot(WindowId::Main)
            .unwrap()
            .probe_outstanding()
            .is_some());
    }

    #[test]
    fn manual_recovery_needs_a_live_slot_and_respects_debounce() {
        let (now, _clock) = clock();
        let mut supervisor = RendererSupervisor::with_clock(SupervisionMode::Recover, now);
        supervisor.created(WindowId::Main, true);
        assert!(supervisor.recover_manually(WindowId::Main));
        assert!(!supervisor.recover_manually(WindowId::Main));
        assert_eq!(
            supervisor.slot(WindowId::Main).unwrap().route.as_deref(),
            Some("/downloads/all")
        );
    }

    #[test]
    fn stale_generation_is_rejected() {
        let (now, _clock) = clock();
        let mut supervisor = RendererSupervisor::with_clock(SupervisionMode::Observe, now);
        let generation = supervisor.created(WindowId::Main, true).generation.clone();
        assert!(supervisor.validate(WindowId::Main, &generation).is_ok());
        supervisor.created(WindowId::Main, true);
        assert!(supervisor.validate(WindowId::Main, &generation).is_err());
    }

    #[test]
    fn submissions_from_a_previous_generation_need_review() {
        let mut journal = SubmissionJournal::default();
        assert!(journal.begin("sub-1", WindowId::Main, "gen-a"));
        assert!(!journal.begin("sub-1", WindowId::Main, "gen-a"));
        assert!(journal.needs_review(WindowId::Main, "gen-b"));
        journal.finish("sub-1");
        assert!(!journal.needs_review(WindowId::Main, "gen-b"));
        assert_eq!(journal.pending(), 0);
    }

    #[test]
    fn exit_classification_matches_motrix() {
        assert_eq!(
            classify_renderer_exit("crashed"),
            RendererExitDecision::Recover
        );
        assert_eq!(classify_renderer_exit("oom"), RendererExitDecision::Memory);
        assert_eq!(
            classify_renderer_exit("something"),
            RendererExitDecision::Block
        );
    }
}
