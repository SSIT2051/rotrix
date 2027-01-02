//! The notifications route: the panel header with its two actions and the
//! list of notices.
//!
//! Structure follows `src/renderer/routes/notifications/notifications-page.tsx`.
//! A row is one button that reads the notice or opens its task, plus a remove
//! button that only shows on hover or keyboard focus. Constants come from
//! `scripts/ui-port/blueprint.py notifications`.

use super::{classes, icon, icons, page_frame, t, time};
use crate::ViewData;
use leptos::prelude::*;
use rotrix_core::model::{Notification, NotificationLevel, TaskStatus};

/// The dot and the title weight carry the unread state; the rest of the row
/// does not change.
const UNREAD_DOT: &str = "mt-[7px] size-1.5 rounded-full bg-sky-600 dark:bg-sky-400";
const TITLE: &str = "text-[13px]/5 text-foreground [overflow-wrap:anywhere]";
const BODY: &str = "whitespace-pre-wrap text-xs/5 text-muted-foreground [overflow-wrap:anywhere]";
const MISSING_STATUS: &str = "whitespace-nowrap text-[11px]/5 text-muted-foreground";
const ICON_FRAME: &str = "flex h-5 w-4 shrink-0 items-center justify-center";
const ICON_INFO_CLASS: &str = "lucide lucide-info motrix-icon size-4";
const ICON_COMPLETE_CLASS: &str = "lucide lucide-circle-check motrix-icon size-4";
const ICON_WARNING_CLASS: &str = "lucide lucide-triangle-exclamation-point motrix-icon size-4";
const ICON_FAILED_CLASS: &str = "lucide lucide-circle-x motrix-icon size-4";

/// Circle-check, triangle-alert and circle-x from the Lucide set the original
/// imports (`lucide-react@1.95`, the version Motrix pins).
const BODY_CHECK: &str =
    "<circle cx=\"12\" cy=\"12\" r=\"10\"></circle><path d=\"m16 9-5.5 5.5L8 12\"></path>";
const BODY_WARNING: &str = "<path d=\"m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3\"></path><path d=\"M12 9v4\"></path><path d=\"M12 17h.01\"></path>";
const BODY_FAILED: &str =
    "<circle cx=\"12\" cy=\"12\" r=\"10\"></circle><path d=\"m15 9-6 6\"></path><path d=\"m9 9 6 6\"></path>";

pub fn page(data: &ViewData) -> impl IntoView + use<> {
    let now = time::now_millis();
    let inner = view! {
        {header(data)}
        {list(data, now)}
    }
    .into_any();
    page_frame(data, true, classes::SIDEBAR_INSET_DIV__4, inner)
}

fn header(data: &ViewData) -> impl IntoView + use<> {
    let title = t(data, "notification.center.title", "Notifications");
    view! {
        <header data-slot="panel-shell-header" class=classes::SIDEBAR_INSET_PANEL_SHELL_HEADER>
            <div class=classes::PANEL_SHELL_HEADER_DIV>
                <h1 class=classes::PANEL_SHELL_HEADER_H1>{title}</h1>
            </div>
            <div
                data-slot="panel-shell-actions"
                class=classes::PANEL_SHELL_HEADER_PANEL_SHELL_ACTIONS
            >
                {toolbar(data)}
            </div>
        </header>
    }
}

fn toolbar(data: &ViewData) -> impl IntoView + use<> {
    let title = t(data, "notification.center.title", "Notifications");
    let mark_all = t(data, "notification.center.markAllRead", "Mark all read");
    let clear = t(data, "notification.center.clearAll", "Clear");
    let has_items = !data.notifications.is_empty();
    view! {
        <div
            role="toolbar"
            aria-orientation="horizontal"
            data-orientation="horizontal"
            data-slot="notifications-toolbar"
            data-density="standard"
            aria-label=title
            class=classes::PANEL_SHELL_ACTIONS_NOTIFICATIONS_TOOLBAR
        >
            <div class=classes::NOTIFICATIONS_TOOLBAR_DIV>
                <button
                    type="button"
                    data-orientation="horizontal"
                    tabindex="0"
                    data-slot="toolbar-button"
                    aria-label=mark_all
                    data-base-ui-tooltip-trigger=""
                    class=classes::NOTIFICATIONS_TOOLBAR_TOOLBAR_BUTTON
                    disabled=data.unread == 0
                >
                    {icon(
                        "mark-all-read",
                        icons::ICON_MARK_ALL_READ,
                        classes::TOOLBAR_BUTTON_SVG__3,
                    )}
                </button>
                <button
                    type="button"
                    data-orientation="horizontal"
                    tabindex="-1"
                    data-slot="toolbar-button"
                    aria-label=clear
                    data-base-ui-tooltip-trigger=""
                    class=classes::NOTIFICATIONS_TOOLBAR_TOOLBAR_BUTTON
                    disabled=!has_items
                >
                    {icon("remove", icons::ICON_REMOVE, classes::TOOLBAR_BUTTON_SVG__4)}
                </button>
            </div>
        </div>
    }
}

fn list(data: &ViewData, now: i64) -> impl IntoView + use<> {
    let mut items: Vec<&Notification> = data.notifications.iter().collect();
    // Newest first, the order the original renders the list in.
    items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
    let content = if items.is_empty() {
        empty(data).into_any()
    } else {
        let label = t(data, "notification.center.title", "Notifications");
        let rows = items
            .iter()
            .map(|item| row(data, item, now).into_any())
            .collect_view();
        view! { <ul aria-label=label>{rows}</ul> }.into_any()
    };
    view! {
        <div class=classes::SIDEBAR_INSET_DIV__23>
            <div
                role="presentation"
                data-slot="scroll-area"
                class=classes::SIDEBAR_INSET_SCROLL_AREA
            >
                <div
                    tabindex="-1"
                    data-slot="scroll-area-viewport"
                    class=classes::SCROLL_AREA_SCROLL_AREA_VIEWPORT__2
                >
                    <div
                        role="presentation"
                        data-slot="scroll-area-content"
                        class=classes::SCROLL_AREA_VIEWPORT_SCROLL_AREA_CONTENT
                    >
                        {content}
                    </div>
                </div>
            </div>
        </div>
    }
}

fn row(data: &ViewData, item: &Notification, now: i64) -> impl IntoView + use<> {
    let unread = !item.read;
    let removed = task_removed(data, item);
    let can_open = item.task_id.is_some() && !removed;
    let title = item.title.clone();
    // An empty title leaves the row without a name, and React drops the
    // attribute rather than writing an empty one.
    let label = if unread {
        t(
            data,
            "notification.center.rowUnreadAria",
            "{{title}} (unread)",
        )
        .replace("{{title}}", &title)
    } else {
        title.clone()
    };
    let label = (!label.is_empty()).then_some(label);
    let button_title = if can_open {
        Some(t(data, "notification.center.viewTask", "View task"))
    } else if removed {
        Some(t(data, "notification.center.taskRemoved", "Task removed"))
    } else if unread {
        Some(t(data, "notification.center.markRead", "Mark as read"))
    } else {
        None
    };
    // A read row whose task is gone has nothing to do, which is what
    // `disabled` says; an unread one can still be marked read.
    let disabled = !can_open && !unread;
    let remove_label =
        t(data, "notification.center.removeAria", "Remove {{title}}").replace("{{title}}", &title);
    let remove_title = t(data, "common.remove", "Remove");
    let meta = time::relative(item.created_at, now);
    let stamp = time::local_stamp(item.created_at);
    let datetime = time::iso_stamp(item.created_at);
    let title_class = if unread {
        format!("{TITLE} font-semibold")
    } else {
        format!("{TITLE} font-normal")
    };
    let body = item.body.clone();
    let body_view = (!body.is_empty()).then(|| view! { <span class=BODY>{body}</span> });
    let status_view = removed.then(|| {
        let text = t(data, "notification.center.taskRemoved", "Task removed");
        view! { <span class=MISSING_STATUS>{text}</span> }
    });
    view! {
        <li class=classes::SCROLL_AREA_CONTENT_LI>
            <button
                type="button"
                aria-label=label
                title=button_title
                disabled=disabled
                class=classes::SCROLL_AREA_CONTENT_BUTTON
            >
                <span
                    aria-hidden="true"
                    class=if unread { UNREAD_DOT } else { classes::SCROLL_AREA_CONTENT_SPAN__7 }
                ></span>
                {severity_icon(item)}
                <span class=classes::SCROLL_AREA_CONTENT_SPAN__9>
                    <span class=title_class>{title}</span>
                    {body_view}
                </span>
                <span class=classes::SCROLL_AREA_CONTENT_SPAN__11>
                    <time datetime=datetime title=stamp class=classes::SCROLL_AREA_CONTENT_TIME>
                        {meta}
                    </time>
                    {status_view}
                </span>
            </button>
            <div class=classes::SCROLL_AREA_CONTENT_DIV__6>
                <button
                    type="button"
                    aria-label=remove_label
                    title=remove_title
                    class=classes::SCROLL_AREA_CONTENT_BUTTON__2
                >
                    {icon(
                        "remove",
                        icons::ICON_REMOVE,
                        classes::SCROLL_AREA_CONTENT_SVG__2,
                    )}
                </button>
            </div>
        </li>
    }
}

/// `notification-icon.tsx`: completions win over severity, and an unknown
/// level falls back to the info icon.
fn severity_icon(item: &Notification) -> impl IntoView + use<> {
    let complete = item.kind == "task-complete";
    let (name, body, class) = if complete {
        ("status-complete", BODY_CHECK, ICON_COMPLETE_CLASS)
    } else {
        match item.level {
            NotificationLevel::Warning => ("warning", BODY_WARNING, ICON_WARNING_CLASS),
            NotificationLevel::Error => ("status-failed", BODY_FAILED, ICON_FAILED_CLASS),
            NotificationLevel::Info | NotificationLevel::Success => {
                ("info", icons::ICON_INFO, ICON_INFO_CLASS)
            }
        }
    };
    let tint = if complete
        || matches!(
            item.level,
            NotificationLevel::Info | NotificationLevel::Success
        ) {
        format!("{ICON_FRAME} text-muted-foreground")
    } else if matches!(item.level, NotificationLevel::Warning) {
        format!("{ICON_FRAME} text-[#8b784d] dark:text-[#baa574]")
    } else {
        format!("{ICON_FRAME} text-[#a96360] dark:text-[#c98f89]")
    };
    view! {
        <span aria-hidden="true" class=tint>
            {icon(name, body, class)}
        </span>
    }
}

/// A notice keeps pointing at a task that may no longer exist.
fn task_removed(data: &ViewData, item: &Notification) -> bool {
    let Some(task_id) = item.task_id.as_deref() else {
        return false;
    };
    !data
        .tasks
        .iter()
        .any(|task| task.id == task_id && !matches!(task.status, TaskStatus::Removed))
}

/// The empty state `useNotifications` renders when nothing was recorded.
fn empty(data: &ViewData) -> impl IntoView + use<> {
    let title = t(data, "notification.center.empty", "No notifications");
    let description = t(
        data,
        "notification.center.emptyDesc",
        "Download activity and important app notices will show up here",
    );
    view! {
        <div
            data-slot="empty"
            class="flex w-full min-w-0 flex-1 flex-col items-center justify-center gap-4 rounded-lg border-dashed p-12 text-center text-balance flex-1 gap-1 px-4 py-8"
        >
            <div
                data-slot="empty-header"
                class="flex max-w-sm flex-col items-center gap-2 gap-1"
            >
                <div
                    data-slot="empty-icon"
                    data-variant="default"
                    class="mb-2 flex shrink-0 items-center justify-center [&_svg]:pointer-events-none [&_svg]:shrink-0 bg-transparent mb-2 size-12 rounded-2xl bg-black/5 text-muted-foreground dark:bg-white/8 [&_svg]:size-6"
                >
                    {icon(
                        "notifications",
                        icons::ICON_NOTIFICATIONS,
                        "lucide lucide-bell motrix-icon size-4",
                    )}
                </div>
                <div
                    data-slot="empty-title"
                    class="font-sans text-sm font-medium tracking-normal"
                >
                    {title}
                </div>
                <div
                    data-slot="empty-description"
                    class="text-xs/normal text-muted-foreground"
                >
                    {description}
                </div>
            </div>
        </div>
    }
}
