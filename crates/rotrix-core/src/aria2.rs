//! aria2 process integration, ported from Motrix
//! `src/core/engine/aria2/aria2-config-builder.ts` and
//! `aria2-process-manager.ts`.
//!
//! The built-in Rust engine is the default and needs no external binary, but
//! Rotrix still ships the aria2 option builder so `backend = "aria2"` reproduces
//! Motrix's engine configuration byte for byte.

use crate::settings::EngineSettings;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::{Child, Command};

/// Build the aria2c argument list from engine settings.
///
/// Mirrors `Aria2ConfigBuilder.buildArgs`: only options that differ from
/// aria2's own defaults are emitted, so the list stays reviewable in logs.
pub fn build_args(settings: &EngineSettings, session: &Path, save_dir: &Path) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut push = |key: &str, value: String| {
        args.push(format!("--{key}={value}"));
    };

    push("dir", save_dir.to_string_lossy().into_owned());
    push("rpc-listen-port", settings.rpc_port.to_string());
    push("rpc-listen-all", "false".into());
    push("rpc-allow-origin-all", "true".into());
    if !settings.rpc_secret.is_empty() {
        push("rpc-secret", settings.rpc_secret.clone());
    }
    push("listen-port", settings.listen_port.to_string());
    push("dht-listen-port", settings.dht_listen_port.to_string());
    push("enable-dht", settings.dht_enabled.to_string());
    push("bt-enable-lpd", settings.bt_enable_lpd.to_string());
    push("enable-rpc", "true".into());
    push("continue", "true".into());
    push(
        "max-concurrent-downloads",
        settings.max_concurrent_downloads.to_string(),
    );
    push(
        "max-connection-per-server",
        settings.max_connection_per_server.to_string(),
    );
    push("split", settings.split.to_string());
    push(
        "min-split-size",
        format!("{}M", settings.min_split_size / 1_048_576),
    );
    push("user-agent", settings.user_agent.clone());
    push("connect-timeout", settings.connect_timeout.to_string());
    push("timeout", settings.socket_timeout.to_string());
    push("max-tries", settings.max_tries.to_string());
    push("retry-wait", settings.retry_wait.to_string());
    if settings.lowest_speed_limit > 0 {
        push(
            "lowest-speed-limit",
            settings.lowest_speed_limit.to_string(),
        );
    }
    if settings.bt_max_peers > 0 {
        push("bt-max-peers", settings.bt_max_peers.to_string());
    }
    push("seed-ratio", format!("{}", settings.seed_ratio));
    push("seed-time", format!("{}", settings.seed_time));
    push("file-allocation", settings.file_allocation.clone());
    if settings.disk_cache > 0 {
        push("disk-cache", settings.disk_cache.to_string());
    }
    if settings.remote_time {
        push("remote-time", "true".into());
    }
    push("save-session", session.to_string_lossy().into_owned());
    push(
        "save-session-interval",
        settings.session_save_interval.to_string(),
    );
    push("input-file", session.to_string_lossy().into_owned());
    push(
        "auto-save-interval",
        settings.session_save_interval.to_string(),
    );
    push("summary-interval", "0".into());
    push("quiet", "true".into());
    args
}

/// Locate `aria2c` on PATH or in the app's bundled `engine/` folder.
pub fn locate_aria2c(bundle_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = bundle_dir {
        for name in ["aria2c", "aria2c.exe"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|dir| ["aria2c", "aria2c.exe"].map(|name| dir.join(name)))
        .find(|candidate| candidate.is_file())
}

#[derive(Debug)]
pub struct Aria2Process {
    child: Child,
    pub pid: Option<u32>,
}

impl Aria2Process {
    pub async fn spawn(binary: &Path, args: &[String]) -> std::io::Result<Self> {
        let child = Command::new(binary)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let pid = child.id();
        Ok(Self { child, pid })
    }

    /// Poll the child without blocking the reactor.
    pub fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }

    pub async fn shutdown(mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::EngineSettings;

    #[test]
    fn args_include_rpc_and_performance_options() {
        let settings = EngineSettings {
            rpc_secret: "abc".into(),
            ..Default::default()
        };
        let args = build_args(
            &settings,
            Path::new("/tmp/session.txt"),
            Path::new("/downloads"),
        );
        let joined = args.join(" ");
        assert!(joined.contains("--dir=/downloads"));
        assert!(joined.contains("--rpc-listen-port=16800"));
        assert!(joined.contains("--rpc-secret=abc"));
        assert!(joined.contains("--listen-port=21301"));
        assert!(joined.contains("--max-concurrent-downloads=10"));
        assert!(joined.contains("--min-split-size=5M"));
        assert!(joined.contains("--user-agent=Motrix/2.0"));
        assert!(joined.contains("--save-session=/tmp/session.txt"));
        assert!(joined.contains("--input-file=/tmp/session.txt"));
        assert!(joined.contains("--enable-rpc=true"));
    }

    #[test]
    fn empty_secret_omits_the_flag() {
        let settings = EngineSettings::default();
        let args = build_args(&settings, Path::new("s"), Path::new("/d"));
        assert!(!args.iter().any(|a| a.starts_with("--rpc-secret")));
    }
}
