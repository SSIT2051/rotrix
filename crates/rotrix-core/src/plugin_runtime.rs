//! The plugin runtime the task manager drives: one QuickJS lane per enabled
//! plugin, hooks dispatched in the order Motrix ranks them.
//!
//! `plugins::PluginHost` (the registry) owns installation, manifests, grants and
//! the contribution surface. This module owns execution: it boots a lane for
//! every installed, enabled plugin that ships `dist/plugin.js`, runs the four
//! task hooks, and hands the effects back so a pre-hook can rewrite a task
//! before it is created.

use crate::plugin_capabilities::{ConfigHost, I18nHost, NotifyHost};
use crate::plugin_host::{
    HookName, HookOutcome, MetadataOp, PluginError, PluginHost, PluginLaunch, PluginLimits,
};
use crate::plugins::{PluginHost as PluginRegistry, PluginManifest};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The bundle Motrix evaluates for a plugin.
pub const BUNDLE_PATH: &str = "dist/plugin.js";

/// A hook outcome with the plugin it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginEffect {
    pub plugin_id: String,
    pub outcome: HookOutcome,
}

/// One running plugin lane plus its registry rank.
struct Lane {
    host: PluginHost,
    order: i64,
}

pub struct PluginRuntime {
    lanes: Arc<Mutex<BTreeMap<String, Lane>>>,
    /// Plugins that could not be started, with the reason. Motrix keeps a failed
    /// plugin in the registry and reports it, so the same here.
    failures: Arc<Mutex<BTreeMap<String, PluginError>>>,
    limits: PluginLimits,
    /// The locale plugin lanes resolve `i18n.t` against.
    language: String,
    /// Desktop notifications, when the runtime has them.
    notify: Arc<NotifyHost>,
    /// The app's proxy route, which plugin HTTP requests are pinned to.
    managed_proxy: Option<String>,
    /// The detected ffmpeg, shared by every lane.
    ffmpeg: Arc<crate::ffmpeg::FfmpegHost>,
}

impl PluginRuntime {
    pub fn new(limits: PluginLimits) -> Self {
        Self {
            lanes: Arc::new(Mutex::new(BTreeMap::new())),
            failures: Arc::new(Mutex::new(BTreeMap::new())),
            limits,
            language: "en-US".to_string(),
            notify: Arc::new(NotifyHost::unavailable()),
            managed_proxy: None,
            ffmpeg: Arc::new(crate::ffmpeg::FfmpegHost::detect_on_path()),
        }
    }

    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = language.into();
        self
    }

    /// The server runtime has no notification surface; the desktop shell passes
    /// an available `NotifyHost` here.
    pub fn with_notify(mut self, notify: Arc<NotifyHost>) -> Self {
        self.notify = notify;
        self
    }

    /// The app-level proxy plugins go through; a plugin can never pick one.
    pub fn with_managed_proxy(mut self, proxy: Option<String>) -> Self {
        self.managed_proxy = proxy.filter(|proxy| !proxy.trim().is_empty());
        self
    }

    /// Boot every installed, enabled plugin under `<data_dir>/plugins`.
    pub fn load(&self, data_dir: &Path) -> usize {
        let registry = PluginRegistry::load(data_dir);
        self.load_from(&registry)
    }

    pub fn load_from(&self, registry: &PluginRegistry) -> usize {
        let mut started = 0;
        for installed in registry.installed() {
            if !installed.record.enabled {
                continue;
            }
            let id = installed.manifest.id.clone();
            let order = installed.record.order;
            match self.start_lane(
                &id,
                &installed.manifest,
                registry.plugins_dir(),
                order,
                &installed.record.config,
            ) {
                Ok(()) => started += 1,
                Err(error) => {
                    if let Ok(mut failures) = self.failures.lock() {
                        failures.insert(id, error);
                    }
                }
            }
        }
        started
    }

    fn start_lane(
        &self,
        id: &str,
        manifest: &PluginManifest,
        plugins_dir: &Path,
        order: i64,
        stored_config: &Map<String, Value>,
    ) -> Result<(), PluginError> {
        let plugin_dir = plugins_dir.join(id);
        let bundle_path = plugin_dir.join(BUNDLE_PATH);
        let bundle = std::fs::read_to_string(&bundle_path)
            .map_err(|error| PluginError::Thrown(format!("{}: {error}", bundle_path.display())))?;
        let mut permissions: Vec<String> = manifest.permissions.clone();
        permissions.sort();
        permissions.dedup();
        let (current, fallback) =
            I18nHost::snapshot(&plugin_dir, manifest.l10n.as_deref(), &self.language);
        let launch = PluginLaunch {
            plugin_id: id.to_string(),
            bundle,
            permissions,
            limits: self.limits.clone(),
            storage_root: plugin_dir.join("storage"),
            config: ConfigHost::new(
                stored_config.clone(),
                Self::configuration_defaults(manifest),
                Self::configuration_secrets(manifest),
            ),
            i18n: I18nHost::new(&self.language, current, fallback),
            notify: self.notify.clone(),
            ffmpeg: self.ffmpeg.clone(),
            http: crate::http::HttpHost::new(
                Some(crate::http::CookieJar::load(&plugin_dir, id)),
                manifest.host_permissions.clone(),
                self.managed_proxy.clone(),
            ),
        };
        let host = PluginHost::start_with(launch)?;
        if let Ok(mut lanes) = self.lanes.lock() {
            lanes.insert(id.to_string(), Lane { host, order });
        }
        Ok(())
    }

    /// The manifest's `contributes.configuration.schema`: every property's
    /// `default` becomes the fallback `config.get` resolves.
    fn configuration_defaults(manifest: &PluginManifest) -> Map<String, Value> {
        let Some(configuration) = &manifest.contributes.configuration else {
            return Map::new();
        };
        let mut defaults = Map::new();
        if let Some(properties) = configuration
            .schema
            .get("properties")
            .and_then(Value::as_object)
        {
            for (key, property) in properties {
                if let Some(default) = property.get("default") {
                    defaults.insert(key.clone(), default.clone());
                }
            }
        }
        defaults
    }

    /// Properties the schema marks `secret: true`, which the host decrypts.
    fn configuration_secrets(manifest: &PluginManifest) -> Vec<String> {
        let Some(configuration) = &manifest.contributes.configuration else {
            return Vec::new();
        };
        let Some(properties) = configuration
            .schema
            .get("properties")
            .and_then(Value::as_object)
        else {
            return Vec::new();
        };
        properties
            .iter()
            .filter(|(_, property)| {
                property
                    .get("secret")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    pub fn running(&self) -> Vec<String> {
        self.lanes
            .lock()
            .map(|lanes| lanes.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn failures(&self) -> BTreeMap<String, PluginError> {
        self.failures
            .lock()
            .map(|failures| failures.clone())
            .unwrap_or_default()
    }

    /// Run `hook` on every lane, in plugin order, and collect the effects.
    ///
    /// A plugin that throws is reported and skipped: one bad plugin never stops
    /// a task, which is what Motrix's hook chain does.
    pub fn run_hook(
        &self,
        hook: HookName,
        payload: &Value,
        metadata: &Map<String, Value>,
    ) -> Vec<PluginEffect> {
        let lanes = match self.lanes.lock() {
            Ok(lanes) => lanes,
            Err(poisoned) => poisoned.into_inner(),
        };
        let mut ordered: Vec<(&String, &Lane)> = lanes.iter().collect();
        ordered.sort_by(|(left_id, left), (right_id, right)| {
            left.order
                .cmp(&right.order)
                .then_with(|| left_id.cmp(right_id))
        });
        let mut effects: Vec<PluginEffect> = Vec::new();
        for (id, lane) in ordered {
            let mut current_metadata = metadata.clone();
            for effect in effects.iter() {
                apply_metadata(&mut current_metadata, &effect.outcome);
            }
            match lane
                .host
                .invoke_hook(hook, payload.clone(), current_metadata)
            {
                Ok(outcome) if outcome.handled => effects.push(PluginEffect {
                    plugin_id: id.clone(),
                    outcome,
                }),
                Ok(_) => {}
                Err(error) => {
                    if let Ok(mut failures) = self.failures.lock() {
                        failures.insert(id.clone(), error);
                    }
                }
            }
        }
        effects
    }

    /// Run a plugin command by id.
    pub fn execute_command(&self, plugin_id: &str, command: &str, args: Value) -> Option<Value> {
        let lanes = match self.lanes.lock() {
            Ok(lanes) => lanes,
            Err(poisoned) => poisoned.into_inner(),
        };
        let lane = lanes.get(plugin_id)?;
        lane.host.execute_command(command, args).ok()
    }

    pub fn deactivate_all(&self) {
        let mut lanes = match self.lanes.lock() {
            Ok(lanes) => lanes,
            Err(poisoned) => poisoned.into_inner(),
        };
        for (_, mut lane) in std::mem::take(&mut *lanes) {
            let _ = lane.host.deactivate();
        }
    }
}

fn apply_metadata(metadata: &mut Map<String, Value>, outcome: &HookOutcome) {
    for op in &outcome.metadata {
        match op {
            MetadataOp::Set { key, value } => {
                metadata.insert(key.clone(), value.clone());
            }
            MetadataOp::Delete { key } => {
                metadata.remove(key);
            }
        }
    }
}

/// Merge every pre-hook patch into one object, later plugins winning, which is
/// the chain Motrix applies before a task is created.
pub fn merged_patch(effects: &[PluginEffect]) -> Map<String, Value> {
    let mut patch = Map::new();
    for effect in effects {
        for (key, value) in &effect.outcome.patch {
            patch.insert(key.clone(), value.clone());
        }
    }
    patch
}

/// The payload a `beforeCreate` hook receives, shaped like Motrix's
/// `BeforeCreateHttpContextDTO`.
pub fn before_create_payload(task: &crate::model::Task) -> Value {
    json!({
        "taskId": task.id,
        "uris": task.uris,
        "filename": task.filename,
        "saveDir": task.save_dir,
        "category": task.category,
        "metadata": {},
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write_plugin(root: &Path, id: &str, enabled: bool, bundle: &str, permissions: &[&str]) {
        let dir = root.join("plugins").join(id);
        fs::create_dir_all(dir.join("dist")).unwrap();
        let manifest = json!({
            "manifestVersion": 1,
            "id": id,
            "name": id,
            "version": "1.0.0",
            "engines": { "motrix": ">=2.0.0" },
            "permissions": permissions,
            "contributes": { "hooks": { "beforeCreate": {} } }
        });
        fs::write(
            dir.join("motrix-plugin.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(dir.join("dist").join("plugin.js"), bundle).unwrap();
        let state_path = root.join("plugins-state.json");
        let mut state: Value = fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_else(|| json!({ "records": {} }));
        state["records"][id] = json!({
            "id": id,
            "enabled": enabled,
            "origin": "community",
            "config": {},
            "grants": [],
            "order": 0,
            "installedAt": 0
        });
        fs::write(&state_path, serde_json::to_string_pretty(&state).unwrap()).unwrap();
    }

    fn write_plugin_with_manifest(
        root: &Path,
        id: &str,
        bundle: &str,
        manifest_extra: Value,
        config: Value,
    ) {
        let dir = root.join("plugins").join(id);
        fs::create_dir_all(dir.join("dist")).unwrap();
        let mut manifest = json!({
            "manifestVersion": 1,
            "id": id,
            "name": id,
            "version": "1.0.0",
            "engines": { "motrix": ">=2.0.0" },
            "permissions": [],
            "contributes": { "hooks": { "beforeCreate": {} } }
        });
        if let Some(extra) = manifest_extra.as_object() {
            for (key, value) in extra {
                manifest[key] = value.clone();
            }
        }
        fs::write(
            dir.join("motrix-plugin.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(dir.join("dist").join("plugin.js"), bundle).unwrap();
        let state_path = root.join("plugins-state.json");
        let mut state: Value = fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_else(|| json!({ "records": {} }));
        state["records"][id] = json!({
            "id": id,
            "enabled": true,
            "origin": "community",
            "config": config,
            "grants": [],
            "order": 0,
            "installedAt": 0
        });
        fs::write(&state_path, serde_json::to_string_pretty(&state).unwrap()).unwrap();
    }

    #[test]
    fn an_enabled_plugin_boots_and_rewrites_the_task() {
        let home = tempfile::tempdir().unwrap();
        write_plugin(
            home.path(),
            "demo.rename",
            true,
            r#"
import { hooks } from 'motrix:plugin-api'
hooks.beforeCreate((ctx) => {
  ctx.metadata.set('seen', ctx.filename)
  ctx.update({ filename: ctx.filename + '.renamed' })
})
"#,
            &[],
        );
        let runtime = PluginRuntime::new(PluginLimits::default());
        assert_eq!(runtime.load(home.path()), 1);
        assert_eq!(runtime.running(), vec!["demo.rename".to_string()]);
        let effects = runtime.run_hook(
            HookName::BeforeCreate,
            &json!({ "filename": "file.iso" }),
            &Map::new(),
        );
        assert_eq!(effects.len(), 1);
        let patch = merged_patch(&effects);
        assert_eq!(patch.get("filename"), Some(&json!("file.iso.renamed")));
        assert_eq!(
            effects[0].outcome.metadata,
            vec![MetadataOp::Set {
                key: "seen".into(),
                value: json!("file.iso")
            }]
        );
    }

    #[test]
    fn a_disabled_plugin_never_boots() {
        let home = tempfile::tempdir().unwrap();
        write_plugin(home.path(), "demo.off", false, "export {}", &[]);
        let runtime = PluginRuntime::new(PluginLimits::default());
        assert_eq!(runtime.load(home.path()), 0);
        assert!(runtime.running().is_empty());
    }

    #[test]
    fn a_broken_bundle_is_reported_and_does_not_stop_the_others() {
        let home = tempfile::tempdir().unwrap();
        write_plugin(
            home.path(),
            "demo.broken",
            true,
            "throw new Error('boom')",
            &[],
        );
        write_plugin(
            home.path(),
            "demo.good",
            true,
            r#"
import { hooks } from 'motrix:plugin-api'
hooks.beforeCreate((ctx) => { ctx.update({ ok: true }) })
"#,
            &[],
        );
        let runtime = PluginRuntime::new(PluginLimits::default());
        assert_eq!(runtime.load(home.path()), 1);
        assert!(runtime.failures().contains_key("demo.broken"));
        let effects = runtime.run_hook(HookName::BeforeCreate, &json!({}), &Map::new());
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].plugin_id, "demo.good");
    }

    #[test]
    fn hooks_are_chained_so_later_plugins_see_earlier_metadata() {
        let home = tempfile::tempdir().unwrap();
        write_plugin(
            home.path(),
            "demo.a",
            true,
            r#"
import { hooks } from 'motrix:plugin-api'
hooks.beforeCreate((ctx) => { ctx.metadata.set('stage', 'a') })
"#,
            &[],
        );
        write_plugin(
            home.path(),
            "demo.b",
            true,
            r#"
import { hooks } from 'motrix:plugin-api'
hooks.beforeCreate((ctx) => { ctx.update({ saw: ctx.metadata.getAll() }) })
"#,
            &[],
        );
        let runtime = PluginRuntime::new(PluginLimits::default());
        assert_eq!(runtime.load(home.path()), 2);
        let effects = runtime.run_hook(HookName::BeforeCreate, &json!({}), &Map::new());
        assert_eq!(effects.len(), 2);
        let second = effects
            .iter()
            .find(|effect| effect.plugin_id == "demo.b")
            .expect("second plugin ran");
        assert_eq!(
            second.outcome.patch.get("saw"),
            Some(&json!({ "stage": "a" }))
        );
    }

    #[test]
    fn a_command_registered_by_a_plugin_runs_through_the_runtime() {
        let home = tempfile::tempdir().unwrap();
        write_plugin(
            home.path(),
            "demo.cmd",
            true,
            r#"
import { commands } from 'motrix:plugin-api'
commands.register('demo.cmd.ping', (args) => ({ pong: args && args.n ? args.n : 0 }))
"#,
            &[],
        );
        let runtime = PluginRuntime::new(PluginLimits::default());
        assert_eq!(runtime.load(home.path()), 1);
        let value = runtime
            .execute_command("demo.cmd", "demo.cmd.ping", json!({ "n": 2 }))
            .expect("command answers");
        assert_eq!(value, json!({ "pong": 2 }));
    }

    #[test]
    fn config_defaults_i18n_and_storage_reach_the_bundle() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("plugins/test.config");
        write_plugin_with_manifest(
            root.path(),
            "test.config",
            r#"
import { hooks, config, i18n, fs, log } from 'motrix:plugin-api'
hooks.beforeCreate(async (ctx) => {
  const quality = await config.get('quality')
  let tokenError = null
  try { await config.get('token') } catch (error) { tokenError = error.code }
  await fs.storage.write('seen.txt', 'yes')
  ctx.update({
    quality: quality,
    tokenError: tokenError,
    label: i18n.t('label', { name: 'Ada' }),
    language: i18n.language,
  })
})
"#,
            json!({
                "l10n": "l10n",
                "permissions": ["fs.storage"],
                "contributes": {
                    "hooks": { "beforeCreate": {} },
                    "configuration": {
                        "title": "Config",
                        "schema": {
                            "type": "object",
                            "properties": {
                                "quality": { "type": "string", "default": "high" },
                                "token": { "type": "string", "secret": true }
                            }
                        }
                    }
                }
            }),
            json!({ "token": "stored" }),
        );
        fs::create_dir_all(dir.join("l10n")).unwrap();
        fs::write(
            dir.join("l10n/de-DE.json"),
            r#"{ "label": "Etikett {{name}}" }"#,
        )
        .unwrap();
        fs::write(
            dir.join("l10n/en-US.json"),
            r#"{ "label": "Label {{name}}" }"#,
        )
        .unwrap();

        let runtime = PluginRuntime::new(PluginLimits::default()).with_language("de-DE");
        let started = runtime.load(root.path());
        assert_eq!(started, 1);
        let effects = runtime.run_hook(HookName::BeforeCreate, &json!({}), &Map::new());
        assert_eq!(effects.len(), 1);
        let patch = &effects[0].outcome.patch;
        assert_eq!(patch.get("quality"), Some(&json!("high")));
        assert_eq!(patch.get("label"), Some(&json!("Etikett Ada")));
        assert_eq!(patch.get("language"), Some(&json!("de-DE")));
        assert!(dir.join("storage/seen.txt").is_file());
        // A secret with no decryptor is reported rather than handed over raw,
        // which is what Motrix does without a SecretStore.
        assert_eq!(
            patch.get("tokenError"),
            Some(&json!("plugin.lifecycle.secrets_seed_missing"))
        );
    }
}
