//! Settings model and persistence, ported from Motrix `src/shared/schemas/*`
//! (`engine-settings.ts`, `app-settings.ts`, `speed-limit.ts`) and
//! `src/core/settings/settings-manager.ts`.
//!
//! Motrix validates every persisted object with a Zod schema that `.catch()`es
//! bad values back to defaults. Serde has no `.catch()`, so [`Settings`
//! deserialization goes through [`Settings::normalized`], which repairs
//! out-of-range values exactly like the Zod catches do.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_CONNECTIONS_PER_SERVER: u32 = 16;
pub const DEFAULT_RPC_PORT: u16 = 16800;
pub const DEFAULT_LISTEN_PORT: u16 = 21301;
pub const DEFAULT_DHT_PORT: u16 = 26701;
pub const SETTINGS_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineSettings {
    pub backend: String,
    pub rpc_port: u16,
    pub rpc_secret: String,
    pub listen_port: u16,
    pub dht_listen_port: u16,
    pub dht_enabled: bool,
    pub performance_profile: String,
    pub max_concurrent_downloads: u32,
    pub max_connection_per_server: u32,
    pub split: u32,
    pub min_split_size: u64,
    pub user_agent: String,
    pub connect_timeout: u32,
    pub socket_timeout: u32,
    pub max_tries: u32,
    pub retry_wait: u32,
    pub lowest_speed_limit: u64,
    pub dns_mode: String,
    pub bt_max_peers: u32,
    pub bt_enable_lpd: bool,
    pub seed_ratio: f64,
    pub seed_time: u32,
    pub file_allocation: String,
    pub remote_time: bool,
    pub disk_cache: u64,
    pub session_save_interval: u32,
    pub sqlite3_persistence: bool,
    pub sqlite3_db_path: String,
    pub sqlite3_history_limit: i64,
    pub magnet_resolve_timeout: u32,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            backend: "native".into(),
            rpc_port: DEFAULT_RPC_PORT,
            rpc_secret: String::new(),
            listen_port: DEFAULT_LISTEN_PORT,
            dht_listen_port: DEFAULT_DHT_PORT,
            dht_enabled: true,
            performance_profile: "auto".into(),
            max_concurrent_downloads: 10,
            max_connection_per_server: 8,
            split: 16,
            min_split_size: 5 * 1024 * 1024,
            user_agent: "Motrix/2.0".into(),
            connect_timeout: 30,
            socket_timeout: 30,
            max_tries: 5,
            retry_wait: 10,
            lowest_speed_limit: 0,
            dns_mode: "auto".into(),
            bt_max_peers: 128,
            bt_enable_lpd: true,
            seed_ratio: 1.0,
            seed_time: 60,
            file_allocation: "none".into(),
            remote_time: false,
            disk_cache: 0,
            session_save_interval: 15,
            sqlite3_persistence: true,
            sqlite3_db_path: String::new(),
            sqlite3_history_limit: -1,
            magnet_resolve_timeout: 600,
        }
    }
}

impl EngineSettings {
    fn normalize(&mut self) {
        self.rpc_port = self.rpc_port.clamp(1024, 65535);
        self.listen_port = self.listen_port.clamp(1024, 65535);
        self.dht_listen_port = self.dht_listen_port.clamp(1024, 65535);
        self.max_concurrent_downloads = self.max_concurrent_downloads.clamp(1, 200);
        self.max_connection_per_server = self
            .max_connection_per_server
            .clamp(1, MAX_CONNECTIONS_PER_SERVER);
        self.split = self.split.clamp(1, 128);
        self.min_split_size = self.min_split_size.clamp(1_048_576, 1_073_741_824);
        self.connect_timeout = self.connect_timeout.clamp(1, 600);
        self.socket_timeout = self.socket_timeout.clamp(1, 600);
        self.max_tries = self.max_tries.min(100);
        self.retry_wait = self.retry_wait.min(300);
        self.bt_max_peers = self.bt_max_peers.clamp(1, 1000);
        self.seed_ratio = self.seed_ratio.clamp(0.0, 100.0);
        self.seed_time = self.seed_time.min(525_600);
        self.session_save_interval = self.session_save_interval.clamp(10, 3600);
        self.sqlite3_history_limit = self.sqlite3_history_limit.clamp(-1, 1_000_000);
        self.magnet_resolve_timeout = self.magnet_resolve_timeout.clamp(30, 900);
        if !matches!(self.dns_mode.as_str(), "auto" | "system" | "engine") {
            self.dns_mode = "auto".into();
        }
        if !matches!(
            self.file_allocation.as_str(),
            "none" | "prealloc" | "trunc" | "falloc"
        ) {
            self.file_allocation = "none".into();
        }
        if !matches!(self.backend.as_str(), "native" | "aria2") {
            self.backend = "native".into();
        }
        self.user_agent
            .retain(|c| (c as u32) > 0x1f && (c as u32) != 0x7f);
        self.rpc_secret
            .retain(|c| (c as u32) > 0x1f && (c as u32) != 0x7f);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeedLimitProfile {
    pub download: u64,
    pub upload: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeedLimitSchedule {
    pub enabled: bool,
    pub from: String,
    pub to: String,
    pub days: Vec<u8>,
}

impl Default for SpeedLimitSchedule {
    fn default() -> Self {
        Self {
            enabled: false,
            from: "23:00".into(),
            to: "07:00".into(),
            days: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeedLimitVideoApp {
    pub enabled: bool,
    pub process_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeedLimitAdaptive {
    pub enabled: bool,
    pub link_down: u64,
    pub link_up: u64,
    pub headroom_percent: u32,
}

impl Default for SpeedLimitAdaptive {
    fn default() -> Self {
        Self {
            enabled: false,
            link_down: 0,
            link_up: 0,
            headroom_percent: 80,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeedLimitAuto {
    pub schedule: SpeedLimitSchedule,
    pub video_app: SpeedLimitVideoApp,
    pub adaptive: SpeedLimitAdaptive,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeedLimitSettings {
    pub base: SpeedLimitProfile,
    pub alt: SpeedLimitProfile,
    /// `off` | `on` | `auto`
    pub turtle: String,
    pub auto: SpeedLimitAuto,
}

impl Default for SpeedLimitSettings {
    fn default() -> Self {
        Self {
            base: SpeedLimitProfile::default(),
            alt: SpeedLimitProfile {
                download: 512 * 1024,
                upload: 64 * 1024,
            },
            turtle: "off".into(),
            auto: SpeedLimitAuto::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProxySettings {
    /// `none` | `system` | `manual`
    pub mode: String,
    pub server: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    #[serde(rename = "bypass")]
    pub bypass_list: String,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            mode: "none".into(),
            server: String::new(),
            port: 0,
            username: String::new(),
            password: String::new(),
            bypass_list: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackerSettings {
    pub auto_sync: bool,
    pub sync_interval_hours: u32,
    pub sources: Vec<String>,
    pub customize_tracker: String,
}

impl Default for TrackerSettings {
    fn default() -> Self {
        Self {
            auto_sync: true,
            sync_interval_hours: 12,
            sources: vec![
                "https://raw.githubusercontent.com/ngosang/trackerslist/master/trackers_best.txt"
                    .into(),
                "https://trackerslist.com/best.txt".into(),
            ],
            customize_tracker: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub theme: String,
    pub language: String,
    pub byte_unit_system: String,
    pub default_save_dir: String,
    pub downloads_opening_view: String,
    pub launch_at_startup: bool,
    pub show_main_window_at_login: bool,
    pub reduce_motion: bool,
    pub hardware_acceleration: bool,
    pub notify_on_complete: bool,
    pub notify_on_error: bool,
    pub notify_in_app_on_complete: bool,
    pub notify_in_app_on_error: bool,
    pub notification_badge_style: String,
    pub autofill_clipboard_links: bool,
    pub show_download_progress: bool,
    pub keep_stats_bar_visible: bool,
    pub tray_speedometer: bool,
    /// 1 Standard, 2 TrayOnly, 3 HideTray (macOS only), as in Motrix's RunMode.
    pub run_mode: u8,
    pub lightweight_mode: bool,
    /// `auto`, `light` or `dark`; names the artwork, not the panel background.
    pub tray_icon_color: String,
    /// Tint of the sidebar glass: `auto` follows the system accent, otherwise
    /// one of `gray`, `blue`, `violet`, `pink`, `orange`, `gold`, `green`,
    /// `cyan`.
    pub sidebar_color: String,
    pub warn_before_quit: bool,
    pub check_for_updates_on_launch: bool,
    pub update_channel: String,
    pub file_deletion_mode: String,
    pub magnet_file_selection: bool,
    pub magnet_file_selection_timeout_seconds: u32,
    pub directory_favorites: Vec<String>,
    pub directory_recent: Vec<String>,
    pub completion_shutdown_enabled: bool,
    pub disclaimer_accepted: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            language: "system".into(),
            byte_unit_system: "system".into(),
            default_save_dir: String::new(),
            downloads_opening_view: "remember".into(),
            launch_at_startup: false,
            show_main_window_at_login: false,
            reduce_motion: false,
            hardware_acceleration: true,
            notify_on_complete: true,
            notify_on_error: true,
            notify_in_app_on_complete: true,
            notify_in_app_on_error: true,
            notification_badge_style: "count".into(),
            autofill_clipboard_links: true,
            show_download_progress: false,
            keep_stats_bar_visible: false,
            tray_speedometer: true,
            run_mode: 1,
            lightweight_mode: false,
            tray_icon_color: "auto".into(),
            sidebar_color: "cyan".into(),
            warn_before_quit: true,
            check_for_updates_on_launch: true,
            update_channel: "stable".into(),
            file_deletion_mode: "trash".into(),
            magnet_file_selection: true,
            magnet_file_selection_timeout_seconds: 60,
            directory_favorites: Vec::new(),
            directory_recent: Vec::new(),
            completion_shutdown_enabled: false,
            disclaimer_accepted: false,
        }
    }
}

impl AppSettings {
    fn normalize(&mut self) {
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = "system".into();
        }
        if !matches!(self.run_mode, 1..=3) {
            self.run_mode = 1;
        }
        if !matches!(self.tray_icon_color.as_str(), "auto" | "light" | "dark") {
            self.tray_icon_color = "auto".into();
        }
        if !matches!(
            self.downloads_opening_view.as_str(),
            "remember" | "all" | "active" | "completed" | "error"
        ) {
            self.downloads_opening_view = "remember".into();
        }
        if !matches!(
            self.byte_unit_system.as_str(),
            "system" | "decimal" | "binary"
        ) {
            self.byte_unit_system = "system".into();
        }
        if !matches!(
            self.notification_badge_style.as_str(),
            "count" | "dot" | "hidden"
        ) {
            self.notification_badge_style = "count".into();
        }
        if !matches!(self.file_deletion_mode.as_str(), "trash" | "permanent") {
            self.file_deletion_mode = "trash".into();
        }
        self.magnet_file_selection_timeout_seconds =
            self.magnet_file_selection_timeout_seconds.clamp(10, 3600);
        self.default_save_dir.retain(|c| c != '\0');
    }
}

/// Media extraction (yt-dlp) settings, from `src/shared/schemas/media-settings.ts`.
/// Opt-in: `ytdlpEnabled` defaults to false so settings that predate it never
/// start handing links to an external binary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaSettings {
    pub ffmpeg_binary_path: String,
    pub ffmpeg_staging_mb: u32,
    pub ffmpeg_op_timeout_sec: u32,
    pub select_before_download: bool,
    pub auto_download_after_selection_timeout: bool,
    pub ytdlp_enabled: bool,
    pub ytdlp_binary_path: String,
    /// yt-dlp `-f` selector; empty means "the best stream this build can save".
    pub ytdlp_format: String,
    /// `null`, or one of 2160/1080/720.
    pub ytdlp_max_height: Option<u32>,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            ffmpeg_binary_path: String::new(),
            ffmpeg_staging_mb: 4096,
            ffmpeg_op_timeout_sec: 1800,
            select_before_download: false,
            auto_download_after_selection_timeout: false,
            ytdlp_enabled: false,
            ytdlp_binary_path: String::new(),
            ytdlp_format: String::new(),
            ytdlp_max_height: None,
        }
    }
}

impl MediaSettings {
    fn normalize(&mut self) {
        self.ffmpeg_staging_mb = self.ffmpeg_staging_mb.clamp(256, 65536);
        self.ffmpeg_op_timeout_sec = self.ffmpeg_op_timeout_sec.clamp(60, 3600);
        self.ytdlp_max_height = match self.ytdlp_max_height {
            Some(height) if matches!(height, 2160 | 1080 | 720) => Some(height),
            _ => None,
        };
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub version: u32,
    pub engine: EngineSettings,
    pub app: AppSettings,
    #[serde(default)]
    pub media: MediaSettings,
    pub proxy: ProxySettings,
    pub tracker: TrackerSettings,
    pub speed_limit: SpeedLimitSettings,
    /// Engine-global download cap in bytes/s, 0 = unlimited. Motrix keeps the
    /// effective limit in the aria2 global options; Rotrix stores the base
    /// profile here and derives the effective one in `speed_limit`.
    pub global_download_speed: u64,
    pub global_upload_speed: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            engine: EngineSettings::default(),
            app: AppSettings::default(),
            media: MediaSettings::default(),
            proxy: ProxySettings::default(),
            tracker: TrackerSettings::default(),
            speed_limit: SpeedLimitSettings::default(),
            global_download_speed: 0,
            global_upload_speed: 0,
        }
    }
}

impl Settings {
    /// Repair a decoded settings object the way Motrix's Zod `.catch()` does.
    pub fn normalized(mut self) -> Self {
        self.version = SETTINGS_VERSION;
        self.engine.normalize();
        self.app.normalize();
        self.media.normalize();
        if !matches!(self.proxy.mode.as_str(), "none" | "system" | "manual") {
            self.proxy.mode = "none".into();
        }
        if !matches!(self.speed_limit.turtle.as_str(), "off" | "on" | "auto") {
            self.speed_limit.turtle = "off".into();
        }
        self.speed_limit.auto.adaptive.headroom_percent = self
            .speed_limit
            .auto
            .adaptive
            .headroom_percent
            .clamp(1, 100);
        self.speed_limit.auto.schedule.from =
            normalize_hhmm(&self.speed_limit.auto.schedule.from, "23:00");
        self.speed_limit.auto.schedule.to =
            normalize_hhmm(&self.speed_limit.auto.schedule.to, "07:00");
        self.speed_limit.auto.schedule.days.retain(|d| *d <= 6);
        if self.app.default_save_dir.trim().is_empty() {
            self.app.default_save_dir = default_download_dir().to_string_lossy().into_owned();
        }
        self
    }

    pub fn bind_global_speed_to_base(&mut self) {
        self.global_download_speed = self.speed_limit.base.download;
        self.global_upload_speed = self.speed_limit.base.upload;
    }
}

fn normalize_hhmm(value: &str, fallback: &str) -> String {
    let bytes = value.as_bytes();
    let valid = bytes.len() == 5
        && bytes[2] == b':'
        && bytes[..2].iter().all(u8::is_ascii_digit)
        && bytes[3..].iter().all(u8::is_ascii_digit)
        && (bytes[0] as u32 - b'0' as u32) * 10 + (bytes[1] as u32 - b'0' as u32) < 24
        && (bytes[3] as u32 - b'0' as u32) * 10 + (bytes[4] as u32 - b'0' as u32) < 60;
    if valid {
        value.to_string()
    } else {
        fallback.to_string()
    }
}

/// Platform download directory, matching Motrix's first-run seeding.
pub fn default_download_dir() -> PathBuf {
    if let Some(dir) = dirs::download_dir() {
        return dir;
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Downloads")
}

/// Platform settings directory (`~/.config/rotrix` etc).
pub fn default_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("ROTRIX_HOME") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config")
        })
        .join("rotrix")
}

/// Crash-safe settings store: write to a sibling temp file, fsync, rename.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn in_data_dir(dir: &Path) -> Self {
        Self::new(dir.join("settings.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Settings {
        match std::fs::read_to_string(&self.path) {
            Ok(raw) => serde_json::from_str::<Settings>(&raw)
                .map(Settings::normalized)
                .unwrap_or_else(|error| {
                    tracing::warn!(path = %self.path.display(), %error, "settings unreadable, using defaults");
                    Settings::default().normalized()
                }),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(path = %self.path.display(), %error, "settings read failed");
                }
                Settings::default().normalized()
            }
        }
    }

    pub fn save(&self, settings: &Settings) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(settings)?;
        {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(&body)?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_motrix_schema() {
        let settings = Settings::default().normalized();
        assert_eq!(settings.engine.rpc_port, 16800);
        assert_eq!(settings.engine.listen_port, 21301);
        assert_eq!(settings.engine.dht_listen_port, 26701);
        assert_eq!(settings.engine.max_concurrent_downloads, 10);
        assert_eq!(settings.engine.split, 16);
        assert_eq!(settings.engine.user_agent, "Motrix/2.0");
        assert_eq!(settings.speed_limit.alt.download, 512 * 1024);
        assert_eq!(settings.speed_limit.alt.upload, 64 * 1024);
        assert_eq!(settings.app.theme, "system");
        assert_eq!(settings.app.update_channel, "stable");
    }

    #[test]
    fn bad_values_are_repaired_like_zod_catch() {
        let mut raw = Settings::default();
        raw.engine.rpc_port = 80;
        raw.engine.split = 999;
        raw.app.theme = "neon".into();
        raw.speed_limit.turtle = "sleepy".into();
        raw.engine.user_agent = "bad\u{0}agent".into();
        raw.speed_limit.auto.schedule.from = "99:99".into();
        let fixed = raw.normalized();
        assert_eq!(fixed.engine.rpc_port, 1024);
        assert_eq!(fixed.engine.split, 128);
        assert_eq!(fixed.app.theme, "system");
        assert_eq!(fixed.speed_limit.turtle, "off");
        assert_eq!(fixed.engine.user_agent, "badagent");
        assert_eq!(fixed.speed_limit.auto.schedule.from, "23:00");
    }

    #[test]
    fn store_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::in_data_dir(dir.path());
        let mut settings = Settings::default();
        settings.engine.max_concurrent_downloads = 42;
        store.save(&settings).unwrap();
        let loaded = store.load();
        assert_eq!(loaded.engine.max_concurrent_downloads, 42);
    }
}
