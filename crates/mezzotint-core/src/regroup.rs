//! Merge and split (ADR 0014): pictures are hard-linked into the gallery they join (where a link can't be made, the
//! stored bytes are copied and read back), its files are written, and only then is the source gallery trashed (merge)
//! or the moved copies set aside (split). No file is removed on any path, so both undo; a half-done one leaves extra
//! pictures in the gallery they were joining, never fewer anywhere.

use crate::download::meta::meta_lock;
use crate::edits::{Applied, Edit};
use crate::gallery::picture_name;
use crate::key::Key;
use crate::library::OpenLibrary;
use crate::organise::{
    MAX_TAGS, clean_note, clean_tags, clean_title, read_json, read_note_raw, read_object, read_strings, strings,
    write_json,
};
use crate::paths::LibraryError;
use crate::stored::{write_stored, write_stored_new};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Merge's marks of some pictures in a gallery's files (`Edit::Traces`): their `gallery.json` records and the sources
/// the merge added, and their `starred.json`, `hidden.json`, `picture-tags.json` and `order.json` entries.
#[derive(Debug, Clone, PartialEq)]
pub struct Traces {
    pub files: Vec<String>,
    pub records: Vec<Value>,
    /// Sources the merge added (one per address): taken out again on undo, so a watch check of the gallery doesn't
    /// download the other gallery's pictures into it.
    pub sources: Vec<Value>,
    pub starred: Vec<String>,
    pub hidden: Vec<String>,
    pub picture_tags: Vec<(String, Vec<String>)>,
    /// Placed last in a custom order (only when the gallery has one).
    pub ordered: bool,
}

#[cfg(test)]
thread_local! {
    /// A drive without hard links, for a test.
    static FAIL_LINKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A copy that reads back wrong, for a test.
    static BAD_COPY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A merge write failing once its pictures joined, for a test.
    static FAIL_AFTER_LINKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A place stopping after its first picture, for a test.
    static FAIL_PLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Split's set-aside of the moved copies failing, for a test.
    static FAIL_SET_ASIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether every copy was made with the index lock free (None: no copy made).
    static COPIED_UNLOCKED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn hard_link(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if FAIL_LINKS.with(std::cell::Cell::get) {
        return Err(ErrorKind::CrossesDevices.into());
    }
    crate::fsio::hard_link(from, to)
}

fn bad_copy() -> bool {
    #[cfg(test)]
    return BAD_COPY.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

/// Pictures made ready to join a gallery, before any lock is taken: hard links (or copies of the stored bytes, read
/// back) in `images/.staging/<id>/`, the same drive as the gallery, so placing them is a rename. Whatever is still
/// staged when this drops is removed: only links and copies this made, never a picture's last copy.
struct Staged {
    dir: PathBuf,
    files: Vec<String>,
    /// Already in the gallery, or gone meanwhile.
    skipped: usize,
    /// One regroup at a time: each clears what a stopped one left staged (dropped after `dir` is removed).
    _one: std::sync::MutexGuard<'static, ()>,
}

/// Where a merge or split stages pictures inside the galleries folder; never a gallery, never backed up or converted.
pub const STAGING: &str = ".staging";

static REGROUP: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes `images/.staging` (links and copies a regroup that never finished left behind; a picture's last copy is
/// never there) when it is a real folder: never through a symlink, never anything else.
pub(crate) fn clear_staging(images: &Path) {
    let dir = images.join(STAGING);
    if real_dir(&dir) {
        drop(std::fs::remove_dir_all(&dir));
    }
}

/// `clear_staging` while no regroup of this process is staging: when the library opens.
pub(crate) fn clear_staging_now(images: &Path) {
    let _one = REGROUP.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_staging(images);
}

impl Drop for Staged {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.dir));
        // `images/.staging` itself too (still under `REGROUP`, so no other regroup is staging): a backup, Verify or a
        // key conversion never finds it
        if let Some(parent) = self.dir.parent() {
            drop(std::fs::remove_dir(parent));
        }
    }
}

/// Pictures an undo left where they are: the copies they would go back to are gone (purged from the Trash).
fn not_undone(n: usize) -> LibraryError {
    let text = if n == 1 {
        "1 picture stays where it is: its other copy is no longer in the Trash".to_string()
    } else {
        format!("{n} pictures stay where they are: their other copies are no longer in the Trash")
    };
    std::io::Error::other(text).into()
}

fn not_there(what: &str) -> LibraryError {
    std::io::Error::new(ErrorKind::NotFound, format!("no {what}")).into()
}

fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Whether two folder paths are one folder (the same name twice, or one reached through a link).
fn same_folder(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return (ma.dev(), ma.ino()) == (mb.dev(), mb.ino());
        }
    }
    a == b
}

/// `files` in the order of `order` (a gallery's order); any it doesn't list after, as they were.
fn in_order(order: Vec<String>, mut files: Vec<String>) -> Vec<String> {
    let place: HashMap<String, usize> = order.into_iter().enumerate().map(|(i, f)| (f, i)).collect();
    files.sort_by_key(|f| place.get(f).copied().unwrap_or(usize::MAX));
    files
}

/// The picture files of a gallery folder: real files only (a symlink is left where it is), by name.
fn pictures_in(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut files: Vec<String> = std::fs::read_dir(dir)?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| picture_name(n))
        .collect();
    files.sort();
    Ok(files)
}

/// Whether `a` and `b` are the same picture: one file under two names (a link, which then has at least two), or the
/// same bytes.
fn same_picture(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) else {
        return false;
    };
    if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (ma.dev(), ma.ino()) == (mb.dev(), mb.ino()) {
            // one name of one file (a folder reached twice): removing it would remove the last copy
            return ma.nlink() >= 2;
        }
    }
    matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y)
}

/// What a source gallery's pictures carry, read strictly before anything changes: a file that won't open or isn't
/// the shape expected stops the regroup with nothing written.
struct Source {
    meta: Map<String, Value>,
    stars: HashSet<String>,
    hidden: HashSet<String>,
    picture_tags: Map<String, Value>,
    tags: Vec<String>,
    note: String,
}

impl Source {
    fn read(dir: &Path, key: Option<&Key>) -> Result<Source, LibraryError> {
        Ok(Source {
            meta: read_object(&dir.join("gallery.json"), key)?,
            stars: read_strings(&dir.join("starred.json"), key)?.into_iter().collect(),
            hidden: read_strings(&dir.join("hidden.json"), key)?.into_iter().collect(),
            picture_tags: read_object(&dir.join("picture-tags.json"), key)?,
            tags: read_strings(&dir.join("tags.json"), key)?,
            note: read_note_raw(&dir.join("note.txt"), key)?,
        })
    }

    /// `gallery.json` `files` records of these pictures (the last record of a name wins, as when read).
    fn records(&self, files: &[String]) -> Vec<Value> {
        let mut by_name: HashMap<&str, &Value> = HashMap::new();
        for r in self.meta.get("files").and_then(Value::as_array).into_iter().flatten() {
            if let Some(f) = r.get("file").and_then(Value::as_str) {
                by_name.insert(f, r);
            }
        }
        files
            .iter()
            .filter_map(|f| by_name.get(f.as_str()).map(|r| (*r).clone()))
            .collect()
    }

    fn sources(&self) -> Vec<Value> {
        self.meta
            .get("sources")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    /// The marks `files` take with them into a gallery whose `gallery.json` is `meta`.
    fn traces(&self, files: &[String], meta: &Map<String, Value>, ordered: bool) -> Traces {
        let had = meta
            .get("sources")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let mut sources: Vec<Value> = Vec::new();
        for s in self.sources() {
            if !had.iter().chain(&sources).any(|h| same_source(h, &s)) {
                sources.push(s);
            }
        }
        Traces {
            files: files.to_vec(),
            records: self.records(files),
            sources,
            starred: files.iter().filter(|f| self.stars.contains(*f)).cloned().collect(),
            hidden: files.iter().filter(|f| self.hidden.contains(*f)).cloned().collect(),
            picture_tags: files
                .iter()
                .map(|f| (f.clone(), strings(self.picture_tags.get(f.as_str()))))
                .filter(|(_, t)| !t.is_empty())
                .collect(),
            ordered,
        }
    }
}

/// Two `sources` entries for the same address (the engine keeps one per address).
fn same_source(a: &Value, b: &Value) -> bool {
    match (a.get("url"), b.get("url")) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

/// A list file with `add` appended (what isn't there yet) or `files` taken out; written only when that changes it.
fn edit_list(
    path: &Path,
    key: Option<&Key>,
    add: bool,
    items: &[String],
    files: &HashSet<&str>,
) -> Result<(), LibraryError> {
    let Some(Value::Array(mut list)) = read_json(path, key, Value::is_array)? else {
        if add && !items.is_empty() {
            write_json(path, &items, key)?;
        }
        return Ok(());
    };
    let before = list.len();
    if add {
        let have: HashSet<String> = strings(Some(&Value::Array(list.clone()))).into_iter().collect();
        let mut seen = have;
        list.extend(
            items
                .iter()
                .filter(|f| seen.insert((*f).clone()))
                .map(|f| Value::from(f.as_str())),
        );
    } else {
        list.retain(|v| !v.as_str().is_some_and(|f| files.contains(f)));
    }
    if list.len() != before {
        write_json(path, &list, key)?;
    }
    Ok(())
}

/// Puts `t` into (or takes it out of) the gallery folder `dir`'s files: one write per file that changes. The caller
/// holds the index lock and, for `gallery.json`, the meta lock.
fn write_traces(dir: &Path, key: Option<&Key>, t: &Traces, add: bool) -> Result<(), LibraryError> {
    let files: HashSet<&str> = t.files.iter().map(String::as_str).collect();
    if !t.records.is_empty() || !t.sources.is_empty() || !add {
        let path = dir.join("gallery.json");
        let mut meta = read_object(&path, key)?;
        let old = meta.clone();
        if add {
            if let Value::Array(list) = meta.entry("files").or_insert_with(|| Value::Array(Vec::new())) {
                list.extend(t.records.iter().cloned());
            }
            if let Value::Array(list) = meta.entry("sources").or_insert_with(|| Value::Array(Vec::new())) {
                for s in &t.sources {
                    if !list.iter().any(|had| same_source(had, s)) {
                        list.push(s.clone());
                    }
                }
            }
        } else {
            if let Some(Value::Array(list)) = meta.get_mut("files") {
                list.retain(|r| !r.get("file").and_then(Value::as_str).is_some_and(|f| files.contains(f)));
            }
            if let Some(Value::Array(list)) = meta.get_mut("sources") {
                list.retain(|had| !t.sources.iter().any(|s| same_source(had, s)));
            }
        }
        if meta != old {
            write_meta(&path, &meta, key)?;
        }
    }
    // the stars a merge gave pictures `into` already held are taken out by name too
    let starred: HashSet<&str> = files
        .iter()
        .copied()
        .chain(t.starred.iter().map(String::as_str))
        .collect();
    edit_list(&dir.join("starred.json"), key, add, &t.starred, &starred)?;
    edit_list(&dir.join("hidden.json"), key, add, &t.hidden, &files)?;
    if t.ordered || !add {
        let path = dir.join("order.json");
        // a gallery with no custom order doesn't get one
        if path.exists() {
            edit_list(&path, key, add, &t.files, &files)?;
        }
    }
    let path = dir.join("picture-tags.json");
    if (add && !t.picture_tags.is_empty()) || (!add && path.exists()) {
        let mut map = read_object(&path, key)?;
        let old = map.clone();
        if add {
            for (f, tags) in &t.picture_tags {
                map.insert(f.clone(), tags.clone().into());
            }
        } else {
            map.retain(|f, _| !files.contains(f.as_str()));
        }
        if map != old {
            map.sort_keys();
            write_json(&path, &map, key)?;
        }
    }
    Ok(())
}

/// `gallery.json` in the engine's layout (`JSON.stringify(meta, null, 2)`).
fn write_meta(path: &Path, meta: &Map<String, Value>, key: Option<&Key>) -> Result<(), LibraryError> {
    let json = serde_json::to_string_pretty(meta).expect("JSON values always serialize");
    Ok(write_stored(path, json.as_bytes(), key)?)
}

fn empty_title() -> LibraryError {
    std::io::Error::new(ErrorKind::InvalidInput, "the title is empty").into()
}

fn applied(parts: Vec<Edit>, stopped: Option<LibraryError>) -> Applied {
    Applied {
        undo: Edit::Batch(parts.into_iter().filter(|p| !p.is_empty()).collect()),
        done: 1,
        skipped: 0,
        already: 0,
        stopped,
    }
}

impl OpenLibrary {
    /// A gallery's pictures (hidden ones too) in gallery order, from its files as they are now.
    fn gallery_order(&self, gallery: &str) -> Result<Vec<String>, LibraryError> {
        let mut index = self.index();
        index.sync_gallery(self.paths(), self.key(), gallery)?;
        Ok(index.pictures(gallery)?.into_iter().map(|p| p.file).collect())
    }

    /// Stages `files` of `from_dir` that `to_dir` doesn't have yet, holding no lock: a long copy (another drive, a
    /// drive without links) never keeps the library waiting. A copy that doesn't read back the same is removed (it
    /// is this one's own new file) and stops it with an error; nothing has joined the gallery then.
    fn stage(
        &self,
        from_dir: &Path,
        to_dir: Option<&Path>,
        files: &[String],
        now_ms: u64,
    ) -> Result<Staged, LibraryError> {
        self.paths().assert_available()?;
        let one = REGROUP.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_staging(&self.paths().images_dir);
        let parent = self.paths().images_dir.join(STAGING);
        match crate::fsio::create_dir(&parent) {
            // what is still there after `clear_staging` isn't a real folder: never staged through
            Err(e) if e.kind() != ErrorKind::AlreadyExists || !real_dir(&parent) => return Err(e.into()),
            _ => {}
        }
        let dir = parent.join(format!("{now_ms}-{:08x}", rand::random::<u32>()));
        crate::fsio::create_dir(&dir)?;
        let mut staged = Staged {
            dir,
            files: Vec::new(),
            skipped: 0,
            _one: one,
        };
        for f in files {
            let (src, dst) = (from_dir.join(f), staged.dir.join(f));
            if to_dir.is_some_and(|d| std::fs::symlink_metadata(d.join(f)).is_ok()) {
                staged.skipped += 1;
                continue;
            }
            match hard_link(&src, &dst) {
                Ok(()) => staged.files.push(f.clone()),
                Err(e) if e.kind() == ErrorKind::NotFound => staged.skipped += 1,
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::CrossesDevices | ErrorKind::Unsupported | ErrorKind::PermissionDenied
                    ) =>
                {
                    // the stored bytes as they are: sealed under the same key, never sealed again
                    let bytes = match crate::fsio::read(&src) {
                        Ok(b) => b,
                        Err(e) if e.kind() == ErrorKind::NotFound => {
                            staged.skipped += 1;
                            continue;
                        }
                        Err(e) => return Err(e.into()),
                    };
                    write_stored_new(&dst, &bytes, None)?;
                    #[cfg(test)]
                    COPIED_UNLOCKED.with(|c| c.set(Some(c.get().unwrap_or(true) && self.index_free())));
                    if bad_copy() || std::fs::read(&dst)? != bytes {
                        drop(std::fs::remove_file(&dst));
                        return Err(std::io::Error::new(
                            ErrorKind::InvalidData,
                            "a copied picture didn't read back the same",
                        )
                        .into());
                    }
                    staged.files.push(f.clone());
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(staged)
    }

    /// Moves staged pictures into `to_dir` (a rename on the same drive): a name already there is skipped. Under the
    /// index lock, so the gallery isn't read half-placed; the gallery isn't in use, so nothing else adds pictures.
    // ponytail: exists-then-rename, safe because Merge, Split, Link and Unlink are refused for galleries a download
    // writes to (`Edit::touches`) and a split's new folder is its own
    fn place_staged(staged: &mut Staged, to_dir: &Path) -> (Vec<String>, Option<LibraryError>) {
        let mut placed = Vec::new();
        for f in std::mem::take(&mut staged.files) {
            let dst = to_dir.join(&f);
            if std::fs::symlink_metadata(&dst).is_ok() {
                staged.skipped += 1;
                continue;
            }
            #[cfg(test)]
            if FAIL_PLACE.with(std::cell::Cell::get) && !placed.is_empty() {
                return (placed, Some(std::io::Error::other("a rename failed").into()));
            }
            if let Err(e) = crate::fsio::rename(&staged.dir.join(&f), &dst) {
                return (placed, Some(e.into()));
            }
            placed.push(f);
        }
        (placed, None)
    }

    /// `Edit::Merge`: every picture of `from` not in `into` linked there with its record, star, hidden flag and tags
    /// (and placed last in a custom order); `into` gains `from`'s sources, tags and note; then `from` is trashed.
    /// Once a picture has joined `into`, a later failure stops it there (`from` stays whole) with an undo for what
    /// was done.
    pub(crate) fn merge(&self, from: &str, into: &str, now_ms: u64) -> Result<Applied, LibraryError> {
        let images = &self.paths().images_dir;
        let (from_dir, into_dir) = (images.join(from), images.join(into));
        if !real_dir(&from_dir) || !real_dir(&into_dir) {
            return Err(not_there("gallery"));
        }
        let key = self.key();
        let src = Source::read(&from_dir, key)?;
        // in `from`'s own order, which is the order they take after `into`'s pictures
        let files = in_order(self.gallery_order(from)?, pictures_in(&from_dir)?);
        let mut staged = self.stage(&from_dir, Some(&into_dir), &files, now_ms)?;
        let mut undo = Vec::new();
        {
            // lock order: index, then gallery.json's
            let mut index = self.index();
            let _meta = meta_lock();
            // every file of `into` this writes, read (strictly) before a picture moves
            let meta = read_object(&into_dir.join("gallery.json"), key)?;
            let order = read_json(&into_dir.join("order.json"), key, Value::is_array)?;
            index.sync_gallery(self.paths(), key, into)?;
            let into_order: Vec<String> = index.pictures(into)?.into_iter().map(|p| p.file).collect();
            let tags_raw = read_json(&into_dir.join("tags.json"), key, Value::is_array)?;
            let old_note = read_note_raw(&into_dir.join("note.txt"), key)?;
            let into_stars = read_strings(&into_dir.join("starred.json"), key)?;
            read_strings(&into_dir.join("hidden.json"), key)?;
            read_object(&into_dir.join("picture-tags.json"), key)?;

            let (linked, err) = Self::place_staged(&mut staged, &into_dir);
            // a blurred gallery's faces go with its pictures, before they can be drawn
            self.carry_face_blur(from, into, &linked);
            if linked.is_empty()
                && let Some(e) = err
            {
                return Err(e);
            }
            // the pictures that joined go again on undo, and so do their marks
            // the order is written whole below (`into`'s, then these), not appended by the marks
            let mut traces = src.traces(&linked, &meta, false);
            // a picture both galleries hold stays `into`'s, but a star `from` gave it isn't lost with `from`: it joins
            // too (and its undo takes it out again)
            traces.starred.extend(
                files
                    .iter()
                    .filter(|f| !linked.contains(f) && into_dir.join(f.as_str()).is_file())
                    .filter(|f| src.stars.contains(*f) && !into_stars.contains(f))
                    .cloned(),
            );
            undo.push(Edit::Unlink {
                gallery: into.to_string(),
                twin: from.to_string(),
                files: linked.clone(),
            });
            // the marks only once they are being written: a stopped place wrote none, so its undo takes none out
            if err.is_none() {
                undo.push(Edit::Traces {
                    gallery: into.to_string(),
                    traces: Box::new(traces.clone()),
                    add: false,
                });
            }
            let wrote = match err {
                Some(e) => Err(e),
                None => self.merge_files(
                    into,
                    &into_dir,
                    &src,
                    &traces,
                    (order, into_order),
                    tags_raw,
                    old_note,
                    &mut undo,
                ),
            };
            drop(index.sync_gallery(self.paths(), key, into));
            if let Err(e) = wrote {
                // `from` stays whole; the undo takes out what joined `into`
                return Ok(applied(undo, Some(e)));
            }
        }
        // the collections `from` is in hold `into` too, just after it (`from` keeps its place there, for an undo)
        if let Err(e) = self.collections_follow(from, into, &mut undo) {
            return Ok(applied(undo, Some(e)));
        }
        // `into` is complete and written: only now does `from` move
        match self.trash_gallery(from, now_ms) {
            Ok(entry) => {
                undo.insert(0, Edit::RestoreGalleries(vec![entry]));
                Ok(applied(undo, None))
            }
            Err(e) => Ok(applied(undo, Some(e))),
        }
    }

    /// Merge's writes to `into` once its pictures are there: their marks, the whole order (`into`'s pictures as they
    /// were ordered, then the ones that joined in `from`'s order), then `from`'s tags and note (each undo part pushed
    /// once written).
    #[allow(clippy::too_many_arguments)]
    fn merge_files(
        &self,
        into: &str,
        into_dir: &Path,
        src: &Source,
        traces: &Traces,
        (order_raw, into_order): (Option<Value>, Vec<String>),
        tags_raw: Option<Value>,
        old_note: String,
        undo: &mut Vec<Edit>,
    ) -> Result<(), LibraryError> {
        let key = self.key();
        write_traces(into_dir, key, traces, true)?;
        #[cfg(test)]
        if FAIL_AFTER_LINKS.with(std::cell::Cell::get) {
            return Err(std::io::Error::other("a write failed").into());
        }
        if !traces.files.is_empty() {
            let mut seen: HashSet<&String> = into_order.iter().collect();
            let mut order: Vec<&String> = into_order.iter().collect();
            order.extend(traces.files.iter().filter(|f| seen.insert(*f)));
            write_json(&into_dir.join("order.json"), &order, key)?;
            // the file as it was (none as `[]`, which orders nothing either)
            let old = strings(order_raw.as_ref())
                .into_iter()
                .filter(|f| picture_name(f))
                .collect();
            // before the marks' undo (the last part), so undoing it sees the whole order and its redo puts it back
            let at = undo.len().saturating_sub(1);
            undo.insert(at, Edit::Order(into.to_string(), old));
        }
        let old_tags = strings(tags_raw.as_ref());
        let mut count = old_tags.len();
        let add: Vec<String> = clean_tags(src.tags.iter().map(String::as_str))
            .into_iter()
            .filter(|t| !old_tags.contains(t))
            .take_while(|_| {
                count += 1;
                count <= MAX_TAGS
            })
            .collect();
        if !add.is_empty() {
            let mut list = match tags_raw {
                Some(Value::Array(a)) => a,
                _ => Vec::new(),
            };
            list.extend(add.into_iter().map(Value::from));
            write_json(&into_dir.join("tags.json"), &list, key)?;
            undo.push(Edit::Tags(vec![(into.to_string(), old_tags)]));
        }
        let note = src.note.trim();
        if !note.is_empty() {
            let joined = if old_note.trim().is_empty() {
                note.to_string()
            } else {
                format!("{}\n\n{note}", old_note.trim_end())
            };
            write_stored(&into_dir.join("note.txt"), clean_note(&joined).0.as_bytes(), key)?;
            undo.push(Edit::Note(into.to_string(), old_note));
        }
        Ok(())
    }

    /// Merge: every plain collection holding `from` but not `into` gains `into` just after `from`; one write, its
    /// undo part pushed.
    fn collections_follow(&self, from: &str, into: &str, undo: &mut Vec<Edit>) -> Result<(), LibraryError> {
        let mut list = self.collections()?;
        let mut changed = false;
        for c in &mut list {
            if let Some(at) = c.galleries.iter().position(|g| g == from)
                && !c.galleries.iter().any(|g| g == into)
            {
                c.galleries.insert(at + 1, into.to_string());
                changed = true;
            }
        }
        if changed {
            undo.push(self.apply_collections(&list)?.undo);
        }
        Ok(())
    }

    /// `Edit::Traces`: `traces` put into (or taken out of) `gallery`'s files; its undo is the other way.
    pub(crate) fn apply_traces(&self, gallery: &str, traces: &Traces, add: bool) -> Result<Applied, LibraryError> {
        let dir = self.paths().images_dir.join(gallery);
        if !real_dir(&dir) {
            return Err(not_there("gallery"));
        }
        let mut index = self.index();
        let wrote = {
            let _meta = meta_lock();
            write_traces(&dir, self.key(), traces, add)
        };
        drop(index.sync_gallery(self.paths(), self.key(), gallery));
        wrote?;
        let undo = Edit::Traces {
            gallery: gallery.to_string(),
            traces: Box::new(traces.clone()),
            add: !add,
        };
        Ok(applied(vec![undo], None))
    }

    /// `Edit::Link`: `files` of `twin` linked (or copied) into `gallery`; its undo unlinks them.
    pub(crate) fn link(
        &self,
        gallery: &str,
        twin: &str,
        files: &[String],
        now_ms: u64,
    ) -> Result<Applied, LibraryError> {
        let images = &self.paths().images_dir;
        let (dir, twin_dir) = (images.join(gallery), images.join(twin));
        if !real_dir(&dir) || !real_dir(&twin_dir) {
            return Err(not_there("gallery"));
        }
        let mut staged = self.stage(&twin_dir, Some(&dir), files, now_ms)?;
        let mut index = self.index();
        let (linked, err) = Self::place_staged(&mut staged, &dir);
        self.carry_face_blur(twin, gallery, &linked);
        drop(index.sync_gallery(self.paths(), self.key(), gallery));
        if linked.is_empty()
            && let Some(e) = err
        {
            return Err(e);
        }
        let undo = Edit::Unlink {
            gallery: gallery.to_string(),
            twin: twin.to_string(),
            files: linked,
        };
        Ok(Applied {
            done: undo.len(),
            skipped: files.len() - undo.len(),
            undo,
            already: 0,
            stopped: err,
        })
    }

    /// `Edit::Unlink`: `gallery`'s copy of each file removed when `twin` holds the same picture (so no picture's last
    /// copy ever goes). A picture `twin` doesn't hold (its copy there was purged meanwhile) stays where it is and stops
    /// the batch, so a split's undo never trashes the gallery holding it. Its undo links back what was removed.
    pub(crate) fn unlink(&self, gallery: &str, twin: &str, files: &[String]) -> Result<Applied, LibraryError> {
        let images = &self.paths().images_dir;
        let (dir, twin_dir) = (images.join(gallery), images.join(twin));
        self.paths().assert_available()?;
        if !real_dir(&dir) || !real_dir(&twin_dir) {
            return Err(not_there("gallery"));
        }
        if same_folder(&dir, &twin_dir) {
            return Err(LibraryError::BadName("gallery".into()));
        }
        let mut removed = Vec::new();
        let mut kept = 0;
        let mut stopped = None;
        {
            let mut index = self.index();
            for f in files {
                let path = dir.join(f);
                if std::fs::symlink_metadata(&path).is_err() {
                    continue;
                }
                if !same_picture(&path, &twin_dir.join(f)) {
                    kept += 1;
                    continue;
                }
                match std::fs::remove_file(&path) {
                    Ok(()) => removed.push(f.clone()),
                    Err(e) => {
                        stopped = Some(e.into());
                        break;
                    }
                }
            }
            drop(index.sync_gallery(self.paths(), self.key(), gallery));
        }
        if stopped.is_none() && kept > 0 {
            stopped = Some(not_undone(kept));
        }
        let done = removed.len();
        let undo = Edit::Batch(
            [Edit::Link {
                gallery: gallery.to_string(),
                twin: twin.to_string(),
                files: removed,
            }]
            .into_iter()
            .filter(|e| !e.is_empty())
            .collect(),
        );
        if done == 0
            && let Some(e) = stopped
        {
            return Err(e);
        }
        Ok(Applied {
            undo,
            done,
            skipped: files.len() - done,
            already: 0,
            stopped,
        })
    }

    /// `Edit::Split`: a new gallery titled `title` (a fresh id with a key, else a free slug) with `from`'s sources and
    /// the records of the files that went, the files linked with their stars, hidden flags and tags; then their copies
    /// in `from` are set aside.
    pub(crate) fn split(
        &self,
        from: &str,
        files: &[String],
        title: &str,
        now_ms: u64,
    ) -> Result<Applied, LibraryError> {
        let images = &self.paths().images_dir;
        let from_dir = images.join(from);
        if !real_dir(&from_dir) {
            return Err(not_there("gallery"));
        }
        let title = clean_title(title);
        if title.is_empty() {
            return Err(empty_title());
        }
        let mut seen = HashSet::new();
        let files: Vec<String> = files.iter().filter(|f| seen.insert(*f)).cloned().collect();
        if files
            .iter()
            .any(|f| !std::fs::symlink_metadata(from_dir.join(f)).is_ok_and(|m| m.is_file()))
        {
            return Err(LibraryError::BadName("picture".into()));
        }
        let key = self.key();
        let src = Source::read(&from_dir, key)?;
        // staged before the new folder exists, so nothing is in its way
        let mut staged = self.stage(&from_dir, None, &files, now_ms)?;
        let (name, linked, err) = {
            let mut index = self.index();
            // the name is chosen and the folder made under the lock, so two splits can't pick the same one
            let exists = |n: &str| images.join(n).exists();
            let name = if key.is_some() {
                crate::download::store::new_gallery_id(self)
            } else {
                let base = crate::ports::scraper::slug(&title);
                let base = if crate::gallery::gallery_name(&base) {
                    base
                } else {
                    from.to_string()
                };
                crate::ports::naming::free_name(&base, None, exists)
            };
            if !crate::gallery::gallery_name(&name) {
                return Err(LibraryError::BadName("gallery".into()));
            }
            let new_dir = images.join(&name);
            self.paths().assert_available()?;
            // never an existing folder, never the library folder made again
            crate::fsio::create_dir(&new_dir)?;
            let (linked, mut err) = Self::place_staged(&mut staged, &new_dir);
            self.carry_face_blur(from, &name, &linked);
            if err.is_none() {
                let mut meta = Map::new();
                meta.insert("title".into(), title.into());
                meta.insert("sources".into(), src.sources().into());
                meta.insert("files".into(), src.records(&linked).into());
                let marks = Traces {
                    records: Vec::new(),
                    sources: Vec::new(),
                    ..src.traces(&linked, &Map::new(), false)
                };
                let wrote = {
                    let _meta = meta_lock();
                    write_meta(&new_dir.join("gallery.json"), &meta, key)
                };
                err = wrote.and_then(|()| write_traces(&new_dir, key, &marks, true)).err();
            }
            drop(index.sync_gallery(self.paths(), key, &name));
            (name, linked, err)
        };
        // the new gallery's copies go only where `from` holds the same picture again (a purged leftover keeps its
        // picture here, and the gallery then stays); the empty gallery goes to the Trash
        let made = vec![
            Edit::Unlink {
                gallery: name.clone(),
                twin: from.to_string(),
                files: linked.clone(),
            },
            Edit::TrashGalleries(vec![name.clone()]),
        ];
        if err.is_some() {
            // the new gallery is there (undo trashes it); `from` keeps every picture
            return Ok(applied(made, err));
        }
        // the new gallery is complete: only now are the copies in `from` set aside
        #[cfg(test)]
        if FAIL_SET_ASIDE.with(std::cell::Cell::get) {
            return Ok(applied(made, Some(std::io::Error::other("a move failed").into())));
        }
        let moved = match self.set_aside_moved(from, &linked, now_ms) {
            Ok(m) => m,
            Err(e) => return Ok(applied(made, Some(e))),
        };
        let mut undo = vec![Edit::Restore(pairs(from, &moved.moved))];
        undo.extend(made);
        Ok(applied(undo, moved.error))
    }
}

fn pairs(gallery: &str, files: &[String]) -> Vec<(String, String)> {
    files.iter().map(|f| (gallery.to_string(), f.clone())).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{BAD_COPY, COPIED_UNLOCKED, FAIL_AFTER_LINKS, FAIL_LINKS, FAIL_PLACE, FAIL_SET_ASIDE};
    use crate::edits::Edit;
    use crate::library::OpenLibrary;
    use std::path::{Path, PathBuf};

    const NOW: u64 = 1_800_000_000_000;

    /// `a` with two pictures (one starred, from a source), `b` with one.
    fn two(d: &Path) -> (PathBuf, OpenLibrary) {
        let data = d.join("data");
        for (g, files) in [
            ("a", &["aaaaaaaaaaaa.png", "cccccccccccc.png"][..]),
            ("b", &["bbbbbbbbbbbb.png"][..]),
        ] {
            let dir = data.join("images").join(g);
            std::fs::create_dir_all(&dir).unwrap();
            for f in files {
                std::fs::write(dir.join(f), format!("picture {g} {f}")).unwrap();
            }
        }
        let meta = serde_json::json!({"sources": [{"url": "https://example.org/a"}],
            "files": [{"file": "aaaaaaaaaaaa.png", "src": "https://example.org/1.png"}]});
        std::fs::write(data.join("images/a/gallery.json"), meta.to_string()).unwrap();
        std::fs::write(data.join("images/a/starred.json"), r#"["aaaaaaaaaaaa.png"]"#).unwrap();
        std::fs::write(data.join("images/b/gallery.json"), r#"{"title": "B", "sources": []}"#).unwrap();
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        lib.sync().unwrap();
        (data, lib)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).map_or_else(
            |_| Vec::new(),
            |r| r.flatten().map(|e| e.file_name().into_string().unwrap()).collect(),
        );
        v.sort();
        v
    }

    fn merge() -> Edit {
        Edit::Merge {
            from: "a".into(),
            into: "b".into(),
        }
    }

    #[test]
    fn link_fallback_copies() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        FAIL_LINKS.with(|f| f.set(true));
        COPIED_UNLOCKED.with(|c| c.set(None));
        let a = lib.apply(&merge(), NOW).unwrap();
        FAIL_LINKS.with(|f| f.set(false));
        assert!(a.stopped.is_none());
        assert_eq!(
            COPIED_UNLOCKED.with(std::cell::Cell::get),
            Some(true),
            "copied with the index lock free"
        );
        let copied = data.join("images/b/aaaaaaaaaaaa.png");
        assert_eq!(
            lib.picture_bytes("b", "aaaaaaaaaaaa.png").unwrap(),
            b"picture a aaaaaaaaaaaa.png"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(std::fs::metadata(&copied).unwrap().nlink(), 1, "a copy, not a link");
        }
        assert!(!data.join("images/a").exists(), "a went to the trash");
        assert_eq!(
            names(&data.join("images/.staging")),
            Vec::<String>::new(),
            "nothing left staged"
        );
    }

    #[test]
    fn bad_copy_removed() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        let b_before = names(&data.join("images/b"));
        FAIL_LINKS.with(|f| f.set(true));
        BAD_COPY.with(|f| f.set(true));
        let got = lib.apply(&merge(), NOW);
        FAIL_LINKS.with(|f| f.set(false));
        BAD_COPY.with(|f| f.set(false));
        let err = got.expect_err("the merge reports it");
        assert!(err.to_string().contains("didn't read back"), "{err}");
        assert_eq!(names(&data.join("images/b")), b_before, "nothing joined b");
        assert_eq!(names(&data.join("images/a")).len(), 4, "a whole");
        assert_eq!(
            names(&data.join("images/.staging")),
            Vec::<String>::new(),
            "the bad copy removed"
        );
    }

    #[test]
    fn merge_stops_after_links() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        let b_dir = data.join("images/b");
        let (b_before, meta_before) = (
            names(&b_dir),
            std::fs::read_to_string(b_dir.join("gallery.json")).unwrap(),
        );
        FAIL_AFTER_LINKS.with(|f| f.set(true));
        let a = lib.apply(&merge(), NOW).unwrap();
        FAIL_AFTER_LINKS.with(|f| f.set(false));
        assert!(a.stopped.is_some(), "stopped, not an error: pictures joined b");
        assert!(data.join("images/a/aaaaaaaaaaaa.png").is_file(), "a stays whole");
        assert!(b_dir.join("aaaaaaaaaaaa.png").is_file());
        lib.apply(&a.undo, NOW).unwrap();
        // starred.json stays, emptied: nothing is ever deleted but the links the merge made
        let mut want = b_before.clone();
        want.push("starred.json".into());
        assert_eq!(names(&b_dir), want, "the extra links gone, nothing set aside in b");
        assert_eq!(std::fs::read_to_string(b_dir.join("starred.json")).unwrap(), "[]");
        let meta: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(b_dir.join("gallery.json")).unwrap()).unwrap();
        let was: serde_json::Value = serde_json::from_str(&meta_before).unwrap();
        assert_eq!(meta["sources"], was["sources"], "a's source taken out again");
        assert_eq!(
            meta["files"].as_array().map_or(0, Vec::len),
            0,
            "a's records taken out again"
        );
        assert_eq!(names(&data.join("images/a")).len(), 4);
    }

    #[test]
    fn unlink_keeps_a_picture_its_twin_lacks() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        std::fs::write(data.join("images/b/aaaaaaaaaaaa.png"), b"another picture").unwrap();
        let e = Edit::Unlink {
            gallery: "b".into(),
            twin: "a".into(),
            files: vec!["aaaaaaaaaaaa.png".into()],
        };
        assert!(lib.apply(&e, NOW).is_err(), "nothing done, and said so");
        assert!(
            data.join("images/b/aaaaaaaaaaaa.png").is_file(),
            "not the same: kept where it is, never removed or set aside"
        );
        assert!(!data.join("images/b/aaaaaaaaaaaa.png.deleted").exists());
    }

    #[test]
    fn staging_cleared_on_open_and_on_merge() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        let left = data.join("images/.staging/1-deadbeef");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("aaaaaaaaaaaa.png"), b"left behind").unwrap();
        drop(lib);
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        assert!(!data.join("images/.staging").exists(), "cleared when the library opens");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("aaaaaaaaaaaa.png"), b"left behind").unwrap();
        let a = lib.apply(&merge(), NOW).unwrap();
        assert!(a.stopped.is_none());
        assert_eq!(
            names(&data.join("images/.staging")),
            Vec::<String>::new(),
            "cleared by the merge"
        );
    }

    #[cfg(unix)]
    #[test]
    fn staging_never_through_a_symlink() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        let outside = d.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.txt"), b"mine").unwrap();
        drop(lib);
        std::os::unix::fs::symlink(&outside, data.join("images/.staging")).unwrap();
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        assert!(outside.join("keep.txt").is_file(), "open never clears through a link");
        assert!(lib.apply(&merge(), NOW).is_err(), "nothing staged through a link");
        assert_eq!(names(&outside), vec!["keep.txt".to_string()]);
        assert_eq!(names(&data.join("images/a")).len(), 4, "a whole");
    }

    #[test]
    fn unlink_needs_two_real_folders() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        let unlink = |g: &str, t: &str| Edit::Unlink {
            gallery: g.into(),
            twin: t.into(),
            files: vec!["aaaaaaaaaaaa.png".into()],
        };
        assert!(lib.apply(&unlink("a", "a"), NOW).is_err(), "one folder twice");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(data.join("images/a"), data.join("images/c")).unwrap();
            assert!(
                lib.apply(&unlink("a", "c"), NOW).is_err(),
                "a folder reached through a link"
            );
            assert!(lib.apply(&unlink("c", "a"), NOW).is_err());
        }
        assert!(data.join("images/a/aaaaaaaaaaaa.png").is_file(), "the last copy stays");
        assert!(!data.join("images/a/aaaaaaaaaaaa.png.deleted").exists());
    }

    #[test]
    fn link_and_unlink_refused_in_use() {
        let d = tempfile::tempdir().unwrap();
        let (_data, lib) = two(d.path());
        let busy: std::collections::HashSet<String> = ["b".to_string()].into();
        let files = vec!["aaaaaaaaaaaa.png".to_string()];
        for e in [
            Edit::Link {
                gallery: "b".into(),
                twin: "a".into(),
                files: files.clone(),
            },
            Edit::Unlink {
                gallery: "b".into(),
                twin: "a".into(),
                files: files.clone(),
            },
        ] {
            let err = lib.apply_in(&e, NOW, &busy).expect_err("refused");
            assert!(err.to_string().contains("download"), "{err}");
        }
    }

    #[test]
    fn stopped_place_undo_has_no_traces() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        FAIL_PLACE.with(|f| f.set(true));
        let a = lib.apply(&merge(), NOW).unwrap();
        FAIL_PLACE.with(|f| f.set(false));
        assert!(a.stopped.is_some());
        let Edit::Batch(parts) = &a.undo else {
            panic!("{:?}", a.undo)
        };
        assert!(
            parts.iter().all(|p| matches!(p, Edit::Unlink { .. })),
            "no marks were written, so none are taken out: {parts:?}"
        );
        lib.apply(&a.undo, NOW).unwrap();
        assert_eq!(names(&data.join("images/b")), vec!["bbbbbbbbbbbb.png", "gallery.json"]);
        assert_eq!(names(&data.join("images/a")).len(), 4, "a whole");
    }

    #[test]
    fn split_set_aside_failure_keeps_from_whole() {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = two(d.path());
        let split = Edit::Split {
            from: "a".into(),
            files: vec!["aaaaaaaaaaaa.png".into()],
            title: "New".into(),
        };
        FAIL_SET_ASIDE.with(|f| f.set(true));
        let a = lib.apply(&split, NOW).unwrap();
        FAIL_SET_ASIDE.with(|f| f.set(false));
        assert!(a.stopped.is_some(), "reported");
        assert!(
            data.join("images/a/aaaaaaaaaaaa.png").is_file(),
            "a keeps every picture"
        );
        assert!(
            data.join("images/new/aaaaaaaaaaaa.png").is_file(),
            "the new gallery is whole"
        );
        lib.apply(&a.undo, NOW).unwrap();
        assert!(!data.join("images/new").exists(), "undo trashes the new gallery");
        assert!(data.join("images/a/aaaaaaaaaaaa.png").is_file());
    }
}
