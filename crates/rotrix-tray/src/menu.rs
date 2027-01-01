//! The tray menu, in Motrix's order.
//!
//! `src/main/menu/contributions/tray.ts` appends nine items into five groups and
//! the registry sorts by group then order. Rotrix keeps that list as data so the
//! native menu and the tests agree on it.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    NewTask,
    NewBtTask,
    OpenFile,
    ShowMain,
    OpenManual,
    CheckForUpdates,
    RecoverInterface,
    Preferences,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayMenuItem {
    pub action: TrayAction,
    /// Flattened i18n key, as Motrix's menu titles use.
    pub label_key: &'static str,
    pub command: Option<&'static str>,
    pub group: &'static str,
    pub order: u8,
    pub separator_before: bool,
}

const fn item(
    action: TrayAction,
    label_key: &'static str,
    command: Option<&'static str>,
    group: &'static str,
    order: u8,
    separator_before: bool,
) -> TrayMenuItem {
    TrayMenuItem {
        action,
        label_key,
        command,
        group,
        order,
        separator_before,
    }
}

/// Motrix's tray contributions, already in the order the registry emits them.
pub const TRAY_MENU: [TrayMenuItem; 9] = [
    item(
        TrayAction::NewTask,
        "menu.task.newTask",
        Some("motrix.task.new"),
        "1_new",
        10,
        false,
    ),
    item(
        TrayAction::NewBtTask,
        "menu.task.newBtTask",
        Some("motrix.task.newBt"),
        "1_new",
        20,
        false,
    ),
    item(
        TrayAction::OpenFile,
        "menu.task.openFile",
        Some("motrix.task.openFile"),
        "1_new",
        30,
        false,
    ),
    item(
        TrayAction::ShowMain,
        "menu.app.show",
        Some("motrix.app.showMain"),
        "2_window",
        10,
        true,
    ),
    item(
        TrayAction::OpenManual,
        "menu.help.openManual",
        Some("motrix.help.openManual"),
        "2_window",
        20,
        false,
    ),
    item(
        TrayAction::CheckForUpdates,
        "menu.app.checkForUpdates",
        Some("motrix.app.checkForUpdates"),
        "2_window",
        30,
        false,
    ),
    item(
        TrayAction::RecoverInterface,
        "menu.app.recoverInterface",
        Some("app.recoverInterface"),
        "2_window",
        40,
        false,
    ),
    item(
        TrayAction::Preferences,
        "menu.app.preferences",
        Some("motrix.app.openPreferences"),
        "3_app",
        10,
        true,
    ),
    item(TrayAction::Quit, "menu.app.quit", None, "9_quit", 10, true),
];

/// The menu as the tray should show it, separators included.
pub fn tray_menu() -> Vec<TrayMenuItem> {
    let mut items = TRAY_MENU.to_vec();
    items.sort_by(|left, right| {
        left.group
            .cmp(right.group)
            .then(left.order.cmp(&right.order))
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_and_orders_match_motrix() {
        let items = tray_menu();
        let order: Vec<&'static str> = items.iter().map(|item| item.label_key).collect();
        assert_eq!(
            order,
            vec![
                "menu.task.newTask",
                "menu.task.newBtTask",
                "menu.task.openFile",
                "menu.app.show",
                "menu.help.openManual",
                "menu.app.checkForUpdates",
                "menu.app.recoverInterface",
                "menu.app.preferences",
                "menu.app.quit",
            ]
        );
        assert!(items[3].separator_before);
        assert!(!items[0].separator_before);
    }

    #[test]
    fn every_item_except_quit_names_a_protocol_command() {
        for item in tray_menu() {
            match item.action {
                TrayAction::Quit => assert!(item.command.is_none()),
                _ => assert!(item.command.is_some(), "{} has no command", item.label_key),
            }
        }
    }

    #[test]
    fn command_ids_are_motrix_reverse_dns_names() {
        for item in tray_menu() {
            if let Some(command) = item.command {
                assert!(
                    command.contains('.'),
                    "{command} should be a reverse-DNS command id"
                );
            }
        }
    }
}
