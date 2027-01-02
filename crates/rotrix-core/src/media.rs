//! Media extraction: turning a video page into a stream a downloader can save.
//!
//! Port of `src/core/media/ytdlp/{ytdlp-locator,ytdlp-resolver}.ts` as far as a
//! single-process engine needs it. Motrix asks yt-dlp for the page's metadata
//! (`--dump-single-json`), picks a format with the user's height cap and hands
//! the direct stream to aria2. Rotrix does the same: the URL, the referrer and
//! the file name all come from the extractor's own answer.

use serde::Deserialize;
use std::path::{Path, PathBuf};

use crate::media_url::{classify_media_url, MediaUrlKind};
use crate::settings::{MediaSettings, ProxySettings};

/// One downloadable variant as yt-dlp describes it.
#[derive(Debug, Clone, Deserialize)]
pub struct MediaFormat {
    #[serde(rename = "format_id", default)]
    pub format_id: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub vcodec: Option<String>,
    #[serde(default)]
    pub acodec: Option<String>,
    #[serde(default)]
    pub tbr: Option<f64>,
    #[serde(default)]
    pub filesize: Option<u64>,
    #[serde(rename = "filesize_approx", default)]
    pub filesize_approx: Option<u64>,
    #[serde(default)]
    pub protocol: Option<String>,
}

impl MediaFormat {
    /// A stream with both tracks can be saved as-is; a video-only or audio-only
    /// one would need muxing, which Rotrix does not do yet.
    pub fn is_combined(&self) -> bool {
        let video = self.vcodec.as_deref().unwrap_or("none");
        let audio = self.acodec.as_deref().unwrap_or("none");
        video != "none" && audio != "none"
    }

    pub fn is_audio_only(&self) -> bool {
        self.vcodec.as_deref().unwrap_or("none") == "none"
            && self.acodec.as_deref().unwrap_or("none") != "none"
    }

    pub fn size(&self) -> Option<u64> {
        self.filesize.or(self.filesize_approx)
    }
}

/// yt-dlp's answer for one page.
#[derive(Debug, Clone, Deserialize)]
pub struct MediaCatalog {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(rename = "webpage_url", default)]
    pub webpage_url: Option<String>,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub formats: Vec<MediaFormat>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub http_headers: Option<HttpHeaders>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct HttpHeaders {
    #[serde(rename = "User-Agent", default)]
    pub user_agent: Option<String>,
    #[serde(rename = "Referer", default)]
    pub referer: Option<String>,
}

/// What the engine is asked to download.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaStream {
    pub url: String,
    pub filename: String,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub format_id: String,
    pub height: Option<u32>,
    pub ext: String,
    pub size: Option<u64>,
}

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("media extraction is disabled")]
    Disabled,
    #[error("yt-dlp was not found")]
    Missing,
    #[error("yt-dlp failed: {0}")]
    Failed(String),
    #[error("the page has no downloadable stream")]
    NoStream,
    #[error("could not parse yt-dlp output: {0}")]
    Parse(String),
}

impl MediaError {
    /// The i18n key Motrix shows for this reason
    /// (`errors.task.create.mediaExtractionFailed`, `…Disabled`).
    pub fn i18n_key(&self) -> &'static str {
        match self {
            MediaError::Disabled => "errors.task.create.mediaExtractionDisabled",
            _ => "errors.task.create.mediaExtractionFailed",
        }
    }
}

/// Where the binary lives: the configured path, then `ROTRIX_YT_DLP_PATH`, then
/// `PATH`. An empty setting means "look it up", as in Motrix.
pub fn locate(settings: &MediaSettings) -> Option<PathBuf> {
    let configured = settings.ytdlp_binary_path.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if is_executable(&path) {
            return Some(path);
        }
    }
    if let Ok(from_env) = std::env::var("ROTRIX_YT_DLP_PATH") {
        let path = PathBuf::from(from_env.trim());
        if is_executable(&path) {
            return Some(path);
        }
    }
    let name = if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Should this URI go through the extractor at all? Only media-site pages do:
/// a direct file is already downloadable, and an unknown URL is a guess Motrix
/// does not make.
pub fn wants_extraction(uri: &str, settings: &MediaSettings) -> bool {
    settings.ytdlp_enabled && classify_media_url(uri) == MediaUrlKind::VideoPage
}

/// Choose the stream to save. Rotation caps the height; without a cap the best
/// combined stream wins, and audio-only is the fallback so a music link still
/// downloads.
pub fn select_stream(catalog: &MediaCatalog, settings: &MediaSettings) -> Option<MediaStream> {
    let headers = catalog.http_headers.clone().unwrap_or_default();
    let top_level_url = catalog.url.clone();
    let mut candidates: Vec<(&MediaFormat, String)> = catalog
        .formats
        .iter()
        .filter_map(|format| format.url.clone().map(|url| (format, url)))
        .collect();
    if let Some(url) = top_level_url {
        if candidates.is_empty() {
            let synthetic = MediaFormat {
                format_id: "best".into(),
                url: Some(url.clone()),
                ext: catalog.ext.clone(),
                height: None,
                width: None,
                vcodec: None,
                acodec: None,
                tbr: None,
                filesize: None,
                filesize_approx: None,
                protocol: None,
            };
            return Some(MediaStream {
                url,
                filename: filename_for(catalog, &synthetic.ext),
                referer: headers.referer.clone(),
                user_agent: headers.user_agent.clone(),
                format_id: synthetic.format_id,
                height: None,
                ext: synthetic.ext,
                size: None,
            });
        }
    }
    if settings.ytdlp_format.trim().is_empty() {
        let cap = settings.ytdlp_max_height;
        candidates.retain(|(format, _)| {
            format.is_combined()
                && cap
                    .map(|height| format.height.unwrap_or(0) <= height)
                    .unwrap_or(true)
        });
        if candidates.is_empty() {
            // Nothing combined fits: take the best audio-only stream rather than
            // nothing at all.
            candidates = catalog
                .formats
                .iter()
                .filter_map(|format| format.url.clone().map(|url| (format, url)))
                .filter(|(format, _)| format.is_audio_only())
                .collect();
        }
    }
    let best = candidates.into_iter().max_by(|(left, _), (right, _)| {
        let key = |format: &MediaFormat| {
            (
                format.height.unwrap_or(0),
                format.tbr.unwrap_or(0.0) as u64,
                format.size().unwrap_or(0),
            )
        };
        key(left).cmp(&key(right))
    })?;
    let (format, url) = best;
    Some(MediaStream {
        url,
        filename: filename_for(catalog, &format.ext),
        referer: headers.referer.clone(),
        user_agent: headers.user_agent.clone(),
        format_id: format.format_id.clone(),
        height: format.height,
        ext: format.ext.clone(),
        size: format.size(),
    })
}

fn filename_for(catalog: &MediaCatalog, ext: &str) -> String {
    let title = sanitize_filename(&catalog.title);
    let title = if title.is_empty() {
        sanitize_filename(&catalog.id)
    } else {
        title
    };
    let ext = ext.trim_start_matches('.');
    let ext = if ext.is_empty() {
        "mp4".to_string()
    } else {
        ext.to_string()
    };
    format!("{title}.{ext}")
}

/// Filenames come from a web page's title, so strip what no filesystem wants.
pub fn sanitize_filename(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    let mut limited: String = trimmed.chars().take(120).collect();
    if limited.is_empty() {
        limited = "media".into();
    }
    limited
}

/// Parse `yt-dlp --dump-single-json` output.
pub fn parse_catalog(raw: &str) -> Result<MediaCatalog, MediaError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MediaError::Parse("empty output".into()));
    }
    // A playlist dump nests the interesting entry; take the first one, as the
    // task pipeline asks for a single file.
    let value: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|error| MediaError::Parse(error.to_string()))?;
    let entry = match value.get("entries").and_then(|entries| entries.get(0)) {
        Some(entry) => entry.clone(),
        None => value,
    };
    serde_json::from_value(entry).map_err(|error| MediaError::Parse(error.to_string()))
}

/// The manual proxy as a yt-dlp `--proxy` URL, or `None` when the proxy does not
/// apply. Motrix only routes the download scope this way, and Rotrix's executor
/// runs the extractor itself, so a manual proxy simply applies.
pub fn proxy_url_for_download(proxy: &ProxySettings) -> Option<String> {
    if proxy.mode != "manual" || proxy.server.trim().is_empty() {
        return None;
    }
    let host = proxy.server.trim();
    // A bracketed literal already carries its port form, a bare IPv6 does not.
    let authority = if host.starts_with('[') || host.rsplit(':').count() == 2 {
        host.to_string()
    } else if host.contains(':') {
        format!("[{host}]:{}", proxy.port)
    } else {
        format!("{host}:{}", proxy.port)
    };
    Some(
        match (proxy.username.is_empty(), proxy.password.is_empty()) {
            (true, _) => format!("http://{authority}"),
            (false, true) => format!("http://{}@{authority}", proxy.username),
            (false, false) => format!("http://{}:{}@{authority}", proxy.username, proxy.password),
        },
    )
}

/// Run the extractor on a page and return the stream to download.
pub async fn resolve(
    uri: &str,
    settings: &MediaSettings,
    proxy: Option<&str>,
) -> Result<MediaStream, MediaError> {
    if !settings.ytdlp_enabled {
        return Err(MediaError::Disabled);
    }
    let binary = locate(settings).ok_or(MediaError::Missing)?;
    let mut command = tokio::process::Command::new(&binary);
    command.args(inspect_args(uri, proxy));
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::piped());
    command.stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(std::time::Duration::from_secs(90), command.output())
        .await
        .map_err(|_| MediaError::Failed("the extractor timed out".into()))?
        .map_err(|error| MediaError::Failed(error.to_string()))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        let first = message
            .lines()
            .rev()
            .find(|line| line.contains("ERROR"))
            .unwrap_or("the extractor exited with an error")
            .trim()
            .to_string();
        return Err(MediaError::Failed(first));
    }
    let catalog = parse_catalog(&String::from_utf8_lossy(&output.stdout))?;
    select_stream(&catalog, settings).ok_or(MediaError::NoStream)
}

/// The yt-dlp arguments: JSON on stdout, no playlist expansion, no progress.
pub fn inspect_args(url: &str, proxy: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "--dump-single-json".to_string(),
        "--no-warnings".to_string(),
        "--no-playlist".to_string(),
        "--no-progress".to_string(),
    ];
    if let Some(proxy) = proxy {
        args.push("--proxy".into());
        args.push(proxy.to_string());
    }
    args.push(url.to_string());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = r#"
    {
      "id": "dQw4w9WgXcQ",
      "title": "Example / Video: \"Title\"?",
      "duration": 212.0,
      "uploader": "Someone",
      "thumbnail": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
      "ext": "mp4",
      "formats": [
        {"format_id": "sb0", "ext": "mhtml", "vcodec": "none", "acodec": "none", "protocol": "mhtml"},
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 129.5, "url": "https://audio/140"},
        {"format_id": "137", "ext": "mp4", "height": 1080, "vcodec": "avc1", "acodec": "none", "tbr": 4000.0, "url": "https://video/137"},
        {"format_id": "22", "ext": "mp4", "height": 720, "vcodec": "avc1", "acodec": "mp4a.40.2", "tbr": 1500.0, "filesize": 30000000, "url": "https://combined/22"},
        {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a.40.2", "tbr": 700.0, "url": "https://combined/18"}
      ],
      "http_headers": {"User-Agent": "Mozilla/5.0", "Referer": "https://www.youtube.com/"}
    }
    "#;

    fn settings() -> MediaSettings {
        MediaSettings {
            ytdlp_enabled: true,
            ..MediaSettings::default()
        }
    }

    #[test]
    fn a_dump_becomes_a_catalog() {
        let catalog = parse_catalog(DUMP).expect("parses");
        assert_eq!(catalog.id, "dQw4w9WgXcQ");
        assert_eq!(catalog.formats.len(), 5);
        assert_eq!(catalog.duration, Some(212.0));
    }

    #[test]
    fn the_best_combined_stream_is_chosen() {
        let catalog = parse_catalog(DUMP).unwrap();
        let stream = select_stream(&catalog, &settings()).expect("a stream");
        assert_eq!(stream.format_id, "22");
        assert_eq!(stream.height, Some(720));
        assert_eq!(stream.referer.as_deref(), Some("https://www.youtube.com/"));
        assert_eq!(stream.size, Some(30_000_000));
    }

    #[test]
    fn the_height_cap_applies() {
        let catalog = parse_catalog(DUMP).unwrap();
        let capped = MediaSettings {
            ytdlp_max_height: Some(360),
            ..settings()
        };
        assert_eq!(select_stream(&catalog, &capped).unwrap().format_id, "18");
    }

    #[test]
    fn a_cap_above_every_stream_still_picks_the_best() {
        let catalog = parse_catalog(DUMP).unwrap();
        let capped = MediaSettings {
            ytdlp_max_height: Some(2160),
            ..settings()
        };
        assert_eq!(select_stream(&catalog, &capped).unwrap().format_id, "22");
    }

    #[test]
    fn titles_are_made_safe_for_the_filesystem() {
        let catalog = parse_catalog(DUMP).unwrap();
        let stream = select_stream(&catalog, &settings()).unwrap();
        assert_eq!(stream.filename, "Example _ Video_ _Title__.mp4");
    }

    #[test]
    fn an_audio_only_page_falls_back_to_its_audio() {
        let dump = r#"{"id":"t1","title":"Song","ext":"mp4","formats":[
            {"format_id":"140","ext":"m4a","vcodec":"none","acodec":"mp4a","url":"https://audio/140"}]}"#;
        let catalog = parse_catalog(dump).unwrap();
        let stream = select_stream(&catalog, &settings()).unwrap();
        assert_eq!(stream.format_id, "140");
        assert!(stream.filename.ends_with(".m4a"));
    }

    #[test]
    fn a_page_without_streams_is_reported() {
        let catalog = parse_catalog(r#"{"id":"x","title":"x","formats":[]}"#).unwrap();
        assert!(select_stream(&catalog, &settings()).is_none());
    }

    #[test]
    fn a_playlist_dump_uses_its_first_entry() {
        let dump = r#"{"id":"playlist","title":"PL","entries":[
            {"id":"e1","title":"First","ext":"mp4","formats":[
                {"format_id":"18","ext":"mp4","height":360,"vcodec":"avc1","acodec":"mp4a","url":"https://a/18"}]}]}"#;
        let catalog = parse_catalog(dump).unwrap();
        assert_eq!(catalog.id, "e1");
        assert_eq!(
            select_stream(&catalog, &settings()).unwrap().format_id,
            "18"
        );
    }

    #[test]
    fn only_media_pages_are_extracted() {
        assert!(wants_extraction(
            "https://www.youtube.com/watch?v=abc123",
            &settings()
        ));
        assert!(!wants_extraction(
            "https://example.com/file.mp4",
            &settings()
        ));
        assert!(!wants_extraction(
            "https://www.youtube.com/watch?v=abc123",
            &MediaSettings::default()
        ));
    }

    #[test]
    fn a_manual_proxy_becomes_a_url() {
        let base = ProxySettings {
            mode: "manual".into(),
            server: "127.0.0.1".into(),
            port: 7890,
            ..ProxySettings::default()
        };
        assert_eq!(
            proxy_url_for_download(&base).as_deref(),
            Some("http://127.0.0.1:7890")
        );
        let with_user = ProxySettings {
            username: "user".into(),
            password: "pass".into(),
            ..base.clone()
        };
        assert_eq!(
            proxy_url_for_download(&with_user).as_deref(),
            Some("http://user:pass@127.0.0.1:7890")
        );
        let v6 = ProxySettings {
            server: "::1".into(),
            ..base.clone()
        };
        assert_eq!(
            proxy_url_for_download(&v6).as_deref(),
            Some("http://[::1]:7890")
        );
        assert!(proxy_url_for_download(&ProxySettings::default()).is_none());
    }

    #[test]
    fn arguments_match_the_extractor_contract() {
        assert_eq!(
            inspect_args("https://v", Some("http://127.0.0.1:7890")),
            vec![
                "--dump-single-json",
                "--no-warnings",
                "--no-playlist",
                "--no-progress",
                "--proxy",
                "http://127.0.0.1:7890",
                "https://v",
            ]
        );
    }

    #[test]
    fn filenames_lose_their_separators() {
        assert_eq!(
            sanitize_filename("a/b\\c:d*e?f\"g<h>i|j"),
            "a_b_c_d_e_f_g_h_i_j"
        );
        assert_eq!(sanitize_filename("  .hidden. "), "hidden");
        assert_eq!(sanitize_filename(""), "media");
    }
}
