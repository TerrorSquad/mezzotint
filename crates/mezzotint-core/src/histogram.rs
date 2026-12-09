//! The details panel's histogram and aspect ratio (ADR 0024), pure: counted from the picture the viewer already
//! decoded, named from the listed size.

use image::RgbaImage;

use crate::query::{Shape, shape_of};

/// Bins per channel.
pub const BINS: usize = 64;

/// Counts per channel and for luminance (Rec. 709 weights on the 8-bit values), and the share of pixels whose
/// luminance is 0 (`clipped_dark`) or 255 (`clipped_light`), 0..1. Fully transparent pixels aren't counted.
#[derive(Debug, Clone, PartialEq)]
pub struct Bins {
    pub r: [u32; BINS],
    pub g: [u32; BINS],
    pub b: [u32; BINS],
    pub luma: [u32; BINS],
    pub clipped_dark: f32,
    pub clipped_light: f32,
}

/// Rec. 709 luminance of 8-bit values, rounded: `0.2126 R + 0.7152 G + 0.0722 B`.
#[must_use]
pub fn luma(r: u8, g: u8, b: u8) -> u8 {
    let y = (2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b) + 5000) / 10_000;
    u8::try_from(y).unwrap_or(u8::MAX)
}

fn bin(v: u8) -> usize {
    usize::from(v >> 2)
}

/// The picture's histogram.
#[must_use]
pub fn bins(img: &RgbaImage) -> Bins {
    let mut out = Bins {
        r: [0; BINS],
        g: [0; BINS],
        b: [0; BINS],
        luma: [0; BINS],
        clipped_dark: 0.0,
        clipped_light: 0.0,
    };
    let (mut counted, mut dark, mut light) = (0u64, 0u64, 0u64);
    for p in img.pixels() {
        let [red, green, blue, alpha] = p.0;
        if alpha == 0 {
            continue;
        }
        counted += 1;
        out.r[bin(red)] += 1;
        out.g[bin(green)] += 1;
        out.b[bin(blue)] += 1;
        let y = luma(red, green, blue);
        out.luma[bin(y)] += 1;
        dark += u64::from(y == 0);
        light += u64::from(y == u8::MAX);
    }
    if counted > 0 {
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "a share in 0..1; f32 is plenty for a percentage"
        )]
        let share = |n: u64| (n as f64 / counted as f64) as f32;
        out.clipped_dark = share(dark);
        out.clipped_light = share(light);
    }
    out
}

/// Bar heights on a square-root scale up to `height`, so one spike (a black background) doesn't flatten the rest.
#[must_use]
pub fn sqrt_heights(counts: &[u32; BINS], height: f32) -> [f32; BINS] {
    let max = counts.iter().copied().max().unwrap_or(0);
    let mut out = [0.0; BINS];
    if max == 0 {
        return out;
    }
    let top = f64::from(max).sqrt();
    for (h, c) in out.iter_mut().zip(counts) {
        #[expect(clippy::cast_possible_truncation, reason = "a ratio in 0..1 times a bar height")]
        let share = (f64::from(*c).sqrt() / top) as f32;
        *h = share * height;
    }
    out
}

/// The common ratios a picture's is named by when within 1 %.
const NAMED: &[(&str, u32, u32)] = &[
    ("1:1", 1, 1),
    ("5:4", 5, 4),
    ("4:3", 4, 3),
    ("3:2", 3, 2),
    ("16:10", 16, 10),
    ("16:9", 16, 9),
    ("21:9", 21, 9),
    ("2:1", 2, 1),
    ("9:16", 9, 16),
    ("2:3", 2, 3),
    ("3:4", 3, 4),
    ("4:5", 4, 5),
];

/// A picture's aspect ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aspect {
    /// A common ratio's name when the picture's is within 1 % of it.
    pub name: Option<&'static str>,
    /// Width over height (0 for a size not known).
    pub ratio: f32,
    /// Width and height divided by their greatest common divisor.
    pub reduced: (u32, u32),
    /// Landscape, portrait, square or panorama, by the search filter's own thresholds (`query::shape_of`).
    pub shape: Option<Shape>,
}

impl Aspect {
    /// The name, else the decimal ratio (`1.37:1`).
    #[must_use]
    pub fn label(&self) -> String {
        self.name.map_or_else(|| format!("{:.2}:1", self.ratio), str::to_owned)
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The aspect ratio of a `width` x `height` picture.
#[must_use]
pub fn aspect(width: u32, height: u32) -> Aspect {
    if width == 0 || height == 0 {
        return Aspect {
            name: None,
            ratio: 0.0,
            reduced: (width, height),
            shape: None,
        };
    }
    let d = gcd(width, height);
    let ratio = f64::from(width) / f64::from(height);
    let name = NAMED
        .iter()
        .map(|(name, w, h)| (name, (ratio / (f64::from(*w) / f64::from(*h)) - 1.0).abs()))
        .filter(|(_, off)| *off <= 0.01)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(name, _)| *name);
    #[expect(clippy::cast_possible_truncation, reason = "a picture's ratio fits an f32")]
    let ratio = ratio as f32;
    Aspect {
        name,
        ratio,
        reduced: (width / d, height / d),
        shape: shape_of(width, height),
    }
}
