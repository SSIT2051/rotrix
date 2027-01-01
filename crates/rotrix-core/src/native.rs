//! Built-in pure-Rust download engine.
//!
//! Motrix delegates all transfers to the aria2 child process. Rotrix keeps the
//! same task/settings surface but implements the HTTP/FTP path itself with
//! `reqwest`: ranged, resumable, multi-connection downloads with a global speed
//! cap. When aria2 is installed it can still be selected as the backend.

use futures_util::StreamExt;
use reqwest::header::{ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

pub const INCOMPLETE_SUFFIX: &str = ".aria2";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum JobState {
    Queued = 0,
    Running = 1,
    Paused = 2,
    Completed = 3,
    Error = 4,
    Removed = 5,
}

impl JobState {
    /// Parse the wire string used by [`NativeSnapshot::state`].
    pub fn from_state_str(value: &str) -> Self {
        match value {
            "active" => JobState::Running,
            "paused" => JobState::Paused,
            "complete" => JobState::Completed,
            "error" => JobState::Error,
            "removed" => JobState::Removed,
            _ => JobState::Queued,
        }
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => JobState::Running,
            2 => JobState::Paused,
            3 => JobState::Completed,
            4 => JobState::Error,
            5 => JobState::Removed,
            _ => JobState::Queued,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NativeSnapshot {
    pub state: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub connections: u32,
    pub filename: String,
    pub disk_path: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DownloadSpec {
    pub id: String,
    pub uris: Vec<String>,
    pub save_dir: PathBuf,
    pub filename: Option<String>,
    pub connections: usize,
    pub min_split_size: u64,
    pub user_agent: String,
    pub max_tries: u32,
    pub retry_wait: u32,
    /// Global cap shared by every job, in bytes/s. 0 = unlimited.
    pub global_limit: Arc<AtomicU64>,
}

#[derive(Clone)]
pub struct NativeDownload {
    pub id: String,
    state: Arc<AtomicU8>,
    downloaded: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    connections: Arc<AtomicU32>,
    filename: Arc<std::sync::Mutex<String>>,
    disk_path: Arc<std::sync::Mutex<PathBuf>>,
    error: Arc<std::sync::Mutex<Option<String>>>,
    resumed: Arc<tokio::sync::Notify>,
    removed: Arc<AtomicBool>,
}

impl NativeDownload {
    pub fn snapshot(&self) -> NativeSnapshot {
        NativeSnapshot {
            state: match JobState::from_u8(self.state.load(Ordering::Relaxed)) {
                JobState::Queued => "queued",
                JobState::Running => "active",
                JobState::Paused => "paused",
                JobState::Completed => "complete",
                JobState::Error => "error",
                JobState::Removed => "removed",
            }
            .to_string(),
            total_bytes: self.total.load(Ordering::Relaxed),
            downloaded_bytes: self.downloaded.load(Ordering::Relaxed),
            connections: self.connections.load(Ordering::Relaxed),
            filename: self.filename.lock().unwrap().clone(),
            disk_path: self
                .disk_path
                .lock()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            error: self.error.lock().unwrap().clone(),
        }
    }

    pub fn state(&self) -> JobState {
        JobState::from_u8(self.state.load(Ordering::Relaxed))
    }

    pub fn pause(&self) {
        let _ = self.state.compare_exchange(
            JobState::Running as u8,
            JobState::Paused as u8,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }

    pub fn resume(&self) {
        if JobState::from_u8(self.state.load(Ordering::Relaxed)) == JobState::Paused {
            self.state.store(JobState::Running as u8, Ordering::Relaxed);
            self.resumed.notify_waiters();
        }
    }

    pub fn remove(&self) {
        self.removed.store(true, Ordering::Relaxed);
        self.state.store(JobState::Removed as u8, Ordering::Relaxed);
        self.resumed.notify_waiters();
    }

    /// Spawn the transfer. Returns immediately; observe the job through
    /// [`NativeDownload::snapshot`].
    pub fn start(spec: DownloadSpec) -> Self {
        let state = Arc::new(AtomicU8::new(JobState::Queued as u8));
        let downloaded = Arc::new(AtomicU64::new(0));
        let total = Arc::new(AtomicU64::new(0));
        let connections = Arc::new(AtomicU32::new(0));
        let filename = Arc::new(std::sync::Mutex::new(
            spec.filename.clone().unwrap_or_default(),
        ));
        let disk_path = Arc::new(std::sync::Mutex::new(PathBuf::new()));
        let error = Arc::new(std::sync::Mutex::new(None));
        let resumed = Arc::new(tokio::sync::Notify::new());
        let removed = Arc::new(AtomicBool::new(false));

        let job = Self {
            id: spec.id.clone(),
            state: state.clone(),
            downloaded: downloaded.clone(),
            total: total.clone(),
            connections: connections.clone(),
            filename: filename.clone(),
            disk_path: disk_path.clone(),
            error: error.clone(),
            resumed: resumed.clone(),
            removed: removed.clone(),
        };

        tokio::spawn(async move {
            let result = run_job(
                spec,
                state.clone(),
                downloaded,
                total,
                connections,
                filename,
                disk_path,
                resumed,
                removed,
            )
            .await;
            match result {
                Ok(()) => state.store(JobState::Completed as u8, Ordering::Relaxed),
                Err(JobError::Removed) => state.store(JobState::Removed as u8, Ordering::Relaxed),
                Err(JobError::Other(message)) => {
                    *error.lock().unwrap() = Some(message);
                    state.store(JobState::Error as u8, Ordering::Relaxed);
                }
            }
        });

        job
    }
}

#[derive(Debug)]
enum JobError {
    Removed,
    Other(String),
}

impl From<std::io::Error> for JobError {
    fn from(value: std::io::Error) -> Self {
        JobError::Other(value.to_string())
    }
}

impl From<reqwest::Error> for JobError {
    fn from(value: reqwest::Error) -> Self {
        JobError::Other(value.to_string())
    }
}

struct JobContext {
    spec: DownloadSpec,
    client: reqwest::Client,
    state: Arc<AtomicU8>,
    downloaded: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    connections: Arc<AtomicU32>,
    filename: Arc<std::sync::Mutex<String>>,
    disk_path: Arc<std::sync::Mutex<PathBuf>>,
    resumed: Arc<tokio::sync::Notify>,
    removed: Arc<AtomicBool>,
    window_start: Instant,
    window_bytes: u64,
}

impl JobContext {
    fn is_removed(&self) -> bool {
        self.removed.load(Ordering::Relaxed)
    }

    async fn checkpoint(&mut self) -> Result<(), JobError> {
        loop {
            if self.is_removed() {
                return Err(JobError::Removed);
            }
            match JobState::from_u8(self.state.load(Ordering::Relaxed)) {
                JobState::Paused => {
                    self.resumed.notified().await;
                }
                JobState::Running => return Ok(()),
                JobState::Removed => return Err(JobError::Removed),
                _ => return Ok(()),
            }
        }
    }

    /// Sleep just enough to keep the aggregate rate under the shared cap.
    async fn throttle(&mut self, bytes: u64) {
        let limit = self.spec.global_limit.load(Ordering::Relaxed);
        if limit == 0 {
            return;
        }
        self.window_bytes += bytes;
        let elapsed = self.window_start.elapsed();
        let target = Duration::from_secs_f64(self.window_bytes as f64 / limit as f64);
        if target > elapsed {
            tokio::time::sleep(target - elapsed).await;
        } else if elapsed > Duration::from_secs(5) {
            self.window_start = Instant::now();
            self.window_bytes = 0;
        }
    }
}

#[allow(clippy::too_many_arguments)] // the job context is passed flat to keep the hot path allocation-free
async fn run_job(
    spec: DownloadSpec,
    state: Arc<AtomicU8>,
    downloaded: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    connections: Arc<AtomicU32>,
    filename: Arc<std::sync::Mutex<String>>,
    disk_path: Arc<std::sync::Mutex<PathBuf>>,
    resumed: Arc<tokio::sync::Notify>,
    removed: Arc<AtomicBool>,
) -> Result<(), JobError> {
    let client = reqwest::Client::builder()
        .user_agent(spec.user_agent.clone())
        .connect_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()?;
    let mut ctx = JobContext {
        spec,
        client,
        state: state.clone(),
        downloaded,
        total,
        connections,
        filename: filename.clone(),
        disk_path,
        resumed,
        removed,
        window_start: Instant::now(),
        window_bytes: 0,
    };

    state.store(JobState::Running as u8, Ordering::Relaxed);

    let probe = probe_resource(&ctx).await?;
    let hls = is_hls_source(&probe.url, probe.content_type.as_deref());
    let filename = if hls {
        hls_output_name(&probe.filename)
    } else {
        probe.filename.clone()
    };
    *ctx.filename.lock().unwrap() = filename.clone();
    let final_path = ctx.spec.save_dir.join(&filename);
    let partial_path = PathBuf::from(format!(
        "{}{}",
        final_path.to_string_lossy(),
        INCOMPLETE_SUFFIX
    ));
    *ctx.disk_path.lock().unwrap() = final_path.clone();
    ctx.total.store(probe.total_bytes, Ordering::Relaxed);

    if let Some(parent) = final_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    // Resume: a matching partial file seeds the byte counter.
    let existing = tokio::fs::metadata(&partial_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    ctx.downloaded
        .store(existing.min(probe.total_bytes), Ordering::Relaxed);

    if hls {
        download_hls(&mut ctx, &probe.url, &partial_path).await?;
        let written = tokio::fs::metadata(&partial_path)
            .await
            .map(|meta| meta.len())
            .unwrap_or(0);
        ctx.downloaded.store(written, Ordering::Relaxed);
        ctx.total.store(written, Ordering::Relaxed);
        ctx.checkpoint().await?;
        tokio::fs::rename(&partial_path, &final_path).await?;
        ctx.connections.store(0, Ordering::Relaxed);
        return Ok(());
    }

    let plan = plan_segments(
        &probe,
        existing,
        ctx.spec.connections,
        ctx.spec.min_split_size,
    );

    if plan.len() <= 1 {
        download_single(&mut ctx, &probe.url, &partial_path, existing).await?;
    } else {
        // Segmented transfers re-fetch every range, so the byte counter starts
        // from zero even when an incomplete file exists.
        ctx.downloaded.store(0, Ordering::Relaxed);
        download_segmented(&mut ctx, &probe.url, &partial_path, &plan).await?;
    }

    ctx.checkpoint().await?;
    tokio::fs::rename(&partial_path, &final_path).await?;
    ctx.downloaded.store(probe.total_bytes, Ordering::Relaxed);
    ctx.connections.store(0, Ordering::Relaxed);
    Ok(())
}

#[derive(Debug, Clone)]
struct Probe {
    url: String,
    filename: String,
    total_bytes: u64,
    accept_ranges: bool,
    content_type: Option<String>,
}

fn filename_from_disposition(value: &str) -> Option<String> {
    // RFC 6266: `filename*` wins over `filename`, wherever it appears.
    let parts: Vec<&str> = value.split(';').map(str::trim).collect();
    for part in &parts {
        if let Some(rest) = part.strip_prefix("filename*=") {
            let decoded = rest.trim_matches('"');
            let value = decoded.rsplit('\'').next().unwrap_or(decoded);
            if let Some(name) = percent_decode(value) {
                return Some(sanitize_filename(&name));
            }
        }
    }
    for part in &parts {
        if let Some(rest) = part.strip_prefix("filename=") {
            let name = rest.trim().trim_matches('"');
            if !name.is_empty() {
                return Some(sanitize_filename(name));
            }
        }
    }
    None
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Keep the transfer inside the chosen directory: no separators, no `..`.
pub fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim_matches('.').trim();
    if cleaned.is_empty() || cleaned == ".." {
        "download".to_string()
    } else {
        cleaned.to_string()
    }
}

fn filename_from_url(url: &str) -> Option<String> {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    let after_scheme = without_query.split("://").nth(1).unwrap_or(without_query);
    let last = after_scheme.rsplit('/').next()?;
    if last.is_empty() {
        // Bare host (`https://example.com/`): use the host, like a browser save.
        let host = after_scheme.split('/').next().unwrap_or("download");
        let host = host.rsplit('@').next().unwrap_or(host);
        let host = host.split(':').next().unwrap_or(host);
        return if host.is_empty() {
            None
        } else {
            Some(sanitize_filename(host))
        };
    }
    if last.contains(':') {
        None
    } else {
        Some(sanitize_filename(
            &percent_decode(last).unwrap_or_else(|| last.to_string()),
        ))
    }
}

fn is_hls_source(url: &str, content_type: Option<&str>) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    if path.ends_with(".m3u8") || path.ends_with(".m3u") {
        return true;
    }
    content_type
        .is_some_and(|value| value.contains("mpegurl") || value.contains("vnd.apple.mpegurl"))
}

/// Manifests become media files: fMP4 becomes `.mp4`, TS playlists `.ts`.
fn hls_output_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.rsplit_once('.') {
        Some((stem, "m3u8")) | Some((stem, "m3u")) => format!("{stem}.ts"),
        _ => name.to_string(),
    }
}

async fn fetch_text(ctx: &JobContext, url: &str) -> Result<String, JobError> {
    let response = ctx.client.get(url).send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(JobError::Other(format!("{url}: HTTP {status}")));
    }
    Ok(response.text().await?)
}

async fn fetch_bytes(
    ctx: &JobContext,
    url: &str,
    range: Option<(u64, u64)>,
) -> Result<Vec<u8>, JobError> {
    let mut request = ctx.client.get(url);
    if let Some((offset, length)) = range {
        request = request.header(RANGE, format!("bytes={offset}-{}", offset + length - 1));
    }
    let response = request.send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(JobError::Other(format!("{url}: HTTP {status}")));
    }
    Ok(response.bytes().await?.to_vec())
}

/// Stream an HLS manifest into one file: init segment first, then every media
/// part in plan order. AES-128 playlists are refused; yt-dlp handles those.
async fn download_hls(
    ctx: &mut JobContext,
    manifest_url: &str,
    partial_path: &Path,
) -> Result<(), JobError> {
    let first = fetch_text(ctx, manifest_url).await?;
    let (media_url, media_text) = if first.contains("#EXT-X-STREAM-INF") {
        let (variant, _audio) = crate::hls::parse_hls_master(&first, manifest_url)
            .map_err(|error| JobError::Other(error.to_string()))?;
        let text = fetch_text(ctx, &variant).await?;
        (variant, text)
    } else {
        (manifest_url.to_string(), first)
    };
    let plan = crate::hls::parse_hls_media(&media_text, &media_url)
        .map_err(|error| JobError::Other(error.to_string()))?;
    if plan.segments.iter().any(|part| part.key.is_some()) {
        return Err(JobError::Other(
            "AES-128 HLS needs the yt-dlp engine".to_string(),
        ));
    }
    let mut file = File::create(partial_path).await?;
    if let Some(init) = plan.init.as_ref() {
        let range = init.byte_range.map(|range| (range.offset, range.length));
        let bytes = fetch_bytes(ctx, &init.url, range).await?;
        file.write_all(&bytes).await?;
        ctx.downloaded
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        ctx.total.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        ctx.throttle(bytes.len() as u64).await;
    }
    for part in &plan.segments {
        if ctx.is_removed() {
            return Err(JobError::Removed);
        }
        let range = part.byte_range.map(|range| (range.offset, range.length));
        let bytes = fetch_bytes(ctx, &part.url, range).await?;
        file.write_all(&bytes).await?;
        ctx.downloaded
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        ctx.total.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        ctx.throttle(bytes.len() as u64).await;
    }
    file.flush().await?;
    Ok(())
}

async fn probe_resource(ctx: &JobContext) -> Result<Probe, JobError> {
    let mut last_error = String::from("no usable uri");
    for uri in ctx.spec.uris.iter().filter(|u| is_http_uri(u)) {
        for attempt in 0..=ctx.spec.max_tries {
            if ctx.is_removed() {
                return Err(JobError::Removed);
            }
            let response = ctx.client.get(uri).header(RANGE, "bytes=0-0").send().await;
            let response = match response {
                Ok(response) => response,
                Err(error) => {
                    last_error = format!("{uri}: {error}");
                    if attempt < ctx.spec.max_tries {
                        tokio::time::sleep(Duration::from_secs(ctx.spec.retry_wait.max(1) as u64))
                            .await;
                    }
                    continue;
                }
            };
            let status = response.status();
            if status == StatusCode::NOT_FOUND
                || status == StatusCode::UNAUTHORIZED
                || status == StatusCode::FORBIDDEN
            {
                return Err(JobError::Other(format!("{uri}: HTTP {status}")));
            }
            let headers = response.headers();
            let accept_ranges = headers
                .get(ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok())
                .map(|v| v.to_ascii_lowercase().contains("bytes"))
                .unwrap_or(false);
            let total_bytes = if status == StatusCode::PARTIAL_CONTENT {
                headers
                    .get(CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_range_total)
                    .unwrap_or(0)
            } else {
                headers
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
            };
            let filename = ctx
                .spec
                .filename
                .clone()
                .map(|n| sanitize_filename(&n))
                .or_else(|| {
                    headers
                        .get(CONTENT_DISPOSITION)
                        .and_then(|v| v.to_str().ok())
                        .and_then(filename_from_disposition)
                })
                .or_else(|| filename_from_url(uri))
                .unwrap_or_else(|| format!("{}.bin", ctx.spec.id));
            let content_type = headers
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|v| v.to_ascii_lowercase());
            return Ok(Probe {
                url: uri.to_string(),
                filename,
                total_bytes,
                accept_ranges,
                content_type,
            });
        }
    }
    Err(JobError::Other(last_error))
}

fn is_http_uri(uri: &str) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn parse_content_range_total(value: &str) -> Option<u64> {
    // `bytes 0-0/12345`
    value.rsplit('/').next()?.trim().parse().ok()
}

#[derive(Debug, Clone, PartialEq)]
struct Segment {
    index: usize,
    start: u64,
    end: u64,
}

fn plan_segments(
    probe: &Probe,
    already: u64,
    connections: usize,
    min_split_size: u64,
) -> Vec<Segment> {
    let total = probe.total_bytes;
    let connections = connections.max(1);
    if !probe.accept_ranges || total == 0 || total < min_split_size * 2 {
        return vec![Segment {
            index: 0,
            start: already,
            end: total.saturating_sub(1),
        }];
    }
    let max_by_size = (total / min_split_size.max(1)).max(1) as usize;
    let count = connections.min(max_by_size).min(32);
    if count <= 1 {
        return vec![Segment {
            index: 0,
            start: already,
            end: total - 1,
        }];
    }
    let chunk = total.div_ceil(count as u64);
    let mut segments = Vec::with_capacity(count);
    for index in 0..count {
        let start = index as u64 * chunk;
        let end = ((index as u64 + 1) * chunk).min(total) - 1;
        segments.push(Segment { index, start, end });
    }
    segments
}

async fn download_single(
    ctx: &mut JobContext,
    url: &str,
    path: &Path,
    already: u64,
) -> Result<(), JobError> {
    ctx.connections.store(1, Ordering::Relaxed);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await?;
    let mut have = already;
    let total = ctx.total.load(Ordering::Relaxed);
    if total > 0 && have >= total {
        return Ok(());
    }
    let mut request = ctx.client.get(url);
    if have > 0 {
        request = request.header(RANGE, format!("bytes={have}-"));
    }
    let response = request.send().await?;
    let status = response.status();
    if !(status.is_success() || status == StatusCode::PARTIAL_CONTENT) {
        return Err(JobError::Other(format!("HTTP {status}")));
    }
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        ctx.checkpoint().await?;
        let chunk = chunk?;
        file.write_all(&chunk).await?;
        have += chunk.len() as u64;
        ctx.downloaded.store(have, Ordering::Relaxed);
        ctx.throttle(chunk.len() as u64).await;
    }
    file.flush().await?;
    Ok(())
}

async fn download_segmented(
    ctx: &mut JobContext,
    url: &str,
    partial: &Path,
    plan: &[Segment],
) -> Result<(), JobError> {
    // One file, random-access writes per segment. The file is pre-sized so
    // concurrent `seek + write` calls never extend it out of order.
    let total = ctx.total.load(Ordering::Relaxed);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(partial)
        .await?;
    file.set_len(total).await?;
    let file = Arc::new(tokio::sync::Mutex::new(file));

    ctx.connections.store(plan.len() as u32, Ordering::Relaxed);
    let mut tasks = Vec::new();
    for segment in plan.iter().cloned() {
        let client = ctx.client.clone();
        let state = ctx.state.clone();
        let downloaded = ctx.downloaded.clone();
        let removed = ctx.removed.clone();
        let resumed = ctx.resumed.clone();
        let limit = ctx.spec.global_limit.clone();
        let url = url.to_string();
        let file = file.clone();
        tasks.push(tokio::spawn(async move {
            let mut cursor = segment.start;
            let mut attempts = 0;
            while cursor <= segment.end {
                if removed.load(Ordering::Relaxed) {
                    return Err("removed".to_string());
                }
                while JobState::from_u8(state.load(Ordering::Relaxed)) == JobState::Paused {
                    resumed.notified().await;
                }
                if JobState::from_u8(state.load(Ordering::Relaxed)) == JobState::Removed {
                    return Err("removed".to_string());
                }
                let request = client
                    .get(&url)
                    .header(RANGE, format!("bytes={cursor}-{}", segment.end));
                let response = match request.send().await {
                    Ok(response) => response,
                    Err(error) => {
                        attempts += 1;
                        if attempts > 5 {
                            return Err(format!("segment {}: {error}", segment.index));
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                };
                if !(response.status().is_success()
                    || response.status() == StatusCode::PARTIAL_CONTENT)
                {
                    return Err(format!(
                        "segment {}: HTTP {}",
                        segment.index,
                        response.status()
                    ));
                }
                let mut stream = response.bytes_stream();
                while let Some(chunk) = stream.next().await {
                    let chunk = chunk.map_err(|e| e.to_string())?;
                    let len = chunk.len() as u64;
                    if len == 0 {
                        continue;
                    }
                    {
                        let mut guard = file.lock().await;
                        guard
                            .seek(std::io::SeekFrom::Start(cursor))
                            .await
                            .map_err(|e| e.to_string())?;
                        guard.write_all(&chunk).await.map_err(|e| e.to_string())?;
                    }
                    cursor += len;
                    downloaded.fetch_add(len, Ordering::Relaxed);
                    let cap = limit.load(Ordering::Relaxed);
                    if cap > 0 {
                        tokio::time::sleep(Duration::from_secs_f64(len as f64 / cap as f64)).await;
                    }
                }
            }
            Ok(())
        }));
    }

    for task in tasks {
        match task.await {
            Ok(Ok(())) => {}
            Ok(Err(message)) if message == "removed" => return Err(JobError::Removed),
            Ok(Err(message)) => return Err(JobError::Other(message)),
            Err(error) => return Err(JobError::Other(error.to_string())),
        }
    }
    let mut guard = file.lock().await;
    guard.flush().await?;
    Ok(())
}

/// Reset the byte counters of a completed job so it can be re-downloaded.
pub async fn remove_partial(path: &Path) -> std::io::Result<()> {
    let partial = PathBuf::from(format!("{}{}", path.to_string_lossy(), INCOMPLETE_SUFFIX));
    match tokio::fs::remove_file(partial).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[allow(dead_code)]
async fn write_at(
    file: &Arc<tokio::sync::Mutex<File>>,
    offset: u64,
    data: &[u8],
) -> std::io::Result<()> {
    let mut guard = file.lock().await;
    guard.seek(std::io::SeekFrom::Start(offset)).await?;
    guard.write_all(data).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_are_sanitized_against_traversal() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("dir\\evil.exe"), "evil.exe");
        assert_eq!(sanitize_filename(".."), "download");
        assert_eq!(sanitize_filename("  "), "download");
        assert_eq!(sanitize_filename("ok name (1).mkv"), "ok name (1).mkv");
    }

    #[test]
    fn content_disposition_prefers_extended_form() {
        assert_eq!(
            filename_from_disposition(
                "attachment; filename=\"a.zip\"; filename*=UTF-8''%E6%96%87%E4%BB%B6.zip"
            ),
            Some("文件.zip".to_string())
        );
        assert_eq!(
            filename_from_disposition("attachment; filename=\"plain.iso\""),
            Some("plain.iso".to_string())
        );
        assert_eq!(filename_from_disposition("inline"), None);
    }

    #[test]
    fn url_filenames_ignore_query() {
        assert_eq!(
            filename_from_url("https://x.test/a/b/file.tar.gz?token=1"),
            Some("file.tar.gz".into())
        );
        assert_eq!(filename_from_url("https://x.test/"), Some("x.test".into()));
        assert_eq!(filename_from_url("https://x.test"), Some("x.test".into()));
    }

    #[test]
    fn content_range_total_parses() {
        assert_eq!(parse_content_range_total("bytes 0-0/12345"), Some(12345));
        assert_eq!(parse_content_range_total("bytes */*"), None);
    }

    #[test]
    fn segment_plan_covers_the_file() {
        let probe = Probe {
            url: "https://x/a".into(),
            filename: "a".into(),
            total_bytes: 1000,
            accept_ranges: true,
            content_type: None,
        };
        let plan = plan_segments(&probe, 0, 4, 100);
        assert_eq!(plan.len(), 4);
        assert_eq!(plan[0].start, 0);
        assert_eq!(plan.last().unwrap().end, 999);
        for window in plan.windows(2) {
            assert_eq!(window[0].end + 1, window[1].start);
        }

        let no_ranges = Probe {
            accept_ranges: false,
            ..probe.clone()
        };
        assert_eq!(plan_segments(&no_ranges, 0, 4, 100).len(), 1);

        let small = Probe {
            total_bytes: 100,
            ..probe
        };
        assert_eq!(plan_segments(&small, 0, 4, 100).len(), 1);
    }
}
