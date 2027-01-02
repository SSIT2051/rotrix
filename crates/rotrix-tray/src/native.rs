//! The real tray item, behind the `native` feature.
//!
//! Motrix's `setupTray` keeps one `Tray`, swaps its image on
//! `engineActiveChanged`/`statsUpdated`, rebuilds the icon when the colour theme
//! changes, applies the tray menu from the menu registry and destroys the item
//! when the desktop background policy stops asking for one. This module keeps
//! the same lifecycle with `tray-icon` and `muda`; every decision it makes comes
//! from [`rotrix_core::tray`] and [`crate::tray_menu`].

use rotrix_core::settings::AppSettings;
use rotrix_core::tray::{
    self, resolve_desktop_background_policy, ByteUnitSystem, Platform, RunMode, TrayIconColor,
};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::menu::TrayMenuItem;
use crate::{assets, icon, tray_menu, TrayAction};

/// What the tray asks the shell to do. The shell owns the window and the RPC
/// client, so the tray only reports intent.
#[derive(Debug, Clone, PartialEq)]
pub enum TrayEvent {
    ShowMain,
    HideMain,
    NewTask,
    NewBtTask,
    OpenFile,
    OpenManual,
    CheckForUpdates,
    RecoverInterface,
    Preferences,
    PauseAll,
    ResumeAll,
    Quit,
}

impl TrayEvent {
    fn for_action(action: TrayAction) -> Self {
        match action {
            TrayAction::NewTask => TrayEvent::NewTask,
            TrayAction::NewBtTask => TrayEvent::NewBtTask,
            TrayAction::OpenFile => TrayEvent::OpenFile,
            TrayAction::ShowMain => TrayEvent::ShowMain,
            TrayAction::OpenManual => TrayEvent::OpenManual,
            TrayAction::CheckForUpdates => TrayEvent::CheckForUpdates,
            TrayAction::RecoverInterface => TrayEvent::RecoverInterface,
            TrayAction::Preferences => TrayEvent::Preferences,
            TrayAction::Quit => TrayEvent::Quit,
        }
    }
}

pub struct TrayItem {
    tray: TrayIcon,
    menu: Menu,
    platform: Platform,
    color: TrayIconColor,
    active: bool,
    speedometer: bool,
    unit_system: ByteUnitSystem,
    system_uses_dark: bool,
    events: Vec<TrayMenuItem>,
}

impl TrayItem {
    /// Create the tray item if the settings ask for one.
    pub fn from_settings(
        settings: &AppSettings,
        system_uses_dark: bool,
    ) -> Result<Option<Self>, String> {
        let platform = Platform::current();
        let policy = tray::policy_for(settings, platform);
        if !policy.keep_tray {
            return Ok(None);
        }
        let color = TrayIconColor::from_setting(&settings.tray_icon_color);
        let unit_system = ByteUnitSystem::resolve(&settings.byte_unit_system, platform);
        let menu = build_menu(&tray_menu())?;
        let icon = icon::render(platform, color, system_uses_dark, false, None)?;
        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip("Rotrix")
            .with_icon(to_icon(&icon)?);
        if platform == Platform::MacOs {
            // Motrix never shows a tooltip on macOS, which draws its own.
            builder = builder.with_tooltip("");
        }
        let tray = builder.build().map_err(|error| error.to_string())?;
        Ok(Some(Self {
            tray,
            menu,
            platform,
            color,
            active: false,
            speedometer: settings.tray_speedometer,
            unit_system,
            system_uses_dark,
            events: tray_menu(),
        }))
    }

    /// `onEngineActiveChanged`: the artwork has a normal and an active state.
    pub fn set_active(&mut self, active: bool) -> Result<(), String> {
        self.active = active;
        self.refresh_icon(None)
    }

    /// `onStatsUpdated`: only macOS draws the speedometer, as in Motrix.
    pub fn set_stats(&mut self, upload: f64, download: f64) -> Result<(), String> {
        if !(self.platform == Platform::MacOs && self.speedometer) {
            return Ok(());
        }
        self.refresh_icon(Some((upload, download, self.unit_system)))
    }

    /// `onSettingsChanged`: run mode, lightweight mode, colour and unit system all
    /// change what the tray looks like, and the policy can ask for it to go away.
    pub fn apply_settings(
        &mut self,
        previous: &AppSettings,
        updated: &AppSettings,
        system_uses_dark: bool,
    ) -> Result<(), String> {
        self.system_uses_dark = system_uses_dark;
        let policy = resolve_desktop_background_policy(
            updated.lightweight_mode,
            self.platform,
            RunMode::from_setting(updated.run_mode),
        );
        if !policy.keep_tray {
            return Err("tray no longer wanted".into());
        }
        if previous.tray_icon_color != updated.tray_icon_color {
            self.color = TrayIconColor::from_setting(&updated.tray_icon_color);
        }
        self.unit_system = ByteUnitSystem::resolve(&updated.byte_unit_system, self.platform);
        self.speedometer = updated.tray_speedometer;
        if previous.tray_speedometer && !updated.tray_speedometer {
            // Revert to the static artwork straight away.
            return self.refresh_icon(None);
        }
        self.refresh_icon(None)
    }

    fn refresh_icon(
        &mut self,
        speedometer: Option<(f64, f64, ByteUnitSystem)>,
    ) -> Result<(), String> {
        let speedometer = if self.platform == Platform::MacOs && self.speedometer {
            speedometer
        } else {
            None
        };
        let icon = icon::render(
            self.platform,
            self.color,
            self.system_uses_dark,
            self.active,
            speedometer,
        )?;
        self.tray
            .set_icon(Some(to_icon(&icon)?))
            .map_err(|error| error.to_string())
    }

    /// The event a menu id maps to, if it is one of the tray's own items.
    pub fn event_for(&self, id: &MenuId) -> Option<TrayEvent> {
        let text = id.0.as_str();
        self.events
            .iter()
            .find(|item| menu_id(item) == text)
            .map(|item| TrayEvent::for_action(item.action))
    }

    /// Drain the platform menu channel.
    pub fn poll(&self) -> Vec<TrayEvent> {
        let mut events = Vec::new();
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if let Some(event) = self.event_for(&event.id) {
                events.push(event);
            }
        }
        events
    }

    pub fn icon_svg(&self) -> &'static str {
        assets::TRAY_SVG
    }

    pub fn menu(&self) -> &Menu {
        &self.menu
    }
}

fn menu_id(item: &TrayMenuItem) -> String {
    format!("rotrix.tray.{}", item.label_key)
}

fn build_menu(items: &[TrayMenuItem]) -> Result<Menu, String> {
    let menu = Menu::new();
    for item in items {
        if item.separator_before {
            menu.append(&PredefinedMenuItem::separator())
                .map_err(|error| error.to_string())?;
        }
        let entry = MenuItem::with_id(menu_id(item), item.label_key, true, None);
        menu.append(&entry).map_err(|error| error.to_string())?;
    }
    Ok(menu)
}

fn to_icon(art: &icon::IconRgba) -> Result<Icon, String> {
    Icon::from_rgba(art.rgba.clone(), art.width, art.height).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_round_trip_through_the_events_list() {
        let wanted = tray_menu();
        for item in &wanted {
            let id = menu_id(item);
            let found = wanted
                .iter()
                .find(|candidate| menu_id(candidate) == id)
                .map(|candidate| TrayEvent::for_action(candidate.action));
            assert!(found.is_some(), "{id} did not resolve");
        }
    }

    #[test]
    fn the_icon_fits_what_tray_icon_accepts() {
        let art = icon::static_icon(Platform::Linux, TrayIconColor::Auto, false, false).unwrap();
        assert!(to_icon(&art).is_ok());
    }
}
