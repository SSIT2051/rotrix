//! Legacy Motrix profile import: source authorisation, profile probing, aria2
//! session parsing and item classification.
//!
//! Port of `src/core/legacy-import/session-parser.ts` and
//! `src/core/legacy-import/source-scanner.ts`. Credential values never leave
//! the parser; only option *names* enter an item.

use crate::torrent::{decode, BValue};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const MAX_LEGACY_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_LEGACY_ITEMS: usize = 10_000;
const MAX_LINE: usize = 16_384;

const OPTIONS: [&str; 29] = [
    "gid",
    "dir",
    "out",
    "select-file",
    "pause",
    "continue",
    "max-connection-per-server",
    "split",
    "min-split-size",
    "max-download-limit",
    "max-upload-limit",
    "bt-seed-unverified",
    "seed-time",
    "seed-ratio",
    "bt-save-metadata",
    "bt-metadata-only",
    "check-integrity",
    "allow-overwrite",
    "auto-file-renaming",
    "file-allocation",
    "pause-metadata",
    "follow-torrent",
    "follow-metalink",
    "enable-peer-exchange",
    "bt-enable-lpd",
    "bt-force-encryption",
    "bt-load-saved-metadata",
    "bt-tracker",
    "index-out",
];

const REQUEST_OPTIONS: [&str; 5] = [
    "referer",
    "http-user",
    "http-passwd",
    "user-agent",
    "no-netrc",
];

const PROXY_OPTIONS: [&str; 10] = [
    "all-proxy",
    "all-proxy-user",
    "all-proxy-passwd",
    "http-proxy",
    "http-proxy-user",
    "http-proxy-passwd",
    "https-proxy",
    "https-proxy-user",
    "https-proxy-passwd",
    "no-proxy",
];

/// Options a legacy profile carries that the port cannot reproduce in place.
const UNSUPPORTED_OPTIONS: [&str; 6] = [
    "bt-metadata-only",
    "pause-metadata",
    "follow-torrent",
    "follow-metalink",
    "index-out",
    "select-file",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LegacyReason {
    FreshDownloadRequired,
    VerificationRequired,
    MetadataRequired,
    SelectionRequired,
    RequestSettingsRequired,
    MirrorsUnsupported,
    UnsupportedOptions,
    InvalidRecord,
    UnsafePath,
    AlreadyImported,
    DeletedImport,
    PathConflict,
    ChangedSource,
    NotSelected,
    Stopped,
    CommitFailed,
}

impl LegacyReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::FreshDownloadRequired => "fresh-download-required",
            Self::VerificationRequired => "verification-required",
            Self::MetadataRequired => "metadata-required",
            Self::SelectionRequired => "selection-required",
            Self::RequestSettingsRequired => "request-settings-required",
            Self::MirrorsUnsupported => "mirrors-unsupported",
            Self::UnsupportedOptions => "unsupported-options",
            Self::InvalidRecord => "invalid-record",
            Self::UnsafePath => "unsafe-path",
            Self::AlreadyImported => "already-imported",
            Self::DeletedImport => "deleted-import",
            Self::PathConflict => "path-conflict",
            Self::ChangedSource => "changed-source",
            Self::NotSelected => "not-selected",
            Self::Stopped => "stopped",
            Self::CommitFailed => "commit-failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LegacyKind {
    Http,
    Bt,
    Magnet,
    Unknown,
}

impl LegacyKind {
    pub fn from_uri(uri: &str) -> Self {
        let lowered = uri.trim().to_ascii_lowercase();
        if lowered.starts_with("magnet:") {
            Self::Magnet
        } else if lowered.starts_with("http://")
            || lowered.starts_with("https://")
            || lowered.starts_with("ftp://")
        {
            Self::Http
        } else if lowered.starts_with("torrent://") || lowered.ends_with(".torrent") {
            Self::Bt
        } else {
            Self::Unknown
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LegacyItem {
    #[serde(rename = "itemId")]
    pub item_id: String,
    pub name: String,
    #[serde(rename = "saveDir")]
    pub save_dir: Option<String>,
    #[serde(rename = "type")]
    pub kind: LegacyKind,
    pub selectable: bool,
    pub reason: &'static str,
    #[serde(rename = "requestOptions", skip_serializing_if = "Option::is_none")]
    pub request_options: Option<Vec<String>>,
    #[serde(rename = "ignoredOptions", skip_serializing_if = "Option::is_none")]
    pub ignored_options: Option<Vec<String>>,
    #[serde(rename = "unsupportedOptions", skip_serializing_if = "Option::is_none")]
    pub unsupported_options: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct LegacyEntry {
    pub gid: String,
    pub uris: Vec<String>,
    pub options: BTreeMap<String, Vec<String>>,
}

impl LegacyEntry {
    pub fn option(&self, key: &str) -> Option<&str> {
        self.options
            .get(key)
            .and_then(|values| values.last())
            .map(String::as_str)
    }
}

#[derive(Debug, Clone)]
pub struct LegacySource {
    pub root: PathBuf,
    pub identity: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyError {
    InvalidSource,
    UnsafeSource,
    ChangedSource,
    TooManySources,
    MetadataMismatch,
    Failed,
}

impl LegacyError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidSource => "invalidSource",
            Self::UnsafeSource => "unsafeSource",
            Self::ChangedSource => "changedSource",
            Self::TooManySources => "tooManySources",
            Self::MetadataMismatch => "metadataMismatch",
            Self::Failed => "failed",
        }
    }
}

fn file_identity(metadata: &std::fs::Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}", metadata.dev(), metadata.ino())
    }
    #[cfg(not(unix))]
    {
        format!("{}", metadata.len())
    }
}

pub fn authorize_source(selected: &Path) -> Result<LegacySource, LegacyError> {
    let root = std::fs::canonicalize(selected).map_err(|_| LegacyError::InvalidSource)?;
    let metadata = std::fs::symlink_metadata(&root).map_err(|_| LegacyError::InvalidSource)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(LegacyError::InvalidSource);
    }
    Ok(LegacySource {
        identity: file_identity(&metadata),
        root,
    })
}

fn single_link_file(path: &Path) -> Result<std::fs::Metadata, LegacyError> {
    let metadata = std::fs::symlink_metadata(path).map_err(|_| LegacyError::InvalidSource)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > MAX_LEGACY_BYTES
    {
        return Err(LegacyError::UnsafeSource);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(LegacyError::UnsafeSource);
        }
    }
    Ok(metadata)
}

/// A legacy profile is exactly `user.json`, `system.json` and
/// `download.session` next to each other.
pub fn probe_source(source: &LegacySource) -> Result<(), LegacyError> {
    let root = std::fs::symlink_metadata(&source.root).map_err(|_| LegacyError::InvalidSource)?;
    if !root.is_dir() || root.file_type().is_symlink() || file_identity(&root) != source.identity {
        return Err(LegacyError::ChangedSource);
    }
    for name in ["user.json", "system.json", "download.session"] {
        single_link_file(&source.root.join(name))?;
    }
    Ok(())
}

fn read_profile_file(source: &LegacySource, relative: &str) -> Result<Vec<u8>, LegacyError> {
    let parts: Vec<&str> = relative.split(['/', '\\']).collect();
    if relative.starts_with('/')
        || parts
            .iter()
            .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err(LegacyError::UnsafeSource);
    }
    let root = std::fs::symlink_metadata(&source.root).map_err(|_| LegacyError::InvalidSource)?;
    if !root.is_dir() || file_identity(&root) != source.identity {
        return Err(LegacyError::ChangedSource);
    }
    let path = source.root.join(parts.join("/"));
    single_link_file(&path)?;
    std::fs::read(&path).map_err(|_| LegacyError::Failed)
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn safe_option_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn valid_request_text(value: &str) -> bool {
    value.len() <= MAX_LINE && !value.chars().any(|c| (c as u32) < 32 || c == '\u{7f}')
}

/// aria2 session files are a bencoded map of gid to a list of directives and
/// `key=value` options.
pub fn parse_session(bytes: &[u8]) -> Result<Vec<LegacyEntry>, LegacyError> {
    let decoded = decode(bytes).map_err(|_| LegacyError::MetadataMismatch)?;
    let BValue::Dict(entries) = decoded else {
        return Err(LegacyError::MetadataMismatch);
    };
    let mut out = Vec::new();
    for (gid, value) in entries {
        let BValue::List(directives) = value else {
            return Err(LegacyError::MetadataMismatch);
        };
        let mut uris = Vec::new();
        let mut options: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for directive in directives {
            let Some(text) = directive.as_str() else {
                return Err(LegacyError::MetadataMismatch);
            };
            match text.split_once('=') {
                Some((key, value)) if !key.is_empty() && safe_option_name(key) => {
                    options
                        .entry(key.to_string())
                        .or_default()
                        .push(value.to_string());
                }
                _ => uris.push(text),
            }
        }
        out.push(LegacyEntry { gid, uris, options });
        if out.len() > MAX_LEGACY_ITEMS {
            return Err(LegacyError::MetadataMismatch);
        }
    }
    Ok(out)
}

fn safe_directory(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 4096
        && !value.contains('\0')
        && !value.split('/').any(|part| part == "..")
}

fn safe_output(value: &str) -> bool {
    safe_directory(value) && !value.contains('\\')
}

fn request_option_names(entry: &LegacyEntry, kind: LegacyKind) -> (Vec<String>, Vec<String>) {
    let mut request = Vec::new();
    let mut ignored = Vec::new();
    for (key, values) in &entry.options {
        if !OPTIONS.contains(&key.as_str())
            && !REQUEST_OPTIONS.contains(&key.as_str())
            && !PROXY_OPTIONS.contains(&key.as_str())
            && !(key == "header")
        {
            ignored.push(key.clone());
        }
        if !REQUEST_OPTIONS.contains(&key.as_str()) {
            continue;
        }
        let Some(value) = values.last() else {
            continue;
        };
        if kind != LegacyKind::Http {
            if !value.is_empty() {
                ignored.push(key.clone());
            }
            continue;
        }
        if key == "no-netrc" {
            if value != "true" {
                ignored.push(key.clone());
            }
            continue;
        }
        if !valid_request_text(value)
            || (key == "referer" && value == "*")
            || (key == "http-user" && value.contains(':'))
        {
            ignored.push(key.clone());
            continue;
        }
        request.push(key.clone());
    }
    request.sort();
    ignored.sort();
    ignored.dedup();
    (request, ignored)
}

#[derive(Debug, Clone)]
pub struct LegacyScanItem {
    pub item: LegacyItem,
    pub uris: Vec<String>,
    pub save_dir: Option<String>,
    pub selected_files: Vec<i64>,
    pub selection_known: bool,
    pub session_digest: String,
}

#[derive(Debug, Clone)]
pub struct LegacyScan {
    pub items: Vec<LegacyScanItem>,
    pub digest: String,
    pub running: bool,
}

fn read_json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

pub fn scan(source: &LegacySource) -> Result<LegacyScan, LegacyError> {
    probe_source(source)?;
    let system = read_json(&read_profile_file(source, "system.json")?);
    let user = read_json(&read_profile_file(source, "user.json")?);
    let session_bytes = read_profile_file(source, "download.session")?;
    let session_digest = digest(&session_bytes);
    let entries = parse_session(&session_bytes)?;
    let running = entries
        .iter()
        .any(|entry| entry.option("pause") == Some("false"));
    let mut items = Vec::new();
    for entry in entries {
        let Some(uri) = entry.uris.first() else {
            continue;
        };
        let kind = LegacyKind::from_uri(uri);
        let save_dir = entry
            .option("dir")
            .map(str::to_string)
            .filter(|dir| safe_directory(dir));
        let name = entry
            .option("out")
            .map(str::to_string)
            .or_else(|| {
                uri.rsplit('/')
                    .next()
                    .filter(|segment| !segment.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| entry.gid.clone());
        let (request_options, ignored_options) = request_option_names(&entry, kind);
        let unsupported: Vec<String> = UNSUPPORTED_OPTIONS
            .iter()
            .filter(|key| entry.options.contains_key(**key))
            .map(|key| key.to_string())
            .collect();
        let selected_files: Vec<i64> = entry
            .options
            .get("select-file")
            .and_then(|values| values.last())
            .map(|value| parse_selection(value))
            .unwrap_or_default();
        let (selectable, reason) = if kind == LegacyKind::Unknown {
            (false, LegacyReason::InvalidRecord)
        } else if entry
            .option("out")
            .map(|out| !safe_output(out))
            .unwrap_or(false)
            || entry
                .option("dir")
                .map(|dir| !safe_directory(dir))
                .unwrap_or(false)
        {
            (false, LegacyReason::UnsafePath)
        } else if matches!(kind, LegacyKind::Bt | LegacyKind::Magnet) {
            (false, LegacyReason::MetadataRequired)
        } else if !unsupported.is_empty() {
            (false, LegacyReason::UnsupportedOptions)
        } else if !request_options.is_empty() {
            (true, LegacyReason::RequestSettingsRequired)
        } else {
            (true, LegacyReason::FreshDownloadRequired)
        };
        let item = LegacyItem {
            item_id: entry.gid.clone(),
            name,
            save_dir: save_dir.clone(),
            kind,
            selectable,
            reason: reason.code(),
            request_options: (!request_options.is_empty()).then_some(request_options),
            ignored_options: (!ignored_options.is_empty()).then_some(ignored_options),
            unsupported_options: (!unsupported.is_empty()).then_some(unsupported),
        };
        items.push(LegacyScanItem {
            item,
            uris: entry.uris.clone(),
            save_dir,
            selected_files,
            selection_known: entry.options.contains_key("select-file"),
            session_digest: session_digest.clone(),
        });
    }
    let overall = digest(
        format!(
            "{}|{}|{}",
            session_digest,
            system.as_object().map(|map| map.len()).unwrap_or(0),
            user.as_object().map(|map| map.len()).unwrap_or(0)
        )
        .as_bytes(),
    );
    Ok(LegacyScan {
        items,
        digest: overall,
        running,
    })
}

/// `select-file` is aria2's 1-based list/index expression; convert to the
/// 0-based indices the renderer stores.
pub fn parse_selection(value: &str) -> Vec<i64> {
    let mut selected = BTreeSet::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        match part.split_once('-') {
            Some((start, end)) => {
                let (Ok(start), Ok(end)) = (start.parse::<i64>(), end.parse::<i64>()) else {
                    continue;
                };
                if start <= end && end - start < 10_000 {
                    for index in start..=end {
                        if index > 0 {
                            selected.insert(index - 1);
                        }
                    }
                }
            }
            None => {
                if let Ok(index) = part.parse::<i64>() {
                    if index > 0 {
                        selected.insert(index - 1);
                    }
                }
            }
        }
    }
    selected.into_iter().take(MAX_LEGACY_ITEMS).collect()
}

/// Candidate roots that look like a legacy Motrix profile, newest first.
pub fn discover_sources() -> Vec<Value> {
    let mut candidates = Vec::new();
    let mut push = |label: &str, path: PathBuf| {
        if path.join("download.session").is_file() {
            candidates.push(json!({
                "name": label,
                "dataPath": path.to_string_lossy(),
            }));
        }
    };
    if let Some(home) = dirs::home_dir() {
        push("Motrix", home.join(".config/Motrix"));
        push("Motrix", home.join("Library/Application Support/Motrix"));
        push("Motrix", home.join("AppData/Roaming/Motrix"));
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir() -> PathBuf {
        let path = std::env::temp_dir().join(format!("rotrix-legacy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[allow(dead_code)]
    fn profile(dir: &Path, session: &str) -> LegacySource {
        std::fs::write(dir.join("user.json"), b"{}").unwrap();
        std::fs::write(dir.join("system.json"), b"{\"dir\":\"/data\"}").unwrap();
        std::fs::write(dir.join("download.session"), session.as_bytes()).unwrap();
        authorize_source(dir).unwrap()
    }

    fn encode_session(entries: &[(&str, Vec<&str>)]) -> Vec<u8> {
        use crate::torrent::{encode, BValue};
        let mut map = BTreeMap::new();
        for (gid, directives) in entries {
            map.insert(
                gid.to_string(),
                BValue::List(
                    directives
                        .iter()
                        .map(|directive| BValue::Bytes(directive.as_bytes().to_vec()))
                        .collect(),
                ),
            );
        }
        encode(&BValue::Dict(map))
    }

    #[test]
    fn session_parsing_splits_uris_from_options() {
        let session = encode_session(&[(
            "0a1b2c3d4e5f607",
            vec!["http://x/a", "gid=0a1b2c3d4e5f607", "dir=/data"],
        )]);
        let entries = parse_session(&session).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].gid, "0a1b2c3d4e5f607");
        assert_eq!(entries[0].uris, vec!["http://x/a".to_string()]);
        assert_eq!(entries[0].option("dir"), Some("/data"));
    }

    fn profile_with(dir: &Path, entries: &[(&str, Vec<&str>)]) -> LegacySource {
        std::fs::write(dir.join("user.json"), b"{}").unwrap();
        std::fs::write(dir.join("system.json"), b"{\"dir\":\"/data\"}").unwrap();
        std::fs::write(dir.join("download.session"), encode_session(entries)).unwrap();
        authorize_source(dir).unwrap()
    }

    #[test]
    fn scan_classifies_http_bt_and_unknown_items() {
        let dir = tempdir();
        let source = profile_with(
            &dir,
            &[
                ("0a1b2c3d4e5f600", vec!["http://x/file1.zip", "dir=/data"]),
                ("0a1b2c3d4e5f601", vec!["magnet:?xt=urn:btih:abcdef"]),
                ("0a1b2c3d4e5f602", vec!["file:///a"]),
            ],
        );
        let scan = scan(&source).unwrap();
        assert_eq!(scan.items.len(), 3);
        assert_eq!(scan.items[0].item.kind, LegacyKind::Http);
        assert_eq!(scan.items[0].item.reason, "fresh-download-required");
        assert!(scan.items[0].item.selectable);
        assert_eq!(scan.items[1].item.kind, LegacyKind::Magnet);
        assert_eq!(scan.items[1].item.reason, "metadata-required");
        assert_eq!(scan.items[2].item.kind, LegacyKind::Unknown);
        assert_eq!(scan.items[2].item.reason, "invalid-record");
    }

    #[test]
    fn request_options_are_reported_by_name_only() {
        let dir = tempdir();
        let source = profile_with(
            &dir,
            &[(
                "0a1b2c3d4e5f600",
                vec!["http://x/file.zip", "referer=*", "http-user=bob"],
            )],
        );
        let scan = scan(&source).unwrap();
        let item = &scan.items[0].item;
        assert_eq!(item.reason, "request-settings-required");
        assert_eq!(
            item.request_options.as_deref(),
            Some(&["http-user".to_string()][..])
        );
        let serialized = serde_json::to_string(item).unwrap();
        assert!(!serialized.contains("bob"));
    }

    #[test]
    fn unsafe_output_paths_are_not_selectable() {
        let dir = tempdir();
        let source = profile_with(
            &dir,
            &[("0a1b2c3d4e5f600", vec!["http://x/file.zip", "out=../evil"])],
        );
        let scan = scan(&source).unwrap();
        assert!(!scan.items[0].item.selectable);
        assert_eq!(scan.items[0].item.reason, "unsafe-path");
    }

    #[test]
    fn unsupported_options_block_import() {
        let dir = tempdir();
        let source = profile_with(
            &dir,
            &[(
                "0a1b2c3d4e5f600",
                vec!["http://x/file.zip", "follow-torrent=true"],
            )],
        );
        let scan = scan(&source).unwrap();
        assert_eq!(scan.items[0].item.reason, "unsupported-options");
        assert_eq!(
            scan.items[0].item.unsupported_options.as_deref(),
            Some(&["follow-torrent".to_string()][..])
        );
    }

    #[test]
    fn probing_rejects_missing_profile_files() {
        let dir = tempdir();
        std::fs::write(dir.join("user.json"), b"{}").unwrap();
        let source = authorize_source(&dir).unwrap();
        assert_eq!(
            probe_source(&source).unwrap_err(),
            LegacyError::InvalidSource
        );
    }

    #[test]
    fn selection_expressions_become_zero_based_indices() {
        assert_eq!(parse_selection("1,3-5"), vec![0, 2, 3, 4]);
        assert_eq!(parse_selection("2"), vec![1]);
        assert!(parse_selection("a-b").is_empty());
    }
}
