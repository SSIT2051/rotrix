//! Page bodies. Each page mirrors a Motrix renderer route
//! (`src/renderer/routes/{dashboard,downloads,settings,trackers,notifications}`).

use crate::icons;
use crate::unit_system;
use crate::{Page, ViewData};
use leptos::prelude::*;
use rotrix_core::format::{format_bytes, format_speed, share_ratio};
use rotrix_core::model::{NotificationLevel, Task, TaskStatus};

fn t_or(data: &ViewData, key: &str, fallback: &str) -> String {
    let value = data.t(key);
    if value == key {
        fallback.to_string()
    } else {
        value
    }
}

fn status_label(data: &ViewData, status: TaskStatus) -> String {
    let key = match status {
        TaskStatus::Queued => "panel.downloads.status.queued",
        TaskStatus::FetchingMetadata => "panel.downloads.status.fetchingMetadata",
        TaskStatus::MetadataReady => "panel.downloads.status.metadataReady",
        TaskStatus::Downloading => "panel.downloads.status.downloading",
        TaskStatus::Finalizing => "panel.downloads.status.finalizing",
        TaskStatus::Seeding => "panel.downloads.status.seeding",
        TaskStatus::Paused => "panel.downloads.status.paused",
        TaskStatus::Completed => "panel.downloads.status.completed",
        TaskStatus::Error => "panel.downloads.status.error",
        TaskStatus::Removed => "panel.downloads.status.removed",
    };
    let fallback = match status {
        TaskStatus::Completed => "Completed",
        TaskStatus::Error => "Error",
        TaskStatus::Paused => "Paused",
        TaskStatus::Queued => "Queued",
        TaskStatus::Downloading => "Downloading",
        TaskStatus::Seeding => "Seeding",
        TaskStatus::Finalizing => "Finalizing",
        TaskStatus::FetchingMetadata => "Fetching",
        TaskStatus::MetadataReady => "Ready",
        TaskStatus::Removed => "Removed",
    };
    t_or(data, key, fallback)
}

fn badge_class(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Completed => "badge done",
        TaskStatus::Error => "badge failed",
        TaskStatus::Paused => "badge paused",
        TaskStatus::Downloading | TaskStatus::Seeding | TaskStatus::Finalizing => "badge active",
        _ => "badge",
    }
}

fn task_icon(task: &Task) -> (&'static str, &'static str) {
    match task.status {
        TaskStatus::Completed => ("task-icon done", icons::CHECK),
        TaskStatus::Error => ("task-icon failed", icons::WARNING),
        _ if task.kind == rotrix_core::model::TaskKind::Bt => ("task-icon bt", icons::TRACKERS),
        _ => ("task-icon", icons::DOWNLOAD),
    }
}

fn task_row(data: &ViewData, task: &Task) -> impl IntoView {
    let unit = unit_system(&data.settings.app.byte_unit_system, &data.platform);
    let (icon_class, icon_svg) = task_icon(task);
    let label = status_label(data, task.status);
    let badge = badge_class(task.status);
    let progress_class = match task.status {
        TaskStatus::Completed => "progress done",
        TaskStatus::Error => "progress failed",
        _ => "progress",
    };
    let percent = format!("{:.1}%", (task.progress * 100.0).clamp(0.0, 100.0));
    let width = format!("width:{percent}");
    let size = if task.total_bytes > 0 {
        format!(
            "{} / {}",
            format_bytes(task.downloaded_bytes.into(), unit, 2),
            format_bytes(task.total_bytes.into(), unit, 2)
        )
    } else {
        format_bytes(task.downloaded_bytes.into(), unit, 2)
    };
    let active = matches!(
        task.status,
        TaskStatus::Downloading | TaskStatus::Seeding | TaskStatus::Finalizing
    );
    let speed = if active {
        Some(format_speed(task.download_speed.into(), unit))
    } else {
        None
    };
    let eta = if active && task.eta_seconds > 0 {
        Some(format_eta(task.eta_seconds))
    } else {
        None
    };
    let connections = if active && task.connections > 0 {
        Some(task.connections)
    } else {
        None
    };
    let error = task.error_message.clone();
    let paused = task.status == TaskStatus::Paused;
    let terminal = matches!(task.status, TaskStatus::Completed | TaskStatus::Error);
    let id = task.id.clone();
    let name = task.filename.clone();
    let name_attr = name.clone();
    let ratio = if task.kind == rotrix_core::model::TaskKind::Bt {
        Some(format!(
            "{:.2}",
            share_ratio(task.uploaded_bytes, task.total_bytes)
        ))
    } else {
        None
    };
    view! {
        <div class="task" data-task-id=id>
            <div class=icon_class inner_html=icon_svg.to_string()></div>
            <div class="task-main">
                <div class="task-title">
                    <span class="task-name" title=name_attr>{name}</span>
                    <span class=badge>{label}</span>
                </div>
                <div class=progress_class><span style=width></span></div>
                <div class="task-meta">
                    <span>{size}</span>
                    {speed.map(|value| view! { <span><strong>{value}</strong></span> })}
                    {eta.map(|value| view! { <span>{value}</span> })}
                    {connections.map(|value| view! { <span>{value}</span> })}
                    {ratio.map(|value| view! { <span>"ratio "{value}</span> })}
                    {error.map(|value| view! { <span>{value}</span> })}
                </div>
            </div>
            <div class="task-actions">
                {if terminal {
                    view! { <button class="btn icon ghost" data-action="open" title="Open"></button> }.into_any()
                } else if paused {
                    view! { <button class="btn icon ghost" data-action="resume" title="Resume">"▶"</button> }.into_any()
                } else {
                    view! { <button class="btn icon ghost" data-action="pause" title="Pause">"❚❚"</button> }.into_any()
                }}
                <button class="btn icon ghost" data-action="remove" title="Remove">"✕"</button>
            </div>
        </div>
    }
}

fn format_eta(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else if seconds < 86_400 {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    } else {
        format!("{}d {}h", seconds / 86_400, (seconds % 86_400) / 3600)
    }
}

fn empty_state(data: &ViewData) -> impl IntoView {
    let title = t_or(data, "panel.downloads.empty.noTasks", "No downloads yet");
    let cta = t_or(
        data,
        "panel.downloads.empty.noTasksCta",
        "Press + to add one",
    );
    view! {
        <div class="empty" data-empty style="display:none">
            <div inner_html=icons::DOWNLOAD.to_string()></div>
            <div>{title}</div>
            <div class="hint">{cta}</div>
        </div>
    }
}

fn downloads_page(data: &ViewData) -> impl IntoView {
    let filter = data.filter.as_str();
    let tabs = [
        ("all", "panel.downloads.tab.all", "All"),
        ("active", "panel.downloads.tab.active", "Active"),
        ("completed", "panel.downloads.tab.completed", "Completed"),
        ("error", "panel.downloads.tab.error", "Error"),
    ];
    let tab_views = tabs
        .into_iter()
        .map(|(value, key, fallback)| {
            let class = if filter == value { "tab active" } else { "tab" };
            view! { <button class=class data-tab=value>{t_or(data, key, fallback)}</button> }
                .into_any()
        })
        .collect_view();
    let rows = data
        .tasks
        .iter()
        .map(|task| task_row(data, task).into_any())
        .collect_view();
    let search_value = data.search.clone();
    let placeholder = t_or(
        data,
        "panel.downloads.searchPlaceholder",
        "Search downloads",
    );
    let pause_all = t_or(data, "menu.task.pauseAllTask", "Pause all");
    let resume_all = t_or(data, "menu.task.resumeAllTask", "Resume all");
    let clear = t_or(data, "notification.center.clearAll", "Clear");
    let heading = format!(
        "{} ({})",
        t_or(data, "panel.downloads.title", "Downloads"),
        data.tasks.len()
    );
    view! {
        <div class="toolbar">
            <div class="tabs">{tab_views}</div>
            <button class="btn small ghost" data-bulk="pauseAll">{pause_all}</button>
            <button class="btn small ghost" data-bulk="resumeAll">{resume_all}</button>
            <button class="btn small ghost" data-bulk="clear">{clear}</button>
            <label class="search">
                <span style="display:contents" inner_html=icons::SEARCH.to_string()></span>
                <input type="search" placeholder=placeholder value=search_value data-search/>
            </label>
        </div>
        <section class="card">
            <div class="card-head">
                <h2>{heading}</h2>
                <span class="spacer"></span>
                <span class="sub">{data.t("panel.downloads.stats.title")}</span>
            </div>
            <div class="task-list" data-task-list>{rows}</div>
            {empty_state(data)}
        </section>
    }
}

fn dashboard_page(data: &ViewData) -> impl IntoView {
    let unit = unit_system(&data.settings.app.byte_unit_system, &data.platform);
    let down = format_speed(data.stats.total_download_speed.into(), unit);
    let up = format_speed(data.stats.total_upload_speed.into(), unit);
    let engine_state = data.engine.state_string();
    let engine_class = format!("dot {}", data.engine.state_class());
    let version = data.engine.version.clone().unwrap_or_else(|| "—".into());
    let completed = data
        .tasks
        .iter()
        .filter(|task| task.status == TaskStatus::Completed)
        .count();
    let failed = data
        .tasks
        .iter()
        .filter(|task| task.status == TaskStatus::Error)
        .count();
    let recent = data
        .tasks
        .iter()
        .take(6)
        .map(|task| task_row(data, task).into_any())
        .collect_view();
    let engine_title = data.t("panel.dashboard.engine.title");
    let rpc_label = data.t("panel.dashboard.engine.rpcPort");
    let listen_label = data.t("panel.dashboard.engine.listenPort");
    let title = t_or(data, "panel.dashboard.title", "Dashboard");
    view! {
        <div class="grid">
            <div class="card tile"><span class="label">{data.t("panel.downloads.stats.downSpeed")}</span>
                <span class="big" data-stat="down">{down}</span></div>
            <div class="card tile"><span class="label">{data.t("panel.downloads.stats.upSpeed")}</span>
                <span class="big" data-stat="up">{up}</span></div>
            <div class="card tile"><span class="label">{data.t("panel.downloads.tab.active")}</span>
                <span class="big">{data.stats.active_tasks}<small>{format!("queued {}", data.stats.waiting_tasks)}</small></span></div>
            <div class="card tile"><span class="label">{data.t("panel.downloads.column.status")}</span>
                <span class="big">{completed}<small>{format!("done · {failed} failed")}</small></span></div>
        </div>
        <div class="grid">
            <section class="card tile">
                <div style="display:flex;align-items:center;gap:9px">
                    <span class=engine_class data-engine-dot></span>
                    <strong>{engine_title}</strong>
                    <span class="pill" data-engine-state>{engine_state}</span>
                </div>
                <div class="kv"><span>{rpc_label}</span><strong data-engine-rpc>{data.engine.rpc_port}</strong></div>
                <div class="kv"><span>{listen_label}</span><strong>{data.engine.listen_port}</strong></div>
                <div class="kv"><span>"Backend"</span><strong data-engine-backend>{data.engine.backend.as_str()}</strong></div>
                <div class="kv"><span>"Version"</span><strong data-engine-version>{version}</strong></div>
            </section>
            <section class="card tile">
                <span class="label">{title}</span>
                <div class="kv"><span>"Files"</span><strong>{data.tasks.len()}</strong></div>
                <div class="kv"><span>"Completed"</span><strong>{completed}</strong></div>
                <div class="kv"><span>"Failed"</span><strong>{failed}</strong></div>
                <div class="kv"><span>"Notifications"</span><strong>{data.unread}</strong></div>
            </section>
        </div>
        <section class="card">
            <div class="card-head"><h2>{data.t("panel.downloads.title")}</h2></div>
            <div class="task-list" data-task-list>{recent}</div>
            {empty_state(data)}
        </section>
    }
}

fn settings_page(data: &ViewData) -> impl IntoView {
    let engine = &data.settings.engine;
    let app = &data.settings.app;
    let base = &data.settings.speed_limit;
    let locales = crate::locale_list()
        .into_iter()
        .map(|code| {
            let selected = data.locale == code;
            view! { <option value=code selected=selected>{code}</option> }.into_any()
        })
        .collect_view();
    let current_lang = data.locale.clone();
    let backend_native = engine.backend == "native";
    let backend_aria2 = engine.backend == "aria2";
    let kb = |value: u64| value / 1024;
    let perf_title = t_or(data, "settings.downloads.performance.title", "Performance");
    let reliability = t_or(
        data,
        "settings.downloads.reliability.title",
        "Connections and retries",
    );
    let speed_title = t_or(data, "settings.downloads.speedLimit.title", "Speed limits");
    let media_title = t_or(data, "settings.media.title", "Media extraction");
    let media = &data.settings.media;
    let general_title = t_or(data, "settings.appearance.themeAndEffects", "General");
    let save = data.t("common.save");
    view! {
        <form class="card" data-settings-form>
            <div class="card-head"><h2>{general_title}</h2><span class="spacer"></span>
                <button class="btn primary" type="submit">{save}</button></div>
            <div class="card-body">
                <div class="section-title">{perf_title}</div>
                <div class="form-grid">
                    <div class="field">
                        <label>"Engine backend"</label>
                        <select name="backend">
                            <option value="native" selected=backend_native>"Native (pure Rust)"</option>
                            <option value="aria2" selected=backend_aria2>"aria2 (external)"</option>
                        </select>
                        <span class="hint">"Native needs no extra binary. aria2 enables BitTorrent/magnet."</span>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.downloads.performance.maxConcurrentDownloads", "Simultaneous downloads")}</label>
                        <input type="number" name="maxConcurrentDownloads" min="1" max="200" value=engine.max_concurrent_downloads/>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.downloads.performance.maxConnectionPerServer", "Max connections per server")}</label>
                        <input type="number" name="maxConnectionPerServer" min="1" max="16" value=engine.max_connection_per_server/>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.downloads.performance.split", "Max connections per file")}</label>
                        <input type="number" name="split" min="1" max="128" value=engine.split/>
                    </div>
                    <div class="field">
                        <label>{data.t("panel.dashboard.engine.rpcPort")}</label>
                        <input type="number" name="rpcPort" min="1024" max="65535" value=engine.rpc_port/>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.downloads.reliability.userAgent", "User-Agent")}</label>
                        <input type="text" name="userAgent" value=engine.user_agent.clone()/>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.general.defaultSaveDir", "Default download folder")}</label>
                        <input type="text" name="defaultSaveDir" value=app.default_save_dir.clone()/>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.appearance.theme", "Theme")}</label>
                        <select name="theme">
                            <option value="system" selected=app.theme == "system">{t_or(data, "settings.appearance.themeAuto", "System")}</option>
                            <option value="light" selected=app.theme == "light">{t_or(data, "settings.appearance.themeLight", "Light")}</option>
                            <option value="dark" selected=app.theme == "dark">{t_or(data, "settings.appearance.themeDark", "Dark")}</option>
                        </select>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.appearance.language", "Language")}</label>
                        <select name="language" data-language=current_lang>{locales}</select>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.appearance.byteUnitSystem", "Byte units")}</label>
                        <select name="byteUnitSystem">
                            <option value="system" selected=app.byte_unit_system == "system">"Follow system"</option>
                            <option value="decimal" selected=app.byte_unit_system == "decimal">"Decimal (KB)"</option>
                            <option value="binary" selected=app.byte_unit_system == "binary">"Binary (KiB)"</option>
                        </select>
                    </div>
                </div>

                <div class="section-title" style="margin-top:22px">{media_title}</div>
                <div class="form-grid">
                    <div class="field">
                        <label class="checkbox">
                            <input type="checkbox" name="ytdlpEnabled" checked=media.ytdlp_enabled/>
                            <span>{t_or(data, "settings.media.ytdlpEnabled", "Extract media pages with yt-dlp")}</span>
                        </label>
                        <span class="hint">{t_or(data, "settings.media.ytdlpEnabledHint", "Video pages (YouTube, Vimeo, bilibili, …) are resolved into a stream instead of being downloaded as HTML.")}</span>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.media.ytdlpBinaryPath", "yt-dlp binary path")}</label>
                        <input type="text" name="ytdlpBinaryPath" placeholder="yt-dlp" value=media.ytdlp_binary_path.clone()/>
                        <span class="hint">{t_or(data, "settings.media.ytdlpBinaryPathHint", "Empty means: look on PATH, then ROTRIX_YT_DLP_PATH.")}</span>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.media.ytdlpMaxHeight", "Maximum height")}</label>
                        <select name="ytdlpMaxHeight">
                            <option value="" selected=media.ytdlp_max_height.is_none()>{t_or(data, "settings.media.maxHeightNone", "Best available")}</option>
                            <option value="2160" selected=media.ytdlp_max_height == Some(2160)>"2160p"</option>
                            <option value="1080" selected=media.ytdlp_max_height == Some(1080)>"1080p"</option>
                            <option value="720" selected=media.ytdlp_max_height == Some(720)>"720p"</option>
                        </select>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.media.ytdlpFormat", "yt-dlp format selector")}</label>
                        <input type="text" name="ytdlpFormat" placeholder="best" value=media.ytdlp_format.clone()/>
                        <span class="hint">{t_or(data, "settings.media.ytdlpFormatHint", "Empty picks the best stream saved without muxing.")}</span>
                    </div>
                    <div class="field">
                        <label class="checkbox">
                            <input type="checkbox" name="selectBeforeDownload" checked=media.select_before_download/>
                            <span>{t_or(data, "settings.media.selectBeforeDownload", "Ask which quality to download")}</span>
                        </label>
                    </div>
                </div>

                <div class="section-title" style="margin-top:22px">{speed_title}</div>
                <div class="form-grid">
                    <div class="field">
                        <label>{t_or(data, "settings.downloads.speedLimit.baseDownload", "Download limit")}" (KB/s)"</label>
                        <input type="number" name="baseDownload" min="0" value=kb(base.base.download)/>
                        <span class="hint">{data.t("settings.downloads.speedLimit.unlimited")}" = 0"</span>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.downloads.speedLimit.baseUpload", "Upload limit")}" (KB/s)"</label>
                        <input type="number" name="baseUpload" min="0" value=kb(base.base.upload)/>
                    </div>
                    <div class="field">
                        <label>{t_or(data, "settings.downloads.speedLimit.turtle", "Speed mode")}</label>
                        <select name="turtle">
                            <option value="off" selected=base.turtle == "off">"Standard"</option>
                            <option value="on" selected=base.turtle == "on">"Low speed"</option>
                            <option value="auto" selected=base.turtle == "auto">"Automatic"</option>
                        </select>
                    </div>
                </div>

                <div class="section-title" style="margin-top:22px">{reliability}</div>
                <div class="form-grid">
                    <div class="field"><label>"Connect timeout (s)"</label>
                        <input type="number" name="connectTimeout" value=engine.connect_timeout/></div>
                    <div class="field"><label>"No-data timeout (s)"</label>
                        <input type="number" name="socketTimeout" value=engine.socket_timeout/></div>
                    <div class="field"><label>"Maximum attempts"</label>
                        <input type="number" name="maxTries" value=engine.max_tries/></div>
                    <div class="field"><label>"Retry delay (s)"</label>
                        <input type="number" name="retryWait" value=engine.retry_wait/></div>
                </div>

                <div class="section-title" style="margin-top:22px">{t_or(data, "settings.general.notifications", "Notifications")}</div>
                <div class="form-grid">
                    <label class="check"><input type="checkbox" name="notifyOnComplete" checked=app.notify_on_complete/>{t_or(data, "settings.general.notifyOnComplete", "Notify when download completes")}</label>
                    <label class="check"><input type="checkbox" name="notifyOnError" checked=app.notify_on_error/>{t_or(data, "settings.general.notifyOnError", "Notify on failure")}</label>
                    <label class="check"><input type="checkbox" name="autofillClipboardLinks" checked=app.autofill_clipboard_links/>{t_or(data, "settings.general.autofillClipboardLinks", "Autofill link from clipboard")}</label>
                    <label class="check"><input type="checkbox" name="showDownloadProgress" checked=app.show_download_progress/>"Show download progress"</label>
                </div>
            </div>
        </form>
    }
}

fn trackers_page(data: &ViewData) -> impl IntoView {
    let rows = data
        .settings
        .tracker
        .sources
        .iter()
        .map(|source| {
            let source = source.clone();
            view! {
                <tr><td class="mono">{source.clone()}</td><td><span class="pill">"HTTP"</span></td>
                    <td>"auto"</td></tr>
            }
            .into_any()
        })
        .collect_view();
    let custom = data.settings.tracker.customize_tracker.clone();
    view! {
        <section class="card">
            <div class="card-head">
                <h2>{t_or(data, "panel.trackers.title", "Trackers")}</h2>
                <span class="spacer"></span>
                <button class="btn small" data-bulk="syncTrackers">{t_or(data, "panel.trackers.syncNow", "Sync Now")}</button>
            </div>
            <div class="card-body">
                <table class="table">
                    <thead><tr><th>"Source"</th><th>"Transport"</th><th>"Schedule"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        </section>
        <section class="card">
            <div class="card-head"><h2>"Custom trackers"</h2></div>
            <div class="card-body">
                <div class="field">
                    <label>"Extra tracker URLs (one per line)"</label>
                    <textarea rows="6" name="trackers" data-custom-trackers>{custom}</textarea>
                    <span class="hint">
                        "Applied to every new BitTorrent task through the engine's --bt-tracker option."
                    </span>
                </div>
            </div>
        </section>
    }
}

fn notifications_page(data: &ViewData) -> impl IntoView {
    if data.notifications.is_empty() {
        return view! {
            <section class="card">
                <div class="card-head"><h2>{t_or(data, "nav.notifications", "Notifications")}</h2></div>
                <div class="empty">
                    <div inner_html=icons::BELL.to_string()></div>
                    <div>"Nothing here yet"</div>
                </div>
            </section>
        }
        .into_any();
    }
    let rows = data
        .notifications
        .iter()
        .map(|notification| {
            let level = match notification.level {
                NotificationLevel::Success => "badge done",
                NotificationLevel::Error => "badge failed",
                NotificationLevel::Warning => "badge paused",
                NotificationLevel::Info => "badge",
            };
            let time = chrono::DateTime::from_timestamp_millis(notification.created_at)
                .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default();
            let title = notification.title.clone();
            let body = notification.body.clone();
            view! {
                <div class="task">
                    <div class="task-icon"><div inner_html=icons::BELL.to_string()></div></div>
                    <div class="task-main">
                        <div class="task-title">
                            <span class="task-name">{title}</span>
                            <span class=level>{notification.kind.clone()}</span>
                        </div>
                        <div class="task-meta"><span>{body}</span><span>{time}</span></div>
                    </div>
                </div>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <section class="card">
            <div class="card-head"><h2>{t_or(data, "nav.notifications", "Notifications")}</h2></div>
            <div class="task-list">{rows}</div>
        </section>
    }
    .into_any()
}

pub fn page_body(data: &ViewData) -> impl IntoView {
    match data.page {
        Page::Dashboard => dashboard_page(data).into_any(),
        Page::Downloads => downloads_page(data).into_any(),
        Page::Trackers => trackers_page(data).into_any(),
        Page::Plugins => trackers_page(data).into_any(),
        Page::Notifications => notifications_page(data).into_any(),
        Page::Settings => settings_page(data).into_any(),
    }
}
