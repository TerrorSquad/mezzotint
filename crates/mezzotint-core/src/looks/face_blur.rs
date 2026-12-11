//! Blur faces while browsing (ADR 0038): which galleries hide their faces and where each picture's faces are,
//! kept in `<data>/mezzotint/face-blur.json` (sealed with a key):
//! `{"galleries":{"<folder>":{"pictures":{"<file>":{"looked":true,"areas":[{"x","y","w","h","source","mask"}],"removed":[[x,y,w,h]]}}}}}`.
//! A gallery listed is blurred; a picture `looked` at has its faces in `areas` (none: a picture with no face).
//! Each area is a face's outline in fractions of the upright picture, its alpha a small PNG in base64; `source` is
//! `found` (the models) or `hand` (Add a blur). A found area removed by hand leaves its box in `removed`, so a
//! later look never brings it back. The window reads it through `face_shield` and draws every picture of a blurred
//! gallery hidden; the pictures on disk never change.
//!
//! The file is read once per open into memory and written whole on each change. Face data is never searchable,
//! grouped, logged or in `Debug`, and never leaves this file. One that won't open or read fails closed: every
//! picture draws hidden whole and nothing is written.

use super::faces::{Finder, Mask, Outliner};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use image::GrayImage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) const FILE: &str = "face-blur.json";
/// Answers are saved this many pictures at a time, so a stop loses at most this many looks.
pub const BATCH: usize = 20;

/// Where an area came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Found,
    Hand,
}

/// One hidden area: a face's outline, its alpha kept as PNG and decoded when drawn. No `Debug`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub source: Source,
    #[serde(with = "b64")]
    mask: Vec<u8>,
}

impl Area {
    #[must_use]
    pub fn new(m: &Mask, source: Source) -> Area {
        let mut png = Vec::new();
        // a GrayImage always encodes
        let _ = image::DynamicImage::ImageLuma8(m.alpha.clone())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
        Area {
            x: m.x,
            y: m.y,
            w: m.w,
            h: m.h,
            source,
            mask: png,
        }
    }

    /// The outline to draw; one whose PNG won't read is its box, wholly hidden.
    #[must_use]
    pub fn mask(&self) -> Mask {
        let alpha = image::load_from_memory_with_format(&self.mask, image::ImageFormat::Png)
            .ok()
            .map(image::DynamicImage::into_luma8)
            .filter(|a| a.width() <= super::faces::MASK_SIDE * 2 && a.height() <= super::faces::MASK_SIDE * 2)
            .unwrap_or_else(|| GrayImage::from_pixel(1, 1, image::Luma([255])));
        Mask {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
            alpha,
        }
    }

    /// Whether `p` (fractions of the picture) falls inside the area's box.
    #[must_use]
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    fn rect(&self) -> [f32; 4] {
        [self.x, self.y, self.w, self.h]
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct PictureFaces {
    /// The models have looked at it (a hand area can come first).
    #[serde(default)]
    looked: bool,
    #[serde(default)]
    areas: Vec<Area>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    removed: Vec<[f32; 4]>,
    #[serde(skip)]
    stamp: u64,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct GalleryFaces {
    #[serde(default)]
    pictures: BTreeMap<String, PictureFaces>,
    #[serde(skip)]
    stamp: u64,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct Stored {
    #[serde(default)]
    galleries: BTreeMap<String, GalleryFaces>,
}

/// The file as held in memory: read, or `None` when it wouldn't open or read (every picture hidden whole).
pub(crate) type Held = Option<Stored>;

/// Every change takes a new stamp from here, so a drawn picture can tell its hiding is stale.
static STAMPS: AtomicU64 = AtomicU64::new(1);

fn stamp() -> u64 {
    STAMPS.fetch_add(1, Ordering::Relaxed)
}

/// How a picture is drawn.
#[derive(Clone)]
pub enum Shield {
    /// Its gallery isn't blurred.
    Off,
    /// Not looked at yet (or the file won't read): hidden whole.
    Whole,
    /// Looked at: these areas hidden (none, a picture with no face).
    Areas(Arc<[Area]>),
}

/// A pass's progress: pictures looked at and to look at, in the gallery being looked through.
#[derive(Default)]
pub struct PassProgress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}

/// Two boxes overlap more than half of the smaller one.
fn same_place(a: [f32; 4], b: [f32; 4]) -> bool {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    w > 0.0 && h > 0.0 && w * h > 0.5 * (a[2] * a[3]).min(b[2] * b[3])
}

impl OpenLibrary {
    fn with_faces<R>(&self, f: impl FnOnce(&mut Held) -> R) -> R {
        let mut held = self.face_blur.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let held = held.get_or_insert_with(|| {
            let stored = match self.read_own_json_strict(FILE, serde_json::Value::is_object) {
                Ok(None) => Some(Stored::default()),
                Ok(Some(v)) => serde_json::from_value::<Stored>(v).ok(),
                Err(_) => None,
            };
            stored.map(|mut s| {
                let now = stamp();
                for g in s.galleries.values_mut() {
                    g.stamp = now;
                    g.pictures.values_mut().for_each(|p| p.stamp = now);
                }
                s
            })
        });
        f(held)
    }

    /// Changes the file: `f` on a copy, written whole, then held. Refused while the file won't read.
    fn change_faces(&self, f: impl FnOnce(&mut Stored)) -> Result<(), LibraryError> {
        self.with_faces(|held| {
            let Some(stored) = held.as_ref() else {
                return Err(LibraryError::Looks("The face blur file won't open".into()));
            };
            let mut next = stored.clone();
            f(&mut next);
            let bytes = serde_json::to_vec(&next).expect("face areas serialize");
            self.save_own_bytes(FILE, &bytes)?;
            *held = Some(next);
            Ok(())
        })
    }

    /// The galleries whose faces are blurred.
    pub fn face_blurred(&self) -> Vec<String> {
        self.with_faces(|h| {
            h.as_ref()
                .map_or_else(Vec::new, |s| s.galleries.keys().cloned().collect())
        })
    }

    /// Whether `gallery`'s faces are blurred (every gallery while the file won't read).
    #[must_use]
    pub fn face_blur_on(&self, gallery: &str) -> bool {
        self.with_faces(|h| h.as_ref().is_none_or(|s| s.galleries.contains_key(gallery)))
    }

    /// How picture `file` of `gallery` is drawn, and a stamp that changes whenever that does.
    #[must_use]
    pub fn face_shield(&self, gallery: &str, file: &str) -> (Shield, u64) {
        self.with_faces(|h| {
            let Some(s) = h.as_ref() else { return (Shield::Whole, 0) };
            match s.galleries.get(gallery) {
                None => (Shield::Off, 0),
                Some(g) => match g.pictures.get(file) {
                    Some(p) if p.looked => (Shield::Areas(p.areas.clone().into()), p.stamp),
                    Some(p) => (Shield::Whole, p.stamp),
                    None => (Shield::Whole, g.stamp),
                },
            }
        })
    }

    /// Turns blurring on for `gallery` (its pictures to be looked at) or off (everything about its faces forgotten).
    pub fn set_face_blur(&self, gallery: &str, on: bool) -> Result<(), LibraryError> {
        if !crate::gallery::gallery_name(gallery) {
            return Err(LibraryError::BadName("gallery".into()));
        }
        self.change_faces(|s| {
            if on {
                s.galleries.entry(gallery.to_string()).or_insert_with(|| GalleryFaces {
                    stamp: stamp(),
                    ..GalleryFaces::default()
                });
            } else {
                s.galleries.remove(gallery);
            }
        })
    }

    /// The pictures of a blurred `gallery` not looked at yet, in gallery order (hidden pictures too: a reveal shows
    /// them). None for a gallery that isn't blurred.
    pub fn face_todo(&self, gallery: &str) -> Result<Vec<String>, LibraryError> {
        let looked: Option<HashSet<String>> = self.with_faces(|h| {
            let g = h.as_ref()?.galleries.get(gallery)?;
            Some(
                g.pictures
                    .iter()
                    .filter(|(_, p)| p.looked)
                    .map(|(f, _)| f.clone())
                    .collect(),
            )
        });
        let Some(looked) = looked else { return Ok(Vec::new()) };
        Ok(self
            .index()
            .pictures(gallery)?
            .into_iter()
            .map(|p| p.file)
            .filter(|f| !looked.contains(f) && !crate::gallery::is_video(f))
            .collect())
    }

    /// Saves what the models found for some pictures of `gallery`: their found areas replaced, hand areas kept, a
    /// found area where one was removed by hand left out. Nothing for a gallery no longer blurred.
    pub fn set_faces_found(&self, gallery: &str, found: Vec<(String, Vec<Mask>)>) -> Result<(), LibraryError> {
        self.change_faces(|s| {
            let Some(g) = s.galleries.get_mut(gallery) else { return };
            let now = stamp();
            for (file, masks) in found {
                let p = g.pictures.entry(file).or_default();
                p.looked = true;
                p.areas.retain(|a| a.source == Source::Hand);
                let removed = p.removed.clone();
                p.areas.extend(
                    masks
                        .iter()
                        .map(|m| Area::new(m, Source::Found))
                        .filter(|a| !removed.iter().any(|r| same_place(*r, a.rect()))),
                );
                p.stamp = now;
            }
        })
    }

    /// Add a blur: `mask` hidden in picture `file` of a blurred `gallery`, kept through any later look.
    pub fn add_face_area(&self, gallery: &str, file: &str, mask: &Mask) -> Result<(), LibraryError> {
        self.change_faces(|s| {
            let Some(g) = s.galleries.get_mut(gallery) else { return };
            let p = g.pictures.entry(file.to_string()).or_default();
            p.areas.push(Area::new(mask, Source::Hand));
            p.stamp = stamp();
        })
    }

    /// Remove this blur: the `i`th area of picture `file` goes; a found one's box is remembered so no later look
    /// brings it back.
    pub fn remove_face_area(&self, gallery: &str, file: &str, i: usize) -> Result<(), LibraryError> {
        self.change_faces(|s| {
            let Some(p) = s.galleries.get_mut(gallery).and_then(|g| g.pictures.get_mut(file)) else {
                return;
            };
            if i < p.areas.len() {
                let a = p.areas.remove(i);
                if a.source == Source::Found {
                    p.removed.push(a.rect());
                }
                p.stamp = stamp();
            }
        })
    }

    /// Gallery `name` was purged for good: its faces go. Best effort.
    pub(crate) fn forget_face_gallery(&self, name: &str) {
        if self.with_faces(|h| h.as_ref().is_some_and(|s| s.galleries.contains_key(name))) {
            let _ = self.change_faces(|s| {
                s.galleries.remove(name);
            });
        }
    }

    /// Pictures of `gallery` purged for good: their faces go. Best effort.
    pub(crate) fn forget_face_pictures(&self, gallery: &str, files: &[String]) {
        let any = self.with_faces(|h| {
            h.as_ref()
                .and_then(|s| s.galleries.get(gallery))
                .is_some_and(|g| files.iter().any(|f| g.pictures.contains_key(f)))
        });
        if any {
            let _ = self.change_faces(|s| {
                if let Some(g) = s.galleries.get_mut(gallery) {
                    for f in files {
                        g.pictures.remove(f);
                    }
                }
            });
        }
    }

    /// Pictures moved from `from` into `into` (a merge, a split, a link): a blurred `from` makes `into` blurred too,
    /// and their faces go with them, so a moved picture is never shown unhidden. Best effort: a picture whose
    /// faces don't follow is looked at again.
    pub(crate) fn carry_face_blur(&self, from: &str, into: &str, files: &[String]) {
        if from == into || !self.with_faces(|h| h.as_ref().is_some_and(|s| s.galleries.contains_key(from))) {
            return;
        }
        let _ = self.change_faces(|s| {
            let moved: Vec<(String, PictureFaces)> = s.galleries.get(from).map_or_else(Vec::new, |g| {
                files
                    .iter()
                    .filter_map(|f| g.pictures.get(f).map(|p| (f.clone(), p.clone())))
                    .collect()
            });
            let g = s.galleries.entry(into.to_string()).or_insert_with(|| GalleryFaces {
                stamp: stamp(),
                ..GalleryFaces::default()
            });
            for (f, p) in moved {
                g.pictures.entry(f).or_insert(p);
            }
        });
    }

    /// Looks through a blurred `gallery`: each picture not looked at yet is decoded, its faces found and outlined,
    /// and the answers saved `BATCH` at a time. Pictures are looked at on `threads` threads. Stops between pictures
    /// when `stop` is set (what is saved stays; the rest is looked at next time). A picture that won't decode is
    /// left (drawn hidden whole) and counted done.
    pub fn face_pass(
        &self,
        gallery: &str,
        models: (&Finder, &Outliner),
        threads: usize,
        stop: &AtomicBool,
        progress: &PassProgress,
    ) -> Result<(), LibraryError> {
        let todo = self.face_todo(gallery)?;
        progress.done.store(0, Ordering::SeqCst);
        progress.total.store(todo.len(), Ordering::SeqCst);
        let next = AtomicUsize::new(0);
        let answers: Mutex<Vec<(String, Vec<Mask>)>> = Mutex::new(Vec::new());
        let failed: Mutex<Option<LibraryError>> = Mutex::new(None);
        let save = |all: bool| {
            let batch = {
                let mut a = answers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if a.is_empty() || (!all && a.len() < BATCH) {
                    return;
                }
                std::mem::take(&mut *a)
            };
            if let Err(e) = self.set_faces_found(gallery, batch) {
                *failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(e);
                stop.store(true, Ordering::SeqCst);
            }
        };
        std::thread::scope(|s| {
            for _ in 0..threads.clamp(1, todo.len().max(1)) {
                s.spawn(|| {
                    loop {
                        if stop.load(Ordering::SeqCst) {
                            return;
                        }
                        let Some(file) = todo.get(next.fetch_add(1, Ordering::SeqCst)) else {
                            return;
                        };
                        if let Some(masks) = self.faces_of(gallery, file, models) {
                            answers
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push((file.clone(), masks));
                        }
                        progress.done.fetch_add(1, Ordering::SeqCst);
                        save(false);
                    }
                });
            }
        });
        save(true);
        failed
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map_or(Ok(()), Err)
    }

    /// One picture's faces, outlined; `None` when it won't decode or the models fail on it.
    fn faces_of(&self, gallery: &str, file: &str, (finder, outliner): (&Finder, &Outliner)) -> Option<Vec<Mask>> {
        let bytes = self.picture_bytes(gallery, file).ok()?;
        let img = match self
            .decoders()
            .and_then(|d| d.route(file, crate::decoders::head(&bytes)).map(|r| (d, r)))
        {
            Some((d, route)) => d.decode(&route, &bytes, None).ok()?,
            None => crate::thumbs::decode_oriented(bytes).ok()?.into_rgba8(),
        };
        let boxes = finder.find(&img).ok()?;
        boxes.iter().map(|b| outliner.outline(&img, b).ok()).collect()
    }
}

/// Standard base64, for the masks' PNG bytes.
mod b64 {
    use serde::{Deserialize, Deserializer, Serializer};

    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub(super) fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for c in bytes.chunks(3) {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                out.push(if i <= c.len() {
                    char::from(ABC[((n >> (18 - 6 * i)) & 63) as usize])
                } else {
                    '='
                });
            }
        }
        out
    }

    pub(super) fn decode(text: &str) -> Option<Vec<u8>> {
        let t = text.trim_end_matches('=').as_bytes();
        let mut out = Vec::with_capacity(t.len() * 3 / 4);
        let (mut acc, mut bits) = (0u32, 0u32);
        for c in t {
            let v = u32::try_from(ABC.iter().position(|a| a == c)?).ok()?;
            acc = ((acc << 6) | v) & 0xffff;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
            }
        }
        Some(out)
    }

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        decode(&text).ok_or_else(|| serde::de::Error::custom("not base64"))
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn round_trips() {
            for n in 0..20u8 {
                let bytes: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37).wrapping_add(n)).collect();
                assert_eq!(super::decode(&super::encode(&bytes)).unwrap(), bytes);
            }
            assert_eq!(super::encode(b"Man"), "TWFu");
            assert_eq!(super::encode(b"Ma"), "TWE=");
            assert!(super::decode("a*b").is_none());
        }
    }
}
