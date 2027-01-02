//! Window commands (`command:closeCurrentWindow`, `minimizeCurrentWindow`,
//! `toggleMaximizeCurrentWindow`, `showMainWindow`, `showAddTaskWindow`,
//! `resizeWindow`).
//!
//! Motrix's window commands are Electron calls. Here the server holds a
//! [`WindowController`]: the desktop shell installs one backed by its real
//! webview window, and a headless server installs [`HeadlessWindow`], which
//! reports that no window exists rather than pretending the command ran.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowResult {
    pub ok: bool,
    /// `webview` | `headless`
    pub target: &'static str,
}

pub trait WindowController: Send + Sync {
    fn close(&self) -> WindowResult;
    fn minimize(&self) -> WindowResult;
    fn toggle_maximize(&self) -> WindowResult;
    fn show_main(&self) -> WindowResult;
    fn show_add_task(&self) -> WindowResult;
    fn resize(&self, width: u32, height: u32) -> WindowResult;
    fn maximized(&self) -> bool;
}

pub struct HeadlessWindow;

impl WindowController for HeadlessWindow {
    fn close(&self) -> WindowResult {
        WindowResult {
            ok: false,
            target: "headless",
        }
    }
    fn minimize(&self) -> WindowResult {
        WindowResult {
            ok: false,
            target: "headless",
        }
    }
    fn toggle_maximize(&self) -> WindowResult {
        WindowResult {
            ok: false,
            target: "headless",
        }
    }
    fn show_main(&self) -> WindowResult {
        WindowResult {
            ok: false,
            target: "headless",
        }
    }
    fn show_add_task(&self) -> WindowResult {
        WindowResult {
            ok: false,
            target: "headless",
        }
    }
    fn resize(&self, _width: u32, _height: u32) -> WindowResult {
        WindowResult {
            ok: false,
            target: "headless",
        }
    }
    fn maximized(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_window_reports_it_cannot_act() {
        let window = HeadlessWindow;
        assert!(!window.close().ok);
        assert_eq!(window.resize(800, 600).target, "headless");
        assert!(!window.maximized());
    }
}
