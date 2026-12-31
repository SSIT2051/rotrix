//! Static assets for the Rotrix web UI. Kept as Rust string constants so the
//! server binary is a single self-contained executable (no asset directory to
//! ship, matching Motrix's bundled renderer).

pub const APP_CSS: &str = include_str!("../assets/app.css");
pub const APP_JS: &str = include_str!("../assets/app.js");
pub const FAVICON: &str = include_str!("../assets/favicon.svg");
