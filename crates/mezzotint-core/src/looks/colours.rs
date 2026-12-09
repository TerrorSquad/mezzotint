//! A picture's dominant colours in Oklab (pure): what "Search by colour" compares. The constants and the picture
//! table in the tests pin what Help says a colour search finds.

use image::DynamicImage;
use image::imageops::FilterType;

/// Lightness, green–red, blue–yellow.
pub type Oklab = [f32; 3];

/// A colour must hold at least this share of a picture to count as a match.
pub const DOMINATES: f32 = 0.20;
const SIDE: u32 = 64;
const K: usize = 5;
const ROUNDS: usize = 12;
const MIN_SHARE: f32 = 0.03;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closeness {
    Same,
    Similar,
}

impl Closeness {
    /// The largest Oklab distance (ΔE) that still counts.
    #[must_use]
    pub fn limit(self) -> f32 {
        match self {
            Closeness::Same => 0.06,
            Closeness::Similar => 0.14,
        }
    }

    #[must_use]
    pub fn holds(self, a: Oklab, b: Oklab) -> bool {
        distance(a, b) < self.limit()
    }
}

#[must_use]
pub fn distance(a: Oklab, b: Oklab) -> f32 {
    dist2(a, b).sqrt()
}

fn dist2(a: Oklab, b: Oklab) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB to Oklab (Björn Ottosson's published matrices).
#[must_use]
#[allow(
    clippy::excessive_precision,
    clippy::unreadable_literal,
    clippy::many_single_char_names
)]
pub fn oklab(rgb: [u8; 3]) -> Oklab {
    let [r, g, b] = rgb.map(linear);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

/// `#c30`, `c33300` or `#C33300`.
#[must_use]
pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok();
    match hex.len() {
        3 => Some([digit(0)? * 17, digit(1)? * 17, digit(2)? * 17]),
        6 => {
            let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            Some([byte(0)?, byte(2)?, byte(4)?])
        }
        _ => None,
    }
}

/// Up to 5 dominant colours, biggest share first: the picture shrunk to fit 64×64 (triangle filter), pixels in
/// Oklab, k-means with k = 5, deterministic farthest-point start from the mean, 12 rounds; clusters under 3 % dropped.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn dominant(img: &DynamicImage) -> Vec<(Oklab, f32)> {
    let small = if img.width() > SIDE || img.height() > SIDE {
        img.resize(SIDE, SIDE, FilterType::Triangle)
    } else {
        img.clone()
    };
    let px: Vec<Oklab> = small.to_rgb8().pixels().map(|p| oklab(p.0)).collect();
    if px.is_empty() {
        return Vec::new();
    }
    let n = px.len() as f32;
    let mean = px
        .iter()
        .fold([0.0; 3], |m, p| [m[0] + p[0] / n, m[1] + p[1] / n, m[2] + p[2] / n]);

    // farthest point from the mean, then each next one farthest from every centre so far; a picture with fewer
    // distinct colours than K gets fewer centres
    let mut centres: Vec<Oklab> = Vec::with_capacity(K);
    while centres.len() < K {
        let gap = |p: &Oklab| {
            if centres.is_empty() {
                dist2(*p, mean)
            } else {
                centres.iter().map(|c| dist2(*p, *c)).fold(f32::MAX, f32::min)
            }
        };
        let (best, far) = px
            .iter()
            .enumerate()
            .map(|(i, p)| (i, gap(p)))
            .fold((0, -1.0), |a, b| if b.1 > a.1 { b } else { a });
        if !centres.is_empty() && far <= 0.0 {
            break;
        }
        centres.push(px[best]);
    }

    let mut counts = vec![0usize; centres.len()];
    for _ in 0..ROUNDS {
        let mut sums = vec![[0.0f32; 3]; centres.len()];
        counts.fill(0);
        for p in &px {
            let c = nearest(&centres, *p);
            counts[c] += 1;
            for d in 0..3 {
                sums[c][d] += p[d];
            }
        }
        for ((c, s), k) in centres.iter_mut().zip(&sums).zip(&counts) {
            // an empty cluster keeps its centre
            if *k > 0 {
                *c = s.map(|v| v / *k as f32);
            }
        }
    }
    // the shares belong to the final centres
    counts.fill(0);
    for p in &px {
        counts[nearest(&centres, *p)] += 1;
    }
    let mut out: Vec<(Oklab, f32)> = centres
        .into_iter()
        .zip(counts)
        .map(|(c, k)| (c, k as f32 / n))
        .filter(|(_, s)| *s >= MIN_SHARE)
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

fn nearest(centres: &[Oklab], p: Oklab) -> usize {
    let mut best = (0, f32::MAX);
    for (i, c) in centres.iter().enumerate() {
        let d = dist2(*c, p);
        if d < best.1 {
            best = (i, d);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn table(img: &RgbImage) -> String {
        dominant(&DynamicImage::ImageRgb8(img.clone()))
            .iter()
            .map(|(c, s)| format!("{s:.2} [{:.3}, {:.3}, {:.3}]", c[0], c[1], c[2]))
            .collect::<Vec<_>>()
            .join("; ")
            // the sign of a zero can differ between maths libraries
            .replace("-0.000", "0.000")
    }

    #[test]
    fn colours_table() {
        let red = Rgb([255, 0, 0]);
        let blue = Rgb([0, 0, 255]);
        let flat = RgbImage::from_pixel(200, 100, red);
        let halves = RgbImage::from_fn(200, 200, |x, _| if x < 100 { red } else { blue });
        // a 10 % green square on white: 63×63 of 200×200 is 9.9 %
        let square = RgbImage::from_fn(200, 200, |x, y| {
            if x < 63 && y < 63 {
                Rgb([0, 160, 0])
            } else {
                Rgb([255, 255, 255])
            }
        });
        #[allow(clippy::cast_possible_truncation)]
        let gradient = RgbImage::from_fn(256, 32, |x, _| Rgb([x as u8, x as u8, x as u8]));
        let one = RgbImage::from_pixel(1, 1, Rgb([200, 120, 40]));
        let long = RgbImage::from_fn(5000, 10, |x, _| if x < 1000 { blue } else { red });
        let rows: Vec<String> = [
            ("flat red", &flat),
            ("half red, half blue", &halves),
            ("white with a green square", &square),
            ("grey gradient", &gradient),
            ("1x1", &one),
            ("5000x10, a fifth blue", &long),
        ]
        .iter()
        .map(|(name, img)| format!("{name}: {}", table(img)))
        .collect();
        insta::assert_snapshot!(rows.join("\n"));
    }

    #[test]
    fn oklab_table() {
        // Björn Ottosson's published values
        let cases: [([u8; 3], Oklab); 5] = [
            ([255, 255, 255], [1.0, 0.0, 0.0]),
            ([0, 0, 0], [0.0, 0.0, 0.0]),
            ([255, 0, 0], [0.627_955, 0.224_863, 0.125_846]),
            ([0, 255, 0], [0.866_440, -0.233_888, 0.179_498]),
            ([0, 0, 255], [0.452_014, -0.032_457, -0.311_528]),
        ];
        for (rgb, want) in cases {
            let got = oklab(rgb);
            for d in 0..3 {
                assert!((got[d] - want[d]).abs() < 1e-3, "{rgb:?}: {got:?} vs {want:?}");
            }
        }
    }

    #[test]
    fn hex_table() {
        assert_eq!(parse_hex("#c30"), Some([0xcc, 0x33, 0x00]));
        assert_eq!(parse_hex("c33300"), Some([0xc3, 0x33, 0x00]));
        assert_eq!(parse_hex("#C33300"), Some([0xc3, 0x33, 0x00]));
        for bad in ["#ggg", "#12345", "", "#", "##c30", "+c30", "é30"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn closeness_table() {
        let base = [0.5, 0.0, 0.0];
        let at = |d: f32| [0.5 + d, 0.0, 0.0];
        assert!(Closeness::Same.holds(base, at(0.059)));
        assert!(!Closeness::Same.holds(base, at(0.061)));
        assert!(Closeness::Similar.holds(base, at(0.139)));
        assert!(!Closeness::Similar.holds(base, at(0.141)));
        // the distance runs over all three axes
        assert!(!Closeness::Same.holds(base, [0.54, 0.04, 0.03]));
        assert!(Closeness::Similar.holds(base, [0.54, 0.04, 0.03]));
    }
}
