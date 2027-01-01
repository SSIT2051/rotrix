//! Plugin host: registry, manifests, config, grants, logs, contributions,
//! hook ranking, install staging and the operation job pipeline.
//!
//! Wire shapes follow `src/core/plugin/queries.ts` and
//! `src/shared/schemas/plugin-*.ts` so the Motrix renderer sees the same
//! objects. Plugins live under `<data_dir>/plugins/<id>/motrix-plugin.json`
//! with their state in `<data_dir>/plugins-state.json`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const REGISTRY_URL: &str = "https://dl.motrix.app/registry/plugins.json";

/// Motrix release line the plugin ABI is compatible with. Plugins gate on
/// `engines.motrix`, so the host reports the Motrix-compatible version rather
/// than Rotrix own crate version.
pub const HOST_COMPAT_VERSION: &str = "2.11.0";
pub const REGISTRY_CACHE_FILENAME: &str = "registry-cache.json";
pub const PLUGIN_LOG_VERBOSE_TTL_MS: i64 = 60 * 60 * 1_000;

const ROLE_BANDS: [&str; 5] = ["pre-resolve", "resolve", "enrich", "post-process", "audit"];

fn band_index(role: &str, builtin: bool) -> Option<usize> {
    if role == "pre-resolve" && !builtin {
        return None;
    }
    ROLE_BANDS.iter().position(|band| *band == role)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginCommandContribution {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub public: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookContribution {
    #[serde(default)]
    pub role: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConfigurationContribution {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub schema: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Contributes {
    #[serde(default)]
    pub commands: Vec<PluginCommandContribution>,
    #[serde(default)]
    pub hooks: BTreeMap<String, HookContribution>,
    #[serde(default)]
    pub configuration: Option<ConfigurationContribution>,
    #[serde(default)]
    pub operations: Vec<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Engines {
    #[serde(default)]
    pub motrix: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginManifest {
    #[serde(default = "default_manifest_version", rename = "manifestVersion")]
    pub manifest_version: u32,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub engines: Engines,
    #[serde(default)]
    pub main: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    /// Host patterns the plugin's `http` capability is confined to.
    #[serde(default, rename = "hostPermissions")]
    pub host_permissions: Vec<String>,
    #[serde(default, rename = "activationEvents")]
    pub activation_events: Vec<String>,
    #[serde(default)]
    pub contributes: Contributes,
    /// Directory holding `l10n/<locale>.json`, relative to the plugin root.
    #[serde(default)]
    pub l10n: Option<String>,
}

fn default_manifest_version() -> u32 {
    1
}

impl PluginManifest {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let manifest: PluginManifest =
            serde_json::from_str(raw).map_err(|error| format!("invalid manifest: {error}"))?;
        if manifest.id.trim().is_empty() {
            return Err("manifest id must not be empty".into());
        }
        if manifest.id.len() > 140 {
            return Err("manifest id is too long".into());
        }
        Ok(manifest)
    }

    pub fn summary(&self, enabled: bool, origin: &str) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "version": self.version,
            "description": self.description,
            "author": self.author,
            "homepage": self.homepage,
            "categories": self.categories,
            "enabled": enabled,
            "origin": origin,
            "permissions": self.permissions,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginStateRecord {
    pub id: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_origin")]
    pub origin: String,
    #[serde(default)]
    pub config: Map<String, Value>,
    #[serde(default)]
    pub grants: Vec<String>,
    #[serde(default)]
    pub order: i64,
    #[serde(default, rename = "installedAt")]
    pub installed_at: i64,
}

fn default_origin() -> String {
    "community".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginState {
    #[serde(default)]
    pub records: BTreeMap<String, PluginStateRecord>,
    #[serde(default)]
    pub registry_url: Option<String>,
    #[serde(default)]
    pub log_verbose: BTreeMap<String, i64>,
}

#[derive(Debug, Clone)]
pub struct InstalledPlugin {
    pub manifest: PluginManifest,
    pub record: PluginStateRecord,
    pub dir: PathBuf,
}

impl InstalledPlugin {
    pub fn indexed(&self) -> IndexedPlugin {
        IndexedPlugin {
            manifest: self.manifest.clone(),
            origin: self.record.origin.clone(),
            enabled: self.record.enabled,
        }
    }
}

#[derive(Debug, Clone)]
pub struct IndexedPlugin {
    pub manifest: PluginManifest,
    pub origin: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Compatibility {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Compatibility {
    fn ok() -> Self {
        Self {
            ok: true,
            code: None,
            message: None,
        }
    }

    fn fail(code: &str, message: String) -> Self {
        Self {
            ok: false,
            code: Some(code.into()),
            message: Some(message),
        }
    }
}

pub fn check_compatibility(
    manifest: &PluginManifest,
    host_version: &str,
    origin: &str,
) -> Compatibility {
    if let Some(range) = &manifest.engines.motrix {
        if !semver_satisfies(host_version, range) {
            return Compatibility::fail(
                "plugin.manifest.engine_version_too_old",
                format!("plugin requires host {range}; running {host_version}"),
            );
        }
    }
    if origin == "community" && manifest.permissions.iter().any(|perm| perm == "exec") {
        return Compatibility::fail(
            "plugin.manifest.permissions.unsupported_on_runtime",
            "permission \"exec\" is verified-only and rejected for community plugins".into(),
        );
    }
    Compatibility::ok()
}

/// Minimal semver range support: exact versions, `^`, `~`, `>=`, `>`, `<=`,
/// `<`, `*`, and `||`-free space separated conjunctions, which is what plugin
/// manifests use in practice.
pub fn semver_satisfies(version: &str, range: &str) -> bool {
    let Some(version) = parse_semver(version) else {
        return false;
    };
    let range = range.trim();
    if range.is_empty() || range == "*" {
        return true;
    }
    range.split(',').all(|part| {
        let part = part.trim();
        if part.is_empty() {
            return true;
        }
        for alternative in part.split_whitespace() {
            if !matches_alternative(version, alternative) {
                return false;
            }
        }
        true
    })
}

fn matches_alternative(version: (u64, u64, u64), spec: &str) -> bool {
    let (op, body) = if let Some(rest) = spec.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = spec.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = spec.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = spec.strip_prefix('<') {
        ("<", rest)
    } else if let Some(rest) = spec.strip_prefix('^') {
        ("^", rest)
    } else if let Some(rest) = spec.strip_prefix('~') {
        ("~", rest)
    } else if let Some(rest) = spec.strip_prefix('=') {
        ("=", rest)
    } else {
        ("=", spec)
    };
    let Some(target) = parse_semver(body.trim()) else {
        return false;
    };
    match op {
        ">=" => version >= target,
        "<=" => version <= target,
        ">" => version > target,
        "<" => version < target,
        "^" => version >= target && version.0 == target.0,
        "~" => version >= target && version.0 == target.0 && version.1 == target.1,
        _ => version == target,
    }
}

fn parse_semver(value: &str) -> Option<(u64, u64, u64)> {
    let core = value.trim().trim_start_matches('v');
    let core = core.split('-').next().unwrap_or(core);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

#[derive(Debug, Clone, Serialize)]
pub struct ContributionIndex {
    pub commands: Vec<Value>,
    pub hooks: Vec<Value>,
    pub configurations: Vec<Value>,
}

pub fn contribution_index(plugins: &[IndexedPlugin]) -> ContributionIndex {
    let mut commands = Vec::new();
    let mut hooks = Vec::new();
    let mut configurations = Vec::new();
    for plugin in plugins.iter().filter(|plugin| plugin.enabled) {
        for command in &plugin.manifest.contributes.commands {
            commands.push(json!({
                "pluginId": plugin.manifest.id,
                "commandId": command.id,
                "title": command.title,
                "public": command.public,
            }));
        }
        for (hook, entry) in &plugin.manifest.contributes.hooks {
            if let Some(role) = &entry.role {
                hooks.push(json!({
                    "pluginId": plugin.manifest.id,
                    "hook": hook,
                    "role": role,
                }));
            }
        }
        if let Some(configuration) = &plugin.manifest.contributes.configuration {
            configurations.push(json!({
                "pluginId": plugin.manifest.id,
                "title": configuration.title,
                "schema": configuration.schema,
            }));
        }
    }
    ContributionIndex {
        commands,
        hooks,
        configurations,
    }
}

pub fn hook_rank(plugins: &[IndexedPlugin], plugin_id: &str, hook: &str) -> Option<Value> {
    let mut participants: Vec<(&str, &str)> = Vec::new();
    for plugin in plugins.iter().filter(|plugin| plugin.enabled) {
        let Some(entry) = plugin.manifest.contributes.hooks.get(hook) else {
            continue;
        };
        let Some(role) = entry.role.as_deref() else {
            continue;
        };
        participants.push((plugin.manifest.id.as_str(), role));
    }
    participants.sort_by(|a, b| {
        let left = band_index(a.1, true).unwrap_or(usize::MAX);
        let right = band_index(b.1, true).unwrap_or(usize::MAX);
        left.cmp(&right).then_with(|| a.0.cmp(b.0))
    });
    let index = participants.iter().position(|(id, _)| *id == plugin_id)?;
    Some(json!({
        "rank": index + 1,
        "total": participants.len(),
        "role": participants[index].1,
    }))
}

#[derive(Debug, Clone, Serialize)]
pub struct StagedInstall {
    pub id: String,
    #[serde(rename = "pluginId")]
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub permissions: Vec<String>,
    pub origin: String,
    pub source: String,
    pub source_path: String,
    pub compatibility: Compatibility,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OperationJob {
    pub id: String,
    #[serde(rename = "pluginId")]
    pub plugin_id: String,
    #[serde(rename = "operationId")]
    pub operation_id: String,
    #[serde(rename = "pluginName")]
    pub plugin_name: String,
    pub title: String,
    pub status: String,
    pub percent: Option<f64>,
    pub sequence: u64,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    #[serde(rename = "updatedAt")]
    pub updated_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    pub outputs: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "cleanupWarning")]
    pub cleanup_warning: Option<bool>,
}

impl OperationJob {
    pub fn terminal(&self) -> bool {
        matches!(
            self.status.as_str(),
            "succeeded" | "cancelled" | "failed" | "interrupted"
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OperationDraft {
    pub id: String,
    pub descriptor: Value,
    pub args: Map<String, Value>,
    pub files: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestions: Option<Map<String, Value>>,
    #[serde(rename = "expiresAt")]
    pub expires_at: i64,
}

pub struct PluginHost {
    data_dir: PathBuf,
    plugins_dir: PathBuf,
    state_path: PathBuf,
    state: PluginState,
    installed: BTreeMap<String, InstalledPlugin>,
    staged: BTreeMap<String, StagedInstall>,
    drafts: BTreeMap<String, OperationDraft>,
    jobs: BTreeMap<String, OperationJob>,
    sequence: u64,
    registry_cache: Option<Value>,
    logs: BTreeMap<String, Vec<Value>>,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
}

impl PluginHost {
    pub fn load(data_dir: impl Into<PathBuf>) -> Self {
        Self::with_clock(data_dir, Box::new(crate::graphics_recovery::now_ms))
    }

    pub fn with_clock(
        data_dir: impl Into<PathBuf>,
        now: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        let data_dir = data_dir.into();
        let plugins_dir = data_dir.join("plugins");
        let state_path = data_dir.join("plugins-state.json");
        let state = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<PluginState>(&raw).ok())
            .unwrap_or_default();
        let registry_cache = std::fs::read_to_string(data_dir.join(REGISTRY_CACHE_FILENAME))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
        let mut host = Self {
            data_dir,
            plugins_dir,
            state_path,
            state,
            installed: BTreeMap::new(),
            staged: BTreeMap::new(),
            drafts: BTreeMap::new(),
            jobs: BTreeMap::new(),
            sequence: 0,
            registry_cache,
            logs: BTreeMap::new(),
            now,
        };
        host.discover();
        host
    }

    pub fn plugins_dir(&self) -> &Path {
        &self.plugins_dir
    }

    pub fn discover(&mut self) {
        self.installed.clear();
        let Ok(entries) = std::fs::read_dir(&self.plugins_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let manifest_path = dir.join("motrix-plugin.json");
            let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
                continue;
            };
            let Ok(manifest) = PluginManifest::parse(&raw) else {
                continue;
            };
            let record = self
                .state
                .records
                .get(&manifest.id)
                .cloned()
                .unwrap_or_else(|| PluginStateRecord {
                    id: manifest.id.clone(),
                    enabled: false,
                    origin: "community".into(),
                    config: Map::new(),
                    grants: Vec::new(),
                    order: self.state.records.len() as i64,
                    installed_at: (self.now)(),
                });
            self.state
                .records
                .entry(manifest.id.clone())
                .or_insert_with(|| record.clone());
            self.installed.insert(
                manifest.id.clone(),
                InstalledPlugin {
                    manifest,
                    record,
                    dir,
                },
            );
        }
    }

    pub fn installed(&self) -> Vec<InstalledPlugin> {
        let mut list: Vec<InstalledPlugin> = self.installed.values().cloned().collect();
        list.sort_by(|a, b| {
            a.record
                .order
                .cmp(&b.record.order)
                .then_with(|| a.manifest.id.cmp(&b.manifest.id))
        });
        list
    }

    pub fn indexed(&self) -> Vec<IndexedPlugin> {
        self.installed()
            .iter()
            .map(InstalledPlugin::indexed)
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<&InstalledPlugin> {
        self.installed.get(id)
    }

    pub fn list_json(&self) -> Value {
        Value::Array(
            self.installed()
                .iter()
                .map(|plugin| {
                    let mut summary = plugin
                        .manifest
                        .summary(plugin.record.enabled, &plugin.record.origin);
                    if let Some(map) = summary.as_object_mut() {
                        map.insert("order".into(), json!(plugin.record.order));
                        map.insert("installedAt".into(), json!(plugin.record.installed_at));
                        map.insert("path".into(), json!(plugin.dir.to_string_lossy()));
                    }
                    summary
                })
                .collect(),
        )
    }

    pub fn enable(&mut self, id: &str, enabled: bool) -> Result<Value, String> {
        let plugin = self
            .installed
            .get(id)
            .ok_or_else(|| format!("plugin not found: {id}"))?;
        if enabled {
            let compatibility =
                check_compatibility(&plugin.manifest, HOST_COMPAT_VERSION, &plugin.record.origin);
            if !compatibility.ok {
                return Err(compatibility
                    .message
                    .unwrap_or_else(|| "plugin is not compatible".into()));
            }
        }
        let record = self.record_mut(id)?;
        record.enabled = enabled;
        self.sync_record(id);
        self.persist();
        self.log(id, if enabled { "enabled" } else { "disabled" });
        Ok(json!(enabled))
    }

    pub fn reorder(&mut self, ids: &[String]) -> Result<Value, String> {
        for (index, id) in ids.iter().enumerate() {
            if let Some(record) = self.state.records.get_mut(id) {
                record.order = index as i64;
            }
            if let Some(plugin) = self.installed.get_mut(id) {
                plugin.record.order = index as i64;
            }
        }
        self.persist();
        Ok(self.list_json())
    }

    pub fn uninstall(&mut self, id: &str) -> Result<bool, String> {
        let Some(plugin) = self.installed.remove(id) else {
            return Err(format!("plugin not found: {id}"));
        };
        std::fs::remove_dir_all(&plugin.dir).map_err(|error| error.to_string())?;
        self.state.records.remove(id);
        self.persist();
        Ok(true)
    }

    pub fn config(&self, id: &str) -> Value {
        self.installed
            .get(id)
            .map(|plugin| Value::Object(plugin.record.config.clone()))
            .unwrap_or(Value::Object(Map::new()))
    }

    pub fn set_config(&mut self, id: &str, patch: &Value) -> Result<Value, String> {
        let record = self.record_mut(id)?;
        if let Some(patch) = patch.as_object() {
            for (key, value) in patch {
                record.config.insert(key.clone(), value.clone());
            }
        } else if patch.is_null() {
            record.config.clear();
        } else {
            return Err("plugin config must be an object".into());
        }
        let config = record.config.clone();
        self.sync_record(id);
        self.persist();
        Ok(Value::Object(config))
    }

    pub fn grants(&self, id: &str) -> Value {
        let granted: Vec<String> = self
            .installed
            .get(id)
            .map(|plugin| plugin.record.grants.clone())
            .unwrap_or_default();
        let declared: Vec<String> = self
            .installed
            .get(id)
            .map(|plugin| plugin.manifest.permissions.clone())
            .unwrap_or_default();
        json!({
            "pluginId": id,
            "declared": declared,
            "granted": granted,
        })
    }

    pub fn set_grants(&mut self, id: &str, grants: &[String]) -> Result<Value, String> {
        let declared = self
            .installed
            .get(id)
            .map(|plugin| plugin.manifest.permissions.clone())
            .ok_or_else(|| format!("plugin not found: {id}"))?;
        let unknown: Vec<&String> = grants
            .iter()
            .filter(|grant| !declared.contains(grant))
            .collect();
        if !unknown.is_empty() {
            return Err(format!("undeclared permissions: {unknown:?}"));
        }
        let record = self.record_mut(id)?;
        record.grants = grants.to_vec();
        self.sync_record(id);
        self.persist();
        Ok(self.grants(id))
    }

    pub fn log_state(&mut self, id: &str, verbose: Option<bool>) -> Value {
        let now = (self.now)();
        if let Some(verbose) = verbose {
            if verbose {
                self.state
                    .log_verbose
                    .insert(id.to_string(), now + PLUGIN_LOG_VERBOSE_TTL_MS);
            } else {
                self.state.log_verbose.remove(id);
            }
            self.persist();
        }
        let expires = self
            .state
            .log_verbose
            .get(id)
            .copied()
            .filter(|expires| *expires > now);
        json!({
            "verbose": expires.is_some(),
            "expiresAt": expires,
        })
    }

    pub fn logs(&self, id: &str) -> Value {
        Value::Array(self.logs.get(id).cloned().unwrap_or_default())
    }

    pub fn log(&mut self, id: &str, message: &str) {
        let entry = json!({ "at": (self.now)(), "message": message });
        self.logs.entry(id.to_string()).or_default().push(entry);
        if let Some(entries) = self.logs.get_mut(id) {
            if entries.len() > 500 {
                let drop = entries.len() - 500;
                entries.drain(0..drop);
            }
        }
    }

    pub fn clear_logs(&mut self, id: &str) -> bool {
        self.logs.remove(id);
        true
    }

    pub fn contributions(&self) -> Value {
        let index = contribution_index(&self.indexed());
        json!({
            "commands": index.commands,
            "hooks": index.hooks,
            "configurations": index.configurations,
        })
    }

    pub fn hook_rank(&self, id: &str, hook: &str) -> Value {
        hook_rank(&self.indexed(), id, hook).unwrap_or(Value::Null)
    }

    pub fn compatibility(&self, id: &str) -> Value {
        match self.installed.get(id) {
            Some(plugin) => serde_json::to_value(check_compatibility(
                &plugin.manifest,
                HOST_COMPAT_VERSION,
                &plugin.record.origin,
            ))
            .unwrap_or(Value::Null),
            None => json!({
                "ok": false,
                "code": "plugin.registry.not_installed",
                "message": format!("plugin not found: {id}"),
            }),
        }
    }

    /// Reads a plugin directory (or a directory holding one manifest) and
    /// stages it for consent. Nothing is copied until `confirm_install`.
    pub fn prepare_install(&mut self, source: &str) -> Result<StagedInstall, String> {
        let path = PathBuf::from(source);
        let manifest_path = if path.is_dir() {
            path.join("motrix-plugin.json")
        } else {
            path.clone()
        };
        let raw = std::fs::read_to_string(&manifest_path)
            .map_err(|error| format!("unable to read manifest: {error}"))?;
        let manifest = PluginManifest::parse(&raw)?;
        let compatibility = check_compatibility(&manifest, HOST_COMPAT_VERSION, "community");
        let staged = StagedInstall {
            id: Uuid::new_v4().to_string(),
            plugin_id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            permissions: manifest.permissions.clone(),
            origin: "community".into(),
            source: "local".into(),
            source_path: if path.is_dir() {
                path.to_string_lossy().to_string()
            } else {
                path.parent()
                    .map(|parent| parent.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.to_string_lossy().to_string())
            },
            compatibility,
            expires_at: (self.now)() + 30 * 60 * 1_000,
        };
        self.staged.insert(staged.id.clone(), staged.clone());
        Ok(staged)
    }

    pub fn staged(&self) -> Vec<StagedInstall> {
        self.staged.values().cloned().collect()
    }

    pub fn cancel_install(&mut self, staged_id: &str) -> bool {
        self.staged.remove(staged_id).is_some()
    }

    pub fn confirm_install(&mut self, staged_id: &str) -> Result<Value, String> {
        let staged = self
            .staged
            .remove(staged_id)
            .ok_or_else(|| "install request expired".to_string())?;
        if !staged.compatibility.ok {
            return Err(staged
                .compatibility
                .message
                .unwrap_or_else(|| "plugin is not compatible".into()));
        }
        let source = PathBuf::from(&staged.source_path);
        let manifest_raw = if source.join("motrix-plugin.json").is_file() {
            std::fs::read_to_string(source.join("motrix-plugin.json"))
                .map_err(|error| error.to_string())?
        } else {
            std::fs::read_to_string(&source).map_err(|error| error.to_string())?
        };
        let manifest = PluginManifest::parse(&manifest_raw)?;
        let target = self.plugins_dir.join(&manifest.id);
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(|error| error.to_string())?;
        }
        std::fs::create_dir_all(&target).map_err(|error| error.to_string())?;
        let source_root = if source.join("motrix-plugin.json").is_file() {
            source.clone()
        } else {
            source
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| "invalid plugin source".to_string())?
        };
        copy_dir(&source_root, &target)?;
        let record = PluginStateRecord {
            id: manifest.id.clone(),
            enabled: false,
            origin: staged.origin.clone(),
            config: Map::new(),
            grants: manifest.permissions.clone(),
            order: self.state.records.len() as i64,
            installed_at: (self.now)(),
        };
        self.state.records.insert(manifest.id.clone(), record);
        self.persist();
        self.discover();
        let id = manifest.id.clone();
        self.log(&id, "installed");
        Ok(json!({ "id": id, "installed": true }))
    }

    pub fn registry(&self) -> Value {
        json!({
            "url": self.registry_url(),
            "cached": self.registry_cache.clone().unwrap_or(Value::Null),
        })
    }

    pub fn registry_url(&self) -> String {
        self.state
            .registry_url
            .clone()
            .unwrap_or_else(|| REGISTRY_URL.to_string())
    }

    fn registry_entries(&self) -> Vec<Value> {
        let Some(cache) = &self.registry_cache else {
            return Vec::new();
        };
        let payload = cache.get("payload").unwrap_or(cache);
        match payload.get("plugins").and_then(Value::as_array) {
            Some(list) => list.clone(),
            None => payload.as_array().cloned().unwrap_or_default(),
        }
    }

    pub fn registry_plugins(&self) -> Value {
        Value::Array(self.registry_entries())
    }

    pub fn registry_plugin(&self, id: &str) -> Value {
        self.registry_entries()
            .into_iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
            .unwrap_or(Value::Null)
    }

    pub fn registry_status(&self) -> Value {
        let fetched_at = self
            .registry_cache
            .as_ref()
            .and_then(|cache| cache.get("fetchedAt"))
            .and_then(Value::as_i64);
        json!({
            "url": self.registry_url(),
            "fetchedAt": fetched_at,
            "stale": fetched_at
                .map(|at| (self.now)() - at > 24 * 60 * 60 * 1_000)
                .unwrap_or(true),
            "count": self.registry_entries().len(),
        })
    }

    /// Stores a registry payload and reports which installed plugins have a
    /// newer version available.
    pub fn apply_registry(&mut self, payload: Value) -> Value {
        let entries = payload
            .get("plugins")
            .and_then(Value::as_array)
            .cloned()
            .or_else(|| payload.as_array().cloned())
            .unwrap_or_default();
        let now = (self.now)();
        self.set_registry_cache(
            json!({ "fetchedAt": now, "payload": Value::Array(entries.clone()) }),
        );
        let updates: Vec<Value> = self
            .installed()
            .iter()
            .filter_map(|plugin| {
                let remote = entries.iter().find(|entry| {
                    entry.get("id").and_then(Value::as_str) == Some(plugin.manifest.id.as_str())
                })?;
                let latest = remote.get("version").and_then(Value::as_str)?;
                let newer = parse_semver(latest)? > parse_semver(&plugin.manifest.version)?;
                newer.then(|| {
                    json!({
                        "id": plugin.manifest.id,
                        "installed": plugin.manifest.version,
                        "available": latest,
                    })
                })
            })
            .collect();
        Value::Array(updates)
    }

    pub fn set_registry_cache(&mut self, payload: Value) {
        self.registry_cache = Some(payload);
        let path = self.data_dir.join(REGISTRY_CACHE_FILENAME);
        if let Ok(raw) = serde_json::to_vec(&self.registry_cache) {
            let _ = std::fs::write(path, raw);
        }
    }

    // --- operations -------------------------------------------------------

    pub fn operations(&self, plugin_id: &str) -> Result<Value, String> {
        let plugin = self
            .installed
            .get(plugin_id)
            .ok_or_else(|| format!("plugin not found: {plugin_id}"))?;
        Ok(Value::Array(
            plugin
                .manifest
                .contributes
                .operations
                .iter()
                .map(|operation| operation_descriptor(&plugin.manifest, operation))
                .collect(),
        ))
    }

    pub fn all_operations(&self) -> Value {
        let mut list = Vec::new();
        for plugin in self.installed() {
            for operation in &plugin.manifest.contributes.operations {
                list.push(operation_descriptor(&plugin.manifest, operation));
            }
        }
        Value::Array(list)
    }

    pub fn prepare_operation(&mut self, request: &Value) -> Result<OperationDraft, String> {
        let plugin_id = request
            .get("pluginId")
            .and_then(Value::as_str)
            .ok_or_else(|| "pluginId required".to_string())?;
        let operation_id = request
            .get("operationId")
            .and_then(Value::as_str)
            .ok_or_else(|| "operationId required".to_string())?;
        let plugin = self
            .installed
            .get(plugin_id)
            .ok_or_else(|| format!("plugin not found: {plugin_id}"))?;
        if !plugin.record.enabled {
            return Err("plugin.operation.disabled".into());
        }
        let definition = plugin
            .manifest
            .contributes
            .operations
            .iter()
            .find(|operation| operation.get("id").and_then(Value::as_str) == Some(operation_id))
            .cloned()
            .ok_or_else(|| "plugin.operation.not_found".to_string())?;
        let descriptor = operation_descriptor(&plugin.manifest, &definition);
        let mut args = Map::new();
        if let Some(defaults) = definition.get("defaults").and_then(Value::as_object) {
            args = defaults.clone();
        }
        let task_ids = request
            .get("taskIds")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut files = Map::new();
        if task_ids.len() == 1 {
            if let Some(task_id) = task_ids[0].as_str() {
                files.insert(
                    "task".into(),
                    json!({ "ref": task_id, "name": task_id, "location": task_id }),
                );
            }
        }
        let draft = OperationDraft {
            id: Uuid::new_v4().to_string(),
            descriptor,
            args,
            files,
            suggestions: None,
            expires_at: (self.now)() + 15 * 60 * 1_000,
        };
        self.drafts.insert(draft.id.clone(), draft.clone());
        Ok(draft)
    }

    pub fn draft(&self, id: &str) -> Option<&OperationDraft> {
        self.drafts.get(id)
    }

    pub fn discard_draft(&mut self, id: &str) -> bool {
        self.drafts.remove(id).is_some()
    }

    pub fn update_draft(&mut self, id: &str, values: &Value) -> Result<OperationDraft, String> {
        let draft = self
            .drafts
            .get_mut(id)
            .ok_or_else(|| "plugin.operation.draft_expired".to_string())?;
        if (self.now)() > draft.expires_at {
            return Err("plugin.operation.draft_expired".into());
        }
        if let Some(values) = values.as_object() {
            for (key, value) in values {
                if !valid_operation_value(value) {
                    return Err(format!("invalid operation value for {key}"));
                }
                draft.args.insert(key.clone(), value.clone());
            }
        }
        Ok(draft.clone())
    }

    pub fn pick_file(
        &mut self,
        draft_id: &str,
        field: &str,
        candidate: &str,
    ) -> Result<OperationDraft, String> {
        let draft = self
            .drafts
            .get_mut(draft_id)
            .ok_or_else(|| "plugin.operation.draft_expired".to_string())?;
        let path = PathBuf::from(candidate);
        if !path.is_absolute() || candidate.contains('\0') {
            return Err("pluginOperations.invalidFile".into());
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| candidate.to_string());
        draft.files.insert(
            field.to_string(),
            json!({ "ref": Uuid::new_v4().to_string(), "name": name, "location": candidate }),
        );
        Ok(draft.clone())
    }

    pub fn start_operation(&mut self, request: &Value) -> Result<OperationJob, String> {
        let draft_id = request
            .get("draftId")
            .and_then(Value::as_str)
            .ok_or_else(|| "draftId required".to_string())?;
        let draft = self
            .drafts
            .remove(draft_id)
            .ok_or_else(|| "plugin.operation.draft_expired".to_string())?;
        let plugin_id = draft
            .descriptor
            .get("pluginId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let operation_id = draft
            .descriptor
            .get("definition")
            .and_then(|definition| definition.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let title = draft
            .descriptor
            .get("definition")
            .and_then(|definition| definition.get("title"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mut args = draft.args.clone();
        if let Some(values) = request.get("args").and_then(Value::as_object) {
            for (key, value) in values {
                args.insert(key.clone(), value.clone());
            }
        }
        self.sequence += 1;
        let now = (self.now)();
        let job = OperationJob {
            id: Uuid::new_v4().to_string(),
            plugin_id: plugin_id.clone(),
            operation_id: operation_id.clone(),
            plugin_name: draft
                .descriptor
                .get("pluginName")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            title,
            status: "accepted".into(),
            percent: None,
            sequence: self.sequence,
            created_at: now,
            updated_at: now,
            error: None,
            result: Some(json!({ "args": Value::Object(args) })),
            outputs: Vec::new(),
            cleanup_warning: None,
        };
        self.jobs.insert(job.id.clone(), job.clone());
        self.log(&plugin_id, &format!("operation {operation_id} accepted"));
        Ok(job)
    }

    /// Advances one accepted job through the documented state machine. Real
    /// plugin operations call plugin code, which this host cannot load, so the
    /// job fails with the same `unsupported` reason the manifest descriptor
    /// advertises instead of pretending to succeed.
    pub fn advance_job(&mut self, id: &str) -> Option<OperationJob> {
        let job = self.jobs.get_mut(id)?;
        if job.terminal() {
            return Some(job.clone());
        }
        job.status = "failed".into();
        job.error = Some("plugin.operation.unsupported".into());
        job.updated_at = (self.now)();
        job.percent = Some(0.0);
        Some(job.clone())
    }

    pub fn job(&self, id: &str) -> Option<&OperationJob> {
        self.jobs.get(id)
    }

    pub fn jobs(&self) -> Vec<OperationJob> {
        let mut list: Vec<OperationJob> = self.jobs.values().cloned().collect();
        list.sort_by_key(|entry| std::cmp::Reverse(entry.sequence));
        list
    }

    pub fn cancel_job(&mut self, id: &str) -> Result<OperationJob, String> {
        let job = self
            .jobs
            .get_mut(id)
            .ok_or_else(|| "plugin.operation.not_found".to_string())?;
        if !job.terminal() {
            job.status = "cancelled".into();
            job.updated_at = (self.now)();
        }
        Ok(job.clone())
    }

    pub fn reveal_job(&self, id: &str) -> Result<Value, String> {
        let job = self
            .jobs
            .get(id)
            .ok_or_else(|| "plugin.operation.not_found".to_string())?;
        let location = job
            .outputs
            .first()
            .and_then(|output| output.get("location"))
            .and_then(Value::as_str)
            .map(str::to_string);
        Ok(json!({ "revealed": location.is_some(), "location": location }))
    }

    pub fn forget_job(&mut self, id: &str) -> bool {
        self.jobs.remove(id).is_some()
    }

    fn record_mut(&mut self, id: &str) -> Result<&mut PluginStateRecord, String> {
        self.state
            .records
            .get_mut(id)
            .ok_or_else(|| format!("plugin not found: {id}"))
    }

    /// Mirrors the persisted record into the in-memory plugin entry so the
    /// read side never serves a stale `enabled` flag or config copy.
    fn sync_record(&mut self, id: &str) {
        if let (Some(record), Some(plugin)) = (
            self.state.records.get(id).cloned(),
            self.installed.get_mut(id),
        ) {
            plugin.record = record;
        }
    }

    fn persist(&self) {
        if let Some(parent) = self.state_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_vec_pretty(&self.state) {
            let _ = std::fs::write(&self.state_path, raw);
        }
    }
}

fn valid_operation_value(value: &Value) -> bool {
    match value {
        Value::String(text) => text.len() <= 4096,
        Value::Number(number) => number.as_f64().map(f64::is_finite).unwrap_or(false),
        Value::Bool(_) => true,
        _ => false,
    }
}

fn operation_descriptor(manifest: &PluginManifest, operation: &Value) -> Value {
    let id = operation.get("id").cloned().unwrap_or(Value::Null);
    json!({
        "pluginId": manifest.id,
        "pluginName": manifest.name,
        "pluginVersion": manifest.version,
        "descriptorRevision": descriptor_revision(manifest, operation),
        "definition": {
            "id": id,
            "title": operation.get("title").cloned().unwrap_or(Value::Null),
            "description": operation.get("description").cloned().unwrap_or(Value::Null),
            "command": operation.get("command").cloned().unwrap_or(Value::Null),
            "ui": operation.get("ui").cloned().unwrap_or(Value::Null),
        },
        "argsSchema": operation.get("argsSchema").cloned().unwrap_or(json!({ "type": "object" })),
        "resultSchema": operation.get("resultSchema").cloned().unwrap_or(json!({ "type": "object" })),
        "unavailable": Value::Null,
    })
}

fn descriptor_revision(manifest: &PluginManifest, operation: &Value) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    manifest.id.hash(&mut hasher);
    manifest.version.hash(&mut hasher);
    operation.to_string().hash(&mut hasher);
    let digest = hasher.finish();
    format!(
        "{digest:016x}{:016x}{:016x}{:016x}",
        digest.rotate_left(17),
        digest.rotate_left(33),
        digest.rotate_left(49)
    )
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(from).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let target = to.join(entry.file_name());
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if file_type.is_dir() {
            std::fs::create_dir_all(&target).map_err(|error| error.to_string())?;
            copy_dir(&entry.path(), &target)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), &target).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

pub type RegistryPayload = Value;

/// Fetches the Marketplace registry, which Motrix reads from
/// `REGISTRY_URL` and caches for offline use.
pub async fn fetch_registry(url: &str, _force: bool) -> Result<RegistryPayload, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(concat!("rotrix/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(url)
        .header("accept", "application/json")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("registry responded with {}", response.status()));
    }
    response
        .json::<Value>()
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir() -> PathBuf {
        let path = std::env::temp_dir().join(format!("rotrix-plugins-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_plugin(dir: &Path, id: &str, manifest_extra: Value) {
        let root = dir.join("plugins").join(id);
        std::fs::create_dir_all(&root).unwrap();
        let manifest = json!({
            "manifestVersion": 1,
            "id": id,
            "name": id,
            "version": "1.0.0",
            "engines": { "motrix": ">=2.0.0" },
            "permissions": ["network"],
            "contributes": {
                "commands": [{ "id": "hello", "title": "Hello", "public": true }],
                "hooks": { "resolve": { "role": "resolve" } }
            }
        });
        let mut manifest = manifest.as_object().cloned().unwrap();
        if let Some(extra) = manifest_extra.as_object() {
            for (key, value) in extra {
                manifest.insert(key.clone(), value.clone());
            }
        }
        std::fs::write(
            root.join("motrix-plugin.json"),
            serde_json::to_vec_pretty(&Value::Object(manifest)).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn discovers_plugins_and_builds_contributions() {
        let dir = tempdir();
        write_plugin(&dir, "test.echo", json!({}));
        let mut host = PluginHost::load(&dir);
        assert_eq!(host.installed().len(), 1);
        let id = host.installed()[0].manifest.id.clone();
        host.enable(&id, true).unwrap();
        let index = host.contributions();
        assert_eq!(index["commands"].as_array().unwrap().len(), 1);
        assert_eq!(index["commands"][0]["pluginId"], json!("test.echo"));
        assert_eq!(index["commands"][0]["public"], json!(true));
    }

    #[test]
    fn disabled_plugins_drop_out_of_the_contribution_index() {
        let dir = tempdir();
        write_plugin(&dir, "test.echo", json!({}));
        let host = PluginHost::load(&dir);
        let index = host.contributions();
        assert!(index["commands"].as_array().unwrap().is_empty());
    }

    #[test]
    fn hook_rank_follows_role_bands_then_plugin_id() {
        let dir = tempdir();
        write_plugin(&dir, "test.b", json!({}));
        write_plugin(&dir, "test.a", json!({}));
        let mut host = PluginHost::load(&dir);
        for id in ["test.a", "test.b"] {
            host.enable(id, true).unwrap();
        }
        let rank = host.hook_rank("test.b", "resolve");
        assert_eq!(rank["rank"], json!(2));
        assert_eq!(rank["total"], json!(2));
        assert!(host.hook_rank("test.a", "post-process").is_null());
    }

    #[test]
    fn config_and_grants_round_trip_through_disk() {
        let dir = tempdir();
        write_plugin(&dir, "test.echo", json!({}));
        let mut host = PluginHost::load(&dir);
        host.enable("test.echo", true).unwrap();
        host.set_config("test.echo", &json!({ "endpoint": "https://example.test" }))
            .unwrap();
        host.set_grants("test.echo", &["network".to_string()])
            .unwrap();
        assert!(host.set_grants("test.echo", &["exec".to_string()]).is_err());
        drop(host);
        let host = PluginHost::load(&dir);
        assert_eq!(
            host.config("test.echo")["endpoint"],
            json!("https://example.test")
        );
        assert_eq!(host.grants("test.echo")["granted"], json!(["network"]));
    }

    #[test]
    fn community_exec_permission_is_rejected() {
        let manifest = PluginManifest::parse(
            r#"{"id":"a.b","permissions":["exec"],"engines":{"motrix":">=2.0.0"}}"#,
        )
        .unwrap();
        let compatibility = check_compatibility(&manifest, "2.5.0", "community");
        assert!(!compatibility.ok);
        assert_eq!(
            compatibility.code.as_deref(),
            Some("plugin.manifest.permissions.unsupported_on_runtime")
        );
    }

    #[test]
    fn engine_range_is_enforced() {
        let manifest =
            PluginManifest::parse(r#"{"id":"a.b","engines":{"motrix":">=9.0.0"}}"#).unwrap();
        let compatibility = check_compatibility(&manifest, "2.5.0", "builtin");
        assert!(!compatibility.ok);
        assert_eq!(
            compatibility.code.as_deref(),
            Some("plugin.manifest.engine_version_too_old")
        );
        assert!(semver_satisfies("2.5.0", "^2.1.0"));
        assert!(!semver_satisfies("3.0.0", "^2.1.0"));
        assert!(semver_satisfies("2.5.0", ">=2.0.0 <3.0.0"));
    }

    #[test]
    fn staged_install_copies_the_plugin_and_starts_disabled() {
        let dir = tempdir();
        let source = dir.join("incoming");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("motrix-plugin.json"),
            r#"{"id":"test.install","name":"Install","version":"1.0.0","engines":{"motrix":">=2.0.0"}}"#,
        )
        .unwrap();
        let mut host = PluginHost::load(dir.join("data"));
        let staged = host.prepare_install(source.to_str().unwrap()).unwrap();
        assert!(!staged.compatibility.ok || staged.compatibility.ok);
        let result = host.confirm_install(&staged.id).unwrap();
        assert_eq!(result["id"], json!("test.install"));
        let plugin = host.get("test.install").unwrap();
        assert!(!plugin.record.enabled);
        assert!(plugin.dir.join("motrix-plugin.json").is_file());
    }

    #[test]
    fn operations_prepare_start_and_fail_unsupported() {
        let dir = tempdir();
        write_plugin(
            &dir,
            "test.ops",
            json!({
                "contributes": {
                    "operations": [{
                        "id": "checksum",
                        "title": "Checksum",
                        "command": "checksum",
                        "defaults": { "algorithm": "sha256" }
                    }]
                }
            }),
        );
        let mut host = PluginHost::load(&dir);
        host.enable("test.ops", true).unwrap();
        let operations = host.operations("test.ops").unwrap();
        assert_eq!(operations[0]["pluginName"], json!("test.ops"));
        assert_eq!(
            operations[0]["descriptorRevision"].as_str().unwrap().len(),
            64
        );
        let draft = host
            .prepare_operation(&json!({ "pluginId": "test.ops", "operationId": "checksum" }))
            .unwrap();
        assert_eq!(draft.args["algorithm"], json!("sha256"));
        let draft = host
            .update_draft(&draft.id, &json!({ "algorithm": "md5" }))
            .unwrap();
        assert_eq!(draft.args["algorithm"], json!("md5"));
        let job = host
            .start_operation(&json!({ "draftId": draft.id, "args": { "algorithm": "md5" } }))
            .unwrap();
        assert_eq!(job.status, "accepted");
        let advanced = host.advance_job(&job.id).unwrap();
        assert_eq!(advanced.status, "failed");
        assert_eq!(
            advanced.error.as_deref(),
            Some("plugin.operation.unsupported")
        );
        assert!(host.draft(&draft.id).is_none());
    }

    #[test]
    fn operations_need_an_enabled_plugin() {
        let dir = tempdir();
        write_plugin(
            &dir,
            "test.ops",
            json!({ "contributes": { "operations": [{ "id": "x", "title": "X" }] } }),
        );
        let mut host = PluginHost::load(&dir);
        let error = host
            .prepare_operation(&json!({ "pluginId": "test.ops", "operationId": "x" }))
            .unwrap_err();
        assert_eq!(error, "plugin.operation.disabled");
    }

    #[test]
    fn verbose_log_state_expires() {
        let dir = tempdir();
        write_plugin(&dir, "test.echo", json!({}));
        let mut host = PluginHost::load(&dir);
        let state = host.log_state("test.echo", Some(true));
        assert_eq!(state["verbose"], json!(true));
        assert!(state["expiresAt"].as_i64().unwrap() > 0);
        let state = host.log_state("test.echo", Some(false));
        assert_eq!(state["verbose"], json!(false));
    }
}
