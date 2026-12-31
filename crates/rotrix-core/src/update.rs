//! Self-update against this project's GitHub releases, behind Motrix's
//! `query:getUpdateState` / `command:checkForUpdates` shapes.

use serde::{Deserialize, Serialize};

pub const RELEASES_LATEST: &str = "https://api.github.com/repos/SSIT2051/rotrix/releases/latest";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    /// `idle` | `checking` | `available` | `downloading` | `ready` | `error`
    pub phase: String,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub notes_url: Option<String>,
    pub asset_url: Option<String>,
    pub error: Option<String>,
}

impl UpdateState {
    pub fn idle(current_version: &str) -> Self {
        Self {
            phase: "idle".into(),
            current_version: current_version.into(),
            latest_version: None,
            notes_url: None,
            asset_url: None,
            error: None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
pub struct Asset {
    name: String,
    browser_download_url: String,
}

/// `1.2.3` / `v1.2.3` → comparable parts. Anything else yields `None`.
pub fn parse_version(tag: &str) -> Option<(u64, u64, u64)> {
    let trimmed = tag.trim().trim_start_matches('v');
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch_text = parts.next()?;
    let patch: String = patch_text
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    Some((major, minor, patch.parse().ok()?))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(new), Some(old)) => new > old,
        _ => false,
    }
}

/// The asset matching this platform, when the release ships one.
pub fn pick_asset<'a>(assets: &'a [Asset], platform: &str) -> Option<&'a Asset> {
    let needle = format!("-{platform}-");
    assets
        .iter()
        .find(|asset| asset.name.contains(&needle) && !asset.name.ends_with(".sha256"))
}

/// Parses the GitHub payload. Kept separate from the request so it is testable.
pub fn state_from_release(body: &str, current_version: &str, platform: &str) -> UpdateState {
    let release: Release = match serde_json::from_str(body) {
        Ok(value) => value,
        Err(error) => {
            return UpdateState {
                phase: "error".into(),
                error: Some(format!("unreadable release: {error}")),
                ..UpdateState::idle(current_version)
            }
        }
    };
    if !is_newer(&release.tag_name, current_version) {
        return UpdateState {
            latest_version: Some(release.tag_name.trim_start_matches('v').to_string()),
            notes_url: Some(release.html_url),
            ..UpdateState::idle(current_version)
        };
    }
    UpdateState {
        phase: "available".into(),
        current_version: current_version.into(),
        latest_version: Some(release.tag_name.trim_start_matches('v').to_string()),
        notes_url: Some(release.html_url.clone()),
        asset_url: pick_asset(&release.assets, platform).map(|a| a.browser_download_url.clone()),
        error: None,
    }
}

pub async fn check(current_version: &str, platform: &str) -> UpdateState {
    let client = match reqwest::Client::builder()
        .user_agent(concat!("rotrix/", env!("CARGO_PKG_VERSION")))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return UpdateState {
                phase: "error".into(),
                error: Some(error.to_string()),
                ..UpdateState::idle(current_version)
            }
        }
    };
    match client.get(RELEASES_LATEST).send().await {
        Ok(response) => match response.text().await {
            Ok(body) => state_from_release(&body, current_version, platform),
            Err(error) => UpdateState {
                phase: "error".into(),
                error: Some(error.to_string()),
                ..UpdateState::idle(current_version)
            },
        },
        Err(error) => UpdateState {
            phase: "error".into(),
            error: Some(error.to_string()),
            ..UpdateState::idle(current_version)
        },
    }
}

/// Downloads the release asset next to the running executable and leaves the
/// swap to the caller: replacing a running binary differs per platform.
pub async fn download(
    url: &str,
    dest_dir: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    let response = reqwest::get(url)
        .await
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let name = url.rsplit('/').next().unwrap_or("rotrix-update");
    let path = dest_dir.join(name);
    let bytes = response
        .bytes()
        .await
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.10", "0.1.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
        assert!(!is_newer("nightly", "0.1.0"));
    }

    #[test]
    fn state_reports_an_available_update_and_picks_the_platform_asset() {
        let body = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/SSIT2051/rotrix/releases/tag/v0.2.0",
            "assets": [
                {"name": "rotrix-0.2.0-linux-x86_64.tar.gz", "browser_download_url": "https://example.test/linux"},
                {"name": "rotrix-0.2.0-windows-x86_64.zip", "browser_download_url": "https://example.test/windows"},
                {"name": "rotrix-0.2.0-linux-x86_64.tar.gz.sha256", "browser_download_url": "https://example.test/sum"}
            ]
        }"#;
        let state = state_from_release(body, "0.1.0", "windows");
        assert_eq!(state.phase, "available");
        assert_eq!(state.latest_version.as_deref(), Some("0.2.0"));
        assert_eq!(
            state.asset_url.as_deref(),
            Some("https://example.test/windows")
        );
    }

    #[test]
    fn state_stays_idle_when_the_release_is_not_newer() {
        let body = r#"{"tag_name":"v0.1.0","html_url":"https://example.test","assets":[]}"#;
        let state = state_from_release(body, "0.1.0", "linux");
        assert_eq!(state.phase, "idle");
    }

    #[test]
    fn unreadable_payload_is_an_error_not_a_panic() {
        let state = state_from_release("not json", "0.1.0", "linux");
        assert_eq!(state.phase, "error");
        assert!(state.error.is_some());
    }
}
