//! Tracker sources: Motrix keeps a list of URLs whose bodies are newline
//! separated tracker URLs, refreshes them on a timer and applies the union to
//! BitTorrent tasks. The fetching and merging half lives here; applying the
//! list to a live swarm still needs a BitTorrent engine (aria2 backend).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerCache {
    pub trackers: Vec<String>,
    pub updated_at: i64,
    pub sources: Vec<String>,
    pub errors: Vec<String>,
}

pub fn normalize_tracker(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let scheme_ok = lower.starts_with("udp://")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("ws://")
        || lower.starts_with("wss://");
    if !scheme_ok || trimmed.len() > 2048 {
        return None;
    }
    Some(trimmed.to_string())
}

/// Body → tracker list. One tracker per line, comments and blanks dropped.
pub fn parse_source(body: &str) -> Vec<String> {
    body.lines().filter_map(normalize_tracker).collect()
}

/// Union of every source body, sorted and deduplicated, like Motrix's merge.
pub fn merge(bodies: &[String]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for body in bodies {
        for tracker in parse_source(body) {
            set.insert(tracker);
        }
    }
    set.into_iter().collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerSyncStatus {
    pub count: usize,
    pub updated_at: i64,
    pub sources: Vec<String>,
    pub errors: Vec<String>,
}

impl From<&TrackerCache> for TrackerSyncStatus {
    fn from(cache: &TrackerCache) -> Self {
        Self {
            count: cache.trackers.len(),
            updated_at: cache.updated_at,
            sources: cache.sources.clone(),
            errors: cache.errors.clone(),
        }
    }
}

impl TrackerCache {
    pub fn status(&self) -> TrackerSyncStatus {
        TrackerSyncStatus::from(self)
    }

    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self)?)
    }
}

/// Fetches every source; a failing source is recorded, not fatal — Motrix
/// keeps the trackers it already has.
pub async fn sync(sources: &[String]) -> TrackerCache {
    let client = reqwest::Client::builder()
        .user_agent(concat!("rotrix/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .ok();
    let mut bodies = Vec::new();
    let mut errors = Vec::new();
    for source in sources {
        let Some(client) = client.as_ref() else {
            errors.push(format!("{source}: no http client"));
            continue;
        };
        match client.get(source).send().await {
            Ok(response) if response.status().is_success() => match response.text().await {
                Ok(body) => bodies.push(body),
                Err(error) => errors.push(format!("{source}: {error}")),
            },
            Ok(response) => errors.push(format!("{source}: HTTP {}", response.status())),
            Err(error) => errors.push(format!("{source}: {error}")),
        }
    }
    TrackerCache {
        trackers: merge(&bodies),
        updated_at: chrono::Utc::now().timestamp_millis(),
        sources: sources.to_vec(),
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_keeps_real_trackers_only() {
        let body = "# comment\n\nudp://tracker.example:80/announce\nhttp://other.example/a\nnot a tracker\n";
        assert_eq!(
            parse_source(body),
            vec![
                "udp://tracker.example:80/announce".to_string(),
                "http://other.example/a".to_string()
            ]
        );
    }

    #[test]
    fn merge_deduplicates_and_sorts() {
        let bodies = vec![
            "udp://b.example:1\nudp://a.example:1".to_string(),
            "udp://a.example:1\nudp://c.example:1".to_string(),
        ];
        assert_eq!(
            merge(&bodies),
            vec![
                "udp://a.example:1",
                "udp://b.example:1",
                "udp://c.example:1"
            ]
        );
    }

    #[test]
    fn cache_roundtrips_through_disk() {
        let dir = std::env::temp_dir().join(format!("rotrix-trackers-{}", std::process::id()));
        let path = dir.join("trackers.json");
        let cache = TrackerCache {
            trackers: vec!["udp://x.example:1".into()],
            updated_at: 42,
            sources: vec!["https://example.test/list".into()],
            errors: vec![],
        };
        cache.save(&path).unwrap();
        let loaded = TrackerCache::load(&path);
        assert_eq!(loaded.trackers, cache.trackers);
        assert_eq!(loaded.updated_at, 42);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Per-task tracker plans, the port of Motrix's `bt-tracker` option: the
/// renderer can push a list onto one task, and the synced source list is the
/// fallback for tasks without their own plan.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerPlans {
    #[serde(default)]
    pub default: Vec<String>,
    #[serde(default)]
    pub tasks: std::collections::BTreeMap<String, Vec<String>>,
}

impl TrackerPlans {
    pub fn path(data_dir: &std::path::Path) -> std::path::PathBuf {
        data_dir.join("tracker-plans.json")
    }

    pub fn load(data_dir: &std::path::Path) -> Self {
        std::fs::read_to_string(Self::path(data_dir))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &std::path::Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        std::fs::write(
            Self::path(data_dir),
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )
    }

    /// Task plan when one was set, otherwise the synced default list.
    pub fn plan_for(&self, task_id: &str) -> Vec<String> {
        self.tasks
            .get(task_id)
            .cloned()
            .unwrap_or_else(|| self.default.clone())
    }

    pub fn set_task(&mut self, task_id: &str, trackers: Vec<String>) {
        if trackers.is_empty() {
            self.tasks.remove(task_id);
        } else {
            self.tasks.insert(task_id.to_string(), trackers);
        }
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    #[test]
    fn plans_roundtrip_and_fall_back_to_the_default_list() {
        let dir = std::env::temp_dir().join(format!("rotrix-plans-{}", std::process::id()));
        let mut plans = TrackerPlans {
            default: vec!["udp://tracker.example:80/announce".into()],
            ..Default::default()
        };
        plans.set_task("a", vec!["https://tracker.example/announce".into()]);
        plans.save(&dir).unwrap();
        let loaded = TrackerPlans::load(&dir);
        assert_eq!(loaded.plan_for("a").len(), 1);
        assert_eq!(loaded.plan_for("b"), plans.default);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_plan_removes_the_task_entry() {
        let mut plans = TrackerPlans::default();
        plans.set_task("a", vec!["udp://t:1/announce".into()]);
        plans.set_task("a", Vec::new());
        assert!(plans.tasks.is_empty());
    }
}
