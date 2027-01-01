//! The dashboard route: seven tiles in the original 4-column grid.

use super::{classes, icons, shell};
use crate::{Page, ViewData};
use leptos::prelude::*;
use rotrix_core::format::{format_byte_parts, ByteValue, UnitSystem};
use serde_json::Value;

/// A number split the way Motrix's `KpiNumber` renders it: the magnitude in its
/// own span and the unit in a smaller one.
struct Kpi {
    number: String,
    unit: String,
}

impl Kpi {
    fn bytes(value: u64, unit: UnitSystem, decimals: u32, per_second: bool) -> Self {
        let parts = format_byte_parts(ByteValue::Count(value), unit, decimals);
        Kpi {
            number: parts.number,
            unit: if per_second {
                format!("{}/s", parts.unit)
            } else {
                parts.unit.to_string()
            },
        }
    }

    fn title(&self) -> String {
        format!("{} {}", self.number, self.unit)
    }
}

fn number(value: &Value, key: &str) -> u64 {
    value
        .get(key)
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                .or_else(|| value.as_f64().map(|float| float.max(0.0) as u64))
        })
        .unwrap_or(0)
}

/// Locale lookup with the English fallback Motrix's catalogue provides.
fn t(data: &ViewData, key: &str, fallback: &str) -> String {
    let value = data.t(key);
    if value == key {
        fallback.to_string()
    } else {
        value
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The parts of a tile the caller varies; everything else is shared chrome.
struct Tile {
    id: &'static str,
    column: &'static str,
    row: &'static str,
    label: String,
    action: Option<AnyView>,
    card_class: &'static str,
    content_class: &'static str,
}

/// One dashboard tile: the outer `<section>` plus the card chrome it shares.
fn tile(tile: Tile, content: AnyView) -> impl IntoView {
    let Tile {
        id,
        column,
        row,
        label,
        action,
        card_class,
        content_class,
    } = tile;
    let grid = format!("--dashboard-grid-column: {column}; --dashboard-grid-row: {row};");
    view! {
        <section
            data-testid=format!("dashboard-tile-{id}")
            dir="ltr"
            data-dashboard-tile-id=id.to_string()
            data-enabled="true"
            class=classes::SIDEBAR_INSET_SECTION
            style=grid
        >
            <div data-dashboard-tile-body="true" class=classes::SIDEBAR_INSET_DIV__17>
                <div class=classes::SIDEBAR_INSET_DIV__18>
                    <div data-slot="card" class=card_class>
                        <header data-slot="tile-header" class=classes::CARD_TILE_HEADER>
                            <span data-slot="tile-label" class=classes::TILE_HEADER_TILE_LABEL>{label}</span>
                            {action.map(|action| {
                                view! { <div data-slot="tile-action" class=classes::TILE_HEADER_TILE_ACTION>{action}</div> }
                            })}
                        </header>
                        <div data-slot="card-content" class=content_class data-tile-content="true">
                            {content}
                        </div>
                    </div>
                </div>
            </div>
        </section>
    }
}

fn kpi_view(kpi: &Kpi, class: &'static str) -> impl IntoView + use<> {
    let title = kpi.title();
    let number = kpi.number.clone();
    let unit = kpi.unit.clone();
    view! {
        <span title=title class=class data-slot="kpi-number">
            <span class=classes::KPI_NUMBER_SPAN>{number}</span>
            {(!unit.is_empty()).then(|| view! { <span class=classes::KPI_NUMBER_SPAN__2>{unit}</span> })}
        </span>
    }
}

fn engine_tile(data: &ViewData) -> impl IntoView + use<> {
    let engine = data.dashboard.get("engine").cloned().unwrap_or(Value::Null);
    let state = text(&engine, "state").to_string();
    let (state_key, fallback, dot) = match state.as_str() {
        "ready" => ("ready", "Ready", "bg-emerald-500"),
        "starting" | "reconnecting" => ("starting", "Starting", "bg-amber-500"),
        "failed" | "disconnected" => ("failed", "Failed", "bg-red-500"),
        _ => ("stopped", "Stopped", "bg-muted-foreground/40"),
    };
    let label = t(
        data,
        &format!("panel.dashboard.engine.state.{state_key}"),
        fallback,
    );
    let label = label.as_str();
    // The original only prints the engine version for an aria2 backend; other
    // backends render the placeholder.
    let short = match text(&engine, "backend") {
        "aria2" => text(&engine, "version").split('-').next().unwrap_or("?"),
        _ => "?",
    };
    let dot_class = format!("status-dot inline-block size-2.5 shrink-0 rounded-full {dot}");
    let action = view! {
        <button
            type="button"
            tabindex="0"
            data-slot="button"
            data-variant="ghost"
            data-size="icon-xs"
            aria-label=t(data, "panel.dashboard.engine.diagnostics.open", "Diagnose")
            class=classes::TILE_ACTION_BUTTON
        >
            {super::icon("diagnostics", icons::ICON_DIAGNOSTICS, classes::BUTTON_SVG)}
        </button>
    }
    .into_any();
    let content = view! {
        <div title=label data-slot="tile-title" class=classes::CARD_CONTENT_TILE_TITLE>
            <span class=classes::TILE_TITLE_SPAN>{label}</span>
        </div>
        <div data-testid="engine-footer" class=classes::CARD_CONTENT_DIV>
            <div class=classes::CARD_CONTENT_DIV__2>{format!("aria2 v{short}")}</div>
            <span
                data-slot="status-dot"
                data-pulse="true"
                class=dot_class
                aria-hidden="true"
            ></span>
        </div>
    }
    .into_any();
    tile(
        Tile {
            id: "engine",
            column: "1 / span 1",
            row: "1 / span 1",
            label: t(data, "panel.dashboard.engine.title", "Engine"),
            action: Some(action),
            card_class: classes::SIDEBAR_INSET_CARD,
            content_class: classes::CARD_CARD_CONTENT,
        },
        content,
    )
}

const MODES: [(&str, &str, &str, &str); 3] = [
    ("off", "Standard mode", "speed-standard", "Standard mode"),
    ("on", "Low-speed mode", "speed-limited", "Low-speed mode"),
    ("auto", "Automatic mode", "speed-auto", "Automatic mode"),
];

fn speed_limit_tile(data: &ViewData) -> impl IntoView + use<> {
    let limit = data
        .dashboard
        .get("speedLimit")
        .cloned()
        .unwrap_or(Value::Null);
    let turtle = text(&limit, "turtle").to_string();
    let mode = MODES.iter().find(|(id, _, _, _)| *id == turtle);
    let active_label = match mode {
        Some((id, _, _, fallback)) => t(
            data,
            &format!("panel.dashboard.speedLimit.turtle.{id}"),
            fallback,
        ),
        None => t(
            data,
            "panel.dashboard.speedLimit.turtle.off",
            "Standard mode",
        ),
    };
    let action = view! {
        <a
            role="link"
            aria-label=t(data, "panel.dashboard.speedLimit.settings", "Speed limit settings")
            tabindex="0"
            data-slot="button"
            data-variant="ghost"
            data-size="icon-xs"
            class=classes::TILE_ACTION_BUTTON__2
            data-discover="true"
            href="#/settings/downloads"
        >
            {super::icon("speed-control", icons::ICON_SPEED_CONTROL, classes::BUTTON_SVG__2)}
        </a>
    }
    .into_any();
    let modes = MODES
        .iter()
        .map(|(id, aria, image, _)| {
            let active = *id == turtle;
            let aria = t(
                data,
                &format!("panel.dashboard.speedLimit.turtle.{id}"),
                aria,
            );
            let button_class = if active {
                classes::CARD_CONTENT_TOOLTIP_TRIGGER
            } else {
                classes::CARD_CONTENT_TOOLTIP_TRIGGER__2
            };
            let image_class = if active {
                classes::TOOLTIP_TRIGGER_IMG
            } else {
                classes::TOOLTIP_TRIGGER_IMG__2
            };
            view! {
                <button
                    type="button"
                    aria-label=aria
                    aria-pressed=if active { "true" } else { "false" }
                    class=button_class
                    data-slot="tooltip-trigger"
                >
                    <img
                        width="52"
                        height="52"
                        alt=""
                        aria-hidden="true"
                        draggable="false"
                        class=image_class
                        src=format!("/assets/motrix/{image}@1x.webp")
                    />
                </button>
            }
        })
        .collect_view();
    let content = view! {
        <div data-testid="speed-limit-selector" class=classes::CARD_CONTENT_DIV__3>
            {modes}
        </div>
        <div data-testid="speed-limit-effective" class=classes::CARD_CONTENT_DIV__4>
            <span data-testid="speed-limit-mode" class=classes::CARD_CONTENT_SPAN>{active_label}</span>
        </div>
    }
    .into_any();
    tile(
        Tile {
            id: "speedLimit",
            column: "2 / span 1",
            row: "1 / span 1",
            label: t(data, "panel.dashboard.speedLimit.title", "Speed Limit"),
            action: Some(action),
            card_class: classes::SIDEBAR_INSET_CARD,
            content_class: classes::CARD_CARD_CONTENT,
        },
        content,
    )
}

/// The Up/Down tiles share their markup; only the chart colour differs.
fn speed_tile(
    data: &ViewData,
    id: &'static str,
    label: &str,
    column: &'static str,
    speed: u64,
    chart: &'static str,
) -> impl IntoView + use<> {
    let label = label.to_string();
    let unit = crate::unit_system(&data.settings.app.byte_unit_system, &data.platform);
    let kpi = Kpi::bytes(speed, unit, 1, true);
    let history = history_points(&data.dashboard);
    let (area, curve) = sparkline(&history);
    let chart_colour = format!("hsl(var(--chart-{chart}))");
    let content = view! {
        <div class=classes::CARD_CONTENT_DIV__5>
            <div data-slot="tile-title" class=classes::CARD_CONTENT_TILE_TITLE__2>
                {kpi_view(&kpi, classes::TILE_TITLE_KPI_NUMBER)}
            </div>
        </div>
        <div
            data-testid="speed-chart"
            data-content-level="compact"
            data-orientation="square"
            class=classes::CARD_CONTENT_DIV__6
        >
            <svg
                data-slot="speed-sparkline"
                aria-hidden="true"
                class=classes::CARD_CONTENT_SPEED_SPARKLINE
                viewBox="0 0 1000 1000"
                preserveAspectRatio="none"
            >
                <rect
                    x="0"
                    y="875"
                    width="1000"
                    height="125"
                    fill=chart_colour.clone()
                    fill-opacity="0.12"
                ></rect>
                <g data-slot="speed-motion" transform="translate(0 875) scale(1 1) translate(0 -875)">
                    <path fill=chart_colour.clone() fill-opacity="0.12" d=area></path>
                    <path
                        data-slot="speed-curve"
                        fill="none"
                        stroke=chart_colour
                        stroke-width="1.5"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                        vector-effect="non-scaling-stroke"
                        d=curve
                    ></path>
                </g>
            </svg>
        </div>
    }
    .into_any();
    tile(
        Tile {
            id,
            column,
            row: "1 / span 1",
            label,
            action: None,
            card_class: "rounded-xl border bg-card text-card-foreground dashboard-tile flex min-h-0 flex-col overflow-hidden shadow-md/5 border-none proportional-nums gap-0 p-4 relative pb-0",
            content_class: classes::CARD_CARD_CONTENT__2,
        },
        content,
    )
}

fn active_tile(data: &ViewData) -> impl IntoView + use<> {
    let stats = data.dashboard.get("stats").cloned().unwrap_or(Value::Null);
    let active = number(&stats, "activeTasks");
    let waiting = number(&stats, "waitingTasks");
    let seeding = number(&data.dashboard, "seeding");
    let dot = if active > 0 {
        "bg-emerald-500"
    } else {
        "bg-muted-foreground/40"
    };
    let dot_class = format!("status-dot inline-block size-2.5 shrink-0 rounded-full {dot}");
    let breakdown = [
        (
            t(data, "panel.dashboard.active.downloading", "Downloading"),
            active,
        ),
        (
            t(data, "panel.dashboard.active.waiting", "Waiting"),
            waiting,
        ),
        (
            t(data, "panel.dashboard.active.seeding", "Seeding"),
            seeding,
        ),
    ]
    .into_iter()
    .map(|(label, value)| {
        view! {
            <div class=classes::CARD_CONTENT_DIV__9>
                <span class=classes::CARD_CONTENT_SPAN__2>{value}</span>
                <span class=classes::CARD_CONTENT_SPAN__3>{label}</span>
            </div>
        }
    })
    .collect_view();
    let action = view! {
        <span data-slot="status-dot" class=dot_class aria-hidden="true"></span>
    }
    .into_any();
    let kpi = Kpi {
        number: active.to_string(),
        unit: String::new(),
    };
    let content = view! {
        <div data-testid="active-content" class=classes::CARD_CONTENT_DIV__7>
            <div data-slot="tile-title" class=classes::CARD_CONTENT_TILE_TITLE__2>
                {kpi_view(&kpi, classes::TILE_TITLE_KPI_NUMBER)}
            </div>
            <div data-testid="active-breakdown" class=classes::CARD_CONTENT_DIV__8>
                {breakdown}
            </div>
        </div>
    }
    .into_any();
    tile(
        Tile {
            id: "active",
            column: "1 / span 2",
            row: "2 / span 1",
            label: t(data, "panel.dashboard.active.title", "Active Tasks"),
            action: Some(action),
            card_class: classes::SIDEBAR_INSET_CARD,
            content_class: classes::CARD_CARD_CONTENT,
        },
        content,
    )
}

fn transfer_tile(data: &ViewData) -> impl IntoView + use<> {
    let unit = crate::unit_system(&data.settings.app.byte_unit_system, &data.platform);
    let transfer = data
        .dashboard
        .get("transfer")
        .cloned()
        .unwrap_or(Value::Null);
    let today = transfer.get("today").cloned().unwrap_or(Value::Null);
    let all = transfer.get("allTime").cloned().unwrap_or(Value::Null);
    let down = number(&today, "downloadBytes");
    let up = number(&today, "uploadBytes");
    let total = Kpi::bytes(down + up, unit, 2, false);
    let up_kpi = Kpi::bytes(up, unit, 2, false);
    let down_kpi = Kpi::bytes(down, unit, 2, false);
    let _ = all;
    let aria = format!("Today transfer total: {}", total.title());
    let download_share = (down * 100).checked_div(down + up).unwrap_or(100);
    let segments = if up == 0 {
        view! {
            <div
                data-testid="transfer-download-segment"
                class=classes::CARD_CONTENT_DIV__18
                style="width: 100%; background: var(--color-down);"
            ></div>
        }
        .into_any()
    } else {
        view! {
            <div
                data-testid="transfer-upload-segment"
                class=classes::CARD_CONTENT_DIV__18
                style=format!("width: {}%; background: var(--color-up);", 100 - download_share)
            ></div>
            <div
                data-testid="transfer-download-segment"
                class=classes::CARD_CONTENT_DIV__18
                style=format!("width: {download_share}%; background: var(--color-down);")
            ></div>
        }
        .into_any()
    };
    let action = view! {
        <div
            role="radiogroup"
            aria-label=t(data, "panel.dashboard.transfer.rangeLabel", "Transfer range")
            data-slot="tile-segmented-control"
            class=classes::TILE_ACTION_TILE_SEGMENTED_CONTROL
        >
            <button
                type="button"
                tabindex="0"
                data-slot="button"
                data-variant="ghost"
                data-size="xs"
                role="radio"
                aria-checked="true"
                class=classes::TILE_SEGMENTED_CONTROL_BUTTON
            >
                {t(data, "panel.dashboard.transfer.scope.today", "Today")}
            </button>
            <button
                type="button"
                tabindex="-1"
                data-slot="button"
                data-variant="ghost"
                data-size="xs"
                role="radio"
                aria-checked="false"
                class=classes::TILE_SEGMENTED_CONTROL_BUTTON__2
            >
                {t(data, "panel.dashboard.transfer.scope.allTime", "All Time")}
            </button>
        </div>
    }
    .into_any();
    let content = view! {
        <div data-testid="transfer-content" data-presentation="2x1" class=classes::CARD_CONTENT_DIV__10>
            <section data-testid="transfer-total" aria-label=aria class=classes::CARD_CONTENT_SECTION>
                <div data-slot="tile-title" class=classes::CARD_CONTENT_TILE_TITLE__2>
                    {kpi_view(&total, classes::TILE_TITLE_KPI_NUMBER)}
                </div>
            </section>
            <div data-testid="transfer-chart" class=classes::CARD_CONTENT_DIV__11>
                <div data-testid="transfer-directions" class=classes::CARD_CONTENT_DIV__12>
                    <div data-testid="transfer-direction-labels" class=classes::CARD_CONTENT_DIV__13>
                        <span class=classes::CARD_CONTENT_SPAN__4>{t(data, "panel.dashboard.transfer.upload", "Up")}</span>
                        <span class=classes::CARD_CONTENT_SPAN__4>{t(data, "panel.dashboard.transfer.download", "Down")}</span>
                    </div>
                    <div data-testid="transfer-direction-values" class=classes::CARD_CONTENT_DIV__14>
                        <div class=classes::CARD_CONTENT_DIV__15>
                            {kpi_view(&up_kpi, classes::CARD_CONTENT_KPI_NUMBER)}
                        </div>
                        <div class=classes::CARD_CONTENT_DIV__16>
                            {kpi_view(&down_kpi, classes::CARD_CONTENT_KPI_NUMBER)}
                        </div>
                    </div>
                </div>
                <div data-testid="transfer-proportion-bar" aria-hidden="true" class=classes::CARD_CONTENT_DIV__17>
                    {segments}
                </div>
            </div>
        </div>
    }
    .into_any();
    tile(
        Tile {
            id: "transfer",
            column: "3 / span 2",
            row: "2 / span 1",
            label: t(data, "panel.dashboard.transfer.title", "Transfer"),
            action: Some(action),
            card_class: classes::SIDEBAR_INSET_CARD,
            content_class: classes::CARD_CARD_CONTENT__3,
        },
        content,
    )
}

fn activity_tile(data: &ViewData) -> impl IntoView + use<> {
    let content = view! {
        <span class=classes::CARD_CONTENT_SPAN__5>"Color intensity shows completed downloads"</span>
        <div role="alert" class=classes::CARD_CONTENT_DIV__19>
            <p class=classes::CARD_CONTENT_P>{t(data, "panel.dashboard.activity.unavailable", "Activity unavailable")}</p>
            <button
                type="button"
                tabindex="0"
                data-slot="button"
                data-variant="outline"
                data-size="sm"
                class=classes::CARD_CONTENT_BUTTON
            >
                {t(data, "common.retry", "Retry")}
            </button>
        </div>
    }
    .into_any();
    tile(
        Tile {
            id: "activity",
            column: "1 / span 4",
            row: "3 / span 1",
            label: t(data, "panel.dashboard.activity.title", "Activity"),
            action: None,
            card_class: "rounded-xl border bg-card text-card-foreground dashboard-tile flex min-h-0 flex-col overflow-hidden shadow-md/5 border-none proportional-nums gap-0 p-4 @container",
            content_class: classes::CARD_CARD_CONTENT__4,
        },
        content,
    )
}

/// Speed samples for the sparkline, oldest first.
fn history_points(dashboard: &Value) -> Vec<f64> {
    dashboard
        .get("history")
        .and_then(Value::as_array)
        .map(|samples| {
            samples
                .iter()
                .map(|sample| sample.get("down").and_then(Value::as_f64).unwrap_or(0.0))
                .collect()
        })
        .unwrap_or_default()
}

/// 24-point sparkline in the original's 1000x1000 viewBox with a 125-unit
/// floor band, so an idle chart is the flat baseline Motrix draws.
fn sparkline(samples: &[f64]) -> (String, String) {
    const POINTS: usize = 24;
    const FLOOR: f64 = 875.0;
    let peak = samples.iter().cloned().fold(0.0_f64, f64::max);
    let curve = (0..POINTS)
        .map(|index| {
            let x = index as f64 * 1000.0 / (POINTS - 1) as f64;
            let sample = samples
                .get(samples.len().saturating_sub(POINTS) + index)
                .copied()
                .unwrap_or(0.0);
            let y = if peak > 0.0 {
                FLOOR - sample / peak * FLOOR
            } else {
                FLOOR
            };
            format!("{x},{y}")
        })
        .collect::<Vec<_>>();
    let line = format!("M{}", curve.join("L"));
    let area = format!("{line}L1000,{FLOOR}L0,{FLOOR}Z");
    (area, line)
}

pub fn page(data: &ViewData) -> impl IntoView + use<> {
    let _ = Page::Dashboard;
    let action = view! {
        <button
            type="button"
            tabindex="0"
            data-slot="tooltip-trigger"
            data-variant="ghost"
            data-size="icon-xs"
            aria-label=t(data, "panel.dashboard.configure", "Configure")
            class=classes::PANEL_SHELL_ACTIONS_TOOLTIP_TRIGGER
        >
            {super::icon("adjust", icons::ICON_ADJUST, classes::TOOLTIP_TRIGGER_SVG__3)}
        </button>
    }
    .into_any();
    let down = number(
        &data.dashboard.get("stats").cloned().unwrap_or(Value::Null),
        "totalDownloadSpeed",
    );
    let up = number(
        &data.dashboard.get("stats").cloned().unwrap_or(Value::Null),
        "totalUploadSpeed",
    );
    let content = view! {
        <div data-testid="dashboard-grid" dir="ltr" class=classes::SIDEBAR_INSET_DIV__16>
            {engine_tile(data)}
            {speed_limit_tile(data)}
            {speed_tile(data, "speedUp", &t(data, "panel.dashboard.speed.up", "UPLOAD"), "3 / span 1", up, "2")}
            {speed_tile(data, "speedDown", &t(data, "panel.dashboard.speed.down", "DOWNLOAD"), "4 / span 1", down, "1")}
            {active_tile(data)}
            {transfer_tile(data)}
            {activity_tile(data)}
        </div>
    }
    .into_any();
    shell(data, "Dashboard".to_string(), action, content)
}
