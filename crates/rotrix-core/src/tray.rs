//! Tray surface: the desktop background policy, the speed label and the
//! macOS speedometer artwork.
//!
//! Motrix keeps its tray in `src/main/platform/{tray,desktop-background-policy,
//! tray-icon,tray-speedometer}.ts` and drives it from Electron. The parts that
//! decide *what* the tray shows are pure functions, so they live here and are
//! diffed against Motrix's own TypeScript by `scripts/parity`; the window,
//! menu and icon plumbing is `rotrix-desktop`.

use crate::settings::AppSettings;

/// Motrix's `RunMode`. `HideTray` is macOS-only: everywhere else the tray is
/// the only reopen surface and is kept whatever the setting says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    Standard,
    TrayOnly,
    HideTray,
}

impl RunMode {
    pub fn from_setting(value: u8) -> Self {
        match value {
            2 => RunMode::TrayOnly,
            3 => RunMode::HideTray,
            _ => RunMode::Standard,
        }
    }

    pub fn as_setting(self) -> u8 {
        match self {
            RunMode::Standard => 1,
            RunMode::TrayOnly => 2,
            RunMode::HideTray => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }

    /// The `process.platform` name, so parity cases can name a platform.
    pub fn as_node_name(self) -> &'static str {
        match self {
            Platform::MacOs => "darwin",
            Platform::Windows => "win32",
            Platform::Linux => "linux",
        }
    }

    pub fn from_node_name(name: &str) -> Option<Self> {
        match name {
            "darwin" => Some(Platform::MacOs),
            "win32" => Some(Platform::Windows),
            "linux" => Some(Platform::Linux),
            _ => None,
        }
    }
}

/// Which reopen surfaces to keep, as one invariant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopBackgroundPolicy {
    pub keep_tray: bool,
    pub release_main_window_when_hidden: bool,
}

pub fn resolve_desktop_background_policy(
    lightweight_mode: bool,
    platform: Platform,
    run_mode: RunMode,
) -> DesktopBackgroundPolicy {
    let keep_tray = platform != Platform::MacOs || run_mode != RunMode::HideTray;
    DesktopBackgroundPolicy {
        keep_tray,
        // macOS can reopen from the Dock. Windows and Linux force the tray
        // above, so releasing the last renderer never removes every surface.
        release_main_window_when_hidden: lightweight_mode
            && (platform == Platform::MacOs || keep_tray),
    }
}

pub fn policy_for(settings: &AppSettings, platform: Platform) -> DesktopBackgroundPolicy {
    resolve_desktop_background_policy(
        settings.lightweight_mode,
        platform,
        RunMode::from_setting(settings.run_mode),
    )
}

/// `auto`, `light` or `dark`: names the artwork, not the panel background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconColor {
    Auto,
    Light,
    Dark,
}

impl TrayIconColor {
    pub fn from_setting(value: &str) -> Self {
        match value {
            "light" => TrayIconColor::Light,
            "dark" => TrayIconColor::Dark,
            _ => TrayIconColor::Auto,
        }
    }
}

/// Linux artwork is named after the *panel*: `dark` artwork for a light panel.
/// An explicit colour describes the artwork itself, so it inverts here.
pub fn linux_theme_prefix(color: TrayIconColor, system_uses_dark: bool) -> &'static str {
    match color {
        TrayIconColor::Auto => {
            if system_uses_dark {
                "dark"
            } else {
                "light"
            }
        }
        TrayIconColor::Light => "dark",
        TrayIconColor::Dark => "light",
    }
}

/// The file Motrix loads for a given platform, colour and activity state.
pub fn icon_asset_name(
    platform: Platform,
    color: TrayIconColor,
    system_uses_dark: bool,
    active: bool,
) -> String {
    let state = if active { "active" } else { "normal" };
    match platform {
        // macOS uses one template image; the system supplies the tint.
        Platform::MacOs => format!("mo-tray-dark-{state}@2x.png"),
        Platform::Windows => format!("mo-tray-colorful-{state}.ico"),
        Platform::Linux => {
            format!(
                "mo-tray-{}-{state}@2x.png",
                linux_theme_prefix(color, system_uses_dark)
            )
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteUnitSystem {
    Decimal,
    Binary,
}

impl ByteUnitSystem {
    /// `resolveByteUnitSystem`: `system` follows the platform, which reports
    /// decimal on macOS and Windows and binary elsewhere.
    pub fn resolve(setting: &str, platform: Platform) -> Self {
        match setting {
            "decimal" => ByteUnitSystem::Decimal,
            "binary" => ByteUnitSystem::Binary,
            _ => {
                if platform == Platform::MacOs || platform == Platform::Windows {
                    ByteUnitSystem::Decimal
                } else {
                    ByteUnitSystem::Binary
                }
            }
        }
    }

    fn base(self) -> f64 {
        match self {
            ByteUnitSystem::Decimal => 1000.0,
            ByteUnitSystem::Binary => 1024.0,
        }
    }

    fn units(self) -> [&'static str; 4] {
        match self {
            ByteUnitSystem::Decimal => ["KB/s", "MB/s", "GB/s", "TB/s"],
            ByteUnitSystem::Binary => ["KiB/s", "MiB/s", "GiB/s", "TiB/s"],
        }
    }
}

/// `formatSpeed`: the tray keeps its compact presentation, so the smallest unit
/// shown is KB/s or KiB/s and four-digit values drop their decimals.
pub fn format_speed(bytes: f64, unit_system: ByteUnitSystem) -> String {
    let base = unit_system.base();
    let units = unit_system.units();
    if bytes == 0.0 {
        return format!("0 {}", units[0]);
    }
    let mut value = bytes / base;
    let mut unit_index = 0;
    let mut number = value.to_fixed0();
    while parse_number(&number) >= base && unit_index < units.len() - 1 {
        value /= base;
        unit_index += 1;
        number = format_speed_number(value);
    }
    format!("{number} {}", units[unit_index])
}

/// `formatSpeedNumber`: rounding across 999.99 never leaves four-digit
/// fractions behind.
fn format_speed_number(value: f64) -> String {
    let two_decimals = value.to_fixed2();
    if parse_number(&two_decimals) >= 1000.0 {
        value.to_fixed0()
    } else {
        two_decimals
    }
}

// `toFixed` rounds the *exact* binary value half away from zero, so
// `(1.005).toFixed(2)` is `"1.00"`. Rust's `{:.2}` rounds half to even, so the
// expansion is taken to full precision and rounded by hand.
trait JsFixed {
    fn to_fixed0(&self) -> String;
    fn to_fixed2(&self) -> String;
}

impl JsFixed for f64 {
    fn to_fixed0(&self) -> String {
        js_to_fixed(*self, 0)
    }

    fn to_fixed2(&self) -> String {
        js_to_fixed(*self, 2)
    }
}

fn parse_number(text: &str) -> f64 {
    text.parse().unwrap_or(0.0)
}

fn js_to_fixed(value: f64, digits: usize) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let negative = value < 0.0;
    let exact = format!("{:.*}", digits + 30, value.abs());
    let (int_part, frac_part) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let mut all: Vec<u8> = int_part.bytes().chain(frac_part.bytes()).collect();
    let keep = int_part.len() + digits;
    let round_up = all.get(keep).is_some_and(|digit| *digit >= b'5');
    all.truncate(keep);
    if round_up {
        let mut index = all.len();
        loop {
            if index == 0 {
                all.insert(0, b'1');
                break;
            }
            index -= 1;
            if all[index] == b'9' {
                all[index] = b'0';
            } else {
                all[index] += 1;
                break;
            }
        }
    }
    let int_len = all.len().saturating_sub(digits);
    let mut text: String = all[..int_len].iter().map(|b| *b as char).collect();
    let trimmed = text.trim_start_matches('0');
    text = if trimmed.is_empty() {
        "0".into()
    } else {
        trimmed.into()
    };
    if digits > 0 {
        let fraction: String = all[int_len..].iter().map(|b| *b as char).collect();
        text.push('.');
        text.push_str(&fraction);
    }
    if negative && text != "0" {
        format!("-{text}")
    } else {
        text
    }
}

// Motrix's @2x layout: 72x22 pt at scale factor 2.
const SVG_WIDTH: f64 = 144.0;
const SVG_HEIGHT: f64 = 44.0;
const ICON_SIZE: f64 = 32.0;
const ICON_SCALE: f64 = ICON_SIZE / 32.0;
const ICON_Y: f64 = (SVG_HEIGHT - ICON_SIZE) / 2.0;
const TEXT_RIGHT: f64 = SVG_WIDTH - 2.0;
const FONT_SIZE: f64 = 18.0;
const LINE_HEIGHT: f64 = 20.0;
const TEXT_TOP: f64 = (SVG_HEIGHT - 2.0 * LINE_HEIGHT) / 2.0;

/// `buildSpeedometerSvg`: the macOS tray item shows the icon plus both speeds,
/// upload over download, right-aligned.
pub fn build_speedometer_svg(
    icon_svg: &str,
    upload_speed: f64,
    download_speed: f64,
    unit_system: ByteUnitSystem,
) -> String {
    let upload = format_speed(upload_speed, unit_system);
    let download = format_speed(download_speed, unit_system);
    let upload_y = TEXT_TOP + FONT_SIZE;
    let download_y = upload_y + LINE_HEIGHT - 2.0;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{SVG_WIDTH}\" height=\"{SVG_HEIGHT}\">\n  \
<g transform=\"translate(0,{ICON_Y}) scale({ICON_SCALE})\">{icon_svg}</g>\n  \
<text x=\"{TEXT_RIGHT}\" y=\"{upload_y}\" text-anchor=\"end\" font-family=\".SF NS,Helvetica,sans-serif\" font-size=\"{FONT_SIZE}\" fill=\"black\">{upload}</text>\n  \
<text x=\"{TEXT_RIGHT}\" y=\"{download_y}\" text-anchor=\"end\" font-family=\".SF NS,Helvetica,sans-serif\" font-size=\"{FONT_SIZE}\" fill=\"black\">{download}</text>\n\
</svg>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_tray_is_macos_only() {
        for platform in [Platform::Windows, Platform::Linux] {
            let policy = resolve_desktop_background_policy(false, platform, RunMode::HideTray);
            assert!(policy.keep_tray, "{platform:?} must keep the tray");
        }
        assert!(
            !resolve_desktop_background_policy(false, Platform::MacOs, RunMode::HideTray).keep_tray
        );
        assert!(
            resolve_desktop_background_policy(false, Platform::MacOs, RunMode::TrayOnly).keep_tray
        );
    }

    #[test]
    fn lightweight_mode_only_releases_the_window_when_a_surface_remains() {
        assert!(
            resolve_desktop_background_policy(true, Platform::MacOs, RunMode::HideTray)
                .release_main_window_when_hidden
        );
        assert!(
            !resolve_desktop_background_policy(false, Platform::Linux, RunMode::TrayOnly)
                .release_main_window_when_hidden
        );
        assert!(
            resolve_desktop_background_policy(true, Platform::Linux, RunMode::Standard)
                .release_main_window_when_hidden
        );
    }

    #[test]
    fn speed_labels_match_motrix_compact_rules() {
        let binary = ByteUnitSystem::Binary;
        assert_eq!(format_speed(0.0, binary), "0 KiB/s");
        assert_eq!(format_speed(512.0, binary), "1 KiB/s");
        assert_eq!(format_speed(1024.0, binary), "1 KiB/s");
        assert_eq!(format_speed(1024.0 * 1024.0, binary), "1.00 MiB/s");
        // 1023.5 KiB rounds up to 1024, so the label steps to the next unit.
        assert_eq!(format_speed(1024.0 * 1023.5, binary), "1.00 MiB/s");
        assert_eq!(format_speed(1024.0 * 1024.0 * 2000.0, binary), "1.95 GiB/s");
        assert_eq!(format_speed(1000.0, ByteUnitSystem::Decimal), "1 KB/s");
        assert_eq!(
            format_speed(1_500_000.0, ByteUnitSystem::Decimal),
            "1.50 MB/s"
        );
    }

    #[test]
    fn an_explicit_linux_colour_names_the_artwork_not_the_panel() {
        assert_eq!(linux_theme_prefix(TrayIconColor::Light, true), "dark");
        assert_eq!(linux_theme_prefix(TrayIconColor::Dark, false), "light");
        assert_eq!(linux_theme_prefix(TrayIconColor::Auto, true), "dark");
        assert_eq!(linux_theme_prefix(TrayIconColor::Auto, false), "light");
    }

    #[test]
    fn icon_names_follow_the_platform() {
        let color = TrayIconColor::Auto;
        assert_eq!(
            icon_asset_name(Platform::MacOs, color, true, false),
            "mo-tray-dark-normal@2x.png"
        );
        assert_eq!(
            icon_asset_name(Platform::Windows, color, true, true),
            "mo-tray-colorful-active.ico"
        );
        assert_eq!(
            icon_asset_name(Platform::Linux, color, false, true),
            "mo-tray-light-active@2x.png"
        );
    }

    #[test]
    fn the_speedometer_stacks_upload_over_download() {
        let svg = build_speedometer_svg("<g/>", 1.5e6, 2.5e6, ByteUnitSystem::Binary);
        assert!(svg.contains(">1.43 MiB/s</text>"), "{svg}");
        assert!(svg.contains(">2.38 MiB/s</text>"), "{svg}");
        assert!(svg.contains("y=\"20\""), "{svg}");
        assert!(svg.contains("y=\"38\""), "{svg}");
    }
}
