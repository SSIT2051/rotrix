//! Tray integration for the desktop shell (`--features tray`).
//!
//! Motrix runs its tray on the Electron main loop, next to the window and the
//! engine it reports on. Here the tray keeps that place: it polls the engine
//! once a second, swaps the artwork when the engine becomes active and applies
//! menu clicks. Everything it decides with — artwork, menu order, background
//! policy, speed labels — comes from `rotrix-tray` and `rotrix_core::tray`.

use rotrix_core::settings::AppSettings;
use rotrix_core::Rotrix;
use rotrix_tray::{TrayEvent, TrayItem};
use std::sync::Arc;
use std::time::Duration;

/// The tray's view of the app: the engine for stats and settings, plus the
/// window actions the shell owns.
pub struct TrayHost {
    pub rotrix: Arc<Rotrix>,
    pub runtime: tokio::runtime::Runtime,
    pub toggle_window: Box<dyn Fn() + Send>,
    pub quit: Box<dyn Fn() + Send>,
}

impl TrayHost {
    fn settings(&self) -> AppSettings {
        self.runtime.block_on(self.rotrix.manager.settings()).app
    }

    fn handle(&self, event: TrayEvent) {
        match event {
            TrayEvent::Quit => (self.quit)(),
            TrayEvent::PauseAll => {
                self.runtime.block_on(self.rotrix.manager.pause_all());
            }
            TrayEvent::ResumeAll => {
                self.runtime.block_on(self.rotrix.manager.resume_all());
            }
            // Motrix brings the window forward and routes the command to the
            // renderer; every other tray item ends up on a page.
            _ => (self.toggle_window)(),
        }
    }
}

/// Run the tray on the calling thread, until the tray is no longer wanted.
pub fn run(
    rotrix: Arc<Rotrix>,
    toggle_window: Box<dyn Fn() + Send>,
    quit: Box<dyn Fn() + Send>,
) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let host = TrayHost {
        rotrix,
        runtime,
        toggle_window,
        quit,
    };
    let mut tray = match TrayItem::from_settings(&host.settings(), system_uses_dark())? {
        Some(tray) => tray,
        // `HideTray` on macOS: no item, the Dock is the reopen surface.
        None => return Ok(()),
    };

    #[cfg(target_os = "linux")]
    gtk::init().map_err(|error| format!("GTK is needed for the tray: {error}"))?;

    let mut previous = host.settings();
    loop {
        for event in tray.poll() {
            host.handle(event);
        }
        let stats = host.runtime.block_on(host.rotrix.manager.stats());
        tray.set_active(stats.active_tasks > 0)?;
        tray.set_stats(
            stats.total_upload_speed as f64,
            stats.total_download_speed as f64,
        )?;
        let current = host.settings();
        if current.tray_icon_color != previous.tray_icon_color
            || current.tray_speedometer != previous.tray_speedometer
            || current.byte_unit_system != previous.byte_unit_system
            || current.run_mode != previous.run_mode
            || current.lightweight_mode != previous.lightweight_mode
        {
            tray.apply_settings(&previous, &current, system_uses_dark())?;
            previous = current;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Motrix asks `nativeTheme` whether the panel is dark. Without a toolkit hook
/// there is nothing to ask, so Rotrix follows the colour the user picked and
/// treats `auto` as a light panel.
fn system_uses_dark() -> bool {
    false
}
