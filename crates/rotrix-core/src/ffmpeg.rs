//! The ffmpeg capability (`capabilities/ffmpeg.ts`): spawn, progress, abort.
//!
//! Motrix hands plugins an operation handle whose `progress` is an async
//! iterable. The QuickJS lane here is synchronous, so `run` blocks until ffmpeg
//! exits and answers the progress events it parsed instead of streaming them;
//! every other rule is the one Motrix enforces: local single-file paths only,
//! protocol and format whitelists, codec allowlists, a sanitised environment,
//! a 60 minute timeout and abort by SIGTERM with a 5 second SIGKILL grace.

use crate::plugin_capabilities::{CapabilityError, CAPABILITY_UNAVAILABLE};
use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const FFMPEG_INVALID_PATH: &str = "plugin.ffmpeg.invalid_path";
pub const FFMPEG_INVALID_CODEC: &str = "plugin.ffmpeg.invalid_codec";
pub const FFMPEG_UNTRUSTED: &str = "plugin.ffmpeg.untrusted";
pub const FFMPEG_SPAWN_ERROR: &str = "plugin.ffmpeg.spawn_error";
pub const FFMPEG_EXIT_NONZERO: &str = "plugin.ffmpeg.exit_nonzero";
pub const FFMPEG_ABORTED: &str = "plugin.ffmpeg.aborted";
pub const FFMPEG_PROBE_TIMEOUT: &str = "plugin.ffmpeg.probe_timeout";

const MAX_TIMEOUT_MS: u64 = 60 * 60 * 1_000;
#[cfg(unix)]
const SIGKILL_GRACE: Duration = Duration::from_secs(5);
/// How long the last stderr line may take to arrive after the child is gone.
const DRAIN_GRACE: Duration = Duration::from_millis(750);
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const PROBE_STDERR_CAP: usize = 1 << 20;

/// 强制单文件本地媒体输入白名单，阻断 HLS/DASH/concat 等跨文件解复用。
const LOCAL_MEDIA_INPUT_OPTIONS: [&str; 4] = [
    "-protocol_whitelist",
    "file",
    "-format_whitelist",
    "mov,matroska,webm,avi,mpegts,mpegvideo,mpeg,aac,mp3,flac,ogg,wav,flv",
];
const LOCAL_MEDIA_OUTPUT_OPTIONS: [&str; 2] = ["-protocol_whitelist", "file"];

/// Variables ffmpeg must not inherit: a report path and any proxy route.
const STRIPPED_ENV_KEYS: [&str; 9] = [
    "FFREPORT",
    "http_proxy",
    "https_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
];

pub const ALLOWED_VIDEO_CODECS: [&str; 7] = [
    "libx264",
    "libx265",
    "libvpx",
    "libvpx-vp9",
    "libaom-av1",
    "libsvtav1",
    "mpeg4",
];

pub const ALLOWED_AUDIO_CODECS: [&str; 7] = [
    "aac",
    "libmp3lame",
    "libopus",
    "libvorbis",
    "flac",
    "pcm_s16le",
    "copy",
];

/// One parsed stderr progress line.
#[derive(Debug, Clone, PartialEq)]
pub struct FfmpegProgress {
    pub percent: f64,
    pub speed: String,
    pub time_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaStream {
    pub kind: String,
    pub codec: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    pub duration_ms: u64,
    pub format: Option<String>,
    pub streams: Vec<MediaStream>,
}

#[derive(Debug, Clone, Default)]
pub struct FfmpegDetection {
    pub available: bool,
    pub binary_path: Option<PathBuf>,
}

/// What `run` answers once ffmpeg has exited.
#[derive(Debug, Clone)]
pub struct FfmpegRun {
    pub id: String,
    pub output_path: PathBuf,
    pub progress: Vec<FfmpegProgress>,
}

#[derive(Default)]
pub struct FfmpegHost {
    detect: FfmpegDetection,
}

impl FfmpegHost {
    pub fn new(detect: FfmpegDetection) -> Self {
        Self { detect }
    }

    /// Look for `ffmpeg` on `PATH` and remember whether it runs.
    pub fn detect_on_path() -> Self {
        let candidate = std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join(binary_name()))
                .find(|candidate| candidate.is_file())
        });
        let Some(binary_path) = candidate else {
            return Self::default();
        };
        let runs = Command::new(&binary_path)
            .arg("-version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        Self {
            detect: FfmpegDetection {
                available: runs,
                binary_path: runs.then_some(binary_path),
            },
        }
    }

    pub fn detection(&self) -> &FfmpegDetection {
        &self.detect
    }

    pub fn set_detection(&mut self, detect: FfmpegDetection) {
        self.detect = detect;
    }

    fn binary(&self) -> Result<&Path, CapabilityError> {
        match (&self.detect.available, &self.detect.binary_path) {
            (true, Some(path)) => Ok(path),
            _ => Err(CapabilityError::coded(
                CAPABILITY_UNAVAILABLE,
                "ffmpeg not available",
            )),
        }
    }

    /// `probe` runs `ffmpeg -i` and reads the header block off stderr; ffmpeg
    /// exits non-zero there because no output was named, which is expected.
    pub fn probe(&self, input: &Path) -> Result<MediaInfo, CapabilityError> {
        let binary = self.binary()?;
        assert_safe_local_path(input, "probe input")?;
        let mut command = Command::new(binary);
        command
            .arg("-nostdin")
            .args(LOCAL_MEDIA_INPUT_OPTIONS)
            .arg("-i")
            .arg(input)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .env_clear()
            .envs(sanitized_env());
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command.spawn().map_err(|error| spawn_error(&error))?;
        let mut stderr = String::new();
        if let Some(stream) = child.stderr.take() {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if stderr.len() < PROBE_STDERR_CAP {
                    stderr.push_str(&line);
                    stderr.push('\n');
                }
            }
        }
        let deadline = Instant::now() + PROBE_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Ok(None) => {
                    terminate(&mut child);
                    return Err(CapabilityError::coded(
                        FFMPEG_PROBE_TIMEOUT,
                        "ffmpeg probe timed out",
                    ));
                }
                Err(error) => return Err(spawn_error(&error)),
            }
        }
        Ok(parse_media_info(&stderr))
    }

    /// Spawn ffmpeg, collect progress as it prints, and answer once it exits.
    pub fn run(
        &self,
        argv: &[String],
        output_path: &Path,
        timeout_ms: Option<u64>,
        expected_duration_ms: u64,
    ) -> Result<FfmpegRun, CapabilityError> {
        let binary = self.binary()?;
        let timeout =
            Duration::from_millis(timeout_ms.unwrap_or(MAX_TIMEOUT_MS).min(MAX_TIMEOUT_MS));
        let mut command = Command::new(binary);
        command
            .args(argv)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .env_clear()
            .envs(sanitized_env());
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command.spawn().map_err(|error| spawn_error(&error))?;

        let (sender, receiver) = mpsc::channel();
        let (drained, drained_rx) = mpsc::channel::<()>();
        let reader = child.stderr.take().map(|stream| {
            std::thread::spawn(move || {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    if let Some(progress) = parse_progress(&line, expected_duration_ms) {
                        let _ = sender.send(progress);
                    }
                }
                let _ = drained.send(());
            })
        });

        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Ok(None) => {
                    terminate(&mut child);
                    break Err(CapabilityError::coded(
                        FFMPEG_ABORTED,
                        "FFmpeg operation cancelled",
                    ));
                }
                Err(error) => break Err(spawn_error(&error)),
            }
        };
        // A killed run can leave a survivor holding the pipe open, so wait for
        // the last progress line only briefly and then let the thread go.
        let _ = drained_rx.recv_timeout(DRAIN_GRACE);
        drop(reader);
        let progress: Vec<FfmpegProgress> = receiver.try_iter().collect();
        let status = status?;
        if !status.success() {
            return Err(CapabilityError::coded(
                FFMPEG_EXIT_NONZERO,
                format!("ffmpeg exited with code {}", status.code().unwrap_or(-1)),
            ));
        }
        Ok(FfmpegRun {
            id: uuid::Uuid::new_v4().to_string(),
            output_path: output_path.to_path_buf(),
            progress,
        })
    }

    pub fn transcode(
        &self,
        input: &Path,
        output: &Path,
        video_codec: Option<&str>,
        audio_codec: Option<&str>,
        timeout_ms: Option<u64>,
        expected_duration_ms: u64,
    ) -> Result<FfmpegRun, CapabilityError> {
        assert_safe_local_path(input, "transcode input")?;
        assert_safe_local_path(output, "transcode output")?;
        let video_codec = video_codec.unwrap_or("libx264");
        let audio_codec = audio_codec.unwrap_or("aac");
        if !ALLOWED_VIDEO_CODECS.contains(&video_codec) {
            return Err(CapabilityError::coded(
                FFMPEG_INVALID_CODEC,
                format!("Unsupported video codec: {video_codec}"),
            ));
        }
        if !ALLOWED_AUDIO_CODECS.contains(&audio_codec) {
            return Err(CapabilityError::coded(
                FFMPEG_INVALID_CODEC,
                format!("Unsupported audio codec: {audio_codec}"),
            ));
        }
        let mut argv = vec!["-nostdin".to_string()];
        argv.extend(LOCAL_MEDIA_INPUT_OPTIONS.map(str::to_string));
        argv.extend([
            "-i".to_string(),
            path_arg(input),
            "-c:v".to_string(),
            video_codec.to_string(),
            "-c:a".to_string(),
            audio_codec.to_string(),
        ]);
        argv.extend(LOCAL_MEDIA_OUTPUT_OPTIONS.map(str::to_string));
        argv.extend(["-y".to_string(), path_arg(output)]);
        self.run(&argv, output, timeout_ms, expected_duration_ms)
    }

    pub fn extract_audio(
        &self,
        input: &Path,
        output: &Path,
        codec: Option<&str>,
        timeout_ms: Option<u64>,
        expected_duration_ms: u64,
    ) -> Result<FfmpegRun, CapabilityError> {
        assert_safe_local_path(input, "extractAudio input")?;
        assert_safe_local_path(output, "extractAudio output")?;
        let ffmpeg_codec = match codec.unwrap_or("mp3") {
            "mp3" => "libmp3lame",
            "aac" => "aac",
            "flac" => "flac",
            "wav" => "pcm_s16le",
            _ => "libmp3lame",
        };
        let mut argv = vec!["-nostdin".to_string()];
        argv.extend(LOCAL_MEDIA_INPUT_OPTIONS.map(str::to_string));
        argv.extend([
            "-i".to_string(),
            path_arg(input),
            "-vn".to_string(),
            "-c:a".to_string(),
            ffmpeg_codec.to_string(),
        ]);
        argv.extend(LOCAL_MEDIA_OUTPUT_OPTIONS.map(str::to_string));
        argv.extend(["-y".to_string(), path_arg(output)]);
        self.run(&argv, output, timeout_ms, expected_duration_ms)
    }
}

fn binary_name() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

fn path_arg(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn spawn_error(error: &std::io::Error) -> CapabilityError {
    CapabilityError::coded(FFMPEG_SPAWN_ERROR, format!("ffmpeg spawn error: {error}"))
}

/// SIGTERM, then SIGKILL after the grace period. The child leads its own
/// process group, so the signal reaches anything ffmpeg spawned and the stderr
/// pipe closes promptly.
fn terminate(child: &mut Child) {
    let pid = child.id();
    #[cfg(unix)]
    {
        signal_group(pid, libc::SIGTERM);
        if wait_grace(child, SIGKILL_GRACE) {
            return;
        }
        signal_group(pid, libc::SIGKILL);
    }
    #[cfg(not(unix))]
    let _ = pid;
    let _ = child.kill();
    let _ = child.wait();
}

/// Poll for the child to go, up to `grace`.
#[cfg(unix)]
fn wait_grace(child: &mut Child, grace: Duration) -> bool {
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return true,
        }
    }
    false
}

#[cfg(unix)]
fn signal_group(pid: u32, signal: i32) {
    // The child leads its own group, so the negative pid reaches everything it
    // spawned, including a grandchild that outlives it.
    unsafe {
        libc::kill(-(pid as libc::pid_t), signal);
    }
}

#[cfg(not(unix))]
fn signal_group(_pid: u32, _signal: i32) {}

fn sanitized_env() -> Vec<(String, String)> {
    std::env::vars()
        .filter(|(key, _)| !STRIPPED_ENV_KEYS.contains(&key.as_str()))
        .collect()
}

/// `isForbiddenFfmpegPathSyntax` then the absolute-path rule: a plugin may only
/// name a real local file, never a protocol URI or an option.
pub fn assert_safe_local_path(path: &Path, label: &str) -> Result<(), CapabilityError> {
    let text = path.to_string_lossy();
    let invalid = || {
        CapabilityError::coded(
            FFMPEG_INVALID_PATH,
            format!("ffmpeg {label} must be a safe absolute local path"),
        )
    };
    if forbidden_path_syntax(&text) || !path.is_absolute() {
        return Err(invalid());
    }
    if cfg!(windows) {
        let bytes = text.as_bytes();
        let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        if !drive || bytes[2] != b'\\' {
            return Err(invalid());
        }
    } else if !text.starts_with('/') {
        return Err(invalid());
    }
    Ok(())
}

pub fn forbidden_path_syntax(value: &str) -> bool {
    if value.trim().is_empty() {
        return true;
    }
    if value.starts_with('-') {
        return true;
    }
    if value.contains('\0') || value.contains('\r') || value.contains('\n') {
        return true;
    }
    if value.starts_with("\\\\") {
        return true;
    }
    let drive_prefixed = {
        let bytes = value.as_bytes();
        bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    };
    // A scheme prefix (`http:`, `concat:`, `image2:`) is a protocol URI.
    if let Some(separator) = value.find(':') {
        if !drive_prefixed || separator != 1 {
            return true;
        }
    }
    false
}

/// `Duration: 00:01:23.45` → milliseconds.
pub fn parse_hms(hours: &str, minutes: &str, seconds: &str) -> u64 {
    let hours = hours.parse::<u64>().unwrap_or(0);
    let minutes = minutes.parse::<u64>().unwrap_or(0);
    let seconds = seconds.parse::<f64>().unwrap_or(0.0);
    hours * 3_600_000 + minutes * 60_000 + (seconds * 1_000.0).round() as u64
}

/// `time=(\d+):(\d+):([\d.]+).*?speed=([\d.]+)x` → one progress event.
pub fn parse_progress(line: &str, expected_duration_ms: u64) -> Option<FfmpegProgress> {
    let time_at = line.find("time=")?;
    let rest = &line[time_at + 5..];
    let mut parts = rest.splitn(3, ':');
    let hours = parts.next()?;
    let minutes = parts.next()?;
    let seconds_and_rest = parts.next()?;
    let seconds_text: String = seconds_and_rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if hours.parse::<u64>().is_err() || minutes.parse::<u64>().is_err() || seconds_text.is_empty() {
        return None;
    }
    let time_ms = parse_hms(hours, minutes, &seconds_text);
    let speed_at = line.find("speed=")?;
    let speed_text: String = line[speed_at + 6..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if speed_text.is_empty() {
        return None;
    }
    let percent = if expected_duration_ms > 0 {
        ((time_ms as f64 / expected_duration_ms as f64) * 100.0).min(100.0)
    } else {
        0.0
    };
    Some(FfmpegProgress {
        percent,
        speed: format!("{speed_text}x"),
        time_ms,
    })
}

/// `Duration`, `Input #0, <format>,` and the `Stream #` lines.
pub fn parse_media_info(stderr: &str) -> MediaInfo {
    let duration_ms = stderr
        .find("Duration:")
        .and_then(|start| {
            let rest = stderr[start + 9..].trim_start();
            let mut parts = rest.splitn(3, [':', ',']);
            let hours = parts.next()?.trim().to_string();
            let minutes = parts.next()?.trim().to_string();
            let seconds = parts
                .next()?
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect::<String>();
            Some(parse_hms(&hours, &minutes, &seconds))
        })
        .unwrap_or(0);

    let format = stderr.find("Input #0,").and_then(|start| {
        let rest = &stderr[start + 9..];
        rest.split(',').next().map(|value| value.trim().to_string())
    });

    let mut streams = Vec::new();
    for line in stderr.lines() {
        let Some(stream_at) = line.find("Stream #") else {
            continue;
        };
        let rest = &line[stream_at..];
        let Some(after_colon) = rest.split_once(": ") else {
            continue;
        };
        let tail = after_colon.1;
        let (kind, codec) = match tail.split_once(": ") {
            Some((kind, codec)) => (kind.trim(), Some(codec.trim())),
            None => (tail.trim(), None),
        };
        if !matches!(kind, "Video" | "Audio" | "Subtitle" | "Data") {
            continue;
        }
        let codec = codec.map(|value| value.split(',').next().unwrap_or(value).trim().to_string());
        streams.push(MediaStream {
            kind: kind.to_lowercase(),
            codec,
        });
    }

    MediaInfo {
        duration_ms,
        format,
        streams,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_progress_line_yields_percent_speed_and_time() {
        let line = "frame=  300 fps= 30 q=28.0 size=  1024kB time=00:00:30.00 bitrate= 279.6kbits/s speed=1.5x";
        let progress = parse_progress(line, 60_000).expect("progress");
        assert_eq!(progress.time_ms, 30_000);
        assert_eq!(progress.speed, "1.5x");
        assert!((progress.percent - 50.0).abs() < 0.01);
        assert!(parse_progress("no progress here", 0).is_none());
        // A speed with no `x` is not a progress line.
        assert!(parse_progress("time=00:00:01.00 speed=fast", 0).is_none());
    }

    #[test]
    fn percent_is_zero_without_an_expected_duration() {
        let progress = parse_progress("time=00:00:10.00 speed=2x", 0).expect("progress");
        assert_eq!(progress.percent, 0.0);
    }

    #[test]
    fn a_probe_block_yields_duration_format_and_streams() {
        let stderr = "ffmpeg version 6.1\nInput #0, mov,mp4,m4a,3gp, from 'movie.mp4':\n  Duration: 00:01:23.45, start: 0.000000, bitrate: 1200 kb/s\n  Stream #0:0(und): Video: h264 (High), yuv420p, 1920x1080\n  Stream #0:1(und): Audio: aac (LC), 48000 Hz, stereo\n";
        let info = parse_media_info(stderr);
        assert_eq!(info.duration_ms, 83_450);
        assert_eq!(info.format.as_deref(), Some("mov"));
        assert_eq!(info.streams.len(), 2);
        assert_eq!(info.streams[0].kind, "video");
        assert_eq!(info.streams[0].codec.as_deref(), Some("h264 (High)"));
        assert_eq!(info.streams[1].kind, "audio");
        assert_eq!(info.streams[1].codec.as_deref(), Some("aac (LC)"));
    }

    #[test]
    fn a_protocol_url_and_an_option_are_not_local_paths() {
        let local = std::env::temp_dir().join("movie.mp4");
        assert!(forbidden_path_syntax("-i"));
        assert!(forbidden_path_syntax("http://example.com/a.mp4"));
        assert!(forbidden_path_syntax("concat:a.mp4|b.mp4"));
        assert!(forbidden_path_syntax("/tmp/a\0b"));
        assert!(!forbidden_path_syntax("/tmp/movie.mp4"));
        assert!(!forbidden_path_syntax("C:\\video\\movie.mp4"));
        assert_eq!(
            assert_safe_local_path(Path::new("relative.mp4"), "probe input")
                .unwrap_err()
                .code
                .as_deref(),
            Some(FFMPEG_INVALID_PATH)
        );
        assert!(assert_safe_local_path(&local, "probe input").is_ok());
    }

    #[test]
    fn a_codec_outside_the_allowlist_is_refused() {
        let input = std::env::temp_dir().join("in.mp4");
        let output = std::env::temp_dir().join("out.mp4");
        let host = FfmpegHost::new(FfmpegDetection {
            available: true,
            binary_path: Some(PathBuf::from(binary_name())),
        });
        let error = host
            .transcode(&input, &output, Some("h264_nvenc"), None, None, 0)
            .unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FFMPEG_INVALID_CODEC));
        let error = host
            .transcode(&input, &output, None, Some("vorbis"), None, 0)
            .unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FFMPEG_INVALID_CODEC));
    }

    #[test]
    fn an_undetected_binary_reports_unavailable() {
        let input = std::env::temp_dir().join("in.mp4");
        let output = std::env::temp_dir().join("out.mp4");
        let host = FfmpegHost::default();
        assert_eq!(
            host.probe(&input).unwrap_err().code.as_deref(),
            Some(CAPABILITY_UNAVAILABLE)
        );
        assert_eq!(
            host.transcode(&input, &output, None, None, None, 0)
                .unwrap_err()
                .code
                .as_deref(),
            Some(CAPABILITY_UNAVAILABLE)
        );
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        /// A stand-in for the ffmpeg binary: it prints progress and creates the
        /// file named after `-y`.
        fn fake_ffmpeg(dir: &Path, script: &str) -> PathBuf {
            let path = dir.join("ffmpeg");
            std::fs::write(&path, script).unwrap();
            let mut permissions = std::fs::metadata(&path).unwrap().permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(&path, permissions).unwrap();
            path
        }

        #[test]
        fn a_transcode_runs_the_binary_and_collects_progress() {
            let home = tempfile::tempdir().unwrap();
            let binary = fake_ffmpeg(
                home.path(),
                "#!/bin/sh\nout=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-y\" ]; then shift; out=\"$1\"; fi; shift; done\necho 'time=00:00:05.00 speed=1.0x' >&2\necho 'time=00:00:10.00 speed=2.0x' >&2\n: > \"$out\"\n",
            );
            let host = FfmpegHost::new(FfmpegDetection {
                available: true,
                binary_path: Some(binary),
            });
            let input = home.path().join("in.mp4");
            std::fs::write(&input, b"input").unwrap();
            let output = home.path().join("out.mp4");
            let run = host
                .transcode(&input, &output, None, None, None, 20_000)
                .expect("transcode runs");
            assert_eq!(run.output_path, output);
            assert!(output.is_file());
            assert_eq!(run.progress.len(), 2);
            assert_eq!(run.progress[1].speed, "2.0x");
            assert!((run.progress[1].percent - 50.0).abs() < 0.01);
        }

        #[test]
        fn a_probe_reads_the_header_block() {
            let home = tempfile::tempdir().unwrap();
            let binary = fake_ffmpeg(
                home.path(),
                "#!/bin/sh\necho \"Input #0, matroska,webm, from 'in.mkv':\" >&2\necho '  Duration: 00:00:07.50, start: 0.0, bitrate: 100 kb/s' >&2\necho '  Stream #0:0: Video: vp9, yuv420p' >&2\nexit 1\n",
            );
            let host = FfmpegHost::new(FfmpegDetection {
                available: true,
                binary_path: Some(binary),
            });
            let input = home.path().join("in.mkv");
            std::fs::write(&input, b"input").unwrap();
            let info = host.probe(&input).expect("probe answers");
            assert_eq!(info.duration_ms, 7_500);
            assert_eq!(info.format.as_deref(), Some("matroska"));
            assert_eq!(info.streams.len(), 1);
        }

        #[test]
        fn a_nonzero_exit_is_reported() {
            let home = tempfile::tempdir().unwrap();
            let binary = fake_ffmpeg(home.path(), "#!/bin/sh\nexit 3\n");
            let host = FfmpegHost::new(FfmpegDetection {
                available: true,
                binary_path: Some(binary),
            });
            let input = home.path().join("in.mp4");
            std::fs::write(&input, b"input").unwrap();
            let output = home.path().join("out.mp4");
            let error = host
                .transcode(&input, &output, None, None, None, 0)
                .unwrap_err();
            assert_eq!(error.code.as_deref(), Some(FFMPEG_EXIT_NONZERO));
            assert!(error.message.contains('3'), "{error:?}");
        }

        #[test]
        fn a_slow_run_times_out_and_is_killed() {
            let home = tempfile::tempdir().unwrap();
            let binary = fake_ffmpeg(home.path(), "#!/bin/sh\nsleep 30\n");
            let host = FfmpegHost::new(FfmpegDetection {
                available: true,
                binary_path: Some(binary),
            });
            let input = home.path().join("in.mp4");
            std::fs::write(&input, b"input").unwrap();
            let output = home.path().join("out.mp4");
            let started = Instant::now();
            let error = host
                .transcode(&input, &output, None, None, Some(200), 0)
                .unwrap_err();
            assert_eq!(error.code.as_deref(), Some(FFMPEG_ABORTED));
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn detection_finds_a_binary_on_the_path() {
            let home = tempfile::tempdir().unwrap();
            fake_ffmpeg(home.path(), "#!/bin/sh\nexit 0\n");
            let previous = std::env::var_os("PATH");
            std::env::set_var("PATH", home.path());
            let host = FfmpegHost::detect_on_path();
            match previous {
                Some(path) => std::env::set_var("PATH", path),
                None => std::env::remove_var("PATH"),
            }
            assert!(host.detection().available);
            assert!(host.detection().binary_path.is_some());
        }
    }
}
