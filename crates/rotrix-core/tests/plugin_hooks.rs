//! A plugin shipped on disk rewrites a task through the real `add_task` path.

use rotrix_core::settings::SettingsStore;
use rotrix_core::tasks::{AddTaskOptions, TaskManager};
use rotrix_core::EventBus;
use serde_json::json;
use std::fs;
use std::path::Path;

fn install_plugin(root: &Path, id: &str, bundle: &str) {
    let dir = root.join("plugins").join(id);
    fs::create_dir_all(dir.join("dist")).unwrap();
    fs::write(
        dir.join("motrix-plugin.json"),
        serde_json::to_string_pretty(&json!({
            "manifestVersion": 1,
            "id": id,
            "name": id,
            "version": "1.0.0",
            "engines": { "motrix": ">=2.0.0" },
            "permissions": [],
            "contributes": { "hooks": { "beforeCreate": {} } }
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(dir.join("dist").join("plugin.js"), bundle).unwrap();
    fs::write(
        root.join("plugins-state.json"),
        serde_json::to_string_pretty(&json!({
            "records": {
                id: {
                    "id": id,
                    "enabled": true,
                    "origin": "community",
                    "config": {},
                    "grants": [],
                    "order": 0,
                    "installedAt": 0
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_before_create_hook_rewrites_the_task_before_it_is_stored() {
    let home = tempfile::tempdir().unwrap();
    install_plugin(
        home.path(),
        "test.rewrite",
        r#"
import { hooks } from 'motrix:plugin-api'
hooks.beforeCreate((ctx) => {
  ctx.update({ filename: ctx.filename.replace('.iso', '.img') })
})
"#,
    );
    let store = SettingsStore::in_data_dir(home.path());
    let settings = store.load();
    let manager = TaskManager::new(store, settings, home.path().to_path_buf(), EventBus::new());

    let task = manager
        .add_task(
            vec!["https://example.test/ubuntu.iso".into()],
            AddTaskOptions::default(),
        )
        .await
        .expect("task is added");

    assert_eq!(task.filename, "ubuntu.img");
    let stored = manager.list_tasks(None, None).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].filename, "ubuntu.img");
}
