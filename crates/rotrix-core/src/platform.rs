//! Platform integration that does not need a GUI: opening files and folders,
//! binary detection and the system accent colour.

use std::path::{Path, PathBuf};
use std::process::Command;

fn launcher(args: &[&str]) -> std::io::Result<()> {
    Command::new(args[0])
        .args(&args[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// `command:openExternal` for a URL and `query:openSettingsDirectory` for a
/// directory: hand the target to the desktop's own handler.
pub fn open_target(target: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        launcher(&["open", target])
    }
    #[cfg(target_os = "windows")]
    {
        launcher(&["cmd", "/C", "start", "", target])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        launcher(&["xdg-open", target])
    }
}

/// `revealInFolder`: select the file in the file manager when the platform can.
pub fn reveal_in_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        launcher(&["open", "-R", &path.to_string_lossy()])
    }
    #[cfg(target_os = "windows")]
    {
        launcher(&["explorer", &format!("/select,{}", path.display())])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let parent = path.parent().unwrap_or(path);
        open_target(&parent.to_string_lossy())
    }
}

/// Opens a task's downloaded file with the default application.
pub fn open_task_file(path: &Path) -> std::io::Result<()> {
    open_target(&path.to_string_lossy())
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.is_file()
            && std::fs::metadata(path)
                .map(|meta| meta.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// `query:getFfmpegDetection` / `getYtdlpDetection` / `getCliToolStatus`:
/// look the tool up on `PATH` the way a shell would.
pub fn detect_binary(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names: Vec<String> = if cfg!(target_os = "windows") {
        vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            format!("{name}.bat"),
        ]
    } else {
        vec![name.to_string()]
    };
    for dir in std::env::split_paths(&path) {
        for candidate in &names {
            let full = dir.join(candidate);
            if is_executable(&full) {
                return Some(full);
            }
        }
    }
    None
}

/// `query:getSystemAccentColor`: the desktop's accent colour as `#rrggbb`.
///
/// `ROTRIX_ACCENT_COLOR` overrides the desktop setting, for themes and for the
/// recorded cases, whose answers would otherwise depend on the machine.
pub fn system_accent_color() -> Option<String> {
    if let Some(forced) = std::env::var("ROTRIX_ACCENT_COLOR")
        .ok()
        .filter(|v| !v.is_empty())
    {
        return Some(forced);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let output = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "accent-color"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let name = text.trim_matches(|c| c == '\'' || c == '"');
        return gnome_accent_hex(name);
    }
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("defaults")
            .args(["read", "-g", "AppleAccentColor"])
            .output()
            .ok()?;
        let index = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<i32>()
            .ok()?;
        return Some(match index {
            -1 => "#8e8e93".into(),
            0 => "#ff5257".into(),
            1 => "#ff9f0a".into(),
            2 => "#ffd60a".into(),
            3 => "#30d158".into(),
            4 => "#0a84ff".into(),
            5 => "#bf5af2".into(),
            6 => "#ff375f".into(),
            _ => return None,
        });
    }
    #[cfg(target_os = "windows")]
    {
        // `HKCU\Software\Microsoft\Windows\DWM\AccentColor` is ABGR.
        let output = Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\DWM",
                "/v",
                "AccentColor",
            ])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let value = text.split_whitespace().last()?.trim_start_matches("0x");
        let abgr = u32::from_str_radix(value, 16).ok()?;
        let r = abgr & 0xFF;
        let g = (abgr >> 8) & 0xFF;
        let b = (abgr >> 16) & 0xFF;
        return Some(format!("#{r:02x}{g:02x}{b:02x}"));
    }
    #[allow(unreachable_code)]
    None
}

#[cfg(all(unix, not(target_os = "macos")))]
fn gnome_accent_hex(name: &str) -> Option<String> {
    let hex = match name {
        "blue" => "#3584e4",
        "teal" => "#2190a4",
        "green" => "#3a944a",
        "yellow" => "#c88800",
        "orange" => "#ed5b00",
        "red" => "#e62d42",
        "pink" => "#d56199",
        "purple" => "#9141ac",
        "slate" => "#6f8396",
        _ => return None,
    };
    Some(hex.to_string())
}

/// Free space in bytes for the filesystem holding `path`, for the storage
/// checks the settings page shows.
pub fn available_space(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stats) };
        if rc != 0 {
            return None;
        }
        Some((stats.f_bavail as u64).saturating_mul(stats.f_frsize as u64))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a_binary_that_must_exist() {
        let found = detect_binary("sh").or_else(|| detect_binary("cmd"));
        assert!(found.is_some(), "no shell found on PATH");
    }

    #[test]
    fn missing_binary_is_none() {
        assert!(detect_binary("rotrix-no-such-tool-xyz").is_none());
    }

    #[test]
    fn available_space_is_reported_or_absent_but_never_panics() {
        let _ = available_space(Path::new("/"));
    }
}
