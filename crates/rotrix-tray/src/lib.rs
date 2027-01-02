//! Tray artwork and menu.
//!
//! Motrix renders its tray from `extra/tray/*.png` and, on macOS, from an SVG
//! built by `tray-speedometer.ts` and rasterised with `@resvg/resvg-wasm`. The
//! artwork and the geometry come from Motrix; the rasteriser here is the Rust
//! `resvg` the wasm build wraps, so the icons are drawn from the same source
//! rather than redrawn.
//!
//! [`rotrix_core::tray`] holds the decisions (policy, speed labels, SVG text);
//! this crate turns them into pixels and, behind the `native` feature, into a
//! real tray item.

mod icon;
mod menu;

pub use icon::{render, IconRgba, SPEEDOMETER_HEIGHT, SPEEDOMETER_WIDTH};
pub use menu::{tray_menu, TrayAction};

/// The icon artwork Motrix ships, embedded so the binary needs no data files.
pub mod assets {
    pub const TRAY_SVG: &str = include_str!("../assets/tray/tray.svg");

    /// `getIconSvg`: the speedometer inlines the icon on a light panel, so every
    /// `fill` becomes black whatever the artwork shipped.
    pub fn icon_svg() -> String {
        let mut out = String::with_capacity(TRAY_SVG.len());
        let mut rest = TRAY_SVG;
        while let Some(index) = rest.find("fill=\"") {
            let (head, tail) = rest.split_at(index);
            out.push_str(head);
            match tail[6..].find('"') {
                Some(end) => {
                    out.push_str("fill=\"black\"");
                    rest = &tail[6 + end + 1..];
                }
                None => {
                    out.push_str(tail);
                    rest = "";
                }
            }
        }
        out.push_str(rest);
        out
    }

    pub fn png(name: &str) -> Option<&'static [u8]> {
        Some(match name {
            "mo-tray-colorful-normal.png" => {
                include_bytes!("../assets/tray/mo-tray-colorful-normal.png")
            }
            "mo-tray-colorful-active.png" => {
                include_bytes!("../assets/tray/mo-tray-colorful-active.png")
            }
            "mo-tray-dark-normal@2x.png" => {
                include_bytes!("../assets/tray/mo-tray-dark-normal@2x.png")
            }
            "mo-tray-dark-active@2x.png" => {
                include_bytes!("../assets/tray/mo-tray-dark-active@2x.png")
            }
            "mo-tray-light-normal@2x.png" => {
                include_bytes!("../assets/tray/mo-tray-light-normal@2x.png")
            }
            "mo-tray-light-active@2x.png" => {
                include_bytes!("../assets/tray/mo-tray-light-active@2x.png")
            }
            _ => return None,
        })
    }
}

#[cfg(feature = "native")]
mod native;
#[cfg(feature = "native")]
pub use native::{TrayEvent, TrayItem};
