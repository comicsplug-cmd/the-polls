//! Static assets embedded in the binary at compile time.

pub const APP_CSS: &str = include_str!(concat!(env!("OUT_DIR"), "/app.css"));
pub const APP_JS: &str = include_str!("../../assets/app.js");
pub const FAVICON_SVG: &str = include_str!("../../assets/favicon.svg");
pub const OG_IMAGE_PNG: &[u8] = include_bytes!("../../assets/og-image.png");
