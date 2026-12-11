//! Blur faces while browsing (ADR 0038), as the window draws it: every decode of a blurred gallery's picture (a
//! thumbnail, the viewer's frame, the strip, Duplicates, the Trash) goes through `apply` before it is uploaded, so a
//! face is never drawn unhidden. A picture not looked at yet is hidden whole until its answer lands. The pictures on
//! disk and the thumbnails cache stay as they are; the hiding happens in memory at each load.

use image::RgbaImage;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::face_blur::Shield;
use mezzotint_core::looks::faces::{self, Style};
use std::sync::atomic::{AtomicU8, Ordering};

/// Copy picture in a blurred gallery asks first: what goes on the clipboard is the picture as it is on disk.
pub const COPY_WHOLE: &str = "This copies the picture without its blur.";

/// The library's style (`prefs.json` `faceBlur.style`), read by the loaders off the UI thread.
static STYLE: AtomicU8 = AtomicU8::new(0);

/// Sets the style the loaders draw with (on open and from Settings).
pub fn set_style(s: Style) {
    STYLE.store(u8::from(s == Style::Pixelate), Ordering::Relaxed);
}

#[must_use]
pub fn style() -> Style {
    if STYLE.load(Ordering::Relaxed) == 1 {
        Style::Pixelate
    } else {
        Style::Blur
    }
}

/// What a picture is drawn under now: 0 when it isn't hidden, else a value that changes whenever its hiding does
/// (its areas, a look landing, the style). A decode made under another key is stale; one made under 0 must never
/// be drawn once the key isn't 0.
#[must_use]
pub fn key(lib: &OpenLibrary, gallery: &str, file: &str) -> u64 {
    key_of(&lib.face_shield(gallery, file))
}

fn key_of((shield, stamp): &(Shield, u64)) -> u64 {
    match shield {
        Shield::Off => 0,
        _ => (stamp.max(&1) << 1) | u64::from(style() == Style::Pixelate),
    }
}

/// Hides `img` (picture `file` of `gallery`, upright, at any size) as its gallery says, and returns the key it was
/// drawn under (`key`).
pub fn apply(lib: &OpenLibrary, gallery: &str, file: &str, img: &mut RgbaImage) -> u64 {
    let now = lib.face_shield(gallery, file);
    match &now.0 {
        Shield::Off => {}
        Shield::Whole => faces::hide_whole(img, style()),
        Shield::Areas(areas) => {
            let masks: Vec<_> = areas.iter().map(mezzotint_core::looks::face_blur::Area::mask).collect();
            faces::hide(img, &masks, style());
        }
    }
    key_of(&now)
}

/// Whether a decode made under key `made` may be drawn when the picture's key is `now`: the same, or one hidden
/// some way (shown until the new one lands), never one drawn whole for a picture now hidden.
#[must_use]
pub fn drawable(made: u64, now: u64) -> bool {
    made == now || made != 0
}

#[cfg(test)]
mod tests {
    use super::drawable;

    #[test]
    fn unhidden_never_stands_in_for_hidden() {
        assert!(drawable(0, 0));
        assert!(drawable(6, 6));
        assert!(drawable(6, 8), "a stale hidden one shows until the new lands");
        assert!(
            drawable(6, 0),
            "turned off: the hidden one shows until the plain one lands"
        );
        assert!(!drawable(0, 6), "turned on: never the unhidden one");
    }
}
