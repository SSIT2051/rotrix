//! Static assets for the Rotrix web UI. Kept as Rust string constants so the
//! server binary is a single self-contained executable (no asset directory to
//! ship, matching Motrix's bundled renderer).

pub const APP_CSS: &str = include_str!("../assets/app.css");
pub const APP_JS: &str = include_str!("../assets/app.js");
pub const FAVICON: &str = include_str!("../assets/favicon.svg");

/// Files vendored from Motrix's renderer (stylesheet, Inter subset, tile icons,
/// logo). Embedded so the server binary stays self-contained.
pub fn motrix(path: &str) -> Option<(&'static str, &'static [u8])> {
    macro_rules! files {
        ($($name:literal => $mime:literal),+ $(,)?) => {
            match path {
                $($name => Some(($mime, include_bytes!(concat!("../assets/motrix/", $name)) as &'static [u8])),)+
                _ => None,
            }
        };
    }
    macro_rules! fonts {
        ($($name:literal),+ $(,)?) => {
            match path {
                $($name => Some((
                    "font/woff2",
                    include_bytes!(concat!("../assets/motrix/fonts/", $name)) as &'static [u8],
                )),)+
                _ => None,
            }
        };
    }
    if let Some(found) = fonts! {
        "inter-cyrillic-ext-wght-normal-msQlbvh4.woff2",
        "inter-cyrillic-wght-normal-2agz58b6.woff2",
        "inter-greek-ext-wght-normal-B3KD7d9_.woff2",
        "inter-greek-wght-normal-Cya7PFu9.woff2",
        "inter-vietnamese-wght-normal-DhWuCktV.woff2",
        "inter-latin-ext-wght-normal-D1UEuuI2.woff2",
        "inter-latin-wght-normal-B-_oQOMI.woff2",
    } {
        return Some(found);
    }
    files! {
        "app.css" => "text/css; charset=utf-8",
        "mo-logo.svg" => "image/svg+xml",
        "speed-standard@1x.webp" => "image/webp",
        "speed-standard@2x.webp" => "image/webp",
        "speed-limited@1x.webp" => "image/webp",
        "speed-limited@2x.webp" => "image/webp",
        "speed-auto@1x.webp" => "image/webp",
        "speed-auto@2x.webp" => "image/webp",
        "icon-about@1x.webp" => "image/webp",
        "icon-about@2x.webp" => "image/webp",
        "icon-advanced@1x.webp" => "image/webp",
        "icon-advanced@2x.webp" => "image/webp",
        "icon-appearance@1x.webp" => "image/webp",
        "icon-appearance@2x.webp" => "image/webp",
        "icon-bittorrent@1x.webp" => "image/webp",
        "icon-bittorrent@2x.webp" => "image/webp",
        "icon-download@1x.webp" => "image/webp",
        "icon-download@2x.webp" => "image/webp",
        "icon-general@1x.webp" => "image/webp",
        "icon-general@2x.webp" => "image/webp",
        "icon-integration@1x.webp" => "image/webp",
        "icon-integration@2x.webp" => "image/webp",
        "icon-network@1x.webp" => "image/webp",
        "icon-network@2x.webp" => "image/webp",
        "fonts/inter-latin-wght-normal-B-_oQOMI.woff2" => "font/woff2",
        "fonts/inter-latin-ext-wght-normal-D1UEuuI2.woff2" => "font/woff2",
        "fonts/inter-cyrillic-wght-normal-2agz58b6.woff2" => "font/woff2",
        "fonts/inter-cyrillic-ext-wght-normal-msQlbvh4.woff2" => "font/woff2",
        "fonts/inter-greek-wght-normal-Cya7PFu9.woff2" => "font/woff2",
        "fonts/inter-greek-ext-wght-normal-B3KD7d9_.woff2" => "font/woff2",
        "fonts/inter-vietnamese-wght-normal-DhWuCktV.woff2" => "font/woff2",
    }
}
