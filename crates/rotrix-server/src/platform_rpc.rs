//! Desktop-integration channels that Motrix handles in the Electron main
//! process: builtin updates, AppImage desktop/native-messaging integration,
//! application menus, media tools, GeoIP data, external tool installs and
//! default-handler queries.

use crate::handlers::AppState;
use rotrix_core::protocol::event;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct StagedUpdate {
    pub version: String,
    pub path: PathBuf,
    pub sha256: Option<String>,
}

#[derive(Default)]
pub struct PlatformRuntime {
    pub menu: Option<Value>,
    pub media_selection: Vec<String>,
    pub staged_update: Option<StagedUpdate>,
    pub pending_port: Option<u16>,
    pub installs: BTreeMap<String, tokio::task::JoinHandle<()>>,
    pub install_results: BTreeMap<String, Value>,
}

impl PlatformRuntime {
    pub fn new() -> Self {
        Self::default()
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn string_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_string)
}

async fn download(url: &str, destination: &Path) -> Result<u64, String> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let response = reqwest::Client::builder()
        .user_agent(concat!("rotrix/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|error| error.to_string())?
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("download failed with status {}", response.status()));
    }
    let bytes = response.bytes().await.map_err(|error| error.to_string())?;
    let temporary = destination.with_extension("part");
    std::fs::write(&temporary, &bytes).map_err(|error| error.to_string())?;
    std::fs::rename(&temporary, destination).map_err(|error| error.to_string())?;
    Ok(bytes.len() as u64)
}

fn sha256_of(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Some(format!("{:x}", hasher.finalize()))
}

fn marker_path(state: &AppState) -> PathBuf {
    state
        .rotrix
        .data_dir
        .join("updates")
        .join("apply-on-restart.json")
}

fn desktop_entry_path() -> Option<PathBuf> {
    home().map(|home| home.join(".local/share/applications/rotrix.desktop"))
}

fn native_host_manifest_path(browser: &str) -> Option<PathBuf> {
    let home = home()?;
    Some(match browser {
        "firefox" => home.join(".mozilla/native-messaging-hosts/io.rotrix.json"),
        _ => home.join(".config/chromium/NativeMessagingHosts/io.rotrix.json"),
    })
}

fn current_executable() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rotrix"))
}

fn appimage_env() -> Option<String> {
    std::env::var("APPIMAGE").ok()
}

fn media_kind(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "m4v" | "flv" => "video",
        "mp3" | "flac" | "wav" | "aac" | "m4a" | "ogg" | "opus" => "audio",
        "srt" | "vtt" | "ass" => "subtitle",
        _ => "other",
    }
}

fn associations_report() -> Value {
    let mut handlers = serde_json::Map::new();
    for mime in ["application/x-bittorrent", "x-scheme-handler/magnet"] {
        let output = std::process::Command::new("xdg-mime")
            .args(["query", "default", mime])
            .output();
        let handler = match output {
            Ok(output) if output.status.success() => {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if text.is_empty() {
                    Value::Null
                } else {
                    Value::from(text)
                }
            }
            _ => Value::Null,
        };
        handlers.insert(mime.to_string(), handler);
    }
    let ours = handlers.values().any(|value| {
        value
            .as_str()
            .map(|text| text.contains("rotrix"))
            .unwrap_or(false)
    });
    json!({
        "supported": cfg!(target_os = "linux"),
        "handlers": handlers,
        "rotrixIsDefault": ours,
    })
}

fn ffmpeg_available() -> Option<String> {
    rotrix_core::platform::detect_binary("ffmpeg").map(|path| path.to_string_lossy().into_owned())
}

async fn install_binary(state: &AppState, name: &str, url: String, archive: bool) -> Value {
    let bin_dir = state.rotrix.data_dir.join("bin");
    if let Some(parent) = bin_dir.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let archive_path = bin_dir.join(format!("{name}.download"));
    if let Err(error) = download(&url, &archive_path).await {
        return json!({ "ok": false, "tool": name, "error": error });
    }
    let target = bin_dir.join(name);
    let installed_path = if archive {
        let staging = bin_dir.join(format!("{name}-staging"));
        let _ = std::fs::create_dir_all(&staging);
        let extracted = std::process::Command::new("tar")
            .args(["-xf"])
            .arg(&archive_path)
            .arg("-C")
            .arg(&staging)
            .status();
        let found = std::fs::read_dir(&staging).ok().and_then(|entries| {
            entries.flatten().map(|entry| entry.path()).find(|path| {
                path.file_name()
                    .and_then(|file| file.to_str())
                    .map(|file| file.starts_with(name))
                    .unwrap_or(false)
                    && path.is_file()
            })
        });
        match (extracted, found) {
            (Ok(status), Some(found)) if status.success() => {
                let _ = std::fs::rename(&found, &target);
                target.clone()
            }
            _ => {
                return json!({ "ok": false, "tool": name, "error": "archive did not contain the binary" })
            }
        }
    } else {
        if let Err(error) = std::fs::rename(&archive_path, &target) {
            return json!({ "ok": false, "tool": name, "error": error.to_string() });
        }
        target.clone()
    };
    let _ = std::fs::remove_file(&archive_path);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(&installed_path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o755);
            let _ = std::fs::set_permissions(&installed_path, permissions);
        }
    }
    let size = std::fs::metadata(&installed_path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    json!({
        "ok": true,
        "tool": name,
        "path": installed_path.to_string_lossy(),
        "size": size,
    })
}

fn install_key(channel: &str) -> &'static str {
    match channel {
        "command:installYtdlp" | "command:cancelYtdlpInstall" => "yt-dlp",
        "command:installFfmpeg" | "command:cancelFfmpegInstall" => "ffmpeg",
        _ => "cli",
    }
}

pub async fn handle_command(state: &AppState, channel: &str, args: &Value) -> Option<Value> {
    match channel {
        "command:installBuiltinUpdate" => {
            let Some(url) = string_arg(args, "url") else {
                return Some(json!({ "ok": false, "error": "url required" }));
            };
            let version = string_arg(args, "version").unwrap_or_else(|| "unknown".into());
            let target = state
                .rotrix
                .data_dir
                .join("updates")
                .join(format!("rotrix-{version}.staged"));
            match download(&url, &target).await {
                Ok(size) => {
                    let digest = sha256_of(&target);
                    if let Some(expected) = string_arg(args, "sha256") {
                        if digest.as_deref() != Some(expected.as_str()) {
                            let _ = std::fs::remove_file(&target);
                            return Some(json!({ "ok": false, "error": "sha256 mismatch" }));
                        }
                    }
                    let mut runtime = state.platform.lock().await;
                    runtime.staged_update = Some(StagedUpdate {
                        version: version.clone(),
                        path: target.clone(),
                        sha256: digest.clone(),
                    });
                    Some(json!({
                        "ok": true,
                        "version": version,
                        "path": target.to_string_lossy(),
                        "size": size,
                        "sha256": digest,
                        "requiresConfirm": true,
                    }))
                }
                Err(error) => Some(json!({ "ok": false, "error": error })),
            }
        }
        "command:confirmBuiltinUpdate" => {
            let staged = state.platform.lock().await.staged_update.clone();
            let Some(staged) = staged else {
                return Some(json!({ "ok": false, "error": "no update staged" }));
            };
            let marker = json!({
                "version": staged.version,
                "path": staged.path.to_string_lossy(),
                "sha256": staged.sha256,
                "replaceTarget": current_executable().to_string_lossy(),
                "stagedAt": chrono::Utc::now().timestamp_millis(),
            });
            let path = marker_path(state);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let written = std::fs::write(
                &path,
                serde_json::to_vec_pretty(&marker).unwrap_or_default(),
            );
            state.platform.lock().await.staged_update = None;
            Some(match written {
                Ok(()) => json!({
                    "ok": true,
                    "version": staged.version,
                    "requiresRestart": true,
                    "marker": path.to_string_lossy(),
                }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            })
        }
        "command:cancelBuiltinUpdate" => {
            let staged = state.platform.lock().await.staged_update.take();
            let mut removed = false;
            if let Some(staged) = staged {
                removed = std::fs::remove_file(&staged.path).is_ok();
            }
            Some(json!({ "ok": true, "cancelled": true, "removed": removed }))
        }
        "command:revertBuiltinToBundled" => {
            let staged = state.platform.lock().await.staged_update.take();
            if let Some(staged) = staged {
                let _ = std::fs::remove_file(&staged.path);
            }
            let marker = marker_path(state);
            let removed = std::fs::remove_file(&marker).is_ok();
            Some(json!({ "ok": true, "reverted": true, "markerRemoved": removed }))
        }
        "command:confirmPortSwitch" => {
            let Some(port) = args.get("port").and_then(Value::as_u64) else {
                return Some(json!({ "ok": false, "error": "port required" }));
            };
            if !(1024..=65535).contains(&port) {
                return Some(json!({ "ok": false, "error": "port out of range" }));
            }
            let port = port as u16;
            state.platform.lock().await.pending_port = Some(port);
            Some(json!({ "ok": true, "port": port, "requiresRestart": true }))
        }
        "command:installUpdate" => {
            let Some(url) = string_arg(args, "url") else {
                return Some(json!({ "ok": false, "error": "url required" }));
            };
            let name = string_arg(args, "filename").unwrap_or_else(|| {
                url.rsplit('/')
                    .next()
                    .unwrap_or("rotrix-update")
                    .to_string()
            });
            let destination = state.rotrix.data_dir.join("updates").join(&name);
            Some(match download(&url, &destination).await {
                Ok(size) => json!({
                    "ok": true,
                    "path": destination.to_string_lossy(),
                    "size": size,
                }),
                Err(error) => json!({ "ok": false, "error": error }),
            })
        }
        "command:enableAppImageIntegration" => {
            if !cfg!(target_os = "linux") {
                return Some(json!({ "ok": false, "error": "AppImage integration is Linux only" }));
            }
            let Some(entry) = desktop_entry_path() else {
                return Some(json!({ "ok": false, "error": "no home directory" }));
            };
            if let Some(parent) = entry.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let exec = appimage_env()
                .unwrap_or_else(|| current_executable().to_string_lossy().into_owned());
            let body = format!(
                "[Desktop Entry]\nType=Application\nName=Rotrix\nComment=Motrix-compatible download manager\nExec=\"{exec}\" %U\nTerminal=false\nCategories=Network;FileTransfer;\nMimeType=application/x-bittorrent;x-scheme-handler/magnet;\n"
            );
            Some(match std::fs::write(&entry, body) {
                Ok(()) => json!({ "ok": true, "desktopEntry": entry.to_string_lossy() }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            })
        }
        "command:configureAppImageNativeHost" => {
            let browser = string_arg(args, "browser").unwrap_or_else(|| "chromium".into());
            let Some(manifest) = native_host_manifest_path(&browser) else {
                return Some(json!({ "ok": false, "error": "no home directory" }));
            };
            if let Some(parent) = manifest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let body = json!({
                "name": "io.rotrix",
                "description": "Rotrix torrent handler",
                "path": current_executable().to_string_lossy(),
                "type": "stdio",
                "allowed_origins": ["chrome-extension://*/"],
            });
            Some(
                match std::fs::write(
                    &manifest,
                    serde_json::to_vec_pretty(&body).unwrap_or_default(),
                ) {
                    Ok(()) => json!({
                        "ok": true,
                        "browser": browser,
                        "manifest": manifest.to_string_lossy(),
                    }),
                    Err(error) => json!({ "ok": false, "error": error.to_string() }),
                },
            )
        }
        "command:removeAppImageIntegration" => {
            let mut removed = Vec::new();
            if let Some(entry) = desktop_entry_path() {
                if std::fs::remove_file(&entry).is_ok() {
                    removed.push(entry.to_string_lossy().to_string());
                }
            }
            for browser in ["chromium", "firefox"] {
                if let Some(manifest) = native_host_manifest_path(browser) {
                    if std::fs::remove_file(&manifest).is_ok() {
                        removed.push(manifest.to_string_lossy().to_string());
                    }
                }
            }
            Some(json!({ "ok": true, "removed": removed }))
        }
        "command:updateMenuContext" => {
            let menu = args.get("menu").cloned().unwrap_or(args.clone());
            let items = menu
                .get("items")
                .and_then(Value::as_array)
                .map(|items| items.len())
                .unwrap_or(0);
            state.platform.lock().await.menu = Some(menu);
            Some(json!({ "ok": true, "items": items }))
        }
        "command:executeApplicationMenuItem" => {
            let Some(id) = string_arg(args, "id").or_else(|| string_arg(args, "itemId")) else {
                return Some(json!({ "ok": false, "error": "menu item id required" }));
            };
            let action = match id.as_str() {
                "preferences" | "settings" => "openSettings",
                "about" => "openAbout",
                "check-for-updates" | "checkUpdates" => "checkUpdates",
                "open-downloads" | "openDownloads" => "openDownloadDir",
                "open-logs" | "openLogs" => {
                    let _ = rotrix_core::platform::open_target(
                        &state.rotrix.data_dir.join("logs").to_string_lossy(),
                    );
                    "openLogDirectory"
                }
                "quit" | "exit" => "quit",
                other => {
                    return Some(
                        json!({ "ok": false, "error": format!("unknown menu item: {other}") }),
                    )
                }
            };
            Some(json!({ "ok": true, "id": id, "action": action }))
        }
        "command:mediaPreview" => {
            let Some(raw) = string_arg(args, "path").or_else(|| string_arg(args, "file")) else {
                return Some(json!({ "ok": false, "error": "path required" }));
            };
            let path = PathBuf::from(&raw);
            let metadata = std::fs::metadata(&path);
            let (exists, size, modified) = match &metadata {
                Ok(meta) => (
                    true,
                    meta.len(),
                    meta.modified()
                        .ok()
                        .map(|time| chrono::DateTime::<chrono::Utc>::from(time).timestamp_millis()),
                ),
                Err(_) => (false, 0, None),
            };
            let kind = media_kind(&path);
            let report = json!({
                "ok": exists,
                "path": raw,
                "exists": exists,
                "size": size,
                "kind": kind,
                "previewable": exists && matches!(kind, "video" | "audio"),
                "modifiedAt": modified,
                "ffmpeg": ffmpeg_available(),
            });
            state.rotrix.events.publish(
                event::MEDIA_TOOLS_CHANGED,
                json!({ "preview": report.clone() }),
            );
            Some(report)
        }
        "command:mediaSelection" => {
            let paths: Vec<String> = args
                .get("paths")
                .and_then(Value::as_array)
                .or_else(|| args.get("selection").and_then(Value::as_array))
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            state.platform.lock().await.media_selection = paths.clone();
            state.rotrix.events.publish(
                event::MEDIA_SELECTION_CHANGED,
                json!({ "selection": paths, "count": paths.len() }),
            );
            Some(json!({ "ok": true, "selection": paths, "count": paths.len() }))
        }
        "command:updateGeoIPDatabase" => {
            let url = string_arg(args, "url").unwrap_or_else(|| {
                "https://raw.githubusercontent.com/P3TERX/GeoLite.mmdb/download/GeoLite2-Country.mmdb"
                    .to_string()
            });
            let destination = state
                .rotrix
                .data_dir
                .join("geoip")
                .join("GeoLite2-Country.mmdb");
            Some(match download(&url, &destination).await {
                Ok(size) => json!({
                    "ok": true,
                    "path": destination.to_string_lossy(),
                    "size": size,
                    "updatedAt": chrono::Utc::now().timestamp_millis(),
                }),
                Err(error) => json!({ "ok": false, "error": error }),
            })
        }
        "command:installCliTool" => {
            let Some(home) = home() else {
                return Some(json!({ "ok": false, "error": "no home directory" }));
            };
            let bin_dir = if cfg!(windows) {
                home.join("bin")
            } else {
                home.join(".local/bin")
            };
            let _ = std::fs::create_dir_all(&bin_dir);
            let source = current_executable();
            let target = bin_dir.join(if cfg!(windows) {
                "rotrix.exe"
            } else {
                "rotrix"
            });
            let result = if target.exists() {
                std::fs::copy(&source, &target).map(|_| ())
            } else {
                #[cfg(unix)]
                {
                    std::os::unix::fs::symlink(&source, &target)
                        .or_else(|_| std::fs::copy(&source, &target).map(|_| ()))
                }
                #[cfg(not(unix))]
                {
                    std::fs::copy(&source, &target).map(|_| ())
                }
            };
            Some(match result {
                Ok(()) => json!({
                    "ok": true,
                    "path": target.to_string_lossy(),
                    "onPath": std::env::var("PATH")
                        .map(|path| path.split(':').any(|entry| Path::new(entry) == bin_dir))
                        .unwrap_or(false),
                }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            })
        }
        "command:installYtdlp" | "command:installFfmpeg" => {
            let name = install_key(channel);
            let default_url = if name == "yt-dlp" {
                "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp"
            } else {
                "https://johnvansickle.com/ffmpeg/releases/ffmpeg-release-amd64-static.tar.xz"
            };
            let url = string_arg(args, "url").unwrap_or_else(|| default_url.to_string());
            let archive = url.ends_with(".tar.xz") || url.ends_with(".tar.gz");
            state.platform.lock().await.installs.remove(name);
            let result = install_binary(state, name, url, archive).await;
            let mut runtime = state.platform.lock().await;
            runtime
                .install_results
                .insert(name.to_string(), result.clone());
            Some(result)
        }
        "command:cancelYtdlpInstall" | "command:cancelFfmpegInstall" => {
            let name = install_key(channel);
            let handle = state.platform.lock().await.installs.remove(name);
            let cancelled = handle.map(|handle| {
                handle.abort();
                true
            });
            Some(json!({ "ok": true, "tool": name, "cancelled": cancelled.unwrap_or(false) }))
        }
        _ => None,
    }
}

pub async fn handle_query(state: &AppState, channel: &str) -> Option<Value> {
    match channel {
        "query:getAppImageIntegrationStatus" => {
            let entry = desktop_entry_path();
            let installed = entry.as_ref().map(|path| path.exists()).unwrap_or(false);
            Some(json!({
                "supported": cfg!(target_os = "linux"),
                "runningFromAppImage": appimage_env().is_some(),
                "appImage": appimage_env(),
                "desktopEntry": entry.map(|path| path.to_string_lossy().into_owned()),
                "installed": installed,
            }))
        }
        "query:getAppImageNativeHostStatus" => {
            let manifests: Vec<Value> = ["chromium", "firefox"]
                .into_iter()
                .filter_map(|browser| {
                    native_host_manifest_path(browser).map(|path| {
                        json!({
                            "browser": browser,
                            "path": path.to_string_lossy(),
                            "installed": path.exists(),
                        })
                    })
                })
                .collect();
            Some(json!({
                "supported": true,
                "installed": manifests.iter().any(|entry| entry["installed"] == true),
                "manifests": manifests,
            }))
        }
        "query:getLinuxDefaultAssociations" => Some(associations_report()),
        "query:getWindowsDefaultAssociations" => Some(json!({
            "supported": cfg!(windows),
            "handlers": Value::Null,
            "rotrixIsDefault": false,
            "note": "default handler detection needs the Windows registry",
        })),
        "query:getGeoIPStatus" => {
            let path = state
                .rotrix
                .data_dir
                .join("geoip")
                .join("GeoLite2-Country.mmdb");
            let metadata = std::fs::metadata(&path).ok();
            Some(json!({
                "available": metadata.is_some(),
                "path": path.to_string_lossy(),
                "size": metadata.as_ref().map(|meta| meta.len()).unwrap_or(0),
                "updatedAt": metadata
                    .and_then(|meta| meta.modified().ok())
                    .map(|time| chrono::DateTime::<chrono::Utc>::from(time).timestamp_millis()),
                "source": "GeoLite2-Country",
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_kinds_cover_video_audio_and_unknown() {
        assert_eq!(media_kind(Path::new("a.mp4")), "video");
        assert_eq!(media_kind(Path::new("b.FLAC")), "audio");
        assert_eq!(media_kind(Path::new("c.srt")), "subtitle");
        assert_eq!(media_kind(Path::new("d.txt")), "other");
    }

    #[test]
    fn installed_tools_map_to_their_channel_names() {
        assert_eq!(install_key("command:installYtdlp"), "yt-dlp");
        assert_eq!(install_key("command:cancelFfmpegInstall"), "ffmpeg");
    }
}
