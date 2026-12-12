//! Where each piece of a collage goes: pure and seeded, so the preview and the pictures made match and a recipe
//! makes the same collages again (within one `LAYOUT_VERSION`).

// pixel maths on a canvas of at most 8000 px a side and 60 pieces: f32 holds it, and counts fit every cast
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
// the maths reads as its formulas: w and h the canvas, k a scale, n the pieces
#![allow(clippy::many_single_char_names)]

use super::{Layout, Order, Recipe};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::{RngCore, SeedableRng};
use std::f32::consts::PI;

/// One piece's box on the canvas in pixels, before it is turned `angle` degrees about its middle. The piece fills
/// the box, cropped where their shapes differ (only Grid and Repeat boxes differ from their piece's shape).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Index into the collage's pieces.
    pub piece: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub angle: f32,
}

/// Pieces one collage takes from the gallery: a Repeat tiles one.
#[must_use]
pub fn per_collage(r: &Recipe) -> usize {
    if r.kind == Layout::Repeat { 1 } else { r.pieces as usize }
}

/// Which of `n` pictures (in the gallery's order) collage `index` is made of. Both orders walk on from where the
/// previous collage ended, so a count uses every picture before any comes again, and a gallery with fewer pictures
/// than pieces goes round again; Random walks a fresh shuffle each time round, so the rounds differ.
#[must_use]
pub fn pick(r: &Recipe, n: usize, index: u32) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let round_order = |round: usize| -> Vec<usize> {
        let mut order: Vec<usize> = (0..n).collect();
        if r.order == Order::Random {
            let mut rng = ChaCha8Rng::seed_from_u64(r.seed ^ (round as u64).wrapping_mul(0xD1B5_4A32_D192_ED03));
            for i in (1..n).rev() {
                let j = (rng.next_u64() % (i as u64 + 1)) as usize;
                order.swap(i, j);
            }
        }
        order
    };
    let per = per_collage(r);
    let start = index as usize * per;
    let mut current: Option<(usize, Vec<usize>)> = None;
    (start..start + per)
        .map(|p| {
            let round = p / n;
            if current.as_ref().is_none_or(|(at, _)| *at != round) {
                current = Some((round, round_order(round)));
            }
            current.as_ref().expect("just set").1[p % n]
        })
        .collect()
}

/// A number from 0 to 1.
fn unit(rng: &mut ChaCha8Rng) -> f32 {
    (rng.next_u32() >> 8) as f32 / (1u32 << 24) as f32
}

/// The places of collage `index` for pieces of these aspects (width / height), on the recipe's canvas.
#[must_use]
pub fn layout(r: &Recipe, aspects: &[f32], index: u32) -> Vec<Place> {
    let (w, h) = r.canvas.size();
    layout_on(r, aspects, index, (w as f32, h as f32))
}

/// `layout` on a canvas of `size` (the preview's smaller one: the same places, scaled).
#[must_use]
pub fn layout_on(r: &Recipe, aspects: &[f32], index: u32, size: (f32, f32)) -> Vec<Place> {
    if aspects.is_empty() {
        return Vec::new();
    }
    // each collage of a count gets its own stream, the same one every time
    let mut rng = ChaCha8Rng::seed_from_u64(r.seed ^ u64::from(index).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let aspects: Vec<f32> = aspects.iter().map(|a| a.clamp(0.05, 20.0)).collect();
    let gap = r.look.gap as f32 / 1000.0 * size.0.min(size.1);
    match r.kind {
        Layout::Grid => grid(&aspects, size, gap),
        Layout::Mosaic => mosaic(&aspects, size, gap),
        Layout::Scatter => scatter(r, &aspects, size, &mut rng),
        Layout::Ring { centre } => ring(r, &aspects, size, centre, &mut rng),
        Layout::Repeat => repeat(r, size, gap),
    }
}

/// A piece turned up to the recipe's rotation either way.
fn turn(r: &Recipe, rng: &mut ChaCha8Rng) -> f32 {
    if r.look.rotation == 0 {
        0.0
    } else {
        (unit(rng) * 2.0 - 1.0) * r.look.rotation as f32
    }
}

/// `count` cells in near-square rows and columns over the canvas, `gap` round each.
fn cells(count: usize, (w, h): (f32, f32), gap: f32) -> (usize, usize, f32, f32) {
    let cols = ((count as f32 * w / h).sqrt().round() as usize).clamp(1, count);
    let rows = count.div_ceil(cols);
    let cw = ((w - gap * (cols as f32 + 1.0)) / cols as f32).max(1.0);
    let ch = ((h - gap * (rows as f32 + 1.0)) / rows as f32).max(1.0);
    (cols, rows, cw, ch)
}

fn grid(aspects: &[f32], size: (f32, f32), gap: f32) -> Vec<Place> {
    let (cols, _, cw, ch) = cells(aspects.len(), size, gap);
    (0..aspects.len())
        .map(|i| Place {
            piece: i,
            x: gap + (i % cols) as f32 * (cw + gap),
            y: gap + (i / cols) as f32 * (ch + gap),
            w: cw,
            h: ch,
            angle: 0.0,
        })
        .collect()
}

/// Justified rows: as many rows as fill the canvas when each is scaled to its width, the pieces shared out so every
/// row holds about the same total aspect (no lone piece blown up on a last row); then the whole scaled down to fit
/// the height and centred.
fn mosaic(aspects: &[f32], (w, h): (f32, f32), gap: f32) -> Vec<Place> {
    let n = aspects.len();
    let total_aspect: f32 = aspects.iter().sum();
    // m rows of equal aspect S/m, each W wide, stand W*m/S high: m*W*m/S = H
    let m = ((h * total_aspect / w).sqrt().round() as usize).clamp(1, n);
    let share = total_aspect / m as f32;
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); m];
    let mut before = 0.0;
    for (i, a) in aspects.iter().enumerate() {
        // by the middle of its span along the rows laid end to end
        let row = (((before + a / 2.0) / share) as usize).min(m - 1);
        rows[row].push(i);
        before += a;
    }
    rows.retain(|r| !r.is_empty());
    let lines: Vec<(Vec<usize>, f32)> = rows
        .into_iter()
        .map(|row| {
            let inner = (w - gap * (row.len() as f32 + 1.0)).max(1.0);
            let line_h = inner / row.iter().map(|&i| aspects[i]).sum::<f32>();
            (row, line_h)
        })
        .collect();
    let total = lines.iter().map(|(_, lh)| lh).sum::<f32>() + gap * (lines.len() as f32 + 1.0);
    let k = (h / total).min(1.0);
    let mut y = (h - total * k) / 2.0 + gap * k;
    let mut out = Vec::with_capacity(n);
    for (row, lh) in lines {
        let row_w = row.iter().map(|&i| aspects[i] * lh * k).sum::<f32>() + gap * k * (row.len() as f32 - 1.0);
        let mut x = (w - row_w) / 2.0;
        for i in row {
            let pw = aspects[i] * lh * k;
            out.push(Place {
                piece: i,
                x,
                y,
                w: pw,
                h: lh * k,
                angle: 0.0,
            });
            x += pw + gap * k;
        }
        y += (lh + gap) * k;
    }
    out
}

/// Random centres over the canvas, the pieces big enough together to cover it about once and a bit, their sizes
/// varied by the recipe's variety.
fn scatter(r: &Recipe, aspects: &[f32], (w, h): (f32, f32), rng: &mut ChaCha8Rng) -> Vec<Place> {
    let area = w * h * 1.3 / aspects.len() as f32;
    let variety = r.look.variety as f32 / 100.0;
    aspects
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            let s = 1.0 + (unit(rng) * 2.0 - 1.0) * variety * 0.6;
            let pw = (area * a).sqrt() * s;
            let ph = pw / a;
            let (cx, cy) = (unit(rng) * w, unit(rng) * h);
            Place {
                piece: i,
                x: cx - pw / 2.0,
                y: cy - ph / 2.0,
                w: pw,
                h: ph,
                angle: turn(r, rng),
            }
        })
        .collect()
}

/// A box of the piece's shape whose longer side is `s`.
fn shaped(a: f32, s: f32) -> (f32, f32) {
    if a >= 1.0 { (s, s / a) } else { (s * a, s) }
}

fn ring(r: &Recipe, aspects: &[f32], (w, h): (f32, f32), centre: bool, rng: &mut ChaCha8Rng) -> Vec<Place> {
    let short = w.min(h);
    let (cx, cy) = (w / 2.0, h / 2.0);
    // with one piece, it is the middle
    let centre = centre && aspects.len() > 1;
    let round = aspects.len() - usize::from(centre);
    let radius = short * if centre { 0.36 } else { 0.32 };
    let size = (short * 0.28).min(if round > 1 {
        2.0 * PI * radius / round as f32 * 0.85
    } else {
        short * 0.4
    });
    let mut out = Vec::with_capacity(aspects.len());
    if centre {
        let (bw, bh) = shaped(aspects[0], short * 0.42);
        out.push(Place {
            piece: 0,
            x: cx - bw / 2.0,
            y: cy - bh / 2.0,
            w: bw,
            h: bh,
            angle: 0.0,
        });
    }
    for k in 0..round {
        let i = k + usize::from(centre);
        let (bw, bh) = shaped(aspects[i], size);
        let (px, py) = if round == 1 && !centre {
            (cx, cy)
        } else {
            let t = k as f32 / round as f32 * 2.0 * PI - PI / 2.0;
            (cx + radius * t.cos(), cy + radius * t.sin())
        };
        out.push(Place {
            piece: i,
            x: px - bw / 2.0,
            y: py - bh / 2.0,
            w: bw,
            h: bh,
            angle: turn(r, rng),
        });
    }
    out
}

/// The first piece in `pieces` tiles over the whole canvas, each filling its tile.
fn repeat(r: &Recipe, size: (f32, f32), gap: f32) -> Vec<Place> {
    let count = r.pieces.max(1) as usize;
    let (cols, rows, cw, ch) = cells(count, size, gap);
    (0..cols * rows)
        .map(|i| Place {
            piece: 0,
            x: gap + (i % cols) as f32 * (cw + gap),
            y: gap + (i / cols) as f32 * (ch + gap),
            w: cw,
            h: ch,
            angle: 0.0,
        })
        .collect()
}
