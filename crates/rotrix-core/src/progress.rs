//! Port of Motrix `src/shared/utils/media-progress.ts`.
//!
//! The progress the UI shows is not simply bytes over total: a media task
//! (HLS, mux) moves through phases and its transfer percentage must never be
//! mixed with the mux percentage. The numbers are `f64` here, like the
//! TypeScript, so non-finite inputs behave the same.

use crate::model::{Task, TaskKind, TaskStatus};
use serde::{Deserialize, Serialize};

pub const PHASE_PREPARING: &str = "preparing";
pub const PHASE_DOWNLOADING: &str = "downloading";
pub const PHASE_DECRYPTING: &str = "decrypting";
pub const PHASE_ASSEMBLING: &str = "assembling";
pub const PHASE_MUXING: &str = "muxing";
pub const PHASE_RENAMING: &str = "renaming";

/// `MEDIA_PHASE_LABELS`: phase → i18n key.
pub fn media_phase_labels(phase: &str) -> Option<&'static str> {
    Some(match phase {
        PHASE_PREPARING => "panel.downloads.media.preparing",
        PHASE_DOWNLOADING => "panel.downloads.status.downloading",
        PHASE_DECRYPTING => "panel.downloads.media.decrypting",
        PHASE_ASSEMBLING => "panel.downloads.media.assembling",
        PHASE_MUXING => "panel.downloads.media.muxing",
        PHASE_RENAMING => "panel.downloads.media.renaming",
        _ => return None,
    })
}

fn phase_order(phase: &str) -> Option<f64> {
    Some(match phase {
        PHASE_PREPARING => 0.0,
        PHASE_DOWNLOADING => 1.0,
        PHASE_DECRYPTING => 2.0,
        PHASE_ASSEMBLING => 3.0,
        PHASE_MUXING => 4.0,
        PHASE_RENAMING => 5.0,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDownload {
    pub progress: f64,
    pub completed_parts: u32,
    pub total_parts: u32,
    pub total_bytes: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaProgress {
    pub version: u32,
    pub phase: String,
    pub download: MediaDownload,
    pub mux_progress: Option<f64>,
    pub output_bytes: Option<f64>,
}

/// `isMediaTask`.
pub fn is_media_task(kind: TaskKind) -> bool {
    matches!(kind, TaskKind::Hls | TaskKind::Mux)
}

/// `finiteProgress`.
pub fn finite_progress(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// `segmentFraction`: a byte-complete transfer still needs a completion event.
pub fn segment_fraction(downloaded: f64, total: f64, completed: bool) -> f64 {
    if completed {
        return 1.0;
    }
    if total.is_finite() && total > 0.0 {
        (downloaded / total).min(0.9999)
    } else {
        0.0
    }
}

/// `mediaProgressPercent`.
pub fn media_progress_percent(progress: f64) -> f64 {
    let value = finite_progress(progress);
    if value >= 1.0 {
        100.0
    } else {
        ((value * 1000.0).round() / 10.0).min(99.9)
    }
}

/// The slice of a task these functions read, in the widths Motrix uses
/// (`number`, not integer), so a parity run can feed the same values.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressTask {
    pub kind: TaskKind,
    pub status: TaskStatus,
    pub progress: f64,
    pub total_bytes: f64,
    pub download_speed: f64,
    pub eta_seconds: f64,
    pub size_when_done: f64,
    #[serde(default)]
    pub media_progress: Option<MediaProgress>,
}

impl ProgressTask {
    pub fn from_task(task: &Task) -> Self {
        Self {
            kind: task.kind,
            status: task.status,
            progress: task.progress,
            total_bytes: task.total_bytes as f64,
            download_speed: task.download_speed as f64,
            eta_seconds: task.eta_seconds as f64,
            size_when_done: task.size_when_done as f64,
            media_progress: task.media_progress.clone(),
        }
    }
}

/// `getDownloadProgress`.
pub fn download_progress(task: &ProgressTask) -> Option<f64> {
    if matches!(task.status, TaskStatus::Completed | TaskStatus::Seeding) {
        return Some(1.0);
    }
    if is_media_task(task.kind) {
        task.media_progress
            .as_ref()
            .map(|media| media.download.progress)
    } else {
        Some(finite_progress(task.progress))
    }
}

/// `getStageProgress`.
pub fn stage_progress(task: &ProgressTask) -> Option<f64> {
    if !is_media_task(task.kind) || media_phase_label(task).is_none() {
        return download_progress(task);
    }
    let media = task.media_progress.as_ref()?;
    match media.phase.as_str() {
        PHASE_DOWNLOADING => Some(media.download.progress),
        PHASE_MUXING => media.mux_progress,
        _ => None,
    }
}

/// `isMediaProcessing`.
pub fn is_media_processing(task: &ProgressTask) -> bool {
    let busy = matches!(
        task.status,
        TaskStatus::Downloading | TaskStatus::Finalizing
    );
    match (&task.media_progress, is_media_task(task.kind)) {
        (Some(media), true) => {
            busy && media.phase != PHASE_PREPARING && media.phase != PHASE_DOWNLOADING
        }
        _ => false,
    }
}

/// `getMediaPhaseLabel`.
pub fn media_phase_label(task: &ProgressTask) -> Option<&'static str> {
    if !is_media_task(task.kind) {
        return None;
    }
    let media = task.media_progress.as_ref()?;
    let visible = matches!(
        task.status,
        TaskStatus::Downloading | TaskStatus::Finalizing | TaskStatus::Queued
    );
    if !visible {
        return None;
    }
    media_phase_labels(&media.phase)
}

/// `getOutputSize`.
pub fn output_size(task: &ProgressTask) -> Option<f64> {
    if !is_media_task(task.kind) {
        return Some(task.size_when_done);
    }
    task.media_progress
        .as_ref()
        .and_then(|media| media.output_bytes)
}

/// `getProgressSortValue`.
pub fn progress_sort_value(task: &ProgressTask) -> Option<f64> {
    if matches!(task.status, TaskStatus::Completed | TaskStatus::Seeding) {
        return Some(12.0);
    }
    if task.status == TaskStatus::Finalizing {
        return Some(10.0);
    }
    if is_media_task(task.kind) {
        let media = task.media_progress.as_ref()?;
        let progress = match media.phase.as_str() {
            PHASE_MUXING => media.mux_progress,
            PHASE_DOWNLOADING => Some(media.download.progress),
            _ => None,
        };
        let order = phase_order(&media.phase)?;
        return Some(order * 2.0 + progress.unwrap_or(0.0));
    }
    let queued = matches!(
        task.status,
        TaskStatus::Queued | TaskStatus::FetchingMetadata | TaskStatus::MetadataReady
    );
    Some(if queued { 0.0 } else { 2.0 } + finite_progress(task.progress))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferMetrics {
    pub bytes_total: Option<f64>,
    pub speed_bps: f64,
    pub eta_sec: Option<f64>,
}

/// `getTransferMetrics`.
pub fn transfer_metrics(task: &ProgressTask) -> TransferMetrics {
    let media = is_media_task(task.kind);
    let bytes_total = if media {
        task.media_progress
            .as_ref()
            .and_then(|m| m.download.total_bytes)
    } else if task.total_bytes > 0.0 {
        Some(task.total_bytes)
    } else {
        None
    };
    let transferring = !media
        || (task.status == TaskStatus::Downloading
            && task.media_progress.as_ref().map(|m| m.phase.as_str()) == Some(PHASE_DOWNLOADING));
    let speed_bps = if transferring && task.download_speed.is_finite() {
        task.download_speed.max(0.0)
    } else {
        0.0
    };
    let eta_sec = if transferring
        && (!media || (bytes_total.is_some() && speed_bps > 0.0))
        && task.eta_seconds.is_finite()
        && task.eta_seconds > 0.0
    {
        Some(task.eta_seconds)
    } else {
        None
    };
    TransferMetrics {
        bytes_total,
        speed_bps,
        eta_sec,
    }
}
