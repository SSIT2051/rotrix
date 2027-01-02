//! Motrix's renderer, re-created in Leptos.
//!
//! The markup is the original renderer's: the same `data-slot` attributes, the
//! same utility classes (vendored from Motrix's compiled stylesheet) and the
//! same icon geometry. `classes.rs` and `icons.rs` are generated from DOM
//! snapshots of the running original (`scripts/ui-port/extract.py`), so the
//! port cannot drift from it by a hand-copied class name.

pub mod classes;
pub mod dashboard;
pub mod downloads;
pub mod icons;
pub mod notifications;
pub mod settings;
pub(crate) mod time;

use crate::{is_rtl, Page, ViewData};
use leptos::prelude::*;

/// Window chrome height, matching `WindowChrome`'s `height: 40px`.
const CHROME_HEIGHT: &str = "height: 40px; display: flex; align-items: center; padding-inline: 12px 20px; flex-shrink: 0; user-select: none; position: fixed; top: 0px; left: 0px; right: 0px; z-index: 30; background: transparent;";

/// The logo mask is a separate SVG request, exactly as the original renderer
/// references it (`mask-image: url("./mo-logo.svg")`).
const LOGO_MASK: &str = "mask-image: url(/assets/motrix/mo-logo.svg); mask-position: center center; mask-repeat: no-repeat; mask-size: contain;";

const SIDEBAR_VARS: &str = "--sidebar-width: 12.5rem; --sidebar-width-icon: 3rem;";

/// Locale lookup with the English fallback Motrix's catalogue provides.
pub(crate) fn t(data: &ViewData, key: &str, fallback: &str) -> String {
    let value = data.t(key);
    if value == key {
        fallback.to_string()
    } else {
        value
    }
}

pub(crate) fn icon(name: &str, body: &str, class: &str) -> impl IntoView + use<> {
    let class = class.to_string();
    let body = body.to_string();
    view! {
        <svg
            xmlns="http://www.w3.org/2000/svg"
            width="24"
            height="24"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            class=class
            data-icon=name.to_string()
            data-icon-set="lucide"
            aria-hidden="true"
            inner_html=body
        ></svg>
    }
}

fn window_chrome() -> impl IntoView {
    view! {
        <div
            class=classes::SIDEBAR_WRAPPER_DIV
            data-fullscreen="false"
            data-window-controls-overlay="false"
            style=CHROME_HEIGHT
        >
            <div data-slot="window-chrome-leading" class=classes::SIDEBAR_WRAPPER_WINDOW_CHROME_LEADING>
                <button
                    type="button"
                    tabindex="0"
                    data-slot="motrix-menu-trigger"
                    data-variant="ghost"
                    data-size="xs"
                    aria-label="Motrix"
                    aria-haspopup="menu"
                    aria-expanded="false"
                    class=classes::WINDOW_CHROME_LEADING_MOTRIX_MENU_TRIGGER
                >
                    <span
                        aria-hidden="true"
                        data-slot="motrix-menu-logo"
                        class=classes::MOTRIX_MENU_TRIGGER_MOTRIX_MENU_LOGO
                        style=LOGO_MASK
                    ></span>
                    {icon("chevron-down", icons::ICON_CHEVRON_DOWN, classes::MOTRIX_MENU_TRIGGER_SVG)}
                </button>
                <input
                    accept=".torrent"
                    multiple=""
                    class=classes::WINDOW_CHROME_LEADING_INPUT
                    aria-label="Open Torrent File…"
                    type="file"
                />
            </div>
            <div data-slot="window-chrome-actions" class=classes::SIDEBAR_WRAPPER_WINDOW_CHROME_ACTIONS>
                <div class=classes::WINDOW_CHROME_ACTIONS_DIV>
                    <button
                        type="button"
                        tabindex="0"
                        data-slot="tooltip-trigger"
                        data-variant="ghost"
                        data-size="icon"
                        data-sidebar="trigger"
                        aria-label="Toggle sidebar"
                        class=classes::WINDOW_CHROME_ACTIONS_TOOLTIP_TRIGGER
                    >
                        {icon("sidebar", icons::ICON_SIDEBAR, classes::TOOLTIP_TRIGGER_SVG)}
                        <span class=classes::TOOLTIP_TRIGGER_SPAN>"Toggle sidebar"</span>
                    </button>
                    <button
                        type="button"
                        tabindex="0"
                        data-slot="tooltip-trigger"
                        data-variant="ghost"
                        data-size="icon"
                        aria-label="New task"
                        data-base-ui-tooltip-trigger=""
                        class=classes::WINDOW_CHROME_ACTIONS_TOOLTIP_TRIGGER__2
                    >
                        {icon("add", icons::ICON_ADD, classes::TOOLTIP_TRIGGER_SVG__2)}
                    </button>
                </div>
            </div>
            <div
                aria-hidden="true"
                data-slot="window-chrome-drag-region"
                class=classes::SIDEBAR_WRAPPER_WINDOW_CHROME_DRAG_REGION
            ></div>
        </div>
    }
}

struct NavItem {
    page: Page,
    href: &'static str,
    label: &'static str,
    icon_name: &'static str,
    icon: &'static str,
    icon_class: &'static str,
}

fn nav_items(data: &ViewData) -> Vec<NavItem> {
    let _ = data;
    vec![
        NavItem {
            page: Page::Dashboard,
            icon_name: "dashboard",
            href: "#/",
            label: "Dashboard",
            icon: icons::ICON_DASHBOARD,
            icon_class: classes::SIDEBAR_MENU_BUTTON_SVG,
        },
        NavItem {
            page: Page::Downloads,
            icon_name: "download-library",
            href: "#/downloads",
            label: "Downloads",
            icon: icons::ICON_DOWNLOAD_LIBRARY,
            icon_class: classes::SIDEBAR_MENU_BUTTON_SVG__2,
        },
        NavItem {
            page: Page::Trackers,
            icon_name: "tracker",
            href: "#/trackers",
            label: "Trackers",
            icon: icons::ICON_TRACKER,
            icon_class: classes::SIDEBAR_MENU_BUTTON_SVG__3,
        },
        NavItem {
            page: Page::Plugins,
            icon_name: "plugin",
            href: "#/plugins",
            label: "Plugins",
            icon: icons::ICON_PLUGIN,
            icon_class: classes::SIDEBAR_MENU_BUTTON_SVG__4,
        },
    ]
}

fn nav_button(item: &NavItem, active: bool, in_footer: bool) -> impl IntoView + use<> {
    let button_class = if in_footer {
        classes::SIDEBAR_MENU_ITEM_SIDEBAR_MENU_BUTTON__2
    } else {
        classes::SIDEBAR_MENU_ITEM_SIDEBAR_MENU_BUTTON
    };
    let link_class = if active {
        classes::SIDEBAR_MENU_ITEM_A
    } else {
        ""
    };
    let active_attr = if active { "true" } else { "false" };
    view! {
        <li data-slot="sidebar-menu-item" data-sidebar="menu-item" class=classes::SIDEBAR_MENU_SIDEBAR_MENU_ITEM>
            <a
                draggable="false"
                aria-current=active.then_some("page")
                class=link_class
                data-discover="true"
                href=item.href
            >
                <span
                    data-slot="sidebar-menu-button"
                    data-sidebar="menu-button"
                    data-size="default"
                    data-active=active_attr
                    class=button_class
                >
                    {icon(item.icon_name, item.icon, item.icon_class)}
                    <span class=classes::SIDEBAR_MENU_BUTTON_SPAN>{item.label}</span>
                </span>
            </a>
        </li>
    }
}

fn sidebar(data: &ViewData) -> impl IntoView {
    let items = nav_items(data);
    let main_items = items
        .into_iter()
        .map(|item| nav_button(&item, item.page == data.page, false).into_any())
        .collect_view();

    let unread = data.unread;
    let unread_label = format!("{unread} unread notifications");
    let badge = (unread > 0).then(|| {
        view! {
            <span
                class=classes::SIDEBAR_MENU_BUTTON_SPAN__2
                role="status"
                data-testid="notification-badge"
                aria-label=unread_label.clone()
            >
                {unread}
            </span>
            <span
                class=classes::SIDEBAR_MENU_BUTTON_SPAN__3
                data-testid="notification-badge-dot"
            ></span>
        }
    });

    let notifications_active = data.page == Page::Notifications;
    let settings_active = data.page == Page::Settings;

    view! {
        <div
            class=classes::SIDEBAR_WRAPPER_SIDEBAR
            data-state="expanded"
            data-collapsible=""
            data-variant="inset"
            data-side="left"
            data-slot="sidebar"
        >
            <div data-slot="sidebar-gap" class=classes::SIDEBAR_SIDEBAR_GAP></div>
            <div data-slot="sidebar-container" class=classes::SIDEBAR_SIDEBAR_CONTAINER>
                <div
                    data-sidebar="sidebar"
                    data-slot="sidebar-inner"
                    class=classes::SIDEBAR_CONTAINER_SIDEBAR_INNER
                >
                    <div
                        data-slot="sidebar-header"
                        data-sidebar="header"
                        class=classes::SIDEBAR_INNER_SIDEBAR_HEADER
                        style="height: 45px;"
                    ></div>
                    <div
                        data-slot="sidebar-content"
                        data-sidebar="content"
                        class=classes::SIDEBAR_INNER_SIDEBAR_CONTENT
                    >
                        <div data-slot="sidebar-group" data-sidebar="group" class=classes::SIDEBAR_CONTENT_SIDEBAR_GROUP>
                            <div
                                data-slot="sidebar-group-content"
                                data-sidebar="group-content"
                                class=classes::SIDEBAR_GROUP_SIDEBAR_GROUP_CONTENT
                            >
                                <ul data-slot="sidebar-menu" data-sidebar="menu" class=classes::SIDEBAR_GROUP_CONTENT_SIDEBAR_MENU>
                                    {main_items}
                                </ul>
                            </div>
                        </div>
                    </div>
                    <div
                        data-slot="sidebar-footer"
                        data-sidebar="footer"
                        class=classes::SIDEBAR_INNER_SIDEBAR_FOOTER
                    >
                        <ul data-slot="sidebar-menu" data-sidebar="menu" class=classes::SIDEBAR_FOOTER_SIDEBAR_MENU>
                            <li data-slot="sidebar-menu-item" data-sidebar="menu-item" class=classes::SIDEBAR_MENU_SIDEBAR_MENU_ITEM>
                                <a
                                    draggable="false"
                                    aria-current=notifications_active.then_some("page")
                                    class=if notifications_active { classes::SIDEBAR_MENU_ITEM_A } else { "" }
                                    data-discover="true"
                                    href="#/notifications"
                                >
                                    <span
                                        data-slot="sidebar-menu-button"
                                        data-sidebar="menu-button"
                                        data-size="default"
                                        data-active=if notifications_active { "true" } else { "false" }
                                        class=classes::SIDEBAR_MENU_ITEM_SIDEBAR_MENU_BUTTON__2
                                    >
                                        {icon("notifications", icons::ICON_NOTIFICATIONS, classes::SIDEBAR_MENU_BUTTON_SVG__5)}
                                        <span class=classes::SIDEBAR_MENU_BUTTON_SPAN>"Notifications"</span>
                                        {badge}
                                    </span>
                                </a>
                            </li>
                            <li data-slot="sidebar-menu-item" data-sidebar="menu-item" class=classes::SIDEBAR_MENU_SIDEBAR_MENU_ITEM>
                                <div
                                    data-orientation="horizontal"
                                    role="separator"
                                    aria-orientation="horizontal"
                                    data-slot="sidebar-separator"
                                    data-sidebar="separator"
                                    class=classes::SIDEBAR_MENU_ITEM_SIDEBAR_SEPARATOR
                                ></div>
                            </li>
                            <li data-slot="sidebar-menu-item" data-sidebar="menu-item" class=classes::SIDEBAR_MENU_SIDEBAR_MENU_ITEM>
                                <a
                                    draggable="false"
                                    aria-current=settings_active.then_some("page")
                                    class=if settings_active { classes::SIDEBAR_MENU_ITEM_A } else { "" }
                                    data-discover="true"
                                    href="#/settings"
                                >
                                    <span
                                        data-slot="sidebar-menu-button"
                                        data-sidebar="menu-button"
                                        data-size="default"
                                        data-active=if settings_active { "true" } else { "false" }
                                        class=classes::SIDEBAR_MENU_ITEM_SIDEBAR_MENU_BUTTON
                                    >
                                        {icon("settings", icons::ICON_SETTINGS, classes::SIDEBAR_MENU_BUTTON_SVG__6)}
                                        <span class=classes::SIDEBAR_MENU_BUTTON_SPAN>"Settings"</span>
                                    </span>
                                </a>
                            </li>
                        </ul>
                    </div>
                </div>
            </div>
        </div>
    }
}

/// The frame every route shares: chrome, sidebar and the inset panel stack.
///
/// `inner` is what fills the panel container, so a route that nests its own
/// wrappers (settings has no scroll area around its grid) passes them itself.
/// `surface` picks the inset styling: the dashboard lets the sidebar background
/// show through its floating tiles, every other route sits on an inset card.
pub fn page_frame(
    data: &ViewData,
    surface: bool,
    container: &'static str,
    inner: AnyView,
) -> impl IntoView + use<> {
    view! {
        <div
            data-slot="sidebar-wrapper"
            data-state="expanded"
            class=classes::SIDEBAR_WRAPPER
            style=SIDEBAR_VARS
        >
            {window_chrome()}
            {sidebar(data)}
            <main
                data-slot="sidebar-inset"
                class=if surface {
                    classes::SIDEBAR_WRAPPER_SIDEBAR_INSET__2
                } else {
                    classes::SIDEBAR_WRAPPER_SIDEBAR_INSET
                }
            >
                <div class=classes::SIDEBAR_INSET_DIV>
                    <div class=classes::SIDEBAR_INSET_DIV__2>
                        <div class=container>{inner}</div>
                    </div>
                </div>
            </main>
        </div>
    }
}

/// A panel header: the route's title and its actions.
fn panel_header(
    title: String,
    actions: AnyView,
    header: &'static str,
    bar: &'static str,
) -> impl IntoView + use<> {
    view! {
        <header data-slot="panel-shell-header" class=header>
            <div class=classes::PANEL_SHELL_HEADER_DIV>
                <h1 class=classes::PANEL_SHELL_HEADER_H1>{title}</h1>
            </div>
            <div data-slot="panel-shell-actions" class=bar>
                {actions}
            </div>
        </header>
    }
}

/// The dashboard frame: header, then a scroll area holding the tile grid.
pub fn shell(
    data: &ViewData,
    title: String,
    actions: AnyView,
    content: AnyView,
) -> impl IntoView + use<> {
    let inner = view! {
        {panel_header(
            title,
            actions,
            classes::SIDEBAR_INSET_PANEL_SHELL_HEADER__2,
            classes::PANEL_SHELL_HEADER_PANEL_SHELL_ACTIONS__2,
        )}
        <div class=classes::SIDEBAR_INSET_DIV__13>
            <div class=classes::SIDEBAR_INSET_DIV__14>
                <div class=classes::SIDEBAR_INSET_DIV__15>{content}</div>
            </div>
        </div>
    }
    .into_any();
    page_frame(data, false, classes::SIDEBAR_INSET_DIV__4, inner)
}

/// A frame for a route whose panel body is its own scroll container.
pub fn panel(
    data: &ViewData,
    title: String,
    actions: AnyView,
    body: AnyView,
) -> impl IntoView + use<> {
    let inner = view! {
        {panel_header(
            title,
            actions,
            classes::SIDEBAR_INSET_PANEL_SHELL_HEADER,
            classes::PANEL_SHELL_HEADER_PANEL_SHELL_ACTIONS,
        )}
        {body}
    }
    .into_any();
    page_frame(data, true, classes::SIDEBAR_INSET_DIV__4, inner)
}

/// Render one route of the ported renderer to a complete HTML document.
pub fn render(data: &ViewData) -> String {
    let lang = data.locale.clone();
    let dir = if is_rtl(&data.locale) { "rtl" } else { "ltr" };
    let theme = data.settings.app.theme.clone();
    let title = match data.page {
        Page::Dashboard => "Dashboard",
        Page::Downloads => "Downloads",
        Page::Trackers => "Trackers",
        Page::Plugins => "Plugins",
        Page::Notifications => "Notifications",
        Page::Settings => "Settings",
    };
    // `auto` follows the system accent; without one the original falls back to
    // the neutral tint.
    let sidebar_color = match data.settings.app.sidebar_color.as_str() {
        "auto" | "" => "gray",
        other => other,
    };
    let body = match data.page {
        Page::Downloads => downloads::page(data).into_any(),
        Page::Notifications => notifications::page(data).into_any(),
        Page::Settings => settings::page(data).into_any(),
        _ => dashboard::page(data).into_any(),
    };
    let boot = data.boot_json.clone();
    let class = format!("platform-linux window-main {}", theme_class(&theme));

    let html = view! {
        <html
            lang=lang
            dir=dir
            class=class
            data-sidebar-color=sidebar_color
            style="color-scheme: light;"
        >
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>{title}</title>
                <link rel="icon" href="/assets/motrix/mo-logo.svg" type="image/svg+xml"/>
                <link rel="stylesheet" href="/assets/motrix/app.css"/>
            </head>
            <body>
                <div id="root">{body}</div>
                <script inner_html=format!("window.__ROTRIX__ = {boot};")></script>
                <script src="/assets/motrix/app.js" defer></script>
            </body>
        </html>
    }
    .to_html();

    format!("<!DOCTYPE html>{html}")
}

fn theme_class(theme: &str) -> &'static str {
    match theme {
        "dark" => "dark",
        _ => "light",
    }
}
