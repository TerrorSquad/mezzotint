//! The near-copy index `skipSimilar` checks each new picture against: every picture's 64-bit dHash, then the
//! closest one within the threshold.
//!
//! Hashes are kept in the index's own `hashes` table.

use super::Stop;
use crate::gallery::is_video;
use crate::index::{HashRow, nanos};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::stored::read_stored;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearPicture {
    pub gallery: String,
    pub file: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearIndex {
    pub threshold: u32,
    pub pictures: Vec<NearPicture>,
}

/// How many pictures `near_index` decoded, so a test can see a seeded or recorded hash is not computed again.
#[doc(hidden)]
pub static DHASHED: AtomicUsize = AtomicUsize::new(0);

/// Width × height, a missing side as 0.
#[must_use]
pub fn pixels(w: Option<u32>, h: Option<u32>) -> u64 {
    u64::from(w.unwrap_or(0)) * u64::from(h.unwrap_or(0))
}

/// The picture closest to `hash` within the
/// threshold, flat pictures (2 or fewer bits set) left out on either side.
#[must_use]
pub fn nearest<'a>(idx: &'a NearIndex, hash: &str) -> Option<&'a NearPicture> {
    crate::ports::similar::nearest(hash, &idx.pictures, idx.threshold, |p| &p.hash)
}

struct Item {
    gallery: String,
    file: String,
    width: Option<u32>,
    height: Option<u32>,
    mtime: SystemTime,
    size: u64,
}

/// `None` when `threshold` is 0. Otherwise every picture in the index but videos, each with its hash: the own
/// table's when the file's mtime and size match, else computed from the plain bytes (on `max(2, cores - 1)` threads) and recorded. A file
/// that didn't read is recorded as such and left out. The same file in two galleries is hashed once.
///
/// A `stop` (Stop, Remove, the engine shutting down) ends the hashing early and gives `None`, recording nothing: the
/// threads never outlive the run, and a half-hashed set is never saved as files that didn't read.
pub fn near_index(lib: &OpenLibrary, threshold: u32, stop: &Stop) -> Result<Option<NearIndex>, LibraryError> {
    if threshold == 0 {
        return Ok(None);
    }
    lib.sync()?;
    let (rows, own) = {
        let index = lib.index();
        (index.all_pictures()?, index.hashes()?)
    };
    let images = &lib.paths().images_dir;
    // one stat per picture, on every core: the largest part of a search once everything is hashed
    let rows: Vec<_> = rows.into_iter().filter(|(_, file, _, _)| !is_video(file)).collect();
    let stats = crate::par_map(&rows, threads(), |(gallery, file, _, _)| {
        // gone since the listing: left out
        let meta = std::fs::metadata(images.join(gallery).join(file)).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    });
    let items: Vec<Item> = rows
        .into_iter()
        .zip(stats)
        .filter_map(|((gallery, file, width, height), stat)| {
            let (mtime, size) = stat?;
            Some(Item {
                mtime,
                size,
                gallery,
                file,
                width,
                height,
            })
        })
        .collect();

    let mut hashes: Vec<Option<Option<String>>> = vec![None; items.len()];
    let mut fresh: Vec<((String, String), HashRow)> = Vec::new();
    let row = |it: &Item, h: Option<String>| {
        let size = i64::try_from(it.size).unwrap_or(i64::MAX);
        ((it.gallery.clone(), it.file.clone()), (nanos(it.mtime), size, h))
    };
    for (it, slot) in items.iter().zip(&mut hashes) {
        let key = (it.gallery.clone(), it.file.clone());
        if let Some((m, s, h)) = own.get(&key)
            && *m == nanos(it.mtime)
            && u64::try_from(*s).ok() == Some(it.size)
        {
            *slot = Some(h.clone());
        }
    }

    // named by content: a file known in one gallery is the same picture in another
    let mut known: HashMap<String, Option<String>> = items
        .iter()
        .zip(&hashes)
        .filter_map(|(it, h)| Some((it.file.clone(), h.clone()?)))
        .collect();
    let mut todo: Vec<(String, PathBuf)> = Vec::new();
    let mut queued = HashSet::new();
    for (it, h) in items.iter().zip(&hashes) {
        if h.is_none() && !known.contains_key(&it.file) && queued.insert(&it.file) {
            todo.push((it.file.clone(), images.join(&it.gallery).join(&it.file)));
        }
    }
    known.extend(hash_all(lib, &todo, stop));
    if stop.is_stopped() {
        return Ok(None);
    }
    for (it, slot) in items.iter().zip(&mut hashes) {
        if slot.is_none() {
            let h = known.get(&it.file).cloned().flatten();
            fresh.push(row(it, h.clone()));
            *slot = Some(h);
        }
    }
    // nothing new, nothing to write: a row left by a picture since gone is dropped by the next save that has one
    // (a file named by its content can't come back as another picture under the same name)
    if !fresh.is_empty() {
        lib.index().save_hashes(&fresh)?;
    }

    let pictures = items
        .into_iter()
        .zip(hashes)
        .filter_map(|(it, h)| {
            Some(NearPicture {
                hash: h.flatten()?,
                gallery: it.gallery,
                file: it.file,
                width: it.width,
                height: it.height,
            })
        })
        .collect();
    Ok(Some(NearIndex { threshold, pictures }))
}

/// Records `hash` for a picture just stored, under the file's own time and size as `near_index` reads them, so it
/// is taken as known there; an error (the file gone, the index busy) leaves it to be hashed then.
pub(crate) fn record_hash(lib: &OpenLibrary, gallery: &str, file: &str, hash: String) {
    let Ok(meta) = std::fs::metadata(lib.paths().images_dir.join(gallery).join(file)) else {
        return;
    };
    let (Ok(mtime), Ok(size)) = (meta.modified(), i64::try_from(meta.len())) else {
        return;
    };
    let _ = lib.index().save_hash(gallery, file, &(nanos(mtime), size, Some(hash)));
}

/// `max(2, cores - 1)`: one core left for the window.
fn threads() -> usize {
    std::thread::available_parallelism()
        .map_or(2, |n| n.get().saturating_sub(1))
        .max(2)
}

/// dHash of each file's plain bytes, on `max(2, cores - 1)` threads; None for a file that didn't read. Each thread
/// looks at `stop` before every file.
fn hash_all(lib: &OpenLibrary, todo: &[(String, PathBuf)], stop: &Stop) -> Vec<(String, Option<String>)> {
    let threads = threads();
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(todo.len()));
    std::thread::scope(|s| {
        for _ in 0..threads.min(todo.len()) {
            s.spawn(|| {
                while !stop.is_stopped()
                    && let Some((file, path)) = todo.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    DHASHED.fetch_add(1, Ordering::Relaxed);
                    let h = read_stored(path, lib.key()).ok().and_then(|b| crate::thumbs::dhash(&b));
                    out.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push((file.clone(), h));
                }
            });
        }
    });
    out.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)
}
