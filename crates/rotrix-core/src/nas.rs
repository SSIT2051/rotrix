//! NAS package settings: port of `src/shared/schemas/nas-settings.ts` and
//! `src/server/platform/nas/settings-store.ts`.
//!
//! Desktop Rotrix reports the package channels as unavailable, exactly like
//! Motrix does outside the Synology/fnOS packages.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NasPackageSettings {
    pub roots: Vec<String>,
    #[serde(rename = "clientPort")]
    pub client_port: u16,
    #[serde(rename = "extensionUrl")]
    pub extension_url: String,
    #[serde(rename = "operatorUrl")]
    pub operator_url: String,
    #[serde(rename = "allowHttp")]
    pub allow_http: bool,
}

impl Default for NasPackageSettings {
    fn default() -> Self {
        Self {
            roots: vec!["/volume1/downloads".into()],
            client_port: 16800,
            extension_url: String::new(),
            operator_url: String::new(),
            allow_http: false,
        }
    }
}

impl NasPackageSettings {
    /// Canonical form used for the revision digest and for comparison.
    pub fn canonical(&self) -> String {
        serde_json::to_string(&json!({
            "roots": self.roots,
            "clientPort": self.client_port,
            "extensionUrl": self.extension_url,
            "operatorUrl": self.operator_url,
            "allowHttp": self.allow_http,
        }))
        .unwrap_or_default()
    }

    pub fn revision(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.canonical().as_bytes());
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub fn validate(&self) -> Result<(), NasError> {
        if self.roots.is_empty() || self.roots.len() > 64 {
            return Err(NasError::Invalid);
        }
        let mut seen: Vec<&String> = Vec::new();
        for root in &self.roots {
            if !valid_root(root) {
                return Err(NasError::Invalid);
            }
            if seen.contains(&root) {
                return Err(NasError::Invalid);
            }
            seen.push(root);
        }
        if !(1024..=65535).contains(&self.client_port) {
            return Err(NasError::Invalid);
        }
        if self.extension_url.len() > 2048 || self.operator_url.len() > 2048 {
            return Err(NasError::Invalid);
        }
        if !self.extension_url.is_empty() || !self.operator_url.is_empty() {
            validate_connections(self)?;
        }
        Ok(())
    }
}

fn valid_root(root: &str) -> bool {
    if root.is_empty() || root.len() > 4096 || !root.starts_with('/') || root.contains(':') {
        return false;
    }
    if root.chars().any(char::is_control) {
        return false;
    }
    root.split('/')
        .skip(1)
        .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn validate_connections(settings: &NasPackageSettings) -> Result<(), NasError> {
    if settings.operator_url.is_empty() != settings.extension_url.is_empty() {
        return Err(NasError::Invalid);
    }
    let operator = url_parts(&settings.operator_url).ok_or(NasError::Invalid)?;
    if !matches!(operator.scheme.as_str(), "http" | "https")
        || !operator.userinfo.is_empty()
        || !operator.query.is_empty()
        || !operator.fragment.is_empty()
        || operator.path.trim_end_matches('/') != "/motrix"
    {
        return Err(NasError::Invalid);
    }
    if operator.scheme == "http" && !settings.allow_http {
        return Err(NasError::Invalid);
    }
    let extension = url_parts(&settings.extension_url).ok_or(NasError::Invalid)?;
    if !matches!(extension.scheme.as_str(), "ws" | "wss")
        || !extension.userinfo.is_empty()
        || extension.path != "/motrix/bridge"
    {
        return Err(NasError::Invalid);
    }
    Ok(())
}

struct UrlParts {
    scheme: String,
    userinfo: String,
    path: String,
    query: String,
    fragment: String,
}

fn url_parts(raw: &str) -> Option<UrlParts> {
    let (scheme, rest) = raw.split_once("://")?;
    let (without_fragment, fragment) = match rest.split_once('#') {
        Some((head, tail)) => (head, tail.to_string()),
        None => (rest, String::new()),
    };
    let (without_query, query) = match without_fragment.split_once('?') {
        Some((head, tail)) => (head, tail.to_string()),
        None => (without_fragment, String::new()),
    };
    let (authority, path) = match without_query.split_once('/') {
        Some((head, tail)) => (head, format!("/{tail}")),
        None => (without_query, String::new()),
    };
    let (userinfo, _host) = match authority.rsplit_once('@') {
        Some((head, tail)) => (head.to_string(), tail.to_string()),
        None => (String::new(), authority.to_string()),
    };
    if scheme.is_empty() || authority.is_empty() {
        return None;
    }
    Some(UrlParts {
        scheme: scheme.to_lowercase(),
        userinfo,
        path,
        query,
        fragment,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NasError {
    Invalid,
    FolderUnavailable,
    PermissionDenied,
    Unavailable,
    Conflict,
}

impl NasError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::FolderUnavailable => "folderUnavailable",
            Self::PermissionDenied => "permissionDenied",
            Self::Unavailable => "unavailable",
            Self::Conflict => "conflict",
        }
    }

    pub fn result(self) -> Value {
        json!({ "ok": false, "error": { "code": self.code() } })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NasState {
    pub platform: String,
    pub settings: NasPackageSettings,
}

pub struct NasSettingsStore {
    path: PathBuf,
    platform: Option<String>,
    state: Option<NasState>,
}

impl NasSettingsStore {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("nas-settings.json");
        let state = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<NasState>(&raw).ok());
        Self {
            path,
            platform: detect_platform(),
            state,
        }
    }

    pub fn platform(&self) -> Option<&str> {
        self.platform.as_deref()
    }

    pub fn available(&self) -> bool {
        self.platform.is_some()
    }

    fn active(&self) -> NasPackageSettings {
        self.state
            .as_ref()
            .map(|state| state.settings.clone())
            .unwrap_or_default()
    }

    pub fn view(&self) -> Result<Value, NasError> {
        let Some(platform) = &self.platform else {
            return Err(NasError::Unavailable);
        };
        let active = self.active();
        let settings = active.clone();
        Ok(json!({
            "platform": platform,
            "revision": active.revision(),
            "settings": serde_json::to_value(&settings).unwrap_or(Value::Null),
            "active": serde_json::to_value(&active).unwrap_or(Value::Null),
            "restartRequired": self
                .state
                .as_ref()
                .map(|state| state.settings != active)
                .unwrap_or(false),
        }))
    }

    /// Saves only when the caller's revision still matches the stored one.
    pub fn save(&mut self, request: &Value) -> Value {
        let Some(platform) = self.platform.clone() else {
            return NasError::Unavailable.result();
        };
        let Some(revision) = request.get("revision").and_then(Value::as_str) else {
            return NasError::Invalid.result();
        };
        if revision.len() != 64 || !revision.chars().all(|c| c.is_ascii_hexdigit()) {
            return NasError::Invalid.result();
        }
        let Some(raw) = request.get("settings") else {
            return NasError::Invalid.result();
        };
        let Ok(settings) = serde_json::from_value::<NasPackageSettings>(raw.clone()) else {
            return NasError::Invalid.result();
        };
        if let Err(error) = settings.validate() {
            return error.result();
        }
        if revision != self.active().revision() {
            return NasError::Conflict.result();
        }
        for root in &settings.roots {
            let path = Path::new(root);
            if !path.exists() {
                return NasError::FolderUnavailable.result();
            }
            if !path.is_dir() {
                return NasError::FolderUnavailable.result();
            }
            if !readable_and_writable(path) {
                return NasError::PermissionDenied.result();
            }
        }
        self.state = Some(NasState { platform, settings });
        if self.persist().is_err() {
            return NasError::PermissionDenied.result();
        }
        match self.view() {
            Ok(view) => json!({ "ok": true, "value": view }),
            Err(error) => error.result(),
        }
    }

    fn persist(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let raw = serde_json::to_vec_pretty(&self.state).map_err(std::io::Error::other)?;
        let temporary = self.path.with_extension("json.tmp");
        std::fs::write(&temporary, raw)?;
        std::fs::rename(temporary, &self.path)
    }
}

fn readable_and_writable(path: &Path) -> bool {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(_) => return false,
    };
    if !metadata.is_dir() {
        return false;
    }
    let probe = path.join(".rotrix-nas-write-test");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// `ROTRIX_NAS_PLATFORM` mirrors the packaging host (DSM sets `synology`,
/// fnOS sets `fnos`); desktop builds leave it unset and stay unavailable.
fn detect_platform() -> Option<String> {
    let value = std::env::var("ROTRIX_NAS_PLATFORM").ok()?;
    match value.trim().to_lowercase().as_str() {
        "synology" => Some("synology".into()),
        "fnos" => Some("fnos".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir() -> PathBuf {
        let path = std::env::temp_dir().join(format!("rotrix-nas-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn store_with_platform(dir: &Path, platform: Option<&str>) -> NasSettingsStore {
        let mut store = NasSettingsStore::load(dir);
        store.platform = platform.map(str::to_string);
        store
    }

    #[test]
    fn desktop_reports_unavailable() {
        let dir = tempdir();
        let store = store_with_platform(&dir, None);
        assert_eq!(store.view().unwrap_err(), NasError::Unavailable);
        let mut store = store_with_platform(&dir, None);
        let result = store.save(&json!({ "revision": "0".repeat(64), "settings": {} }));
        assert_eq!(result["error"]["code"], json!("unavailable"));
    }

    #[test]
    fn revision_is_stable_and_matches_the_view() {
        let dir = tempdir();
        let store = store_with_platform(&dir, Some("synology"));
        let view = store.view().unwrap();
        let revision = view["revision"].as_str().unwrap().to_string();
        assert_eq!(revision.len(), 64);
        assert_eq!(revision, store.active().revision());
    }

    #[cfg(unix)]
    #[test]
    fn stale_revision_is_a_conflict() {
        let root = tempdir();
        let mut store = store_with_platform(&root, Some("fnos"));
        let settings = NasPackageSettings {
            roots: vec![root.to_string_lossy().to_string()],
            ..Default::default()
        };
        let result = store.save(&json!({
            "revision": "a".repeat(64),
            "settings": settings,
        }));
        assert_eq!(result["error"]["code"], json!("conflict"));
    }

    #[cfg(unix)]
    #[test]
    fn valid_save_round_trips_through_disk() {
        let dir = tempdir();
        let root = tempdir();
        let mut store = store_with_platform(&dir, Some("synology"));
        let revision = store.view().unwrap()["revision"]
            .as_str()
            .unwrap()
            .to_string();
        let settings = NasPackageSettings {
            roots: vec![root.to_string_lossy().to_string()],
            client_port: 17000,
            ..Default::default()
        };
        let result = store.save(&json!({ "revision": revision, "settings": settings }));
        assert_eq!(result["ok"], json!(true));
        assert_eq!(result["value"]["settings"]["clientPort"], json!(17000));
        let reloaded = NasSettingsStore::load(&dir);
        assert_eq!(reloaded.active().client_port, 17000);
    }

    #[test]
    fn missing_root_is_reported_as_folder_unavailable() {
        let dir = tempdir();
        let mut store = store_with_platform(&dir, Some("synology"));
        let revision = store.view().unwrap()["revision"]
            .as_str()
            .unwrap()
            .to_string();
        let settings = NasPackageSettings {
            roots: vec!["/definitely/not/here".into()],
            ..Default::default()
        };
        let result = store.save(&json!({ "revision": revision, "settings": settings }));
        assert_eq!(result["error"]["code"], json!("folderUnavailable"));
    }

    #[test]
    fn invalid_roots_and_ports_are_rejected() {
        let settings = NasPackageSettings {
            roots: vec!["relative/path".into()],
            ..Default::default()
        };
        assert_eq!(settings.validate().unwrap_err(), NasError::Invalid);
        let settings = NasPackageSettings {
            roots: vec!["/data".into(), "/data".into()],
            ..Default::default()
        };
        assert_eq!(settings.validate().unwrap_err(), NasError::Invalid);
        let settings = NasPackageSettings {
            roots: vec!["/data".into()],
            client_port: 80,
            ..Default::default()
        };
        assert_eq!(settings.validate().unwrap_err(), NasError::Invalid);
    }

    #[test]
    fn insecure_operator_http_needs_consent() {
        let settings = NasPackageSettings {
            roots: vec!["/data".into()],
            operator_url: "http://dsm.local/motrix".into(),
            extension_url: "ws://dsm.local/motrix/bridge".into(),
            ..Default::default()
        };
        assert_eq!(settings.validate().unwrap_err(), NasError::Invalid);
        let settings = NasPackageSettings {
            allow_http: true,
            ..settings
        };
        assert!(settings.validate().is_ok());
    }
}
