//! Find by look (ADR 0015): a local CLIP model that turns pictures and words into vectors, all on this computer;
//! each picture's dominant colours and vector in the index's `looks` table; and the searches over them.
//!
//! The `looks` table lives outside the index's `VERSION`: it is created when missing and never dropped by a schema
//! bump (looking at a big library again takes hours). It is keyed by file name: names are content ids, so a picture
//! in two galleries is looked at once.

pub mod colours;
pub mod duplicates;
pub mod face_blur;
pub mod faces;
pub mod model;
pub mod suggest;
pub mod tokenizer;
pub mod upscale;

use crate::download::Stop;
use crate::download::similar::{NearIndex, NearPicture, near_index};
use crate::gallery::is_video;
use crate::index::nanos;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::stored::read_stored;
use colours::{DOMINATES, Oklab, SAME, SIMILAR, dominant, oklab};
use image::DynamicImage;
use model::{DIM, Model};
use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LooksError {
    /// The model's files are missing, damaged or won't run. Never names a picture or typed words.
    #[error("{0}")]
    Model(String),
}

/// What a look search asks for.
#[derive(Clone, PartialEq)]
pub enum LookSearch {
    Words(String),
    /// Pictures mostly this colour or one close to it, the colour itself first.
    Colour([u8; 3]),
    /// A dropped picture's bytes: decoded and embedded in memory, never written anywhere.
    Image(Vec<u8>),
    /// More like this picture: (gallery, file).
    LikeThis(String, String),
}

/// Typed words and dropped pictures are library data: never in a log.
impl std::fmt::Debug for LookSearch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LookSearch::Words(_) => "Words",
            LookSearch::Colour(..) => "Colour",
            LookSearch::Image(_) => "Image",
            LookSearch::LikeThis(..) => "LikeThis",
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LookHit {
    pub gallery: String,
    pub file: String,
    pub score: f32,
}

/// The most hits a search gives.
pub const LIMIT: usize = 500;
/// "More like this" without vectors: dHash pictures at most this many bits apart.
const DHASH_LIMIT: u32 = 8;
/// A dropped picture's caps, checked before anything is decoded.
pub const DROP_BYTES: usize = 64 << 20;
pub const DROP_PIXELS: u64 = 100_000_000;
/// The indexer's background threads: enough to finish 50k pictures in a few hours, few enough to leave the window
/// smooth. A picture over `thumbs::BIG_PIXELS` is decoded by one thread at a time.
pub const THREADS: usize = 2;

#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub paused: AtomicBool,
    pub stop: AtomicBool,
    /// Set while `index_looks` runs a round: suggestions' word pass waits on it (`suggest::WordVectors::embed`), so
    /// the indexer's threads and the words tower never run at once.
    pub busy: AtomicBool,
}

/// Clears `Progress::busy` when a round ends, however it ends.
struct Busy<'a>(&'a AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Every picture vector in memory: (file name, unit vector × 127).
#[derive(Debug, Default, Clone)]
pub struct Vectors(pub Vec<(String, [i8; DIM])>);

/// The indexer's embedder: a decoded picture to its unit vector (None when the model failed on it).
pub type Embed<'a> = &'a (dyn Fn(&DynamicImage) -> Option<[f32; DIM]> + Sync);

const TABLE: &str = "CREATE TABLE IF NOT EXISTS looks (
  file TEXT PRIMARY KEY, mtime INTEGER NOT NULL, size INTEGER NOT NULL, colours BLOB NOT NULL, vec BLOB
) WITHOUT ROWID;
-- the colours alone, so a colour search reads 4 MB at 50k instead of the vectors' 30 MB
CREATE INDEX IF NOT EXISTS looks_colours ON looks (file, colours);";

/// Makes the `looks` table when it is missing.
pub(crate) fn ensure(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(TABLE)
}

/// An error the window shows as it is: plain words, never a picture's name or the words typed.
fn plain(text: &str) -> LibraryError {
    LibraryError::Looks(text.to_string())
}

const COLOUR_BYTES: usize = 13;

/// 3 × f32 (little endian) and the share × 255 per colour.
fn encode_colours(c: &[(Oklab, f32)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(c.len() * COLOUR_BYTES);
    for (lab, share) in c {
        for v in lab {
            out.extend_from_slice(&v.to_le_bytes());
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        out.push((share * 255.0).round().clamp(0.0, 255.0) as u8);
    }
    out
}

fn decode_colours(b: &[u8]) -> impl Iterator<Item = (Oklab, f32)> + '_ {
    b.as_chunks::<COLOUR_BYTES>().0.iter().map(|c| {
        let f = |i: usize| f32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
        ([f(0), f(4), f(8)], f32::from(c[12]) / 255.0)
    })
}

#[allow(clippy::cast_possible_truncation)]
fn quantize(v: &[f32; DIM]) -> [i8; DIM] {
    v.map(|x| (x * 127.0).round().clamp(-127.0, 127.0) as i8)
}

fn dot(a: &[i8; DIM], b: &[i8; DIM]) -> i32 {
    a.iter().zip(b).map(|(x, y)| i32::from(*x) * i32::from(*y)).sum()
}

/// A dropped picture's byte count and header size against the caps, before anything is decoded.
fn check_dropped(bytes: &[u8]) -> Result<(), LibraryError> {
    if bytes.len() > DROP_BYTES {
        return Err(plain("That picture is too big to search with (more than 64 MB)"));
    }
    let unreadable = || plain("That picture can't be read");
    let (w, h) = crate::gallery::dims_of(bytes).ok_or_else(unreadable)?;
    if u64::from(w) * u64::from(h) > DROP_PIXELS {
        return Err(plain(
            "That picture is too big to search with (more than 100 megapixels)",
        ));
    }
    Ok(())
}

fn model_error(e: &LooksError) -> LibraryError {
    plain(&e.to_string())
}

/// How many bits a dHash has set (flat pictures, 2 or fewer, all look alike).
fn bits(h: &str) -> u32 {
    crate::ports::similar::distance(h, "0000000000000000")
}

fn now_ns(meta: &std::fs::Metadata) -> (i64, i64) {
    (
        meta.modified().map_or(0, nanos),
        i64::try_from(meta.len()).unwrap_or(i64::MAX),
    )
}

impl OpenLibrary {
    /// Pictures with no `looks` row (or a stale one: mtime or size changed), videos left out, library order. With
    /// `vectors`, a picture whose row has colours but no vector yet counts too (the model came after it was seen).
    pub fn looks_todo(&self, vectors: bool) -> Result<Vec<(String, String)>, LibraryError> {
        self.sync()?;
        self.prune_looks()?;
        let (rows, known) = {
            let index = self.index();
            let db = index.db();
            let rows: Vec<(String, String)> = db
                .prepare(
                    "SELECT gallery, file FROM pictures JOIN galleries ON galleries.name = pictures.gallery
                     ORDER BY updated_at DESC, gallery, ord IS NULL, ord, pos IS NULL, pos, mtime, file",
                )?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let known: HashMap<String, (i64, i64, bool)> = db
                .prepare("SELECT file, mtime, size, length(colours) = 0 OR vec IS NOT NULL FROM looks")?
                .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
                .collect::<Result<_, _>>()?;
            (rows, known)
        };
        let images = &self.paths().images_dir;
        // per file: the first copy on disk, and whether any copy matches its row
        let mut order: Vec<String> = Vec::new();
        let mut files: HashMap<String, (String, bool)> = HashMap::new();
        for (gallery, file) in rows {
            if is_video(&file) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(images.join(&gallery).join(&file)) else {
                continue;
            };
            let stamp = now_ns(&meta);
            let fresh = known
                .get(&file)
                .is_some_and(|&(m, s, done)| (m, s) == stamp && (done || !vectors));
            if let Some(entry) = files.get_mut(&file) {
                entry.1 |= fresh;
            } else {
                order.push(file.clone());
                files.insert(file, (gallery, fresh));
            }
        }
        Ok(order
            .into_iter()
            .filter_map(|file| {
                let (gallery, fresh) = files.remove(&file)?;
                (!fresh).then_some((gallery, file))
            })
            .collect())
    }

    /// Drops the `looks` rows of pictures gone from the library (deleted, set aside, their gallery trashed), so their
    /// colours and vector don't outlive them. Refused while a custom galleries folder is unplugged: the index then
    /// lists nothing, and that must never wipe hours of looking.
    pub fn prune_looks(&self) -> Result<(), LibraryError> {
        self.paths().assert_available()?;
        let index = self.index();
        let db = index.db();
        ensure(db)?;
        db.execute("DELETE FROM looks WHERE file NOT IN (SELECT file FROM pictures)", [])?;
        Ok(())
    }

    /// The indexer's loop: decode, colours, and `embed` when given; one row per picture, written as it goes.
    /// Returns when the list is done or `stop` is set; sleeps in 200 ms steps while `paused`. Runs on `THREADS`
    /// threads sharing `embed`.
    pub fn index_looks(
        &self,
        todo: &[(String, String)],
        embed: Option<Embed<'_>>,
        progress: &Progress,
    ) -> Result<(), LibraryError> {
        ensure(self.index().db())?;
        progress.busy.store(true, Ordering::SeqCst);
        let _busy = Busy(&progress.busy);
        progress.total.store(todo.len(), Ordering::SeqCst);
        progress.done.store(0, Ordering::SeqCst);
        let threads = THREADS.min(todo.len());
        let next = AtomicUsize::new(0);
        let failed: Mutex<Option<LibraryError>> = Mutex::new(None);
        let stopped = || progress.stop.load(Ordering::SeqCst);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    loop {
                        while progress.paused.load(Ordering::SeqCst) && !stopped() {
                            std::thread::sleep(Duration::from_millis(200));
                        }
                        if stopped() {
                            break;
                        }
                        let Some((gallery, file)) = todo.get(next.fetch_add(1, Ordering::SeqCst)) else {
                            break;
                        };
                        if let Err(e) = self.look_at(gallery, file, embed) {
                            failed
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert(e);
                            // the index failing stops every thread: nothing more would be recorded
                            progress.stop.store(true, Ordering::SeqCst);
                            break;
                        }
                        progress.done.fetch_add(1, Ordering::SeqCst);
                    }
                });
            }
        });
        match failed.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// One picture's row. A file gone or unreadable is skipped (looked at again next time); one that won't decode
    /// gets a row with no colours, and one the model fails on an empty vector, so it isn't decoded again until it
    /// changes. Only an index error is an error.
    fn look_at(&self, gallery: &str, file: &str, embed: Option<Embed<'_>>) -> Result<(), LibraryError> {
        let Ok(path) = self.picture_path(gallery, file) else {
            return Ok(());
        };
        // the time and size before reading: a write in between makes the row stale, never wrongly fresh
        let Ok(meta) = std::fs::metadata(&path) else {
            return Ok(());
        };
        let Ok(bytes) = read_stored(&path, self.key()) else {
            return Ok(());
        };
        // held until the decoded picture is dropped at the end of this function
        let _turn = crate::thumbs::big_picture_turn(&bytes);
        let (colours, vec) = match crate::thumbs::decode_oriented(bytes) {
            Ok(img) => (
                encode_colours(&dominant(&img)),
                embed.map(|e| e(&img).map_or_else(Vec::new, |v| quantize(&v).map(i8::cast_unsigned).to_vec())),
            ),
            Err(_) => (Vec::new(), None),
        };
        let (mtime, size) = now_ns(&meta);
        self.index().db().execute(
            "INSERT OR REPLACE INTO looks (file, mtime, size, colours, vec) VALUES (?, ?, ?, ?, ?)",
            params![file, mtime, size, colours, vec],
        )?;
        Ok(())
    }

    /// Every vector in the `looks` table, in memory for the searches.
    pub fn load_vectors(&self) -> Result<Vectors, LibraryError> {
        let index = self.index();
        let db = index.db();
        ensure(db)?;
        let rows: Vec<(String, Vec<u8>)> = db
            .prepare("SELECT file, vec FROM looks WHERE vec IS NOT NULL")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(Vectors(
            rows.into_iter()
                .filter_map(|(file, v)| {
                    let v: [u8; DIM] = v.try_into().ok()?;
                    Some((file, v.map(u8::cast_signed)))
                })
                .collect(),
        ))
    }

    /// One picture's stored vector (suggested tags read it; nothing is embedded here): `None` when it hasn't been
    /// looked at with the model yet. A lookup by name, as `picture_path` is.
    pub fn look_vector(&self, gallery: &str, file: &str) -> Result<Option<[i8; DIM]>, LibraryError> {
        self.picture_path(gallery, file)?;
        let index = self.index();
        let db = index.db();
        ensure(db)?;
        let v: Option<Vec<u8>> = db
            .query_row("SELECT vec FROM looks WHERE file = ?1", [file], |r| r.get(0))
            .map_or_else(
                |e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    e => Err(e),
                },
                Ok,
            )?;
        Ok(v.and_then(|v| <[u8; DIM]>::try_from(v).ok())
            .map(|v| v.map(u8::cast_signed)))
    }

    /// Ranked hits, hidden pictures left out, at most `LIMIT`. `Words` needs `model`; `Image` uses it when given,
    /// else its dHash. `LikeThis` uses vectors when the picture has one, else dHash distance (8 bits at most) from
    /// the `hashes` table. `vectors` is the app's copy; without it they are read from the index. `stop` ends the
    /// dHash reading (which hashes pictures not hashed yet) early, with no hits.
    pub fn search_looks(
        &self,
        q: &LookSearch,
        model: Option<&Model>,
        vectors: Option<&Vectors>,
        stop: &Stop,
    ) -> Result<Vec<LookHit>, LibraryError> {
        let mut owned = None;
        match q {
            LookSearch::Words(words) => {
                let model = model.ok_or_else(|| {
                    plain("Searching in words needs the look-search model: turn on Search by look in Settings")
                })?;
                if words.trim().is_empty() {
                    return Ok(Vec::new());
                }
                let v = model.embed_text(words).map_err(|e| model_error(&e))?;
                self.rank_vectors(&quantize(&v), self.vectors_or_load(vectors, &mut owned)?, None)
            }
            LookSearch::Image(bytes) => {
                check_dropped(bytes)?;
                let unreadable = || plain("That picture can't be read");
                if let Some(model) = model {
                    let turn = crate::thumbs::big_picture_turn(bytes);
                    let img = crate::thumbs::decode_oriented(bytes.clone()).map_err(|_| unreadable())?;
                    let v = model.embed_image(&img).map_err(|e| model_error(&e))?;
                    drop((img, turn));
                    return self.rank_vectors(&quantize(&v), self.vectors_or_load(vectors, &mut owned)?, None);
                }
                // without the model only its dHash, which decodes it once; the turn is let go before `near`, which
                // may hash a big library picture
                let hash = crate::thumbs::dhash(bytes).ok_or_else(unreadable)?;
                let Some(near) = self.near(stop)? else {
                    return Ok(Vec::new());
                };
                self.rank_near(&hash, &near, None)
            }
            LookSearch::LikeThis(gallery, file) => {
                self.picture_path(gallery, file)?;
                let vs = self.vectors_or_load(vectors, &mut owned)?;
                if let Some((_, v)) = vs.0.iter().find(|(f, _)| f == file) {
                    return self.rank_vectors(v, vs, Some((gallery, file)));
                }
                let Some(near) = self.near(stop)? else {
                    return Ok(Vec::new());
                };
                let hash = match near.pictures.iter().find(|p| &p.gallery == gallery && &p.file == file) {
                    Some(p) => p.hash.clone(),
                    None => match crate::thumbs::dhash(&self.picture_bytes(gallery, file)?) {
                        Some(h) => h,
                        None => return Ok(Vec::new()),
                    },
                };
                self.rank_near(&hash, &near, Some((gallery, file)))
            }
            LookSearch::Colour(rgb) => self.rank_colours(oklab(*rgb)),
        }
    }

    fn vectors_or_load<'a>(
        &self,
        given: Option<&'a Vectors>,
        owned: &'a mut Option<Vectors>,
    ) -> Result<&'a Vectors, LibraryError> {
        match given {
            Some(v) => Ok(v),
            None => Ok(owned.insert(self.load_vectors()?)),
        }
    }

    /// Every picture's dHash, the ones not hashed yet hashed now and recorded (`download::similar`); None when
    /// stopped.
    fn near(&self, stop: &Stop) -> Result<Option<NearIndex>, LibraryError> {
        near_index(self, DHASH_LIMIT, stop)
    }

    /// Visible pictures (not hidden, in a gallery shown: `shown`): file name to the galleries holding it. Every look
    /// search and the duplicate pairs keep only these.
    fn visible(&self) -> Result<HashMap<String, Vec<String>>, LibraryError> {
        let shown = self.view();
        let index = self.index();
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let mut stmt = index.db().prepare(&format!(
            "SELECT p.gallery, p.file FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {}
             ORDER BY p.gallery, p.file",
            crate::index::sight_and(shown, "NOT p.hidden")
        ))?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            map.entry(r.get(1)?).or_default().push(r.get(0)?);
        }
        Ok(map)
    }

    #[allow(clippy::cast_precision_loss)]
    fn rank_vectors(
        &self,
        q: &[i8; DIM],
        vectors: &Vectors,
        except: Option<(&str, &str)>,
    ) -> Result<Vec<LookHit>, LibraryError> {
        let visible = self.visible()?;
        let mut scored: Vec<(i32, usize)> = vectors.0.iter().enumerate().map(|(i, (_, v))| (dot(q, v), i)).collect();
        scored.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut hits = Vec::new();
        for (score, i) in scored {
            let file = &vectors.0[i].0;
            for gallery in visible.get(file).into_iter().flatten() {
                if except == Some((gallery.as_str(), file.as_str())) {
                    continue;
                }
                hits.push(LookHit {
                    gallery: gallery.clone(),
                    file: file.clone(),
                    score: score as f32 / (127.0 * 127.0),
                });
                if hits.len() == LIMIT {
                    return Ok(hits);
                }
            }
        }
        Ok(hits)
    }

    #[allow(clippy::cast_precision_loss)]
    fn rank_near(
        &self,
        hash: &str,
        near: &NearIndex,
        except: Option<(&str, &str)>,
    ) -> Result<Vec<LookHit>, LibraryError> {
        if bits(hash) <= 2 {
            return Ok(Vec::new());
        }
        let visible = self.visible()?;
        let mut found: Vec<(u32, &NearPicture)> = near
            .pictures
            .iter()
            .filter(|p| except != Some((p.gallery.as_str(), p.file.as_str())))
            .filter(|p| visible.get(&p.file).is_some_and(|g| g.contains(&p.gallery)))
            .filter(|p| bits(&p.hash) > 2)
            .map(|p| (crate::ports::similar::distance(hash, &p.hash), p))
            .filter(|(d, _)| *d <= DHASH_LIMIT)
            .collect();
        found.sort_by_key(|(d, _)| *d);
        Ok(found
            .into_iter()
            .take(LIMIT)
            .map(|(d, p)| LookHit {
                gallery: p.gallery.clone(),
                file: p.file.clone(),
                score: 1.0 - d as f32 / 64.0,
            })
            .collect())
    }

    /// Pictures where a colour within `SIMILAR` holds at least `DOMINATES`: those with the colour itself (within
    /// `SAME`) first, then by that share, then by distance.
    fn rank_colours(&self, target: Oklab) -> Result<Vec<LookHit>, LibraryError> {
        // two plain scans joined here: a join in SQL looks each row up through the cipher, twice as slow at 50k
        let mut matched: Vec<(bool, f32, f32, String)> = Vec::new();
        {
            let index = self.index();
            let db = index.db();
            ensure(db)?;
            let mut stmt = db.prepare("SELECT file, colours FROM looks INDEXED BY looks_colours")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let blob = r.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?;
                // the best colour: the same one over a close one, then the biggest share, then the nearest
                let best = decode_colours(blob)
                    .map(|(c, share)| (share, colours::distance(c, target)))
                    .filter(|(share, d)| *share >= DOMINATES && *d < SIMILAR)
                    .max_by(|a, b| {
                        (a.1 < SAME)
                            .cmp(&(b.1 < SAME))
                            .then(a.0.total_cmp(&b.0))
                            .then(b.1.total_cmp(&a.1))
                    });
                if let Some((share, d)) = best {
                    matched.push((d < SAME, share, d, r.get(0)?));
                }
            }
        }
        matched.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.total_cmp(&a.1))
                .then(a.2.total_cmp(&b.2))
                .then(a.3.cmp(&b.3))
        });
        let visible = self.visible()?;
        Ok(matched
            .into_iter()
            .flat_map(|(_, score, _, file)| {
                visible.get(&file).into_iter().flatten().map(move |gallery| LookHit {
                    gallery: gallery.clone(),
                    file: file.clone(),
                    score,
                })
            })
            .take(LIMIT)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_round_trip() {
        let c = vec![([0.5, -0.1, 0.2], 0.6), ([1.0, 0.0, 0.0], 0.03)];
        let back: Vec<_> = decode_colours(&encode_colours(&c)).collect();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].0, c[0].0);
        assert!((back[0].1 - 0.6).abs() < 1.0 / 255.0);
    }

    #[test]
    fn quantize_and_dot() {
        let mut v = [0.0f32; DIM];
        v[0] = 1.0;
        let q = quantize(&v);
        assert_eq!(q[0], 127);
        assert_eq!(dot(&q, &q), 127 * 127);
        v[0] = -1.0;
        assert_eq!(dot(&q, &quantize(&v)), -127 * 127);
    }

    #[test]
    fn search_debug_hides_what_was_asked() {
        assert_eq!(format!("{:?}", LookSearch::Words("red car at night".into())), "Words");
        assert_eq!(format!("{:?}", LookSearch::Image(vec![1, 2, 3])), "Image");
    }
}
