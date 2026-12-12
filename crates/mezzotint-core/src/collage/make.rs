//! A gallery's collages drawn in memory: which pictures, their places, their pieces at the size drawn, then the
//! pictures. Nothing here writes: the window lands the JPEGs through `Edit::Collage`.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // pixel sizes

use super::render::{Prepare, jpeg, load_pieces, render, side_to_cover};
use super::{CollageError, Recipe, layout_on, pick};
use crate::edits::PictureBytes;
use crate::gallery::{Picture, is_video};
use crate::library::OpenLibrary;
use crate::looks::face_blur::Shield;
use image::RgbaImage;
use std::collections::HashMap;

/// The pictures a recipe draws from, in the gallery's order: the gallery's pictures as the window shows them (its
/// own hidden ones left out, refused for a gallery out of sight), stills only, only the starred ones when asked,
/// and in a gallery with face blur on only those its pass has looked at.
pub fn sources(lib: &OpenLibrary, gallery: &str, r: &Recipe) -> Result<Vec<Picture>, CollageError> {
    let mut pictures = lib.pictures(gallery)?;
    pictures.retain(|p| !is_video(&p.file) && (!r.only_starred || p.starred));
    if pictures.is_empty() {
        return Err(if r.only_starred {
            CollageError::NoStarred
        } else {
            CollageError::NoPictures
        });
    }
    // with face blur on, a picture its pass hasn't looked at would be a blurred block: left out of the pick
    if lib.face_blur_on(gallery) {
        pictures.retain(|p| !matches!(lib.face_shield(gallery, &p.file).0, Shield::Whole));
        if pictures.is_empty() {
            return Err(CollageError::NotLookedYet);
        }
    }
    Ok(pictures)
}

fn aspect(p: &Picture) -> f32 {
    match (p.width, p.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => w as f32 / h as f32,
        _ => 1.0,
    }
}

/// Collage `index` of the recipe, from `sources` (`sources`' result): the whole canvas, or scaled down to at most
/// `longest` px on its longer side (the preview). A picture that won't decode, or that `prepare` leaves out, is
/// skipped and the collage laid out from the rest; none left is `Unreadable`.
pub fn draw(
    lib: &OpenLibrary,
    gallery: &str,
    r: &Recipe,
    sources: &[Picture],
    index: u32,
    longest: Option<u32>,
    prepare: Prepare,
) -> Result<RgbaImage, CollageError> {
    let picked = pick(r, sources.len(), index);
    let (cw, ch) = r.canvas.size();
    let k = longest.map_or(1.0, |l| (l as f32 / cw.max(ch) as f32).min(1.0));
    let size = (
        (cw as f32 * k).round().max(1.0) as u32,
        (ch as f32 * k).round().max(1.0) as u32,
    );
    let sizef = (size.0 as f32, size.1 as f32);
    let aspects: Vec<f32> = picked.iter().map(|&i| aspect(&sources[i])).collect();
    let places = layout_on(r, &aspects, index, sizef);
    // each distinct picture loaded once, at the largest size any of its places draws it
    let mut distinct: Vec<usize> = Vec::new();
    let mut slot_of: HashMap<usize, usize> = HashMap::new();
    let mut sides: Vec<u32> = Vec::new();
    for p in &places {
        let src = picked[p.piece];
        let need = side_to_cover(aspects[p.piece], p.w, p.h);
        let at = *slot_of.entry(src).or_insert_with(|| {
            distinct.push(src);
            sides.push(0);
            distinct.len() - 1
        });
        sides[at] = sides[at].max(need);
    }
    let files: Vec<String> = distinct.iter().map(|&i| sources[i].file.clone()).collect();
    let loaded = load_pieces(lib, gallery, &files, &sides, prepare);
    if loaded.iter().all(Option::is_none) {
        return Err(CollageError::Unreadable);
    }
    let missing = loaded.iter().any(Option::is_none);
    // the pieces that read, by their slot among the distinct pictures
    let mut pieces: Vec<RgbaImage> = Vec::new();
    let mut piece_of: HashMap<usize, usize> = HashMap::new();
    for (src, img) in distinct.iter().zip(loaded) {
        if let Some(img) = img {
            piece_of.insert(*src, pieces.len());
            pieces.push(img);
        }
    }
    let places = if missing {
        // laid out again from the pictures that read, so no hole is left where one failed
        let kept: Vec<usize> = picked.iter().copied().filter(|s| piece_of.contains_key(s)).collect();
        let aspects: Vec<f32> = kept
            .iter()
            .map(|s| {
                let img = &pieces[piece_of[s]];
                img.width() as f32 / img.height() as f32
            })
            .collect();
        let mut again = layout_on(r, &aspects, index, sizef);
        for p in &mut again {
            p.piece = piece_of[&kept[p.piece]];
        }
        again
    } else {
        let mut places = places;
        for p in &mut places {
            p.piece = piece_of[&picked[p.piece]];
        }
        places
    };
    Ok(render(r, &places, &pieces, size))
}

/// Every collage of the recipe as JPEG bytes, in memory: `progress` after each, `stop` checked before each (a lock,
/// the cover, a close). A collage none of whose pictures read is left out; none made at all is `Unreadable`.
pub fn make(
    lib: &OpenLibrary,
    gallery: &str,
    r: &Recipe,
    prepare: Prepare,
    progress: &dyn Fn(u32),
    stop: &dyn Fn() -> bool,
) -> Result<Vec<PictureBytes>, CollageError> {
    let sources = sources(lib, gallery, r)?;
    // ponytail: every JPEG is held until the one Edit lands them (one undo step); at 50 collages of 8000 px that is
    // up to a few hundred MB, so land them in batches if big canvases become common
    let mut out = Vec::new();
    for index in 0..r.count {
        if stop() {
            return Err(CollageError::Stopped);
        }
        match draw(lib, gallery, r, &sources, index, None, prepare) {
            Ok(img) => out.push(PictureBytes::new(jpeg(&img))),
            Err(CollageError::Unreadable) => {}
            Err(e) => return Err(e),
        }
        progress(index + 1);
    }
    if out.is_empty() {
        return Err(CollageError::Unreadable);
    }
    Ok(out)
}
