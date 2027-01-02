//! The downloads route: the task table, its toolbar and its status bar.
//!
//! Structure follows `src/renderer/routes/downloads/*`: a panel header whose
//! title opens the status menu, a virtual grid with one column header row and
//! one row per task, and a footer with the transfer rates. Constants come from
//! `scripts/ui-port/blueprint.py downloads`, which names every node's class.

use super::{classes, icon, icons, page_frame, t, time};
use crate::ViewData;
use leptos::prelude::*;
use rotrix_core::format::{format_byte_parts, ByteValue, UnitSystem};
use rotrix_core::model::{Task, TaskStatus};

/// `36px` for the selection column, then one width per column.
const GRID_STYLE: &str = "grid-template-columns: 36px minmax(200px, 1fr) 84px 104px 100px 128px 128px 112px 112px 196px 196px; min-width: 1404px;";

const CHECKBOX_STYLE: &str = "transform: translateX(-100%); position: absolute; pointer-events: none; opacity: 0; margin: 0px; width: 16px; height: 16px;";

/// The direction a column starts at when it becomes the sorted one
/// (`DEFAULT_DIRECTION` in the original's `sort.ts`).
fn default_direction(id: &str) -> &'static str {
    match id {
        "name" | "status" | "eta" => "asc",
        _ => "desc",
    }
}

/// One column: id and the width bounds the resizer advertises.
struct Column {
    id: &'static str,
    min: u32,
    max: u32,
    width: u32,
}

const COLUMNS: [Column; 10] = [
    Column {
        id: "name",
        min: 160,
        max: 900,
        width: 200,
    },
    Column {
        id: "size",
        min: 72,
        max: 240,
        width: 84,
    },
    Column {
        id: "progress",
        min: 100,
        max: 300,
        width: 104,
    },
    Column {
        id: "status",
        min: 80,
        max: 240,
        width: 100,
    },
    Column {
        id: "down",
        min: 128,
        max: 240,
        width: 128,
    },
    Column {
        id: "up",
        min: 128,
        max: 240,
        width: 128,
    },
    Column {
        id: "eta",
        min: 112,
        max: 240,
        width: 112,
    },
    Column {
        id: "connections",
        min: 72,
        max: 240,
        width: 112,
    },
    Column {
        id: "createdAt",
        min: 140,
        max: 300,
        width: 196,
    },
    Column {
        id: "finishedAt",
        min: 140,
        max: 300,
        width: 196,
    },
];

/// The column the list is sorted by until the user picks another one, and the
/// direction it starts in (`DEFAULT_TASK_SORT` in the original).
const SORTED_COLUMN: &str = "createdAt";
const SORTED_DIRECTION: &str = "desc";

fn unit_system(data: &ViewData) -> UnitSystem {
    crate::unit_system(&data.settings.app.byte_unit_system, &data.platform)
}

fn bytes(data: &ViewData, value: u64) -> String {
    format_byte_parts(ByteValue::Count(value), unit_system(data), 2).display()
}

fn speed(data: &ViewData, value: u64) -> String {
    format!(
        "{}/s",
        format_byte_parts(ByteValue::Count(value), unit_system(data), 1).display()
    )
}

/// `hh:mm:ss`, dropping the hours when they are zero.
fn duration(seconds: u64) -> String {
    let (hours, minutes, rest) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{rest:02}")
    } else {
        format!("{minutes:02}:{rest:02}")
    }
}

/// The label a task timestamp shows: `today, 8:40:16 PM` for the current and
/// the previous day, a compact date otherwise (`format-task-timestamp.ts`).
fn stamp_label(millis: i64, now: i64, data: &ViewData) -> String {
    let (year, month, day, hour, minute, second) = time::date_time(millis);
    let (now_year, now_month, now_day, _, _, _) = time::date_time(now);
    let days = (year, month, day) == (now_year, now_month, now_day);
    let yesterday = {
        let (y, m, d, _, _, _) = time::date_time(now - 86_400_000);
        (year, month, day) == (y, m, d)
    };
    let clock_text = time::clock(hour, minute, second);
    let date_word = if days {
        Some("today")
    } else if yesterday {
        Some("yesterday")
    } else {
        None
    };
    match date_word {
        Some(word) => t(
            data,
            "panel.downloads.timestamp.relativeDateTime",
            "{{date}}, {{time}}",
        )
        .replace("{{date}}", word)
        .replace("{{time}}", &clock_text),
        None if year == now_year => {
            format!("{}, {clock_text}", time::month_name(month))
        }
        None => format!("{} {}, {year}, {clock_text}", time::month_name(month), day),
    }
}

fn status_key(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Queued => "panel.downloads.status.queued",
        TaskStatus::FetchingMetadata => "panel.downloads.status.fetchingMetadata",
        TaskStatus::MetadataReady => "panel.downloads.status.metadataReady",
        TaskStatus::Downloading => "panel.downloads.status.downloading",
        TaskStatus::Finalizing => "panel.downloads.status.finalizing",
        TaskStatus::Seeding => "panel.downloads.status.seeding",
        TaskStatus::Paused => "panel.downloads.status.paused",
        TaskStatus::Completed => "panel.downloads.status.completed",
        TaskStatus::Error | TaskStatus::Removed => "panel.downloads.status.error",
    }
}

/// The pill's tone classes, from `lib/task-status-ui.ts`.
fn status_tone(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Queued | TaskStatus::FetchingMetadata | TaskStatus::Downloading => {
            "bg-blue-100 text-blue-800"
        }
        TaskStatus::MetadataReady => "bg-violet-100 text-violet-800",
        TaskStatus::Finalizing => "bg-purple-100 text-purple-700",
        TaskStatus::Seeding => "bg-green-100 text-green-700",
        TaskStatus::Paused => "bg-amber-100 text-amber-700",
        TaskStatus::Completed => "bg-slate-100 text-slate-600",
        TaskStatus::Error => "bg-red-100 text-red-700",
        TaskStatus::Removed => "bg-slate-100 text-slate-500",
    }
}

/// The progress bar's fill, from `getProgressBarTone`.
fn progress_tone(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Queued | TaskStatus::FetchingMetadata | TaskStatus::Downloading => {
            "bg-blue-500"
        }
        TaskStatus::MetadataReady => "bg-violet-500",
        TaskStatus::Finalizing => "bg-purple-500",
        TaskStatus::Seeding => "bg-green-500",
        TaskStatus::Paused => "bg-amber-500",
        TaskStatus::Completed => "bg-green-500",
        TaskStatus::Error => "bg-red-500",
        TaskStatus::Removed => "bg-slate-400",
    }
}

fn column_label(data: &ViewData, column: &Column) -> String {
    match column.id {
        "down" | "up" => t(
            data,
            &format!("panel.downloads.columnHeader.{}", column.id),
            if column.id == "down" {
                "Download"
            } else {
                "Upload"
            },
        ),
        _ => t(
            data,
            &format!("panel.downloads.column.{}", column.id),
            column.id,
        ),
    }
}

/// A checkbox as the original renders it: a button plus the hidden input the
/// component library keeps for form submission.
fn checkbox(label: String, class: &'static str) -> impl IntoView + use<> {
    view! {
        <button
            type="button"
            data-unchecked=""
            tabindex="0"
            role="checkbox"
            aria-checked="false"
            data-slot="checkbox"
            aria-label=label
            class=class
        ></button>
        <input tabindex="-1" aria-hidden="true" type="checkbox" style=CHECKBOX_STYLE />
    }
}

fn toolbar(data: &ViewData) -> impl IntoView + use<> {
    let title = t(data, "panel.downloads.title", "Downloads");
    view! {
        <div
            data-orientation="horizontal"
            aria-orientation="horizontal"
            role="toolbar"
            data-slot="downloads-toolbar"
            data-density="standard"
            aria-label=title
            data-visible-actions="3"
            class=classes::PANEL_SHELL_ACTIONS_DOWNLOADS_TOOLBAR
        >
            <div
                data-slot="downloads-action-group"
                class=classes::DOWNLOADS_TOOLBAR_DOWNLOADS_ACTION_GROUP
            >
                <button
                    type="button"
                    data-orientation="horizontal"
                    tabindex="0"
                    data-slot="dropdown-menu-trigger"
                    aria-label=t(data, "panel.downloads.action.more", "More")
                    title=t(data, "panel.downloads.action.more", "More")
                    aria-disabled="false"
                    aria-haspopup="menu"
                    aria-expanded="false"
                    class=classes::DOWNLOADS_ACTION_GROUP_DROPDOWN_MENU_TRIGGER
                >
                    {icon("more", icons::ICON_MORE, classes::DROPDOWN_MENU_TRIGGER_SVG__2)}
                </button>
                <button
                    type="button"
                    data-orientation="horizontal"
                    tabindex="-1"
                    data-slot="dropdown-menu-trigger"
                    aria-label=t(data, "panel.downloads.view.title", "List View")
                    title=t(data, "panel.downloads.view.title", "List View")
                    aria-disabled="false"
                    aria-haspopup="menu"
                    aria-expanded="false"
                    class=classes::DOWNLOADS_ACTION_GROUP_DROPDOWN_MENU_TRIGGER
                >
                    {icon("columns", icons::ICON_COLUMNS, classes::DROPDOWN_MENU_TRIGGER_SVG__3)}
                </button>
                <button
                    type="button"
                    data-disabled=""
                    data-orientation="horizontal"
                    disabled
                    tabindex="-1"
                    data-slot="toolbar-button"
                    aria-label=t(data, "panel.downloads.inspector.open", "Show Inspector")
                    title=t(
                        data,
                        "panel.downloads.inspector.hint",
                        "Select a task to view its details.",
                    )
                    aria-pressed="false"
                    class=classes::DOWNLOADS_ACTION_GROUP_TOOLBAR_BUTTON
                >
                    {icon("info", icons::ICON_INFO, classes::TOOLBAR_BUTTON_SVG)}
                </button>
            </div>
            <div
                data-slot="downloads-search"
                data-expanded="false"
                data-filter-active="false"
                style="width: 36px;"
                class=classes::DOWNLOADS_TOOLBAR_DOWNLOADS_SEARCH
            >
                <button
                    type="button"
                    data-orientation="horizontal"
                    tabindex="-1"
                    data-slot="toolbar-button"
                    aria-label=t(data, "panel.downloads.search.label", "Search downloads")
                    aria-expanded="false"
                    data-base-ui-tooltip-trigger=""
                    class=classes::DOWNLOADS_SEARCH_TOOLBAR_BUTTON
                >
                    {icon("search", icons::ICON_SEARCH, classes::TOOLBAR_BUTTON_SVG__2)}
                </button>
            </div>
        </div>
    }
}

fn header(data: &ViewData, count: usize) -> impl IntoView + use<> {
    let title = t(data, "panel.downloads.title", "Downloads");
    view! {
        <header data-slot="panel-shell-header" class=classes::SIDEBAR_INSET_PANEL_SHELL_HEADER__3>
            <div class=classes::PANEL_SHELL_HEADER_DIV__2>
                <button
                    type="button"
                    tabindex="0"
                    aria-haspopup="menu"
                    aria-expanded="false"
                    data-slot="dropdown-menu-trigger"
                    class=classes::PANEL_SHELL_HEADER_DROPDOWN_MENU_TRIGGER
                >
                    <h1 class=classes::DROPDOWN_MENU_TRIGGER_H1>{title}</h1>
                    {icon(
                        "chevron-down",
                        icons::ICON_CHEVRON_DOWN,
                        classes::DROPDOWN_MENU_TRIGGER_SVG,
                    )}
                </button>
                <div class=classes::PANEL_SHELL_HEADER_DIV__3>
                    <span
                        data-slot="badge"
                        data-variant="outline"
                        class=classes::PANEL_SHELL_HEADER_BADGE
                    >
                        {count}
                    </span>
                </div>
            </div>
            <div
                data-slot="panel-shell-actions"
                class=classes::PANEL_SHELL_HEADER_PANEL_SHELL_ACTIONS__3
            >
                {toolbar(data)}
            </div>
        </header>
    }
}

fn column_header(data: &ViewData) -> impl IntoView + use<> {
    let cells = COLUMNS
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let label = column_label(data, column);
            let active = column.id == SORTED_COLUMN;
            let speed_column = column.id == "down" || column.id == "up";
            // Screen readers hear the long name of a speed column, the header
            // itself keeps the short one.
            let spoken = if speed_column {
                t(data, &format!("panel.downloads.sort.{}", column.id), &label)
            } else {
                label.clone()
            };
            let accessible = if active {
                t(
                    data,
                    &format!("panel.downloads.sort.{}", SORTED_DIRECTION),
                    "{{column}}: descending",
                )
                .replace("{{column}}", &spoken)
            } else {
                spoken.clone()
            };
            // Clicking the sorted column flips it; any other column starts at
            // its own default direction.
            let next = if active {
                if SORTED_DIRECTION == "desc" {
                    "asc"
                } else {
                    "desc"
                }
            } else {
                default_direction(column.id)
            };
            let title = t(
                data,
                if next == "asc" {
                    "panel.downloads.sort.sortAscending"
                } else {
                    "panel.downloads.sort.sortDescending"
                },
                "Sort {{column}} ascending",
            )
            .replace("{{column}}", &spoken);
            let resize = t(
                data,
                "panel.downloads.view.resizeColumn",
                "Resize {{column}} column",
            )
            .replace("{{column}}", &spoken);
            let col_index = (index + 2).to_string();
            view! {
                <div
                    tabindex="-1"
                    role="columnheader"
                    aria-colindex=col_index
                    aria-sort=active.then_some(if SORTED_DIRECTION == "asc" {
                        "ascending"
                    } else {
                        "descending"
                    })
                    class=classes::CONTEXT_MENU_TRIGGER_DIV__2
                >
                    <button
                        type="button"
                        draggable="true"
                        aria-pressed=if active { "true" } else { "false" }
                        aria-label=accessible
                        title=title
                        class=if active {
                            classes::CONTEXT_MENU_TRIGGER_BUTTON__2
                        } else {
                            classes::CONTEXT_MENU_TRIGGER_BUTTON
                        }
                    >
                        <span class=classes::CONTEXT_MENU_TRIGGER_SPAN>{label}</span>
                        {active.then(|| {
                            if SORTED_DIRECTION == "asc" {
                                icon(
                                    "chevron-up",
                                    icons::ICON_CHEVRON_UP,
                                    classes::CONTEXT_MENU_TRIGGER_SVG,
                                )
                                .into_any()
                            } else {
                                icon(
                                    "chevron-down",
                                    icons::ICON_CHEVRON_DOWN,
                                    classes::CONTEXT_MENU_TRIGGER_SVG,
                                )
                                .into_any()
                            }
                        })}
                    </button>
                    <div
                        role="separator"
                        tabindex="0"
                        aria-label=resize
                        aria-orientation="vertical"
                        aria-valuemin=column.min.to_string()
                        aria-valuemax=column.max.to_string()
                        aria-valuenow=column.width.to_string()
                        class=classes::CONTEXT_MENU_TRIGGER_DIV__3
                    ></div>
                </div>
            }
        })
        .collect_view();
    view! {
        <div
            role="row"
            tabindex="-1"
            aria-rowindex="1"
            data-slot="context-menu-trigger"
            class=classes::SCROLL_AREA_CONTENT_CONTEXT_MENU_TRIGGER
            style=GRID_STYLE
        >
            <div
                role="columnheader"
                tabindex="-1"
                aria-colindex="1"
                class=classes::CONTEXT_MENU_TRIGGER_DIV
            >
                {checkbox(
                    t(data, "menu.task.selectAllTask", "Select All Tasks"),
                    classes::CONTEXT_MENU_TRIGGER_CHECKBOX,
                )}
            </div>
            {cells}
        </div>
    }
}

fn cell_class(numeric: bool) -> &'static str {
    if numeric {
        classes::SCROLL_AREA_CONTENT_DIV__4
    } else {
        classes::SCROLL_AREA_CONTENT_DIV__3
    }
}

fn row(data: &ViewData, task: &Task, index: usize) -> impl IntoView + use<> {
    let name = task.name.clone();
    let (stem, extension) = match name.rfind('.') {
        Some(at) if at > 0 && name.len() - at <= 16 => {
            (name[..at].to_string(), name[at..].to_string())
        }
        _ => (name.clone(), String::new()),
    };
    let pill_class = format!(
        "inline-flex w-fit max-w-full items-center rounded px-1.5 py-0.5 text-[11px] leading-4 {}",
        status_tone(task.status)
    );
    let status_label = t(data, status_key(task.status), "");
    let percent = (task.progress * 100.0).clamp(0.0, 100.0);
    let size = if task.total_bytes == 0 {
        "—".to_string()
    } else {
        bytes(data, task.total_bytes)
    };
    let down = speed(data, task.download_speed);
    let up = speed(data, task.upload_speed);
    let eta = duration(task.eta_seconds);
    let fill = format!("width: {percent:.1}%;");
    // base-ui marks the bar complete at 100% and progressing below it.
    let complete = task.progress >= 1.0;
    let fill_class = format!(
        "h-full transition-all motion-reduce:transition-none {}",
        progress_tone(task.status)
    );
    let now = time::now_millis();
    let created = stamp_label(task.created_at, now, data);
    let finished = task.finished_at.map(|value| stamp_label(value, now, data));
    let finished_label = finished.clone().unwrap_or_else(|| {
        t(
            data,
            "panel.downloads.timestamp.notCompleted",
            "Not completed yet",
        )
    });
    // A row only counts as failed when the engine marked it so; a stray
    // message on a live task is not a failure yet.
    let failed = task.status == TaskStatus::Error;
    let reason = failed.then(|| t(data, "task.error.reason.generic", "Download failed"));
    let name_title = match (reason.clone(), task.error_message.clone()) {
        (Some(reason), Some(detail)) => format!("{name}\n{reason}\n{detail}"),
        (Some(reason), None) => format!("{name}\n{reason}"),
        (None, _) => name.clone(),
    };
    view! {
        <div data-index=index.to_string()>
            <div
                role="row"
                id=format!("_r_-{}", task.id)
                data-task-id=task.id.clone()
                data-alternate=(index % 2 == 1).then_some("true")
                aria-label=name.clone()
                aria-rowindex=(index + 2).to_string()
                aria-selected="false"
                aria-description=reason.clone()
                tabindex="-1"
                title=task.error_message.clone()
                class=classes::SCROLL_AREA_CONTENT_DIV
                style=GRID_STYLE
            >
                <div
                    role="gridcell"
                    tabindex="-1"
                    aria-colindex="1"
                    class=classes::SCROLL_AREA_CONTENT_DIV__2
                >
                    {checkbox(name.clone(), classes::SCROLL_AREA_CONTENT_CHECKBOX)}
                </div>
                <div
                    tabindex="-1"
                    role="gridcell"
                    aria-colindex="2"
                    class=classes::SCROLL_AREA_CONTENT_DIV__3
                >
                    <span dir="ltr" title=name_title class=classes::SCROLL_AREA_CONTENT_SPAN>
                        <span class=classes::SCROLL_AREA_CONTENT_SPAN__2>{stem}</span>
                        {(!extension.is_empty()).then(|| {
                            view! {
                                <span class=classes::SCROLL_AREA_CONTENT_SPAN__3>{extension}</span>
                            }
                        })}
                    </span>
                </div>
                <div tabindex="-1" role="gridcell" aria-colindex="3" class=cell_class(true)>
                    <bdi>{size}</bdi>
                </div>
                <div tabindex="-1" role="gridcell" aria-colindex="4" class=cell_class(true)>
                    <bdi>
                        <div
                            title=format!("{percent:.1}%")
                            class=classes::SCROLL_AREA_CONTENT_DIV__5
                        >
                            <div
                                data-progressing=(!complete).then_some("")
                                data-complete=complete.then_some("")
                                aria-valuemax="100"
                                aria-valuemin="0"
                                aria-valuenow=(percent.round() as u64).to_string()
                                aria-valuetext=format!("{percent:.0}%")
                                role="progressbar"
                                data-slot="progress"
                                aria-label=format!("{name}: {percent:.1}%")
                                class=classes::SCROLL_AREA_CONTENT_PROGRESS
                            >
                                <div
                                    data-progressing=(!complete).then_some("")
                                    data-complete=complete.then_some("")
                                    class=classes::PROGRESS_DIV
                                >
                                    <div
                                        data-progressing=(!complete).then_some("")
                                        data-complete=complete.then_some("")
                                        class=fill_class
                                        style=fill
                                    ></div>
                                </div>
                                <span role="presentation"></span>
                            </div>
                            <span class=classes::SCROLL_AREA_CONTENT_SPAN__4>
                                {format!("{percent:.1}%")}
                            </span>
                        </div>
                    </bdi>
                </div>
                <div
                    tabindex="-1"
                    role="gridcell"
                    aria-colindex="5"
                    class=classes::SCROLL_AREA_CONTENT_DIV__3
                >
                    <span
                        data-testid="task-status-pill"
                        title=status_label.clone()
                        class=pill_class
                    >
                        <span class=classes::SCROLL_AREA_CONTENT_SPAN__2>
                            {status_label.clone()}
                        </span>
                    </span>
                </div>
                <div tabindex="-1" role="gridcell" aria-colindex="6" class=cell_class(true)>
                    <bdi>{down}</bdi>
                </div>
                <div tabindex="-1" role="gridcell" aria-colindex="7" class=cell_class(true)>
                    <bdi>{up}</bdi>
                </div>
                <div tabindex="-1" role="gridcell" aria-colindex="8" class=cell_class(true)>
                    <bdi>{eta}</bdi>
                </div>
                <div tabindex="-1" role="gridcell" aria-colindex="9" class=cell_class(true)>
                    <bdi>{task.connections}</bdi>
                </div>
                <div tabindex="-1" role="gridcell" aria-colindex="10" class=cell_class(false)>
                    <time
                        datetime=time::iso_stamp(task.created_at)
                        data-base-ui-tooltip-trigger=""
                        data-slot="tooltip-trigger"
                        tabindex="-1"
                        aria-label=time::detailed_stamp(task.created_at)
                        class=classes::SCROLL_AREA_CONTENT_TOOLTIP_TRIGGER
                    >
                        {created.clone()}
                    </time>
                </div>
                <div tabindex="-1" role="gridcell" aria-colindex="11" class=cell_class(false)>
                    {match (finished.clone(), task.finished_at) {
                        (Some(label), Some(stamp)) => view! {
                            <time
                                datetime=time::iso_stamp(stamp)
                                data-base-ui-tooltip-trigger=""
                                data-slot="tooltip-trigger"
                                tabindex="-1"
                                aria-label=time::detailed_stamp(stamp)
                                class=classes::SCROLL_AREA_CONTENT_TOOLTIP_TRIGGER
                            >
                                {label}
                            </time>
                        }
                        .into_any(),
                        _ => view! {
                            <span
                                data-base-ui-tooltip-trigger=""
                                data-slot="tooltip-trigger"
                                tabindex="-1"
                                aria-label=finished_label
                                class=classes::SCROLL_AREA_CONTENT_TOOLTIP_TRIGGER
                            >
                                "—"
                            </span>
                        }
                        .into_any(),
                    }}
                </div>
            </div>
        </div>
    }
}

fn list(data: &ViewData) -> impl IntoView + use<> {
    let rows = data
        .tasks
        .iter()
        .enumerate()
        .map(|(index, task)| row(data, task, index).into_any())
        .collect_view();
    view! {
        <div
            role="grid"
            aria-label=t(data, "panel.downloads.title", "Downloads")
            aria-multiselectable="true"
            aria-rowcount=(data.tasks.len() + 1).to_string()
            aria-colcount="11"
            data-downloads-grid="true"
            data-active="false"
            data-keyboard-focus="false"
            tabindex="0"
            data-slot="context-menu-trigger"
            class=classes::SIDEBAR_INSET_CONTEXT_MENU_TRIGGER
        >
            <div
                role="presentation"
                data-slot="scroll-area"
                data-has-overflow-x=""
                data-overflow-x-end=""
                class=classes::CONTEXT_MENU_TRIGGER_SCROLL_AREA
            >
                <div
                    tabindex="-1"
                    data-slot="scroll-area-viewport"
                    data-testid="virtual-list-container"
                    data-has-overflow-x=""
                    data-overflow-x-end=""
                    class=classes::SCROLL_AREA_SCROLL_AREA_VIEWPORT
                >
                    <div
                        role="presentation"
                        data-slot="scroll-area-content"
                        data-has-overflow-x=""
                        data-overflow-x-end=""
                    >
                        {column_header(data)}
                        <div>{rows}</div>
                    </div>
                </div>
                <div
                    data-has-overflow-x=""
                    data-overflow-x-end=""
                    data-orientation="horizontal"
                    aria-hidden="true"
                    data-slot="scroll-area-scrollbar"
                    class=classes::SCROLL_AREA_SCROLL_AREA_SCROLLBAR
                >
                    <div
                        data-orientation="horizontal"
                        data-slot="scroll-area-thumb"
                        class=classes::SCROLL_AREA_SCROLLBAR_SCROLL_AREA_THUMB
                    ></div>
                </div>
            </div>
            <svg aria-hidden="true" class=classes::CONTEXT_MENU_TRIGGER_SVG__2>
                <rect data-testid="marquee-box" x="0" y="0" width="0" height="0"></rect>
            </svg>
        </div>
    }
}

fn footer(data: &ViewData) -> impl IntoView + use<> {
    let down = speed(data, data.stats.total_download_speed);
    let up = speed(data, data.stats.total_upload_speed);
    let speed_mode = t(data, "panel.downloads.speedLimit.standard", "Standard");
    let engine_ok = t(data, "panel.downloads.stats.engineOk", "Engine ready");
    let down_label = t(data, "panel.downloads.stats.downSpeed", "Download speed");
    let up_label = t(data, "panel.downloads.stats.upSpeed", "Upload speed");
    view! {
        <footer data-slot="panel-shell-footer" class=classes::SIDEBAR_INSET_PANEL_SHELL_FOOTER>
            <div
                data-slot="downloads-stats-bar"
                data-compact="false"
                class=classes::PANEL_SHELL_FOOTER_DOWNLOADS_STATS_BAR
            >
                <button
                    type="button"
                    tabindex="0"
                    aria-haspopup="menu"
                    aria-expanded="false"
                    data-slot="downloads-more"
                    aria-label=t(data, "panel.downloads.stats.more", "More download actions")
                    title=t(data, "panel.downloads.stats.more", "More download actions")
                    data-active="false"
                    class=classes::DOWNLOADS_STATS_BAR_DOWNLOADS_MORE
                >
                    {icon("more", icons::ICON_MORE, classes::DOWNLOADS_MORE_SVG)}
                </button>
                <div class=classes::DOWNLOADS_STATS_BAR_DIV>
                    <div class=classes::DOWNLOADS_STATS_BAR_DIV__2>
                        <button
                            type="button"
                            data-slot="downloads-speed-limit"
                            data-variant="secondary"
                            data-mode="off"
                            data-reduced="false"
                            aria-label=format!(
                                "{}: {speed_mode}",
                                t(data, "panel.downloads.speedLimit.title", "Speed mode"),
                            )
                            aria-busy="false"
                            tabindex="0"
                            aria-haspopup="menu"
                            aria-expanded="false"
                            data-base-ui-tooltip-trigger=""
                            class=classes::DOWNLOADS_STATS_BAR_DOWNLOADS_SPEED_LIMIT
                        >
                            {icon(
                                "speed-unlimited",
                                icons::ICON_SPEED_UNLIMITED,
                                classes::DOWNLOADS_SPEED_LIMIT_SVG,
                            )}
                            {icon(
                                "chevron-down",
                                icons::ICON_CHEVRON_DOWN,
                                classes::DOWNLOADS_SPEED_LIMIT_SVG__2,
                            )}
                        </button>
                        <dl
                            data-slot="downloads-transfer-rates"
                            data-variant="secondary"
                            class=classes::DOWNLOADS_STATS_BAR_DOWNLOADS_TRANSFER_RATES
                        >
                            <div
                                data-base-ui-tooltip-trigger=""
                                data-slot="tooltip-trigger"
                                class=classes::DOWNLOADS_TRANSFER_RATES_TOOLTIP_TRIGGER
                            >
                                <dt class=classes::TOOLTIP_TRIGGER_DT>
                                    {icon(
                                        "transfer-up",
                                        icons::ICON_TRANSFER_UP,
                                        classes::TOOLTIP_TRIGGER_SVG__4,
                                    )}
                                    <span class=classes::TOOLTIP_TRIGGER_SPAN>{up_label}</span>
                                </dt>
                                <dd dir="ltr" class=classes::TOOLTIP_TRIGGER_DD>{up}</dd>
                            </div>
                            <div
                                data-base-ui-tooltip-trigger=""
                                data-slot="tooltip-trigger"
                                class=classes::DOWNLOADS_TRANSFER_RATES_TOOLTIP_TRIGGER__2
                            >
                                <dt class=classes::TOOLTIP_TRIGGER_DT>
                                    {icon(
                                        "transfer-down",
                                        icons::ICON_TRANSFER_DOWN,
                                        classes::TOOLTIP_TRIGGER_SVG__5,
                                    )}
                                    <span class=classes::TOOLTIP_TRIGGER_SPAN>{down_label}</span>
                                </dt>
                                <dd dir="ltr" class=classes::TOOLTIP_TRIGGER_DD>{down}</dd>
                            </div>
                        </dl>
                    </div>
                    <div class=classes::DOWNLOADS_STATS_BAR_DIV__3>
                        <button
                            type="button"
                            data-slot="badge"
                            data-variant="secondary"
                            aria-haspopup="dialog"
                            title=format!(
                                "{}: {engine_ok}",
                                t(data, "panel.downloads.stats.diagnostics", "Engine diagnostics"),
                            )
                            class=classes::DOWNLOADS_STATS_BAR_BADGE
                        >
                            <span class=classes::BADGE_SPAN></span>
                            <span role="status">{engine_ok.clone()}</span>
                        </button>
                    </div>
                </div>
            </div>
        </footer>
    }
}

pub fn page(data: &ViewData) -> impl IntoView + use<> {
    let count = data.tasks.len();
    let inner = view! {
        <div class=classes::SIDEBAR_INSET_DIV__20>
            <div class=classes::SIDEBAR_INSET_DIV__4>
                {header(data, count)}
                <div class=classes::SIDEBAR_INSET_DIV__21>{list(data)}</div>
                {footer(data)}
            </div>
        </div>
    }
    .into_any();
    page_frame(data, true, classes::SIDEBAR_INSET_DIV__19, inner)
}
