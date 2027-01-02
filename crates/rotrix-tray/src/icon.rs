//! Rasterising the tray artwork.
//!
//! Two sources feed the tray: the PNGs Motrix ships (static icon, one per
//! platform, colour theme and activity state) and the speedometer SVG built by
//! [`rotrix_core::tray::build_speedometer_svg`]. Both end up as straight RGBA,
//! which is what every platform tray API wants.

use rotrix_core::tray::{
    build_speedometer_svg, icon_asset_name, ByteUnitSystem, Platform, TrayIconColor,
};

use crate::assets;

pub const SPEEDOMETER_WIDTH: u32 = 144;
pub const SPEEDOMETER_HEIGHT: u32 = 44;

/// Straight (non-premultiplied) RGBA, as Motrix's `nativeImage` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconRgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl IconRgba {
    fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba,
        }
    }

    /// Opaque pixels, for the tests that only care that something was drawn.
    pub fn opaque_pixels(&self) -> usize {
        self.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count()
    }
}

/// Decode one of Motrix's PNGs.
pub fn decode_png(bytes: &[u8]) -> Result<IconRgba, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // Motrix's artwork is palette based; normalising gives 8-bit RGB(A) with the
    // transparency chunk already applied.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;
    buffer.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buffer
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        png::ColorType::Grayscale => buffer
            .iter()
            .flat_map(|value| [*value, *value, *value, 255])
            .collect(),
        png::ColorType::Indexed => {
            return Err("palette PNGs should have been normalised".into());
        }
    };
    Ok(IconRgba::new(info.width, info.height, rgba))
}

/// The static icon for a platform, colour theme and activity state.
pub fn static_icon(
    platform: Platform,
    color: TrayIconColor,
    system_uses_dark: bool,
    active: bool,
) -> Result<IconRgba, String> {
    let name = icon_asset_name(platform, color, system_uses_dark, active);
    // The PNGs are the ones Motrix ships for Linux and macOS; the Windows .ico
    // is skipped (a tray API takes RGBA, and the same artwork exists as PNG).
    let name = if name.ends_with(".ico") {
        format!(
            "mo-tray-colorful-{}.png",
            if active { "active" } else { "normal" }
        )
    } else {
        name
    };
    let bytes = assets::png(&name).ok_or_else(|| format!("no tray artwork named {name}"))?;
    decode_png(bytes)
}

/// Render an SVG string at its intrinsic size.
pub fn render_svg(svg: &str) -> Result<IconRgba, String> {
    let options = resvg::usvg::Options {
        font_family: ".SF NS".into(),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(svg, &options)
        .map_err(|error| format!("invalid tray SVG: {error}"))?;
    let size = tree.size().to_int_size();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| "tray SVG has no size".to_string())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    Ok(IconRgba::new(
        pixmap.width(),
        pixmap.height(),
        pixmap.data().to_vec(),
    ))
}

/// The macOS speedometer: Motrix's SVG, rasterised.
pub fn speedometer_icon(
    upload: f64,
    download: f64,
    unit_system: ByteUnitSystem,
) -> Result<IconRgba, String> {
    let svg = build_speedometer_svg(&assets::icon_svg(), upload, download, unit_system);
    render_svg(&svg)
}

/// What the tray shows right now: the speedometer on macOS when it is enabled,
/// the static artwork otherwise.
pub fn render(
    platform: Platform,
    color: TrayIconColor,
    system_uses_dark: bool,
    active: bool,
    speedometer: Option<(f64, f64, ByteUnitSystem)>,
) -> Result<IconRgba, String> {
    match (platform, speedometer) {
        (Platform::MacOs, Some((upload, download, unit_system))) => {
            speedometer_icon(upload, download, unit_system)
        }
        _ => static_icon(platform, color, system_uses_dark, active),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_icon_decodes_to_rgba() {
        for name in [
            "mo-tray-dark-normal@2x.png",
            "mo-tray-dark-active@2x.png",
            "mo-tray-light-normal@2x.png",
            "mo-tray-light-active@2x.png",
            "mo-tray-colorful-normal.png",
            "mo-tray-colorful-active.png",
        ] {
            let bytes = assets::png(name).unwrap_or_else(|| panic!("{name} missing"));
            let icon = decode_png(bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(icon.width > 0 && icon.height > 0, "{name}");
            assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
        }
    }

    #[test]
    fn linux_artwork_follows_the_colour_setting() {
        let dark = static_icon(Platform::Linux, TrayIconColor::Auto, true, false).unwrap();
        let light = static_icon(Platform::Linux, TrayIconColor::Auto, false, false).unwrap();
        assert_eq!((dark.width, dark.height), (light.width, light.height));
        assert_ne!(dark.rgba, light.rgba);
        let active = static_icon(Platform::Linux, TrayIconColor::Auto, false, true).unwrap();
        assert_ne!(active.rgba, light.rgba);
    }

    #[test]
    fn windows_falls_back_to_the_png_artwork() {
        let icon = static_icon(Platform::Windows, TrayIconColor::Auto, true, false).unwrap();
        assert_eq!(icon.width, 512);
    }

    #[test]
    fn the_speedometer_renders_at_motrix_geometry() {
        let icon = speedometer_icon(1_500_000.0, 2_500_000.0, ByteUnitSystem::Binary)
            .expect("speedometer renders");
        assert_eq!(
            (icon.width, icon.height),
            (SPEEDOMETER_WIDTH, SPEEDOMETER_HEIGHT)
        );
        assert!(
            icon.opaque_pixels() > 100,
            "the icon artwork should be visible: {}",
            icon.opaque_pixels()
        );
    }

    #[test]
    fn the_static_icon_is_opaque_enough_to_see() {
        let icon = static_icon(Platform::Linux, TrayIconColor::Auto, false, false).unwrap();
        assert!(icon.opaque_pixels() > 0);
    }
}
