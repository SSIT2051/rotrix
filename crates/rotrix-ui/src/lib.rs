#![recursion_limit = "512"]
//! Rotrix UI: server-rendered Leptos components.
//!
//! The renderer is Rust all the way down. Leptos renders the page on the server
//! (no Node, no bundler), and a small vanilla script upgrades it with live
//! WebSocket updates. A native shell (`rotrix-desktop`) points a webview at the
//! same server, which is how Rotrix runs on Linux, Windows and macOS.

pub mod assets;
pub mod icons;
pub mod motrix;
pub mod pages;

use leptos::prelude::*;
use rotrix_core::i18n::{self, translate};
use rotrix_core::model::{EngineStatus, GlobalStats, Notification, Task};
use rotrix_core::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Downloads,
    Trackers,
    Plugins,
    Notifications,
    Settings,
}

impl Page {
    pub fn slug(self) -> &'static str {
        match self {
            Page::Dashboard => "dashboard",
            Page::Downloads => "downloads",
            Page::Trackers => "trackers",
            Page::Plugins => "plugins",
            Page::Notifications => "notifications",
            Page::Settings => "settings",
        }
    }

    pub fn nav_key(self) -> &'static str {
        match self {
            Page::Dashboard => "nav.dashboard",
            Page::Downloads => "nav.downloads",
            Page::Trackers => "nav.trackers",
            Page::Plugins => "nav.plugins",
            Page::Notifications => "nav.notifications",
            Page::Settings => "nav.settings",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Page> {
        match slug {
            "" | "dashboard" => Some(Page::Dashboard),
            "downloads" => Some(Page::Downloads),
            "trackers" => Some(Page::Trackers),
            "plugins" => Some(Page::Plugins),
            "notifications" => Some(Page::Notifications),
            "settings" => Some(Page::Settings),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ViewData {
    pub page: Page,
    pub locale: String,
    pub version: String,
    pub settings: Settings,
    pub tasks: Vec<Task>,
    pub stats: GlobalStats,
    pub engine: EngineStatus,
    pub notifications: Vec<Notification>,
    pub unread: usize,
    pub filter: String,
    pub search: String,
    pub boot_json: String,
    pub platform: String,
    /// Raw data behind the dashboard tiles, gathered from the same query
    /// handlers the renderer's RPC uses.
    pub dashboard: serde_json::Value,
}

impl ViewData {
    pub fn t(&self, key: &str) -> String {
        translate(&self.locale, key)
    }
}

pub fn is_rtl(locale: &str) -> bool {
    matches!(locale, "ar" | "fa")
}

fn t_or(data: &ViewData, key: &str, fallback: &str) -> String {
    let value = data.t(key);
    if value == key {
        fallback.to_string()
    } else {
        value
    }
}

fn nav_item(data: &ViewData, page: Page) -> impl IntoView {
    let active = data.page == page;
    let class = if active {
        "nav-item active"
    } else {
        "nav-item"
    };
    let label = data.t(page.nav_key());
    let href = format!("/{}", page.slug());
    let badge = if page == Page::Notifications && data.unread > 0 {
        Some(data.unread)
    } else if page == Page::Downloads && data.stats.active_tasks > 0 {
        Some(data.stats.active_tasks)
    } else {
        None
    };
    let icon = icons::nav_icon(page.slug()).to_string();
    view! {
        <a class=class href=href data-nav=page.slug()>
            <span style="display:contents" inner_html=icon></span>
            <span>{label}</span>
            {badge.map(|count| view! { <em class="nav-badge">{count}</em> })}
        </a>
    }
}

fn stat_strip(data: &ViewData) -> impl IntoView {
    let unit = unit_system(&data.settings.app.byte_unit_system, &data.platform);
    let down = rotrix_core::format::format_speed(data.stats.total_download_speed.into(), unit);
    let up = rotrix_core::format::format_speed(data.stats.total_upload_speed.into(), unit);
    let limit = if data.settings.speed_limit.base.download > 0 {
        rotrix_core::format::format_speed_limit(
            data.settings.speed_limit.base.download.into(),
            unit,
        )
    } else {
        data.t("settings.downloads.speedLimit.unlimited")
    };
    view! {
        <div class="stat-strip">
            <div class="stat"><span class="label">{data.t("panel.downloads.stats.downSpeed")}</span>
                <span class="value down" data-stat="down">{down}</span></div>
            <div class="stat"><span class="label">{data.t("panel.downloads.stats.upSpeed")}</span>
                <span class="value up" data-stat="up">{up}</span></div>
            <div class="stat"><span class="label">{data.t("panel.downloads.tab.active")}</span>
                <span class="value" data-stat="active">{data.stats.active_tasks}</span></div>
            <div class="stat"><span class="label">{data.t("settings.downloads.speedLimit.title")}</span>
                <span class="value" data-stat="limit">{limit}</span></div>
        </div>
    }
}

pub fn unit_system(preference: &str, platform: &str) -> rotrix_core::format::UnitSystem {
    rotrix_core::format::UnitSystem::resolve(preference, platform)
}

fn add_task_dialog(data: &ViewData) -> impl IntoView {
    let save_dir = data.settings.app.default_save_dir.clone();
    let hint = {
        let label = data.t("panel.addTask.urls");
        if label.starts_with("panel.") {
            "Links (one per line)".to_string()
        } else {
            label
        }
    };
    let title = t_or(data, "chrome.newTask", "New task");
    let name_label = data.t("common.name");
    let dir_label = data.t("settings.general.defaultSaveDir");
    let cancel = data.t("common.cancel");
    let submit = data.t("common.download");
    view! {
        <dialog data-add-dialog>
            <form method="dialog">
                <div class="dialog-head">{title}</div>
                <div class="dialog-body">
                    <div class="field">
                        <label>"URL / Magnet / Torrent"</label>
                        <textarea name="uris" rows="4" placeholder="https://…&#10;magnet:?xt=urn:btih:…"></textarea>
                        <span class="hint">{hint}</span>
                    </div>
                    <div class="field">
                        <label>{name_label}</label>
                        <input type="text" name="filename" placeholder="(optional)"/>
                    </div>
                    <div class="field">
                        <label>{dir_label}</label>
                        <input type="text" name="saveDir" value=save_dir/>
                    </div>
                    <div class="hint">
                        "BitTorrent and magnet links need the aria2 backend (Settings → Engine)."
                    </div>
                </div>
                <div class="dialog-actions">
                    <button type="button" class="btn ghost" data-cancel>{cancel}</button>
                    <button type="submit" class="btn primary">{submit}</button>
                </div>
            </form>
        </dialog>
    }
}

/// Render a full page to an HTML string.
pub fn render(data: &ViewData) -> String {
    let brand_icon = icons::BRAND.to_string();
    let title = format!("{} · Rotrix", data.t(data.page.nav_key()));
    let theme = data.settings.app.theme.clone();
    let lang = data.locale.clone();
    let dir = if is_rtl(&data.locale) { "rtl" } else { "ltr" };
    let pages = [
        Page::Dashboard,
        Page::Downloads,
        Page::Trackers,
        Page::Notifications,
        Page::Settings,
    ];
    let nav_views = pages
        .into_iter()
        .map(|page| nav_item(data, page).into_any())
        .collect_view();
    let title_h1 = data.t(data.page.nav_key());
    let add_label = t_or(data, "chrome.newTask", "New task");
    let stats = stat_strip(data).into_any();
    let body = pages::page_body(data).into_any();
    let dialog = add_task_dialog(data).into_any();
    let boot = data.boot_json.clone();
    let footer = format!("Rotrix {} · {}", data.version, data.engine.backend.as_str());

    let html = view! {
        <html lang=lang dir=dir data-theme=theme>
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>{title}</title>
                <link rel="icon" href="/assets/favicon.svg" type="image/svg+xml"/>
                <link rel="stylesheet" href="/assets/app.css"/>
            </head>
            <body>
                <div class="app">
                    <aside class="sidebar">
                        <a class="brand" href="/">
                            <span class="brand-mark" style="display:grid" inner_html=brand_icon></span>
                            <span>"Rotrix"<small>"Motrix, in Rust"</small></span>
                        </a>
                        {nav_views}
                        <div class="sidebar-footer">{footer}</div>
                    </aside>
                    <div class="main">
                        <header class="topbar">
                            <h1>{title_h1}</h1>
                            <span class="spacer"></span>
                            {stats}
                            <button class="btn primary" data-open-add>
                                <span style="display:contents" inner_html=icons::PLUS.to_string()></span>
                                {add_label}
                            </button>
                        </header>
                        <main class="content">{body}</main>
                    </div>
                </div>
                {dialog}
                <div class="toast-stack"></div>
                <script inner_html=format!("window.__ROTRIX__ = {boot};")></script>
                <script src="/assets/app.js" defer></script>
            </body>
        </html>
    }
    .to_html();

    format!("<!DOCTYPE html>{html}")
}

/// Escape a JSON payload so it can live inside a `<script>` element.
pub fn boot_script(boot: &serde_json::Value) -> String {
    serde_json::to_string(boot)
        .unwrap_or_else(|_| "{}".into())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

/// Labels the client script uses, resolved from the Motrix locale catalogue.
pub fn client_labels(locale: &str) -> serde_json::Value {
    let keys = [
        ("left", "panel.downloads.column.eta"),
        ("connections", "panel.downloads.column.connections"),
        ("pause", "panel.downloads.status.paused"),
        ("resume", "panel.downloads.status.downloading"),
        ("remove", "common.remove"),
        ("open", "common.download"),
        ("unlimited", "settings.downloads.speedLimit.unlimited"),
        ("taskAdded", "panel.downloads.empty.noTasksCta"),
        ("settingsSaved", "common.save"),
        ("openingFile", "common.name"),
    ];
    let mut map = serde_json::Map::new();
    for (alias, key) in keys {
        map.insert(alias.to_string(), serde_json::json!(translate(locale, key)));
    }
    serde_json::Value::Object(map)
}

pub fn locale_list() -> Vec<&'static str> {
    i18n::SUPPORTED_LOCALES.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rotrix_core::model::{EngineBackend, TaskStatus};

    fn data() -> ViewData {
        let mut settings = Settings::default().normalized();
        settings.app.default_save_dir = "/downloads".into();
        ViewData {
            page: Page::Downloads,
            locale: "en-US".into(),
            version: "0.1.0".into(),
            settings,
            tasks: vec![],
            stats: GlobalStats::default(),
            engine: EngineStatus::stopped(EngineBackend::Native, 16800, 21301),
            notifications: vec![],
            unread: 0,
            filter: "all".into(),
            search: String::new(),
            boot_json: "{}".into(),
            platform: "Linux".into(),
            dashboard: serde_json::json!({}),
        }
    }

    #[test]
    fn renders_shell_and_navigation() {
        let html = render(&data());
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("Rotrix"));
        assert!(html.contains("data-nav=\"downloads\""));
        assert!(html.contains("/assets/app.css"));
        assert!(html.contains("data-stat=\"down\""));
        assert!(html.contains("data-add-dialog"));
    }

    #[test]
    fn downloads_page_renders_task_rows() {
        let mut view = data();
        let mut task = Task::new(
            "t1".into(),
            "t1".into(),
            vec!["https://example.com/ubuntu.iso".into()],
            "/downloads".into(),
            "ubuntu.iso".into(),
        );
        task.status = TaskStatus::Downloading;
        task.total_bytes = 1000;
        task.downloaded_bytes = 500;
        task.download_speed = 100;
        task.recompute();
        view.tasks = vec![task];
        let html = render(&view);
        assert!(html.contains("data-task-id=\"t1\""));
        assert!(html.contains("50.0%"));
    }

    #[test]
    fn rtl_locales_switch_direction() {
        let mut view = data();
        view.locale = "ar".into();
        assert!(render(&view).contains("dir=\"rtl\""));
    }

    #[test]
    fn boot_script_cannot_break_out() {
        let escaped = boot_script(&serde_json::json!({"x": "</script><script>alert(1)"}));
        assert!(!escaped.contains("</script>"));
    }
}
