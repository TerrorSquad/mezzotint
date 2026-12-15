//! Renders `assets/icon.svg` (`icon-small.svg` up to `SMALL_UP_TO`) into the app icons committed beside it: `icon-<size>.png` for every size in `SIZES`
//! (the Linux desktop entry's hicolor icons, and the window's) and `Mezzotint.icns` (the macOS bundle's), assembled by
//! hand so no icon tool is needed; and `assets/tray.svg` into `tray-<size>.png` (the menu bar / tray template glyph),
//! `assets/tray-plain.svg` (Plain tray icon's dot in a ring) into `tray-plain-<size>.png`, and the browser extension's
//! `extension/icons/icon-<size>.png` for `EXTENSION_SIZES`.
//! Run `cargo run -p mezzotint-app --example make_icon` after changing the SVG;
//! `tests/install.rs` renders them again and fails when the committed files differ.

use std::path::Path;

/// The app icon's PNG sizes.
pub const SIZES: [u32; 10] = [16, 22, 24, 32, 48, 64, 128, 256, 512, 1024];

/// The sizes drawn from `assets/icon-small.svg` instead: at these few pixels the master's margin and glow blur it.
pub const SMALL_UP_TO: u32 = 32;

/// The browser extension's icon sizes, written to `extension/icons/` at the repository root.
pub const EXTENSION_SIZES: [u32; 4] = [16, 32, 48, 128];

/// The tray glyph's PNG sizes: a Linux panel's, and 44 for a Retina menu bar.
pub const TRAY_SIZES: [u32; 4] = [16, 22, 24, 44];

/// The ICNS chunks: the type and the PNG's size in pixels, the order Apple's own tools write.
pub const ICNS_CHUNKS: [(&[u8; 4], u32); 8] = [
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
    (b"ic10", 1024),
];

/// The SVG as a `size`×`size` PNG.
#[must_use]
pub fn render(svg: &[u8], size: u32) -> Vec<u8> {
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).expect("the icon parses");
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("a non-zero size");
    #[allow(clippy::cast_precision_loss)]
    let scale = size as f32 / tree.size().width();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().expect("the PNG encodes")
}

/// An ICNS file: `icns`, the whole length, then each chunk as its type, its length (8 + the PNG's) and the PNG.
#[must_use]
pub fn icns(svg: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, size) in ICNS_CHUNKS {
        let png = render(svg, size);
        body.extend_from_slice(kind);
        body.extend_from_slice(&u32::try_from(png.len() + 8).expect("a small PNG").to_be_bytes());
        body.extend_from_slice(&png);
    }
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&u32::try_from(body.len() + 8).expect("a small file").to_be_bytes());
    out.extend_from_slice(&body);
    out
}

#[allow(dead_code)]
fn main() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let svg = std::fs::read(assets.join("icon.svg")).expect("assets/icon.svg");
    let small = std::fs::read(assets.join("icon-small.svg")).expect("assets/icon-small.svg");
    for size in SIZES {
        let from = if size <= SMALL_UP_TO { &small } else { &svg };
        std::fs::write(assets.join(format!("icon-{size}.png")), render(from, size)).expect("written");
    }
    let extension = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extension/icons");
    std::fs::create_dir_all(&extension).expect("extension/icons");
    for size in EXTENSION_SIZES {
        let from = if size <= SMALL_UP_TO { &small } else { &svg };
        std::fs::write(extension.join(format!("icon-{size}.png")), render(from, size)).expect("written");
    }
    for glyph in ["tray", "tray-plain"] {
        let svg = std::fs::read(assets.join(format!("{glyph}.svg"))).expect("the tray glyph");
        for size in TRAY_SIZES {
            std::fs::write(assets.join(format!("{glyph}-{size}.png")), render(&svg, size)).expect("written");
        }
    }
    std::fs::write(assets.join("Mezzotint.icns"), icns(&svg)).expect("written");
}
