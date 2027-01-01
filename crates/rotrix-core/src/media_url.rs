//! Which URLs are media-site pages, and which are plain files.
//!
//! Port of `src/shared/lib/media-url.ts`. Motrix asks this on every task it
//! creates: a video page (a YouTube watch link, a Vimeo clip) is handed to
//! yt-dlp, while a direct file goes straight to aria2. Getting the borderline
//! cases right — a YouTube URL without a video id, a `%2F` in the file name, a
//! GitHub release asset — decides whether a paste downloads or breaks.

use std::collections::HashSet;
use std::sync::OnceLock;
use url::Url;

/// Video extensions recognised by torrent filtering and the media pipeline.
pub const VIDEO_FILE_EXTENSIONS: [&str; 10] = [
    ".mp4", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".m4v", ".ts", ".rmvb",
];

/// Hosts eligible for an explicit format lookup from the browser extension.
pub const MEDIA_SITE_SUFFIXES: [&str; 45] = [
    "youtube.com",
    "youtube-nocookie.com",
    "youtu.be",
    "vimeo.com",
    "dailymotion.com",
    "dai.ly",
    "facebook.com",
    "fb.watch",
    "instagram.com",
    "tiktok.com",
    "twitter.com",
    "x.com",
    "t.co",
    "reddit.com",
    "redd.it",
    "twitch.tv",
    "soundcloud.com",
    "on.soundcloud.com",
    "bilibili.com",
    "b23.tv",
    "nicovideo.jp",
    "vk.com",
    "vkvideo.ru",
    "ok.ru",
    "rutube.ru",
    "pinterest.com",
    "pin.it",
    "streamable.com",
    "bandcamp.com",
    "mixcloud.com",
    "ted.com",
    "archive.org",
    "imgur.com",
    "9gag.com",
    "likee.video",
    "snapchat.com",
    "linkedin.com",
    "loom.com",
    "wistia.com",
    "viddler.com",
    "rumble.com",
    "odysee.com",
    "bitchute.com",
    "peertube.fr",
    "media.ccc.de",
];

const DOWNLOAD_EXTENSIONS: [&str; 58] = [
    ".7z",
    ".aac",
    ".aab",
    ".apk",
    ".appimage",
    ".avif",
    ".bin",
    ".bmp",
    ".bz2",
    ".csv",
    ".deb",
    ".dmg",
    ".doc",
    ".docx",
    ".epub",
    ".exe",
    ".flac",
    ".gif",
    ".gz",
    ".ico",
    ".img",
    ".iso",
    ".jar",
    ".jpeg",
    ".jpg",
    ".json",
    ".m3u8",
    ".m4a",
    ".mobi",
    ".mp3",
    ".mpd",
    ".mpeg",
    ".mpg",
    ".msi",
    ".msix",
    ".ogg",
    ".opus",
    ".pdf",
    ".pkg",
    ".png",
    ".ppt",
    ".pptx",
    ".rar",
    ".rpm",
    ".srt",
    ".svg",
    ".tar",
    ".tgz",
    ".torrent",
    ".txt",
    ".vtt",
    ".wav",
    ".webp",
    ".xls",
    ".xlsx",
    ".xz",
    ".zip",
    ".zst",
];

/// What a URL looks like from the task pipeline's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MediaUrlKind {
    VideoPage,
    DirectFile,
    Unknown,
}

/// `extractExtension`: the last dot wins unless it sits in the last path segment
/// marker (`a.b/file`, `.bashrc`).
pub fn extract_extension(file_path: &str) -> String {
    let dot = match file_path.rfind('.') {
        Some(index) => index,
        None => return String::new(),
    };
    let slash = file_path
        .rfind('/')
        .unwrap_or(usize::MAX)
        .min(file_path.rfind('\\').unwrap_or(usize::MAX));
    let slash = if slash == usize::MAX {
        None
    } else {
        Some(slash)
    };
    if dot <= slash.map(|value| value + 1).unwrap_or(0) {
        return String::new();
    }
    file_path[dot..].to_lowercase()
}

pub fn is_video_file_path(file_path: &str) -> bool {
    let extension = extract_extension(file_path);
    VIDEO_FILE_EXTENSIONS.contains(&extension.as_str())
}

fn http_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some(url)
}

fn host_of(url: &Url) -> String {
    url.host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_string()
}

fn matches_suffix(host: &str, suffix: &str) -> bool {
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

/// Site-wide browser distribution policy, independent of playback-route
/// detection.
pub fn is_youtube_url(value: &str) -> bool {
    let Some(url) = http_url(value) else {
        return false;
    };
    let host = host_of(&url);
    ["youtube.com", "youtube-nocookie.com", "youtu.be"]
        .iter()
        .any(|suffix| matches_suffix(&host, suffix))
}

pub fn is_media_site_url(value: &str) -> bool {
    let Some(url) = http_url(value) else {
        return false;
    };
    let host = host_of(&url);
    MEDIA_SITE_SUFFIXES
        .iter()
        .any(|suffix| matches_suffix(&host, suffix))
}

/// `decodeURIComponent`: percent escapes decode to bytes, and a malformed escape
/// or invalid UTF-8 makes the whole URL unknown rather than guessed.
fn decode_uri_component(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = bytes.get(index + 1..index + 3)?;
            let text = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(text, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn download_extensions() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| DOWNLOAD_EXTENSIONS.into_iter().collect())
}

fn regexes() -> &'static PlaybackPatterns {
    static PATTERNS: OnceLock<PlaybackPatterns> = OnceLock::new();
    PATTERNS.get_or_init(PlaybackPatterns::new)
}

struct PlaybackPatterns {
    github_release: regex::Regex,
    youtube_id: regex::Regex,
    youtube_page: regex::Regex,
    bilibili_id: regex::Regex,
    bilili_playback: regex::Regex,
    youtu_be: regex::Regex,
    youtube_nocookie: regex::Regex,
    vimeo: regex::Regex,
    player_vimeo: regex::Regex,
    dailymotion: regex::Regex,
    dai_ly: regex::Regex,
    twitch: regex::Regex,
    clips_twitch: regex::Regex,
    tiktok: regex::Regex,
    instagram: regex::Regex,
    facebook: regex::Regex,
    nicovideo: regex::Regex,
    rutube: regex::Regex,
    loom: regex::Regex,
    ted: regex::Regex,
}

impl PlaybackPatterns {
    fn new() -> Self {
        Self {
            github_release: regex::Regex::new(
                r"^/[^/]+/[^/]+/releases/(?:download/[^/]+|latest/download)/[^/]+$",
            )
            .expect("static pattern"),
            youtube_id: regex::Regex::new(r"^[\w-]+$").expect("static pattern"),
            youtube_page: regex::Regex::new(r"^/(?:shorts|live|embed|v)/[\w-]+/?$")
                .expect("static pattern"),
            bilibili_id: regex::Regex::new(r"^(?:BV\w+)$|^\d+$").expect("static pattern"),
            bilili_playback: regex::Regex::new(
                r"^/(?:video/(?:BV\w+|av\d+)|bangumi/play/(?:ep|ss)\d+)/?$",
            )
            .expect("static pattern"),
            youtu_be: regex::Regex::new(r"^/[\w-]+/?$").expect("static pattern"),
            youtube_nocookie: regex::Regex::new(r"^/embed/[\w-]+/?$").expect("static pattern"),
            vimeo: regex::Regex::new(
                r"^/(?:\d+(?:/[a-f\d]+)?|channels/[\w-]+/\d+|groups/[\w-]+/videos/\d+|showcase/\d+/video/\d+)/?$",
            )
            .expect("static pattern"),
            player_vimeo: regex::Regex::new(r"^/video/\d+/?$").expect("static pattern"),
            dailymotion: regex::Regex::new(r"^/(?:embed/)?video/[\w-]+/?$")
                .expect("static pattern"),
            dai_ly: regex::Regex::new(r"^/[a-z\d]+/?$").expect("static pattern"),
            twitch: regex::Regex::new(r"^/(?:videos/\d+|\w+/clip/[\w-]+)/?$")
                .expect("static pattern"),
            clips_twitch: regex::Regex::new(r"^/[\w-]+/?$").expect("static pattern"),
            tiktok: regex::Regex::new(r"^/@[^/]+/video/\d+/?$").expect("static pattern"),
            instagram: regex::Regex::new(r"^/reel/[\w-]+/?$").expect("static pattern"),
            facebook: regex::Regex::new(r"^/(?:reel/\d+|[^/]+/videos/\d+)/?$")
                .expect("static pattern"),
            nicovideo: regex::Regex::new(r"^/watch/(?:sm|so|nm)?\d+/?$").expect("static pattern"),
            rutube: regex::Regex::new(r"^/video/[a-f\d]{32}/?$").expect("static pattern"),
            loom: regex::Regex::new(r"^/(?:share|embed)/[a-f\d]{32}/?$").expect("static pattern"),
            ted: regex::Regex::new(r"^/talks/[\w-]+/?$").expect("static pattern"),
        }
    }
}

/// `classifyMediaUrl`. Only positive playback routes are automatic: a media
/// site's other pages can be ordinary HTML.
pub fn classify_media_url(value: &str) -> MediaUrlKind {
    let Some(url) = http_url(value) else {
        return MediaUrlKind::Unknown;
    };
    let host = host_of(&url);
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let pathname = url.path();
    let Some(pathname) = decode_uri_component(pathname) else {
        return MediaUrlKind::Unknown;
    };
    let patterns = regexes();

    if is_video_file_path(&pathname)
        || download_extensions().contains(extract_extension(&pathname).as_str())
        || (host == "github.com" && patterns.github_release.is_match(&pathname))
        || ((host == "googlevideo.com" || host.ends_with(".googlevideo.com"))
            && pathname == "/videoplayback")
    {
        return MediaUrlKind::DirectFile;
    }

    if matches!(
        host.as_str(),
        "youtube.com" | "m.youtube.com" | "music.youtube.com"
    ) {
        let video_id = url
            .query_pairs()
            .find(|(key, _)| key == "v")
            .map(|(_, value)| value.to_string())
            .unwrap_or_default();
        let watch = pathname == "/watch" && patterns.youtube_id.is_match(&video_id);
        return if watch || patterns.youtube_page.is_match(&pathname) {
            MediaUrlKind::VideoPage
        } else {
            MediaUrlKind::Unknown
        };
    }
    if host == "player.bilibili.com" && pathname == "/player.html" {
        let matches = url.query_pairs().any(|(key, value)| match key.as_ref() {
            "bvid" => patterns.bilibili_id.is_match(&value),
            "aid" => value.chars().all(|c| c.is_ascii_digit()) && !value.is_empty(),
            _ => false,
        });
        return if matches {
            MediaUrlKind::VideoPage
        } else {
            MediaUrlKind::Unknown
        };
    }
    if host == "facebook.com"
        && (pathname == "/watch" || pathname == "/watch/")
        && url.query_pairs().any(|(key, value)| {
            key == "v" && !value.is_empty() && value.chars().all(|c| c.is_ascii_digit())
        })
    {
        return MediaUrlKind::VideoPage;
    }

    let playback = match host.as_str() {
        "youtu.be" => Some(&patterns.youtu_be),
        "youtube-nocookie.com" => Some(&patterns.youtube_nocookie),
        "bilibili.com" | "m.bilibili.com" => Some(&patterns.bilili_playback),
        "vimeo.com" => Some(&patterns.vimeo),
        "player.vimeo.com" => Some(&patterns.player_vimeo),
        "dailymotion.com" => Some(&patterns.dailymotion),
        "dai.ly" => Some(&patterns.dai_ly),
        "twitch.tv" => Some(&patterns.twitch),
        "clips.twitch.tv" => Some(&patterns.clips_twitch),
        "tiktok.com" => Some(&patterns.tiktok),
        "instagram.com" => Some(&patterns.instagram),
        "facebook.com" => Some(&patterns.facebook),
        "nicovideo.jp" => Some(&patterns.nicovideo),
        "rutube.ru" => Some(&patterns.rutube),
        "loom.com" => Some(&patterns.loom),
        "ted.com" => Some(&patterns.ted),
        _ => None,
    };
    match playback {
        Some(pattern) if pattern.is_match(&pathname) => MediaUrlKind::VideoPage,
        _ => MediaUrlKind::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_follow_javascript_rules() {
        assert_eq!(extract_extension("clip.MP4"), ".mp4");
        assert_eq!(extract_extension("dir.mp4/file"), "");
        assert_eq!(extract_extension(".bashrc"), "");
        assert_eq!(extract_extension("a/b/c.tar.gz"), ".gz");
        assert_eq!(extract_extension("dir.mp4\\file"), "");
        assert_eq!(extract_extension("trailing."), ".");
        assert_eq!(extract_extension("no-extension"), "");
    }

    #[test]
    fn video_files_are_recognised_by_extension() {
        assert!(is_video_file_path("/tmp/film.mkv"));
        assert!(!is_video_file_path("/tmp/film.mkv.txt"));
        assert!(!is_video_file_path("/tmp/dir.mp4/file"));
    }

    #[test]
    fn youtube_watch_pages_are_video_pages() {
        assert_eq!(
            classify_media_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            MediaUrlKind::VideoPage
        );
        assert_eq!(
            classify_media_url("https://youtube.com/watch?v=dQw4w9WgXcQ&t=10s"),
            MediaUrlKind::VideoPage
        );
        assert_eq!(
            classify_media_url("https://m.youtube.com/shorts/abc123"),
            MediaUrlKind::VideoPage
        );
        assert_eq!(
            classify_media_url("https://youtu.be/dQw4w9WgXcQ"),
            MediaUrlKind::VideoPage
        );
    }

    #[test]
    fn youtube_pages_without_a_video_are_unknown() {
        assert_eq!(
            classify_media_url("https://www.youtube.com/watch?v="),
            MediaUrlKind::Unknown
        );
        assert_eq!(
            classify_media_url("https://www.youtube.com/feed/subscriptions"),
            MediaUrlKind::Unknown
        );
        assert_eq!(
            classify_media_url("https://www.youtube.com/results?search_query=rust"),
            MediaUrlKind::Unknown
        );
    }

    #[test]
    fn direct_files_win_over_site_matching() {
        assert_eq!(
            classify_media_url("https://example.com/files/report.pdf"),
            MediaUrlKind::DirectFile
        );
        assert_eq!(
            classify_media_url("https://www.youtube.com/watch.mp4"),
            MediaUrlKind::DirectFile
        );
        assert_eq!(
            classify_media_url("https://github.com/owner/repo/releases/download/v1/tool.tar.gz"),
            MediaUrlKind::DirectFile
        );
        assert_eq!(
            classify_media_url("https://rr1.googlevideo.com/videoplayback?id=1"),
            MediaUrlKind::DirectFile
        );
    }

    #[test]
    fn percent_encoded_paths_still_classify() {
        assert_eq!(
            classify_media_url("https://example.com/files/a%20b.mp4"),
            MediaUrlKind::DirectFile
        );
        assert_eq!(
            classify_media_url("https://example.com/files/a%2Fb.mp4"),
            MediaUrlKind::DirectFile
        );
        assert_eq!(
            classify_media_url("https://example.com/%zz/a.mp4"),
            MediaUrlKind::Unknown
        );
    }

    #[test]
    fn credentials_and_other_schemes_are_never_media() {
        assert_eq!(
            classify_media_url("https://user:pass@youtube.com/watch?v=abc"),
            MediaUrlKind::Unknown
        );
        assert_eq!(
            classify_media_url("ftp://youtube.com/watch?v=abc"),
            MediaUrlKind::Unknown
        );
        assert_eq!(
            classify_media_url("magnet:?xt=urn:btih:abc"),
            MediaUrlKind::Unknown
        );
        assert_eq!(classify_media_url("not a url"), MediaUrlKind::Unknown);
    }

    #[test]
    fn media_sites_and_youtube_are_recognised() {
        assert!(is_media_site_url("https://youtube.com/watch?v=1"));
        assert!(is_media_site_url("https://www.bilibili.com/video/BV1x"));
        assert!(!is_media_site_url("https://notyoutube.com/watch?v=1"));
        assert!(is_youtube_url("https://music.youtube.com/watch?v=1"));
        assert!(!is_youtube_url("https://example.com/"));
    }
}
