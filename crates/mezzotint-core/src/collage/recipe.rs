//! A collage recipe: what a set of collages is made of and how they look. Kept beside the pictures it made
//! (`collage.json`) so **Make again** makes the same ones; every number is clamped to its range on the way in, so a
//! hand-edited file can't ask for more than the dialog can.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The layout maths this build draws. A change that would move a piece of an existing recipe bumps it (and may keep
/// the old function), so the same recipe makes the same collages; a recipe with a higher number is refused.
pub const LAYOUT_VERSION: u32 = 1;

/// The most collages one make writes, and the most pieces one collage holds.
pub const MAX_COUNT: u32 = 50;
pub const MAX_PIECES: u32 = 60;
/// A custom canvas's sides, in pixels.
pub const MIN_SIDE: u32 = 640;
pub const MAX_SIDE: u32 = 8000;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Recipe {
    /// `LAYOUT_VERSION` when it was made.
    #[serde(rename = "layout")]
    pub layout_version: u32,
    pub kind: Layout,
    pub canvas: Canvas,
    pub look: Look,
    pub only_starred: bool,
    pub order: Order,
    pub seed: u64,
    /// How many collages.
    pub count: u32,
    /// Pieces in each (for Repeat: its tiles).
    pub pieces: u32,
    /// Keys a newer Mezzotint wrote, kept as they were.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe {
            layout_version: LAYOUT_VERSION,
            kind: Layout::Mosaic,
            canvas: Canvas::Desktop,
            look: Look::default(),
            only_starred: false,
            order: Order::Random,
            seed: 1,
            count: 3,
            pieces: 12,
            other: Map::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    /// Near-square cells, each picture cropped to fill its cell.
    Grid,
    /// Justified rows, nothing cropped.
    #[default]
    Mosaic,
    /// Random places, angles and overlaps.
    Scatter,
    /// Round a circle, optionally one in the middle.
    Ring { centre: bool },
    /// One picture tiled.
    Repeat,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Order {
    #[default]
    Random,
    /// The gallery's own order, each collage taking up where the last one ended.
    Gallery,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Canvas {
    Phone,
    #[default]
    Desktop,
    Square,
    Portrait,
    Custom {
        w: u32,
        h: u32,
    },
}

/// The fixed canvases, with the names the dialog shows.
pub const CANVASES: [(Canvas, &str); 4] = [
    (Canvas::Phone, "Phone"),
    (Canvas::Desktop, "Desktop (4K)"),
    (Canvas::Square, "Square"),
    (Canvas::Portrait, "Portrait"),
];

impl Canvas {
    /// Width and height in pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        match *self {
            Canvas::Phone => (1179, 2556),
            Canvas::Desktop => (3840, 2160),
            Canvas::Square => (2400, 2400),
            Canvas::Portrait => (2400, 3200),
            Canvas::Custom { w, h } => (w, h),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Look {
    pub background: Background,
    /// Between pieces, in thousandths of the canvas's shorter side (0-100).
    pub gap: u32,
    /// Round each piece, in thousandths of the canvas's shorter side (0-50).
    pub border: u32,
    /// `0xRRGGBB`.
    pub border_colour: u32,
    pub corners: Corners,
    pub shadow: bool,
    /// Scatter and Ring: each piece turned up to this many degrees either way (0-45).
    pub rotation: u32,
    /// Scatter: how much the pieces' sizes differ, % (0-100).
    pub variety: u32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            background: Background::Colour(0x11_1111),
            gap: 10,
            border: 0,
            border_colour: 0xff_ffff,
            corners: Corners::Square,
            shadow: false,
            rotation: 12,
            variety: 40,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Background {
    /// `0xRRGGBB`.
    Colour(u32),
    /// The collage's first picture, blurred and darkened.
    Blurred,
}

impl Default for Background {
    fn default() -> Self {
        Background::Colour(0x11_1111)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Corners {
    #[default]
    Square,
    /// Rounded by this % of a piece's shorter side (0-50).
    Rounded(u32),
    /// Each piece an ellipse.
    Circle,
}

/// Every number in its range; nothing is refused (a recipe from a newer version is `read`'s to refuse).
#[must_use]
pub fn clean(mut r: Recipe) -> Recipe {
    r.layout_version = r.layout_version.max(1);
    r.count = r.count.clamp(1, MAX_COUNT);
    r.pieces = r.pieces.clamp(1, MAX_PIECES);
    if let Canvas::Custom { w, h } = &mut r.canvas {
        *w = (*w).clamp(MIN_SIDE, MAX_SIDE);
        *h = (*h).clamp(MIN_SIDE, MAX_SIDE);
    }
    let l = &mut r.look;
    l.gap = l.gap.min(100);
    l.border = l.border.min(50);
    l.border_colour &= 0xff_ffff;
    if let Background::Colour(c) = &mut l.background {
        *c &= 0xff_ffff;
    }
    if let Corners::Rounded(p) = &mut l.corners {
        *p = (*p).min(50);
    }
    l.rotation = l.rotation.min(45);
    l.variety = l.variety.min(100);
    r
}

/// A recipe from its JSON, cleaned. One from a newer layout is refused before the rest is read, so a newer shape
/// never half-parses.
pub fn read(bytes: &[u8]) -> Result<Recipe, super::CollageError> {
    #[derive(Deserialize)]
    struct Head {
        #[serde(default)]
        layout: u32,
    }
    let head: Head = serde_json::from_slice(bytes).map_err(|_| super::CollageError::Damaged)?;
    if head.layout > LAYOUT_VERSION {
        return Err(super::CollageError::Newer);
    }
    let r: Recipe = serde_json::from_slice(bytes).map_err(|_| super::CollageError::Damaged)?;
    Ok(clean(r))
}
