//! The near-copy index `skipSimilar` checks each new picture against, as the reference's `nearIndex`
//! (server/utils/jobs/fetch.ts) over `hashPictures` (server/utils/similar.ts): every picture's 64-bit dHash, then the
//! closest one within the threshold.
//!
//! Hashes are kept in the index's own `hashes` table. A gallery's `hashes.json` (the reference's cache) is read as a
//! seed when its time and size still match the file, and never written.

use super::Stop;
use crate::gallery::is_video;
use crate::index::{HashRow, nanos};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::stored::{read_stored, read_stored_json};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// A `hashes.json` entry: `h` null when the reference couldn't read the picture, `m` its `mtimeMs`, `s` its size.
#[derive(Deserialize)]
struct Seed {
    h: Option<String>,
    m: f64,
    s: f64,
}

/// Node's `mtimeMs`: seconds × 1000 + nanoseconds / 1e6, in doubles, as `hashes.json` holds it.
fn mtime_ms(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH).map_or(0.0, |d| {
        #[allow(clippy::cast_precision_loss)]
        let secs = d.as_secs() as f64;
        secs * 1000.0 + f64::from(d.subsec_nanos()) / 1e6
    })
}

/// The reference's `pixels`: width × height, a missing side as 0.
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

/// `nearIndex` + `hashPictures`: `None` when `threshold` is 0. Otherwise every picture in the index but videos, each
/// with its hash: the own table's when the file's mtime and size match, else the gallery's `hashes.json` entry when
/// its `m` and `s` match, else computed from the plain bytes (on `max(2, cores - 1)` threads) and recorded. A file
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
    let items: Vec<Item> = rows
        .into_iter()
        .filter(|(_, file, _, _)| !is_video(file))
        .filter_map(|(gallery, file, width, height)| {
            // gone since the listing: left out
            let meta = std::fs::metadata(images.join(&gallery).join(&file)).ok()?;
            Some(Item {
                mtime: meta.modified().ok()?,
                size: meta.len(),
                gallery,
                file,
                width,
                height,
            })
        })
        .collect();

    let mut hashes: Vec<Option<Option<String>>> = vec![None; items.len()];
    let mut fresh: Vec<((String, String), HashRow)> = Vec::new();
    let mut seeds: HashMap<String, HashMap<String, Seed>> = HashMap::new();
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
            continue;
        }
        let seed = seeds.entry(it.gallery.clone()).or_insert_with(|| {
            // only a cache: one that won't open (or a sealed one without the key) just isn't used
            read_stored_json(&images.join(&it.gallery).join("hashes.json"), lib.key(), HashMap::new())
                .unwrap_or_default()
        });
        #[allow(clippy::cast_precision_loss)]
        if let Some(c) = seed.get(&it.file)
            // within a microsecond: the JSON number may be a bit off the double Node wrote
            && (c.m - mtime_ms(it.mtime)).abs() < 1e-3
            && (c.s - it.size as f64).abs() < 0.5
        {
            *slot = Some(c.h.clone());
            fresh.push(row(it, c.h.clone()));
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
    lib.index().save_hashes(&fresh)?;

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

/// dHash of each file's plain bytes, on `max(2, cores - 1)` threads; None for a file that didn't read. Each thread
/// looks at `stop` before every file.
fn hash_all(lib: &OpenLibrary, todo: &[(String, PathBuf)], stop: &Stop) -> Vec<(String, Option<String>)> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get().saturating_sub(1))
        .max(2);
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
