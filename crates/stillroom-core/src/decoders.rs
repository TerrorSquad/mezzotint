//! Decoder plugins' side in core (M25, ADR 0025 decision 3): which plugin reads a picture Stillroom can't (the
//! routing table: magic first, then extension, never a format Stillroom reads itself), and the caps every answer is
//! held to before a pixel buffer is built. Core stays wasmtime-free: the window fills the `Decoders` port from its
//! plugin host and sets it on the open library (`OpenLibrary::set_decoders`); the CLI never does.

use std::collections::BTreeSet;

use image::RgbaImage;

use crate::import::MAX_PICTURE_BYTES;
use crate::limits::{MAX_ALLOC, MAX_PIXELS};

/// What a probe sees of a picture: its first bytes.
pub const HEAD: usize = 64 * 1024;
/// Every magic pattern lies within a file's first this many bytes (the manifest's own cap).
pub const MAGIC_WITHIN: usize = 64;
/// The side a thumbnail asks a decoder for: twice the 480 px tile, so the @2x one is sharp too.
pub const THUMB_MAX_SIDE: u32 = 960;

/// Bytes a file of the format holds at `offset`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Magic {
    pub offset: usize,
    pub bytes: Vec<u8>,
}

/// One decoder an on plugin declares, with what it claims. The table keeps them in install order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    /// The plugin's id.
    pub plugin: String,
    /// The plugin's name, for "Read by plugin <name>".
    pub plugin_name: String,
    /// The decoder's id in the manifest: what the plugin is asked for.
    pub decoder: String,
    /// Lower-case, without the dot.
    pub extensions: Vec<String>,
    pub magic: Vec<Magic>,
}

/// Where a picture goes: one plugin's decoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub plugin: String,
    pub plugin_name: String,
    pub decoder: String,
}

impl From<&Claim> for Route {
    fn from(c: &Claim) -> Route {
        Route {
            plugin: c.plugin.clone(),
            plugin_name: c.plugin_name.clone(),
            decoder: c.decoder.clone(),
        }
    }
}

/// Extensions Stillroom reads itself, or stores as videos: never routed to a plugin.
const BUILTIN_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "tif", "tiff", "jxl"];

fn extension_of(name: &str) -> Option<String> {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())
}

/// Whether Stillroom reads this picture itself (by its bytes or its name), so no plugin may: a plugin can't
/// intercept a JPEG.
#[must_use]
pub fn builtin(name: &str, head: &[u8]) -> bool {
    use image::ImageFormat as F;
    if crate::jxl::is_jxl(head) || crate::gallery::is_video(name) {
        return true;
    }
    if matches!(
        image::guess_format(head),
        Ok(F::Jpeg | F::Png | F::Gif | F::WebP | F::Tiff)
    ) {
        return true;
    }
    extension_of(name).is_some_and(|e| BUILTIN_EXTENSIONS.contains(&e.as_str()))
}

/// The routing table: every on decoder's claims, in install order. Two plugins claiming one format: the first
/// installed wins, and the other is listed by `also_claimed` (no silent switch).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    claims: Vec<Claim>,
}

impl Table {
    #[must_use]
    pub fn new(claims: Vec<Claim>) -> Table {
        Table { claims }
    }

    #[must_use]
    pub fn claims(&self) -> &[Claim] {
        &self.claims
    }

    /// The decoder for a picture named `name` that starts with `head`: a magic match first (any claim, in install
    /// order), then the extension. `None` for a format Stillroom reads itself, or one nobody claims.
    #[must_use]
    pub fn route(&self, name: &str, head: &[u8]) -> Option<Route> {
        if builtin(name, head) {
            return None;
        }
        let magic_hit = |m: &Magic| {
            m.offset + m.bytes.len() <= MAGIC_WITHIN && head.get(m.offset..m.offset + m.bytes.len()) == Some(&m.bytes)
        };
        if let Some(c) = self.claims.iter().find(|c| c.magic.iter().any(magic_hit)) {
            return Some(c.into());
        }
        let ext = extension_of(name)?;
        self.claims
            .iter()
            .find(|c| c.extensions.contains(&ext))
            .map(Route::from)
    }

    /// Every extension an on decoder claims (never a built-in one or a video's): what import takes besides its own kinds.
    #[must_use]
    pub fn extensions(&self) -> BTreeSet<String> {
        self.claims
            .iter()
            .flat_map(|c| c.extensions.iter().cloned())
            .filter(|e| !builtin(&format!("x.{e}"), &[]))
            .collect()
    }

    /// Each later claim of an extension or a magic pattern an earlier plugin already holds: (the later plugin's
    /// id, its decoder, the earlier plugin's name). The Plugins screen shows it as "also claimed by".
    #[must_use]
    pub fn also_claimed(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for (i, c) in self.claims.iter().enumerate() {
            let earlier = self.claims[..i].iter().find(|e| {
                e.plugin != c.plugin
                    && (c.extensions.iter().any(|x| e.extensions.contains(x))
                        || c.magic.iter().any(|m| e.magic.contains(m)))
            });
            if let Some(e) = earlier {
                out.push((c.plugin.clone(), c.decoder.clone(), e.plugin_name.clone()));
            }
        }
        out
    }
}

/// What a decoder returned, before any check.
#[derive(Clone, PartialEq, Eq)]
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

// Pixels never reach a log or `Debug`: only the size.
impl std::fmt::Debug for Decoded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Decoded")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.rgba.len())
            .finish()
    }
}

/// Why a plugin decode gave no picture. Plain words for the window; nothing the plugin said is logged.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("the picture is too large to hand to a plugin")]
    InputTooLarge,
    #[error("the plugin can't read this picture")]
    Declined,
    #[error("the plugin's picture has no pixels")]
    Empty,
    #[error("the plugin's picture has more pixels than Stillroom shows")]
    TooManyPixels,
    #[error("the plugin's picture would take more memory than Stillroom allows")]
    TooLarge,
    #[error("the plugin's picture isn't the size it says")]
    SizeMismatch,
    /// Locked, covered, converting, or the plugin is off or gone.
    #[error("{0}")]
    Refused(String),
    #[error("the plugin failed: {0}")]
    Failed(String),
}

/// Holds a decoder's answer to the caps: no pixels, more than `MAX_PIXELS`, more than `MAX_ALLOC` or a buffer that
/// isn't `width * height * 4` bytes is an error, checked before any image is built (never a panic or a partial
/// picture).
pub fn check(d: Decoded) -> Result<RgbaImage, DecodeError> {
    let pixels = u64::from(d.width) * u64::from(d.height);
    if pixels == 0 {
        return Err(DecodeError::Empty);
    }
    if pixels > MAX_PIXELS {
        return Err(DecodeError::TooManyPixels);
    }
    let want = pixels * 4;
    if want > MAX_ALLOC || d.rgba.len() as u64 > MAX_ALLOC {
        return Err(DecodeError::TooLarge);
    }
    if d.rgba.len() as u64 != want {
        return Err(DecodeError::SizeMismatch);
    }
    RgbaImage::from_raw(d.width, d.height, d.rgba).ok_or(DecodeError::SizeMismatch)
}

/// The port the window fills with its plugin host. It must not hold the open library strongly (the library holds
/// the port): a lock lets both go.
pub trait Decoders: Send + Sync {
    /// The routing table's answer for a picture named `name` that starts with `head` (`Table::route`).
    fn route(&self, name: &str, head: &[u8]) -> Option<Route>;

    /// Every extension an on decoder claims (`Table::extensions`).
    fn extensions(&self) -> BTreeSet<String>;

    /// Runs the plugin: its raw answer, unchecked. A refusal (locked, covered, converting) is `Refused`.
    ///
    /// # Errors
    /// Why the plugin gave no picture.
    fn call(&self, route: &Route, bytes: &[u8], max_side: Option<u32>) -> Result<Decoded, DecodeError>;

    /// The picture through `route`, held to the caps: the input to `MAX_PICTURE_BYTES`, the answer by `check`.
    ///
    /// # Errors
    /// Why there is no picture.
    fn decode(&self, route: &Route, bytes: &[u8], max_side: Option<u32>) -> Result<RgbaImage, DecodeError> {
        if bytes.len() > MAX_PICTURE_BYTES {
            return Err(DecodeError::InputTooLarge);
        }
        check(self.call(route, bytes, max_side)?)
    }
}

/// The first `HEAD` bytes of a picture.
#[must_use]
pub fn head(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.len().min(HEAD)]
}
