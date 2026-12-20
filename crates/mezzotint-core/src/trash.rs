//! The trash (ADR 0013): pictures set aside as `<file>.deleted` with their times in the folder's `deleted.json`,
//! galleries moved to `images/.trash/<ms>-<name>/`, the 30-day purge and Delete now (ADR 0029: what the owner
//! chooses on the Trash screen, at once). The two deletions pick their entries differently and remove them through
//! one path (`sweep_gallery`, `remove_entry`). The download engine's set-aside (a replaced or similar picture) and
//! the window's are this one implementation, under one lock.

use crate::gallery::{gallery_name, gallery_names, picture_name};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::shown::Marks;
use crate::stored::{StoredError, read_stored_json, write_stored};
use crate::thumbs::{Size, thumb_path};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// How long something set aside is kept before the purge deletes it.
pub const KEEP_DAYS: u64 = 30;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const TRASH: &str = ".trash";
const RECORD: &str = "deleted.json";
pub(crate) const SUFFIX: &str = ".deleted";
const PURGED: &str = "purged";
/// A due `.trash` entry is renamed to this prefix + its name (under the index lock) before it is deleted, so a
/// restore racing the purge either wins whole or finds nothing.
const PURGING: &str = ".purging-";
/// 2020-01-01: a time at or before it is a clock far in the past. A set-aside under such a clock is stamped with
/// exactly this time, which means "no time known": never due. The purge, run with the clock right, stamps such a
/// record (and renames such a `.trash` entry) with its own time, so a wrong clock can't make anything look 30 days
/// old.
pub const FLOOR_MS: u64 = 1_577_836_800_000;

/// One change to a `deleted.json` at a time, in every gallery, for the window and the engine alike.
// ponytail: one lock for the whole library; per-gallery locks if two galleries' writes ever wait on each other
static ASIDE: Mutex<()> = Mutex::new(());

/// Galleries whose files `move_many` moves at once: each waits mostly on the disk (its `deleted.json` write's
/// sync), and the disk takes many at once (2942 pictures in 500 galleries: 370 ms on 8 threads, 110 ms on 32).
const MOVERS: usize = 32;

fn aside_lock() -> std::sync::MutexGuard<'static, ()> {
    ASIDE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct AsidePicture {
    pub gallery: String,
    pub file: String,
    /// None: no record yet (the purge gives it one).
    pub at_ms: Option<u64>,
}

pub struct TrashedGallery {
    /// `<ms>-<name>`, the `.trash` entry.
    pub dir: String,
    /// The folder name it had.
    pub name: String,
    /// `gallery.json`'s title, else the name.
    pub title: String,
    pub count: usize,
    pub at_ms: u64,
}

/// Everything in the trash, newest first.
#[derive(Default)]
pub struct TrashList {
    pub galleries: Vec<TrashedGallery>,
    pub pictures: Vec<AsidePicture>,
}

impl TrashList {
    /// Everything listed, for Empty the Trash (only what the list shows: a hidden gallery's entries stay).
    #[must_use]
    pub fn pick_all(&self) -> TrashPick {
        TrashPick {
            galleries: self.galleries.iter().map(|g| g.dir.clone()).collect(),
            pictures: self
                .pictures
                .iter()
                .map(|p| (p.gallery.clone(), p.file.clone()))
                .collect(),
        }
    }
}

/// What Delete now removes (ADR 0029): Trash entries the owner chose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrashPick {
    /// `.trash` entries, `<ms>-<name>`.
    pub galleries: Vec<String>,
    /// Set-aside pictures as (gallery folder, picture file).
    pub pictures: Vec<(String, String)>,
}

impl TrashPick {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.galleries.is_empty() && self.pictures.is_empty()
    }
}

/// Which set-aside pictures of a gallery a sweep removes: the purge's, what is due; Delete now's, the files chosen.
enum Pick<'a> {
    Due,
    Files(&'a HashSet<&'a str>),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PurgeReport {
    /// `.deleted` files deleted.
    pub pictures: usize,
    /// `.trash` folders deleted.
    pub galleries: usize,
    /// `.deleted` files with no record that got one (deleted 30 days after that).
    pub recorded: usize,
    /// Symlinks and other things of the right name but the wrong kind, entries holding a link, removals that failed
    /// and (Delete now) pictures whose record won't open: left alone.
    pub skipped: usize,
}

/// Whether something set aside at `at_ms` is due for the purge at `now_ms` (30 days or more; a time in the future
/// or at or before `FLOOR_MS` is never due).
#[must_use]
pub fn due(now_ms: u64, at_ms: u64) -> bool {
    at_ms > FLOOR_MS && now_ms.checked_sub(at_ms).is_some_and(|age| age >= KEEP_DAYS * DAY_MS)
}

/// `<ms>-<name>` with 13-digit ms and a gallery name; None otherwise.
#[must_use]
pub fn parse_trash_dir(dir: &str) -> Option<(u64, &str)> {
    let (ms, name) = dir.split_once('-')?;
    if ms.len() != 13 || !ms.bytes().all(|b| b.is_ascii_digit()) || !gallery_name(name) {
        return None;
    }
    Some((ms.parse().ok()?, name))
}

/// A record's time: a positive number of ms (Mezzotint writes integers; a float is cut to one).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn record_ms(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|t| t.is_finite() && *t >= 1.0).map(|t| t as u64))
        .filter(|t| *t > 0)
}

/// A tombstone: a picture the purge deleted, `{ "purged": ms }` in place of its time. It keeps Repair from taking a
/// picture the owner set aside and let go for one lost on disk and fetching it again.
fn tombstone(at_ms: u64) -> Value {
    serde_json::json!({ PURGED: at_ms })
}

fn is_tombstone(v: &Value) -> bool {
    v.get(PURGED).is_some_and(|t| record_ms(t).is_some())
}

/// A folder's `deleted.json` (`{ file: ms }`, or a tombstone): missing or bad counts as `{}`, other entries are
/// dropped. A record that won't open (a wrong key, a folder in its place) is an error, so the caller leaves it.
fn read_record(dir: &Path, lib: &OpenLibrary) -> Result<Map<String, Value>, StoredError> {
    let rec = read_stored_json(&dir.join(RECORD), lib.key(), Value::Null)?;
    Ok(rec
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, t)| record_ms(t).is_some() || is_tombstone(t))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect())
}

/// The file names `gallery.json` records in a gallery folder; None when it won't open.
fn recorded_files(dir: &Path, lib: &OpenLibrary) -> Option<HashSet<String>> {
    let meta = read_stored_json(&dir.join("gallery.json"), lib.key(), Value::Null).ok()?;
    Some(
        meta.get("files")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|f| f.get("file").and_then(Value::as_str).map(String::from))
            .collect(),
    )
}

/// Best effort: a failed write doesn't undo a rename. A picture whose time didn't land counts
/// from when the purge next sees it, so nothing goes early.
fn write_record(dir: &Path, lib: &OpenLibrary, rec: &Map<String, Value>) {
    let json = serde_json::to_vec(rec).expect("JSON values always serialize");
    let _ = write_stored(&dir.join(RECORD), &json, lib.key());
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn check_names(gallery: &str, files: &[String]) -> Result<(), LibraryError> {
    match files.iter().find(|f| !picture_name(f)) {
        _ if !gallery_name(gallery) => Err(LibraryError::BadName(gallery.to_string())),
        Some(f) => Err(LibraryError::BadName(format!("{gallery}/{f}"))),
        None => Ok(()),
    }
}

/// The engine's single-picture path (a replaced or similar picture): renames it to `<file>.deleted` and notes when
/// in the folder's `deleted.json`. A file that isn't there is an error. A record that won't open is left alone.
pub fn set_aside_one(lib: &OpenLibrary, gallery: &str, file: &str) -> Result<(), LibraryError> {
    let path = lib.picture_path(gallery, file)?;
    let _guard = aside_lock();
    crate::fsio::rename(&path, &path.with_file_name(format!("{file}{SUFFIX}")))?;
    let dir = path.parent().expect("a picture is inside its gallery");
    if let Ok(mut rec) = read_record(dir, lib) {
        rec.insert(file.to_string(), now_ms().max(FLOOR_MS).into());
        write_record(dir, lib, &rec);
    }
    Ok(())
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn taken(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Renames without ever replacing what is at `to` (`AlreadyExists` when something is there): atomic where the system
/// has it, else a check then the rename (a filesystem without `RENAME_NOREPLACE`).
pub(crate) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;
        crate::fsio::before(crate::fsio::Op::Rename, from)?;
        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Err(e) if [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP].contains(&e) => {}
            r => return r.map_err(std::io::Error::from),
        }
    }
    if taken(to) {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    crate::fsio::rename(from, to)
}

/// What a batch of picture moves did. Every file was tried: one that failed doesn't stop the rest.
pub(crate) struct Batch {
    /// Renamed, in the order asked.
    pub moved: Vec<String>,
    /// Already as asked (a restore whose live copy is back), in the order asked.
    pub already: Vec<String>,
    /// The first rename that failed for a reason other than the file not being there, or the index sync after.
    pub error: Option<LibraryError>,
}

impl Batch {
    fn result(self, files: &[String]) -> Result<Vec<String>, LibraryError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let done: std::collections::HashSet<&String> = self.moved.iter().chain(&self.already).collect();
        Ok(files.iter().filter(|f| done.contains(f)).cloned().collect())
    }
}

impl OpenLibrary {
    /// Sets pictures aside; returns the files done (a file already gone is skipped). One `deleted.json` write.
    pub fn set_aside(&self, gallery: &str, files: &[String], now_ms: u64) -> Result<Vec<String>, LibraryError> {
        self.set_aside_moved(gallery, files, now_ms)?.result(files)
    }

    /// `set_aside`, saying what moved even when a file failed (so the window can undo what was done).
    pub(crate) fn set_aside_moved(&self, gallery: &str, files: &[String], now_ms: u64) -> Result<Batch, LibraryError> {
        Ok(self.move_many(&[(gallery, files.to_vec())], true, now_ms)?.remove(0))
    }

    /// Puts set-aside pictures back; returns the files done. A file whose live copy exists again counts as done and
    /// its `.deleted` copy keeps its record (purged on its own schedule). One `deleted.json` write.
    pub fn restore(&self, gallery: &str, files: &[String]) -> Result<Vec<String>, LibraryError> {
        self.restore_moved(gallery, files)?.result(files)
    }

    /// `restore`, saying which files moved and which were already back, even when a file failed.
    pub(crate) fn restore_moved(&self, gallery: &str, files: &[String]) -> Result<Batch, LibraryError> {
        Ok(self.move_many(&[(gallery, files.to_vec())], false, 0)?.remove(0))
    }

    /// Sets pictures aside (`aside`) or puts them back, in many galleries at once, a `Batch` each in the order given.
    /// Each gallery's renames and its one `deleted.json` write run on up to `MOVERS` threads, since each write
    /// waits for the disk and a disk takes several at once; then one index transaction for every gallery changed (a
    /// commit waits for the disk too). Setting aside every starred picture of a 50k library (about 2900, in all
    /// 500 galleries) took 3.7 s one gallery at a time, 0.36 s so (`bench_set_aside_starred`). An index error is
    /// the first changed gallery's.
    pub(crate) fn move_many(
        &self,
        galleries: &[(&str, Vec<String>)],
        aside: bool,
        now_ms: u64,
    ) -> Result<Vec<Batch>, LibraryError> {
        for (gallery, files) in galleries {
            check_names(gallery, files)?;
        }
        // each gallery's deleted.json is read and written by one thread: the same gallery twice would lose a write
        debug_assert!(
            galleries
                .iter()
                .map(|(g, _)| g)
                .collect::<std::collections::HashSet<_>>()
                .len()
                == galleries.len(),
            "move_many: a gallery listed twice"
        );
        self.paths().assert_available()?;
        // under the index lock, so a sync can't read a folder between its renames and its rows
        let mut index = self.index();
        let mut out = {
            let _guard = aside_lock();
            crate::par_map(galleries, MOVERS, |(gallery, files)| {
                let dir = self.paths().images_dir.join(gallery);
                if aside {
                    self.aside_files(&dir, files, now_ms)
                } else {
                    self.restore_files(&dir, files)
                }
            })
        };
        // the renames stand whatever the index says: reported with them, so the caller can still undo them
        let changed: Vec<usize> = (0..out.len()).filter(|&i| !out[i].moved.is_empty()).collect();
        let names: Vec<&str> = changed.iter().map(|&i| galleries[i].0).collect();
        match index.sync_galleries(self.paths(), self.key(), &names) {
            Ok(errors) => {
                for (&i, e) in changed.iter().zip(errors) {
                    if let Some(e) = e {
                        out[i].error.get_or_insert(e);
                    }
                }
            }
            Err(e) => {
                if let Some(&i) = changed.first() {
                    out[i].error.get_or_insert(e);
                }
            }
        }
        Ok(out)
    }

    /// One gallery's set-aside renames and its `deleted.json` write (under the caller's `aside_lock`).
    fn aside_files(&self, dir: &Path, files: &[String], now_ms: u64) -> Batch {
        let mut out = Batch {
            moved: Vec::new(),
            already: Vec::new(),
            error: None,
        };
        for file in files {
            match crate::fsio::rename(&dir.join(file), &dir.join(format!("{file}{SUFFIX}"))) {
                Ok(()) => out.moved.push(file.clone()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    out.error.get_or_insert(e.into());
                }
            }
        }
        if !out.moved.is_empty()
            && let Ok(mut rec) = read_record(dir, self)
        {
            for file in &out.moved {
                rec.insert(file.clone(), now_ms.max(FLOOR_MS).into());
            }
            write_record(dir, self, &rec);
        }
        out
    }

    /// One gallery's restore renames and its `deleted.json` write (under the caller's `aside_lock`).
    fn restore_files(&self, dir: &Path, files: &[String]) -> Batch {
        let mut out = Batch {
            moved: Vec::new(),
            already: Vec::new(),
            error: None,
        };
        for file in files {
            let live = dir.join(file);
            // never over a live copy: the check, then a rename that refuses to replace one landing meanwhile
            if taken(&live) {
                out.already.push(file.clone());
                continue;
            }
            match rename_new(&dir.join(format!("{file}{SUFFIX}")), &live) {
                Ok(()) => out.moved.push(file.clone()),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => out.already.push(file.clone()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    out.error.get_or_insert(e.into());
                }
            }
        }
        if !out.moved.is_empty()
            && let Ok(mut rec) = read_record(dir, self)
        {
            for file in &out.moved {
                rec.remove(file.as_str());
            }
            write_record(dir, self, &rec);
        }
        out
    }

    /// Moves a gallery to `.trash/<now_ms>-<name>` (ms bumped while taken); returns the entry.
    pub fn trash_gallery(&self, name: &str, now_ms: u64) -> Result<String, LibraryError> {
        if !gallery_name(name) {
            return Err(LibraryError::BadName(name.to_string()));
        }
        let lib = self.paths();
        lib.assert_available()?;
        let mut index = self.index();
        let from = lib.images_dir.join(name);
        if !is_real_dir(&from) {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("no gallery {name}")).into());
        }
        let trash = lib.images_dir.join(TRASH);
        lib.mkdir_in_library(&trash)?;
        let mut ms = now_ms.max(FLOOR_MS);
        // a rename onto an empty folder would replace it, so a taken name is never the target
        let dir = loop {
            let dir = format!("{ms:013}-{name}");
            if !taken(&trash.join(&dir)) {
                break dir;
            }
            ms += 1;
        };
        if parse_trash_dir(&dir).is_none() {
            // only past the year 2286: a name the purge and the list wouldn't read
            return Err(LibraryError::BadName(dir));
        }
        crate::fsio::rename(&from, &trash.join(&dir))?;
        // the move stands whatever the index says (a stale row goes with the next sync), so the caller can undo it
        let _ = index.forget_gallery(name);
        Ok(dir)
    }

    /// Moves a `.trash` entry back; returns the folder name it now has (`<name>`, else a free one: `<name>-2`…
    /// plain, a new random 10-character id with a key).
    pub fn restore_gallery(&self, dir: &str) -> Result<String, LibraryError> {
        let Some((_, name)) = parse_trash_dir(dir) else {
            return Err(LibraryError::BadName(dir.to_string()));
        };
        let lib = self.paths();
        lib.assert_available()?;
        let dir = self.trashed_again(dir, name).unwrap_or_else(|| dir.to_string());
        let from = lib.images_dir.join(TRASH).join(&dir);
        if !is_real_dir(&from) {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("no trashed gallery {dir}")).into());
        }
        let exists = |n: &str| taken(&lib.images_dir.join(n));
        let to = if !exists(name) {
            name.to_string()
        } else if self.key().is_some() {
            crate::download::store::new_gallery_id(self)
        } else {
            crate::ports::naming::free_name(name, None, exists)
        };
        // the marks reach the new name before the folder does, so no listing shows it unmarked (a move that fails
        // after leaves a mark on an unused name: it hides nothing that shows)
        let carried = if to == name {
            Marks::default()
        } else {
            self.carry_marks(name, &to)?
        };
        let mut index = self.index();
        rename_new(&from, &lib.images_dir.join(&to))?;
        // the move stands whatever the index says (the next sync reads it), so the caller can undo it
        let _ = index.sync_gallery(lib, self.key(), &to);
        drop(index);
        if carried.safe {
            self.drop_safe(name);
        }
        Ok(to)
    }

    /// The entry the gallery `name` of the gone entry `dir` is in now: an undo stack still names the entry it was
    /// trashed into first, but an undone restore and its redo moved it to a newer one (found by the model-based tests,
    /// M32). Only while no live gallery has the name, and only an entry newer than `dir`; None when `dir` is there.
    fn trashed_again(&self, dir: &str, name: &str) -> Option<String> {
        let images = &self.paths().images_dir;
        let trash = images.join(TRASH);
        if taken(&trash.join(dir)) || taken(&images.join(name)) {
            return None;
        }
        let (ms, _) = parse_trash_dir(dir)?;
        trash_entries(&trash)
            .into_iter()
            .filter(|(d, at, n)| n == name && *at >= ms && is_real_dir(&trash.join(d)))
            .max_by_key(|(_, at, _)| *at)
            .map(|(d, _, _)| d)
    }

    /// Whether the gallery `name` is set aside: no live folder of that name, and a `.trash` entry for it. A download
    /// of it must not recreate `images/<name>` while it waits there.
    #[must_use]
    pub fn gallery_in_trash(&self, name: &str) -> bool {
        let images = &self.paths().images_dir;
        gallery_name(name)
            && !taken(&images.join(name))
            && trash_entries(&images.join(TRASH)).iter().any(|(_, _, n)| n == name)
    }

    /// The pictures of `gallery` the purge deleted (their tombstones), so Repair never counts one as lost. None when
    /// the record won't open (the caller then counts nothing as lost).
    #[must_use]
    pub fn purged(&self, gallery: &str) -> Option<HashSet<String>> {
        if !gallery_name(gallery) {
            return None;
        }
        let rec = read_record(&self.paths().images_dir.join(gallery), self).ok()?;
        Some(
            rec.into_iter()
                .filter(|(_, v)| is_tombstone(v))
                .map(|(k, _)| k)
                .collect(),
        )
    }

    /// Everything set aside of the galleries shown (`shown`, by folder name): trashed galleries and `.deleted`
    /// pictures in the live galleries, each newest first (a picture with no record yet first).
    pub fn trash(&self) -> Result<TrashList, LibraryError> {
        let lib = self.paths();
        let shown = self.view();
        let in_sight = |name: &str| self.index().in_sight(shown, name);
        let mut galleries = Vec::new();
        for (dir, ms, name) in trash_entries(&lib.images_dir.join(TRASH)) {
            let path = lib.images_dir.join(TRASH).join(&dir);
            if !is_real_dir(&path) || !in_sight(&name)? {
                continue;
            }
            let meta = read_stored_json(&path.join("gallery.json"), self.key(), Value::Null).unwrap_or(Value::Null);
            let title = crate::gallery::shown_title(&meta, &name, self.key().is_some());
            let count = std::fs::read_dir(&path).map_or(0, |entries| {
                entries
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                    .filter(|e| e.file_name().to_str().is_some_and(picture_name))
                    .count()
            });
            galleries.push(TrashedGallery {
                dir,
                name,
                title,
                count,
                at_ms: ms,
            });
        }
        galleries.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.dir.cmp(&b.dir)));
        let mut pictures = Vec::new();
        for gallery in gallery_names(lib) {
            let dir = lib.images_dir.join(&gallery);
            let files = aside_files(&dir);
            if files.is_empty() || !in_sight(&gallery)? {
                continue;
            }
            let rec = read_record(&dir, self).unwrap_or_default();
            pictures.extend(files.into_iter().map(|(file, _)| AsidePicture {
                at_ms: rec.get(&file).and_then(record_ms),
                gallery: gallery.clone(),
                file,
            }));
        }
        pictures.sort_by(|a, b| {
            let newest = |p: &AsidePicture| p.at_ms.unwrap_or(u64::MAX);
            newest(b)
                .cmp(&newest(a))
                .then_with(|| a.gallery.cmp(&b.gallery))
                .then_with(|| a.file.cmp(&b.file))
        });
        Ok(TrashList { galleries, pictures })
    }

    /// Deletes what is due, records unrecorded `.deleted` files at `now_ms`, stops between galleries once `stop`.
    /// The colours and vectors of pictures gone for good go with them.
    pub fn purge(&self, now_ms: u64, stop: &AtomicBool) -> PurgeReport {
        let report = self.purge_with(now_ms, stop, || {});
        if report.pictures + report.galleries > 0 {
            // only a cache of what was looked at: a failure here leaves the rows to the next indexer run
            let _ = self.prune_looks();
        }
        self.sweep_thumbs(stop);
        report
    }

    /// The thumbnails of galleries in neither the library nor the Trash go: what a purge cut short, a merge or an
    /// older Mezzotint (which left a deleted gallery's) forgot. Only in the library's own thumbnails folder: in a
    /// custom one, which may be shared, a folder naming none of this library's galleries may be another's.
    fn sweep_thumbs(&self, stop: &AtomicBool) {
        let lib = self.paths();
        // an unplugged galleries folder has no galleries to see: nothing is an orphan
        if lib.thumbs_dir != lib.data_dir.join("thumbs")
            || lib.assert_available().is_err()
            || !is_real_dir(&lib.images_dir)
            || !is_real_dir(&lib.thumbs_dir)
        {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&lib.thumbs_dir) else {
            return;
        };
        for e in entries.flatten() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(name) = e.file_name().into_string()
                && gallery_name(&name)
            {
                self.forget_thumbs(&name);
            }
        }
    }

    /// A deleted gallery's thumbnails go, unless one of that name is in the library or the Trash. Best effort: they are
    /// a cache, and `sweep_thumbs` takes what is left.
    fn forget_thumbs(&self, name: &str) {
        if !self.gone_for_good(name) {
            return;
        }
        let dir = self.paths().thumbs_dir.join(name);
        // never through a link, and only thumbnails: a custom folder may hold other things
        if !is_real_dir(&dir) {
            return;
        }
        let Ok(files) = std::fs::read_dir(&dir) else {
            return;
        };
        for f in files.flatten() {
            if f.file_type().is_ok_and(|t| t.is_file()) && crate::convert::thumb_file(&f.file_name().to_string_lossy())
            {
                let _ = crate::fsio::remove_file(&f.path());
            }
        }
        let _ = crate::fsio::remove_dir(&dir);
    }

    /// No gallery `name` in the library or the Trash.
    fn gone_for_good(&self, name: &str) -> bool {
        let images = &self.paths().images_dir;
        !taken(&images.join(name)) && !trash_entries(&images.join(TRASH)).iter().any(|(_, _, n)| n == name)
    }

    /// `purge`, calling `between` after each gallery and after each due `.trash` entry is renamed, before it is
    /// deleted (a test's hook to stop it partway or race it).
    fn purge_with(&self, now_ms: u64, stop: &AtomicBool, mut between: impl FnMut()) -> PurgeReport {
        let lib = self.paths();
        let mut report = PurgeReport::default();
        let mut names = gallery_names(lib);
        names.sort();
        for gallery in names {
            if stop.load(Ordering::Relaxed) {
                return report;
            }
            self.sweep_gallery(&lib.images_dir.join(&gallery), &Pick::Due, now_ms, stop, &mut report);
            between();
        }
        let trash = lib.images_dir.join(TRASH);
        // what an earlier run renamed and didn't get to delete
        for dir in purging_entries(&trash) {
            if stop.load(Ordering::Relaxed) {
                return report;
            }
            if remove_counted(&trash.join(&dir), &mut report)
                && let Some((_, name)) = dir.strip_prefix(PURGING).and_then(parse_trash_dir)
            {
                self.forget_purged(name, stop);
            }
        }
        for (dir, ms, name) in trash_entries(&trash) {
            if stop.load(Ordering::Relaxed) {
                return report;
            }
            let path = trash.join(&dir);
            match std::fs::symlink_metadata(&path) {
                Ok(m) if m.is_dir() => {}
                Ok(_) => {
                    report.skipped += 1;
                    continue;
                }
                Err(_) => continue,
            }
            if ms <= FLOOR_MS && now_ms > FLOOR_MS {
                // set aside under a wrong clock: it starts counting now, under the lock a restore holds
                let _index = self.index();
                let stamped = trash.join(format!("{now_ms:013}-{name}"));
                if is_real_dir(&path) && rename_new(&path, &stamped).is_ok() {
                    report.recorded += 1;
                }
                continue;
            }
            if due(now_ms, ms) {
                self.remove_entry(&trash, &dir, &name, stop, &mut report, &mut between);
            }
        }
        report
    }

    /// Delete now (ADR 0029): removes the chosen Trash entries for good, at once, the purge's own way: a picture
    /// leaves its tombstone, a gallery is renamed out of a restore's reach before it goes, an entry holding a link is
    /// left whole, and every removal goes through `fsio`. Something no longer there (restored meanwhile) is passed
    /// over. Refused while the library is being converted.
    pub fn delete_now(&self, pick: &TrashPick, now_ms: u64) -> Result<PurgeReport, LibraryError> {
        if let Some(dir) = pick.galleries.iter().find(|d| parse_trash_dir(d).is_none()) {
            return Err(LibraryError::BadName(dir.clone()));
        }
        let mut chosen: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
        for (gallery, file) in &pick.pictures {
            check_names(gallery, std::slice::from_ref(file))?;
            chosen.entry(gallery).or_default().insert(file);
        }
        let lib = self.paths();
        lib.assert_available()?;
        crate::paths::refuse_converting(&lib.data_dir)?;
        let stop = AtomicBool::new(false);
        let mut report = PurgeReport::default();
        for (gallery, files) in &chosen {
            self.sweep_gallery(
                &lib.images_dir.join(gallery),
                &Pick::Files(files),
                now_ms,
                &stop,
                &mut report,
            );
        }
        let trash = lib.images_dir.join(TRASH);
        for dir in &pick.galleries {
            let (_, name) = parse_trash_dir(dir).expect("checked above");
            self.remove_entry(&trash, dir, name, &stop, &mut report, &mut || {});
        }
        if report.pictures + report.galleries > 0 {
            // only a cache of what was looked at: a failure here leaves the rows to the next indexer run
            let _ = self.prune_looks();
        }
        Ok(report)
    }

    /// Removes one `.trash` entry for good: renamed `.purging-<entry>` under the lock `restore_gallery` holds (a
    /// restore racing it either moved it back whole already or finds it gone), then removed file by file through
    /// `fsio`. An entry holding a link anywhere is left as it is, before anything changes. `between` runs after the
    /// rename (a test's hook).
    fn remove_entry(
        &self,
        trash: &Path,
        dir: &str,
        name: &str,
        stop: &AtomicBool,
        report: &mut PurgeReport,
        between: &mut impl FnMut(),
    ) {
        let path = trash.join(dir);
        let gone = trash.join(format!("{PURGING}{dir}"));
        let renamed = {
            let _index = self.index();
            if !is_real_dir(&path) {
                Err(std::io::ErrorKind::NotFound.into())
            } else if holds_link(&path) {
                Err(std::io::ErrorKind::InvalidInput.into())
            } else {
                rename_new(&path, &gone)
            }
        };
        match renamed {
            Ok(()) => {
                between();
                if remove_counted(&gone, report) {
                    self.forget_purged(name, stop);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => report.skipped += 1,
        }
    }

    /// A gallery purged for good: its labels, seen mark and thumbnails go with it, unless a gallery of that name is still in the
    /// library or the Trash (they are its own there) or a lock or quit came (a purge stopping writes nothing more).
    // ponytail: a stop between the delete and this leaves the name's entries on disk for good (they match nothing
    // until a new gallery takes the name); a sweep of names in neither place would catch them, if that ever shows.
    fn forget_purged(&self, name: &str, stop: &AtomicBool) {
        if stop.load(Ordering::Relaxed) || !self.gone_for_good(name) {
            return;
        }
        self.forget_gallery_marks(name);
        self.forget_thumbs(name);
    }

    /// One gallery's set-aside pictures: those `pick` takes are removed (with a tombstone while gallery.json records
    /// them), records without a file dropped, and (the purge) unrecorded files given a time.
    fn sweep_gallery(&self, dir: &Path, pick: &Pick, now_ms: u64, stop: &AtomicBool, report: &mut PurgeReport) {
        if !dir.join(RECORD).exists() && aside_files(dir).is_empty() {
            return;
        }
        let _guard = aside_lock();
        // listed under the lock, so a picture set aside meanwhile is in the list with its record
        let files = aside_files(dir);
        // a record that won't open is left alone, and so is everything it would time
        let Ok(mut rec) = read_record(dir, self) else {
            if let Pick::Files(chosen) = pick {
                report.skipped += chosen.len();
            }
            return;
        };
        // a record with no file (a purge stopped partway before its record was written, a file removed by hand)
        // would never be read again: dropped. A tombstone stays while gallery.json records its picture and no live
        // copy is back (both bound it: a gallery's tombstones never outnumber its recorded pictures); a gallery.json
        // that won't open keeps them all.
        let recorded = recorded_files(dir, self);
        let wanted = |file: &str| recorded.as_ref().is_none_or(|r| r.contains(file)) && !dir.join(file).exists();
        let names: HashSet<&str> = files.iter().map(|(f, _)| f.as_str()).collect();
        let before = rec.clone();
        rec.retain(|k, v| names.contains(k.as_str()) || (is_tombstone(v) && wanted(k)));
        let mut changed = rec != before;
        // pictures gone for good (no live copy back): their faces go too
        let mut gone = Vec::new();
        for (file, aside) in files {
            // a lock or a quit: what is done so far is written below
            if stop.load(Ordering::Relaxed) {
                break;
            }
            match std::fs::symlink_metadata(&aside) {
                Ok(m) if m.is_file() => {}
                Ok(_) => {
                    report.skipped += 1;
                    continue;
                }
                Err(_) => continue,
            }
            // a time at or before the floor is a clock that was wrong: no time known
            let at = rec.get(&file).and_then(record_ms).filter(|t| *t > FLOOR_MS);
            let go = match (pick, at) {
                (Pick::Files(chosen), _) => chosen.contains(file.as_str()),
                (Pick::Due, Some(at)) => due(now_ms, at),
                // the clock is still wrong: nothing to count from yet
                (Pick::Due, None) if now_ms <= FLOOR_MS => false,
                (Pick::Due, None) => {
                    // no time known: it starts counting now, never goes early
                    rec.insert(file, now_ms.into());
                    report.recorded += 1;
                    changed = true;
                    continue;
                }
            };
            if !go {
                continue;
            }
            match crate::fsio::remove_file(&aside) {
                Ok(()) => {
                    if !dir.join(&file).exists() {
                        gone.push(file.clone());
                    }
                    if wanted(&file) {
                        rec.insert(file, tombstone(now_ms));
                    } else {
                        rec.remove(&file);
                    }
                    report.pictures += 1;
                    changed = true;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    rec.remove(&file);
                    changed = true;
                }
                Err(_) => report.skipped += 1,
            }
        }
        if changed {
            write_record(dir, self, &rec);
        }
        if let Some(name) = dir.file_name().and_then(|n| n.to_str())
            && !gone.is_empty()
        {
            self.forget_face_pictures(name, &gone);
            for file in &gone {
                for size in [Size::Normal, Size::Double, Size::Lqip] {
                    let _ = crate::fsio::remove_file(&thumb_path(self.paths(), name, file, size));
                }
            }
        }
    }
}

/// A gallery folder's `<12 hex>.<ext>.deleted` entries as (picture file, path), any kind (the caller checks).
fn aside_files(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let file = name.strip_suffix(SUFFIX).filter(|f| picture_name(f))?;
            Some((file.to_string(), e.path()))
        })
        .collect()
}

/// Deletes a renamed `.trash/.purging-<entry>` folder through `fsio`: a gallery purged (true), or skipped when it
/// won't go (gone is fine; what is left goes on the next purge).
fn remove_counted(path: &Path, report: &mut PurgeReport) -> bool {
    if !taken(path) {
        return false;
    }
    if crate::start_over::remove_tree(path).is_ok() {
        report.galleries += 1;
        true
    } else {
        report.skipped += 1;
        false
    }
}

/// Whether a link is anywhere under `path`: Delete now and the purge leave such an entry whole.
fn holds_link(path: &Path) -> bool {
    let mut links = Vec::new();
    crate::start_over::measure(path, &mut links);
    !links.is_empty()
}

/// A `.trash` entry name a purge gave a due gallery before deleting it: `.purging-<ms>-<name>`.
pub(crate) fn purging_name(name: &str) -> bool {
    name.strip_prefix(PURGING).and_then(parse_trash_dir).is_some()
}

/// Deletes the `.trash/.purging-<entry>` folders a purge renamed and didn't get to delete (they were due already),
/// so a conversion never meets them. Never through a link: a `.trash` that is one is left alone.
pub(crate) fn finish_purging(images: &Path) -> std::io::Result<()> {
    let trash = images.join(TRASH);
    if !is_real_dir(&trash) {
        return Ok(());
    }
    for dir in purging_entries(&trash) {
        crate::start_over::remove_tree(&trash.join(dir))?;
    }
    Ok(())
}

/// `.trash/.purging-<entry>` folders (real folders, `<entry>` parsing), sorted.
fn purging_entries(trash: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(trash) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| purging_name(n))
        .collect();
    out.sort();
    out
}

/// The `.trash` entries whose names parse, as (entry, ms, name), sorted; any kind (the caller checks).
fn trash_entries(trash: &Path) -> Vec<(String, u64, String)> {
    let Ok(entries) = std::fs::read_dir(trash) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let dir = e.file_name().into_string().ok()?;
            let (ms, name) = parse_trash_dir(&dir)?;
            let name = name.to_string();
            Some((dir, ms, name))
        })
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{DAY_MS, FLOOR_MS, KEEP_DAYS, OpenLibrary, PurgeReport, due, parse_trash_dir};
    use crate::paths::LibraryError;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn due_table() {
        let now = 1_764_460_800_000;
        let hour = 60 * 60 * 1000;
        assert!(!due(now, now - (KEEP_DAYS * DAY_MS - hour)), "29 days 23 h");
        assert!(due(now, now - KEEP_DAYS * DAY_MS), "30 days");
        assert!(due(now, now - KEEP_DAYS * DAY_MS - 1));
        assert!(!due(now, now + 1), "a future time");
        assert!(!due(now, u64::MAX));
        assert!(!due(u64::MAX, 0), "before the floor: never");
        assert!(!due(now, FLOOR_MS - 1));
        assert!(
            !due(FLOOR_MS + KEEP_DAYS * DAY_MS, FLOOR_MS),
            "the floor is no time known"
        );
        assert!(due(FLOOR_MS + 1 + KEEP_DAYS * DAY_MS, FLOOR_MS + 1));
        assert!(!due(0, 0));
    }

    #[test]
    fn parse_trash_dir_table() {
        assert_eq!(parse_trash_dir("1764460800000-cats"), Some((1_764_460_800_000, "cats")));
        assert_eq!(
            parse_trash_dir("1764460800000-a-b-2"),
            Some((1_764_460_800_000, "a-b-2"))
        );
        for bad in [
            "176446080000-cats",
            "17644608000000-cats",
            "1764460800000cats",
            "1764460800000-",
            "1764460800000-..",
            "1764460800000-a/b",
            "1764460800000-Cats",
            "+764460800000-cats",
            "junk",
            "",
        ] {
            assert_eq!(parse_trash_dir(bad), None, "{bad}");
        }
    }

    #[test]
    fn purge_stops() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let now = 1_764_460_800_000;
        let old = now - KEEP_DAYS * DAY_MS;
        for g in ["a", "b", "c"] {
            let dir = data.join("images").join(g);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("aaaaaaaaaaaa.png.deleted"), b"x").unwrap();
            std::fs::write(dir.join("deleted.json"), format!("{{\"aaaaaaaaaaaa.png\":{old}}}")).unwrap();
        }
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        let stop = AtomicBool::new(false);
        let report = lib.purge_with(now, &stop, || stop.store(true, Ordering::Relaxed));
        assert_eq!(
            report,
            PurgeReport {
                pictures: 1,
                ..PurgeReport::default()
            }
        );
        let left = |g: &str| data.join("images").join(g).join("aaaaaaaaaaaa.png.deleted").exists();
        assert!(!left("a") && left("b") && left("c"));
        // set before it starts: nothing at all
        let report = lib.purge(now, &stop);
        assert_eq!(report, PurgeReport::default());
        assert!(left("b") && left("c"));
    }

    /// A restore racing the purge: before the purge reaches a due entry the restore wins whole and nothing is
    /// deleted; once the purge has renamed it, the restore finds it gone and the folder is deleted.
    #[test]
    fn purge_races_restore() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let now = 1_764_460_800_000;
        let old = now - KEEP_DAYS * DAY_MS;
        let trash = data.join("images/.trash");
        std::fs::create_dir_all(data.join("images/live")).unwrap();
        for g in ["early", "late"] {
            std::fs::create_dir_all(trash.join(format!("{old}-{g}"))).unwrap();
            std::fs::write(trash.join(format!("{old}-{g}/aaaaaaaaaaaa.png")), b"x").unwrap();
        }
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        let mut calls = 0;
        let mut results = Vec::new();
        let report = lib.purge_with(now, &AtomicBool::new(false), || {
            calls += 1;
            match calls {
                // after the one live gallery: the restore beats the purge to "early"
                1 => results.push(lib.restore_gallery(&format!("{old}-early"))),
                // "early" is gone, so the next call is "late", renamed and not yet deleted
                2 => results.push(lib.restore_gallery(&format!("{old}-late"))),
                _ => {}
            }
        });
        assert_eq!(report.galleries, 1, "{report:?}");
        assert_eq!(results[0].as_ref().unwrap(), "early");
        assert!(matches!(&results[1], Err(LibraryError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound));
        assert!(data.join("images/early/aaaaaaaaaaaa.png").is_file(), "restored whole");
        assert!(!data.join("images/late").exists());
        assert_eq!(
            std::fs::read_dir(&trash).unwrap().count(),
            0,
            "{:?}",
            std::fs::read_dir(&trash)
        );
    }

    /// Delete now racing a restore of the same entry (they share the purge's lock and rename): a restore first wins
    /// whole and Delete now passes the entry over; once Delete now has renamed it, the restore finds it gone.
    #[test]
    fn delete_now_races_restore() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let now = 1_764_460_800_000;
        let trash = data.join("images/.trash");
        for g in ["early", "late"] {
            std::fs::create_dir_all(trash.join(format!("{now}-{g}"))).unwrap();
            std::fs::write(trash.join(format!("{now}-{g}/aaaaaaaaaaaa.png")), b"x").unwrap();
        }
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        assert_eq!(lib.restore_gallery(&format!("{now}-early")).unwrap(), "early");
        let pick = super::TrashPick {
            galleries: vec![format!("{now}-early")],
            ..super::TrashPick::default()
        };
        assert_eq!(lib.delete_now(&pick, now).unwrap(), PurgeReport::default());
        assert!(data.join("images/early/aaaaaaaaaaaa.png").is_file(), "restored whole");

        let (stop, mut report, mut restored) = (AtomicBool::new(false), PurgeReport::default(), None);
        let late = format!("{now}-late");
        lib.remove_entry(&trash, &late, "late", &stop, &mut report, &mut || {
            restored = Some(lib.restore_gallery(&late));
        });
        assert!(matches!(restored, Some(Err(LibraryError::Io(e))) if e.kind() == std::io::ErrorKind::NotFound));
        assert_eq!(report.galleries, 1);
        assert!(!data.join("images/late").exists());
        assert_eq!(std::fs::read_dir(&trash).unwrap().count(), 0);
    }

    /// A `.purging-` folder a run left behind (a quit between the rename and the delete) goes next time; other
    /// dot-names don't.
    #[test]
    fn purge_finishes_leftovers() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let trash = data.join("images/.trash");
        std::fs::create_dir_all(trash.join(".purging-1700000000000-cats/sub")).unwrap();
        std::fs::create_dir_all(trash.join(".purging-junk")).unwrap();
        std::fs::create_dir_all(trash.join(".other-1700000000000-cats")).unwrap();
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        let report = lib.purge(1_764_460_800_000, &AtomicBool::new(false));
        assert_eq!(report.galleries, 1);
        assert!(!trash.join(".purging-1700000000000-cats").exists());
        assert!(trash.join(".purging-junk").is_dir() && trash.join(".other-1700000000000-cats").is_dir());
    }
}
