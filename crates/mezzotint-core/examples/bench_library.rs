//! A big synthetic library for the benches and budgets (M29): `MEZZOTINT_BENCH_DATA` without anyone's pictures.
//!
//! `cargo run --release -p mezzotint-core --example bench_library -- <data-dir> [pictures] [galleries]`
//! (default 50,000 pictures in 500 galleries). Plain, in the library format: `images/<gallery>/` with JPEGs named
//! by content id and a `gallery.json`, a few starred. The same arguments always write the same bytes, so a bench's
//! numbers compare across machines and runs. Gallery 0 holds a tenth of the pictures (the strip and select benches
//! use the largest gallery); the rest share what is left. Pictures are 400 px on the long side, landscape, portrait
//! and square in turn (justified rows need a mix), a gradient and blocks of colour so thumbnails cost a real decode.
#![allow(clippy::unwrap_used, clippy::cast_possible_truncation)]

use image::{Rgb, RgbImage};
use mezzotint_core::key::content_id;
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::path::PathBuf;

/// A small, fast pseudo-random step (xorshift): the same seed always paints the same picture.
fn next(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

fn paint(n: u64) -> RgbImage {
    let (w, h) = match n % 3 {
        0 => (400, 266),
        1 => (266, 400),
        _ => (320, 320),
    };
    let mut s = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let base = [next(&mut s) as u8, next(&mut s) as u8, next(&mut s) as u8];
    let mut img = RgbImage::from_fn(w, h, |x, y| {
        Rgb([
            base[0].wrapping_add((x / 3) as u8),
            base[1].wrapping_add((y / 3) as u8),
            base[2].wrapping_add(((x + y) / 5) as u8),
        ])
    });
    for _ in 0..6 {
        let (bx, by) = (next(&mut s) as u32 % w, next(&mut s) as u32 % h);
        let colour = Rgb([next(&mut s) as u8, next(&mut s) as u8, next(&mut s) as u8]);
        for y in by..(by + h / 5).min(h) {
            for x in bx..(bx + w / 5).min(w) {
                img.put_pixel(x, y, colour);
            }
        }
    }
    img
}

fn jpeg(img: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80)
        .encode_image(img)
        .unwrap();
    out
}

fn main() {
    let mut args = std::env::args().skip(1);
    let data = PathBuf::from(
        args.next()
            .expect("usage: bench_library <data-dir> [pictures] [galleries]"),
    );
    let pictures: u64 = args.next().map_or(50_000, |a| a.parse().unwrap());
    let galleries: u64 = args.next().map_or(500, |a| a.parse().unwrap());
    assert!(
        galleries >= 2 && pictures >= galleries * 2,
        "at least two galleries of two pictures"
    );
    let big = pictures / 10;
    let rest = pictures - big;
    let mut n = 0u64;
    for g in 0..galleries {
        let count = if g == 0 {
            big
        } else {
            // the rest spread evenly, the remainder over the first ones
            rest / (galleries - 1) + u64::from(g - 1 < rest % (galleries - 1))
        };
        let name = format!("gallery-{g:04}");
        let dir = data.join("images").join(&name);
        std::fs::create_dir_all(&dir).unwrap();
        let mut files = Vec::new();
        let mut starred = Vec::new();
        for i in 0..count {
            let img = paint(n);
            let bytes = jpeg(&img);
            let file = format!("{}.jpg", content_id(&bytes, None));
            write_stored(&dir.join(&file), &bytes, None).unwrap();
            files.push(
                json!({ "file": file, "width": img.width(), "height": img.height(), "offset": i,
                               "src": format!("https://example.org/{name}/{i}.jpg") }),
            );
            if n.is_multiple_of(17) {
                starred.push(file);
            }
            n += 1;
        }
        // a date per gallery, so sorting by newest has an order to show
        let day = 1 + g % 28;
        let month = 1 + (g / 28) % 12;
        let meta = json!({
            "title": format!("Gallery {g}"),
            "sources": [{ "url": format!("https://example.org/{name}"),
                          "scrapedAt": format!("2025-{month:02}-{day:02}T10:00:00.000Z") }],
            "files": files,
        });
        std::fs::write(dir.join("gallery.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
        std::fs::write(dir.join("starred.json"), serde_json::to_vec(&starred).unwrap()).unwrap();
    }
    eprintln!(
        "bench_library: {n} pictures in {galleries} galleries under {}",
        data.display()
    );
}
