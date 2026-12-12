//! Drawing a collage in memory with tiny-skia: the background, then each piece in its place (its shadow, its
//! border, the picture clipped to its corners or ellipse, turned about its middle), then a JPEG. The same code draws
//! the dialog's preview on a smaller canvas, so the preview is what Make writes.

// pixel maths on a canvas of at most 8000 px a side: f32 holds it, and every cast is of a size that fits
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
// the maths reads as its formulas: w and h a size, s a scale, x and y a corner
#![allow(clippy::many_single_char_names)]

use super::{Background, Corners, Place, Recipe};
use crate::library::OpenLibrary;
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, RgbaImage};
use tiny_skia::{
    Color, FillRule, FilterQuality, IntSize, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint, Rect, SpreadMode,
    Transform,
};

/// JPEG quality of the pictures made.
pub const QUALITY: u8 = 90;

/// Called with each picture as it is decoded, before it is scaled (gallery, file, pixels): the window draws face
/// blur's hiding in here. `false` leaves the picture out (blur hasn't looked at it yet).
pub type Prepare<'a> = &'a dyn Fn(&str, &str, &mut RgbaImage) -> bool;

/// Each file decoded upright through the one decode path (`thumbs::decode_oriented`, held to `MAX_PIXELS` and
/// `MAX_ALLOC`), passed through `prepare`, then scaled down to at most its `max_side` on its longer side, so a
/// collage holds its pieces at the size they are drawn, one full decode at a time. `None` for a picture that won't
/// read or that `prepare` leaves out.
#[must_use]
pub fn load_pieces(
    lib: &OpenLibrary,
    gallery: &str,
    files: &[String],
    max_side: &[u32],
    prepare: Prepare,
) -> Vec<Option<RgbaImage>> {
    files
        .iter()
        .zip(max_side)
        .map(|(file, &side)| {
            let bytes = lib.picture_bytes(gallery, file).ok()?;
            let mut img = crate::thumbs::decode_oriented(bytes).ok()?.into_rgba8();
            if !prepare(gallery, file, &mut img) {
                return None;
            }
            Some(shrink(img, side.max(1)))
        })
        .collect()
}

/// At most `side` on its longer side, never enlarged.
fn shrink(img: RgbaImage, side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w.max(h) <= side {
        return img;
    }
    let k = f64::from(side) / f64::from(w.max(h));
    let (nw, nh) = (
        ((f64::from(w) * k).round() as u32).max(1),
        ((f64::from(h) * k).round() as u32).max(1),
    );
    let src = DynamicImage::ImageRgba8(img);
    let mut out = DynamicImage::new_rgba8(nw, nh);
    let lanczos = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    match Resizer::new().resize(&src, &mut out, &lanczos) {
        Ok(()) => out.into_rgba8(),
        // both sides are the same 8-bit layout, so this is never reached
        Err(_) => src
            .resize_exact(nw, nh, image::imageops::FilterType::Lanczos3)
            .into_rgba8(),
    }
}

/// The longest side a piece of aspect `a` needs to cover a `w` x `h` box.
#[must_use]
pub fn side_to_cover(a: f32, w: f32, h: f32) -> u32 {
    let a = a.clamp(0.05, 20.0);
    let side = if a >= 1.0 { w.max(h * a) } else { h.max(w / a) };
    side.ceil().max(1.0) as u32
}

/// Premultiplied, as tiny-skia draws.
fn pixmap_of(img: &RgbaImage) -> Option<Pixmap> {
    let mut data = img.as_raw().clone();
    for px in data.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        if a < 255 {
            for c in &mut px[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, IntSize::from_wh(img.width(), img.height())?)
}

fn rgb(c: u32) -> Color {
    Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
}

/// A paint drawing `shader`, its edges smoothed.
fn shaded(shader: tiny_skia::Shader<'_>) -> Paint<'_> {
    Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    }
}

/// A rectangle with corners of radius `rad`, from four quarter circles.
fn rounded(x: f32, y: f32, w: f32, h: f32, rad: f32) -> Option<Path> {
    let rad = rad.min(w / 2.0).min(h / 2.0);
    if rad <= 0.0 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?));
    }
    // a cubic's control points for a quarter circle
    let c = rad * 0.552_284_8;
    let (r, b) = (x + w, y + h);
    let mut p = PathBuilder::new();
    p.move_to(x + rad, y);
    p.line_to(r - rad, y);
    p.cubic_to(r - rad + c, y, r, y + rad - c, r, y + rad);
    p.line_to(r, b - rad);
    p.cubic_to(r, b - rad + c, r - rad + c, b, r - rad, b);
    p.line_to(x + rad, b);
    p.cubic_to(x + rad - c, b, x, b - rad + c, x, b - rad);
    p.line_to(x, y + rad);
    p.cubic_to(x, y + rad - c, x + rad - c, y, x + rad, y);
    p.close();
    p.finish()
}

/// A piece's outline: its box with the recipe's corners, grown by `grow` on every side.
fn outline(corners: Corners, p: &Place, grow: f32) -> Option<Path> {
    let (x, y, w, h) = (p.x - grow, p.y - grow, p.w + 2.0 * grow, p.h + 2.0 * grow);
    match corners {
        Corners::Square => Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?)),
        Corners::Rounded(pc) => rounded(x, y, w, h, pc as f32 / 100.0 * p.w.min(p.h) + grow),
        Corners::Circle => PathBuilder::from_oval(Rect::from_xywh(x, y, w, h)?),
    }
}

/// A picture scaled to cover the box (x, y, w, h), centred: the transform from its pixels to the canvas.
fn cover(img_w: f32, img_h: f32, x: f32, y: f32, w: f32, h: f32) -> Transform {
    let s = (w / img_w).max(h / img_h);
    Transform::from_row(s, 0.0, 0.0, s, x + (w - img_w * s) / 2.0, y + (h - img_h * s) / 2.0)
}

/// One collage on a canvas of `size`: `places` index into `pieces`. Never fails: a place whose piece is missing or
/// whose box is empty is left out.
#[must_use]
pub fn render(r: &Recipe, places: &[Place], pieces: &[RgbaImage], size: (u32, u32)) -> RgbaImage {
    let (w, h) = (size.0.max(1), size.1.max(1));
    let mut canvas = Pixmap::new(w, h).expect("a canvas of at most 8000 px a side");
    let maps: Vec<Option<Pixmap>> = pieces.iter().map(pixmap_of).collect();
    let short = w.min(h) as f32;
    let fill = |c: u32| {
        let mut p = Paint::default();
        p.set_color(rgb(c));
        p.anti_alias = true;
        p
    };
    match r.look.background {
        Background::Colour(c) => canvas.fill(rgb(c)),
        Background::Blurred => match maps.first().and_then(Option::as_ref) {
            Some(first) => blurred_background(&mut canvas, first),
            None => canvas.fill(Color::BLACK),
        },
    }
    let border = r.look.border as f32 / 1000.0 * short;
    for place in places {
        let Some(Some(piece)) = maps.get(place.piece) else {
            continue;
        };
        if place.w < 1.0 || place.h < 1.0 {
            continue;
        }
        let turn = Transform::from_rotate_at(place.angle, place.x + place.w / 2.0, place.y + place.h / 2.0);
        if r.look.shadow {
            shadow(&mut canvas, r.look.corners, place, border, turn, short);
        }
        if border > 0.0
            && let Some(path) = outline(r.look.corners, place, border)
        {
            canvas.fill_path(&path, &fill(r.look.border_colour), FillRule::Winding, turn, None);
        }
        let Some(path) = outline(r.look.corners, place, 0.0) else {
            continue;
        };
        let paint = shaded(Pattern::new(
            piece.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bicubic,
            1.0,
            cover(
                piece.width() as f32,
                piece.height() as f32,
                place.x,
                place.y,
                place.w,
                place.h,
            ),
        ));
        canvas.fill_path(&path, &paint, FillRule::Winding, turn, None);
    }
    let raw = canvas.take_demultiplied();
    RgbaImage::from_raw(w, h, raw).expect("the canvas's own size")
}

/// The first piece cover-fitted at an eighth of the canvas, blurred and darkened, then scaled up over it.
fn blurred_background(canvas: &mut Pixmap, first: &Pixmap) {
    let (w, h) = (canvas.width(), canvas.height());
    let (sw, sh) = ((w / 8).max(1), (h / 8).max(1));
    let Some(mut small) = Pixmap::new(sw, sh) else {
        return;
    };
    let paint = shaded(Pattern::new(
        first.as_ref(),
        SpreadMode::Pad,
        FilterQuality::Bilinear,
        1.0,
        cover(
            first.width() as f32,
            first.height() as f32,
            0.0,
            0.0,
            sw as f32,
            sh as f32,
        ),
    ));
    if let Some(rect) = Rect::from_xywh(0.0, 0.0, sw as f32, sh as f32) {
        small.fill_rect(rect, &paint, Transform::identity(), None);
    }
    let Some(img) = RgbaImage::from_raw(sw, sh, small.take()) else {
        return;
    };
    let mut blurred = image::imageops::fast_blur(&img, 6.0);
    for px in blurred.pixels_mut() {
        for c in &mut px.0[..3] {
            *c = (f32::from(*c) * 0.7) as u8;
        }
        px.0[3] = 255;
    }
    let Some(blurred) = Pixmap::from_vec(blurred.into_raw(), IntSize::from_wh(sw, sh).expect("non-zero")) else {
        return;
    };
    canvas.fill(Color::BLACK);
    let paint = shaded(Pattern::new(
        blurred.as_ref(),
        SpreadMode::Pad,
        FilterQuality::Bilinear,
        1.0,
        Transform::from_scale(w as f32 / sw as f32, h as f32 / sh as f32),
    ));
    if let Some(rect) = Rect::from_xywh(0.0, 0.0, w as f32, h as f32) {
        canvas.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

/// A soft shadow under a piece: its outline (border included) in 35 % black, blurred by 1 % of the canvas's shorter
/// side and set down 0.6 % of it, drawn through a scratch pixmap the size of the shadow only.
fn shadow(canvas: &mut Pixmap, corners: Corners, place: &Place, border: f32, turn: Transform, short: f32) {
    let blur = (short * 0.01).max(1.0);
    let offset = short * 0.006;
    let Some(path) = outline(corners, place, border) else {
        return;
    };
    let Some(path) = path.transform(turn) else {
        return;
    };
    let b = path.bounds();
    let margin = blur * 3.0;
    let (x0, y0) = ((b.left() - margin).floor(), (b.top() - margin).floor());
    let (sw, sh) = (
        (b.width() + 2.0 * margin).ceil() as u32 + 1,
        (b.height() + 2.0 * margin).ceil() as u32 + 1,
    );
    let Some(mut scratch) = Pixmap::new(sw, sh) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(0, 0, 0, 89));
    paint.anti_alias = true;
    scratch.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::from_translate(-x0, -y0),
        None,
    );
    let Some(img) = RgbaImage::from_raw(sw, sh, scratch.take()) else {
        return;
    };
    // premultiplied pixels blur as they are
    let blurred = image::imageops::fast_blur(&img, blur);
    let Some(soft) = Pixmap::from_vec(blurred.into_raw(), IntSize::from_wh(sw, sh).expect("non-zero")) else {
        return;
    };
    canvas.draw_pixmap(
        (x0 + offset) as i32,
        (y0 + offset) as i32,
        soft.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

/// The collage as a JPEG at `QUALITY`.
#[must_use]
pub fn jpeg(img: &RgbaImage) -> Vec<u8> {
    let rgb = DynamicImage::ImageRgba8(img.clone()).into_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY)
        .encode_image(&rgb)
        .expect("JPEG into memory does not fail");
    out
}
