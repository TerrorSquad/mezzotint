//! One open library: located, its key checked and its index opened once, then shared (`Arc<OpenLibrary>`) by
//! whoever reads it, from any thread. The app and the CLI go through this; the free functions in `gallery` stay as
//! one-shot wrappers.

use crate::gallery::{GallerySummary, Picture, gallery_name, picture_name, write_star};
use crate::index::{Index, SyncReport};
use crate::key::{Key, KeyState, key_state};
use crate::paths::{Library, LibraryError, refuse_locked};
use crate::query::Query;
use crate::query_sql::{PictureScope, galleries_sql, pictures_sql};
use crate::shown::Shown;
use crate::stored::{read_stored, read_stored_json, write_stored};
use crate::thumbs::{Size, make_thumbnail};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// Installed plugins' components under `<data>/mezzotint/` (ADR 0023); their list is `plugins.json`.
pub const PLUGINS_DIR: &str = "plugins";

pub struct OpenLibrary {
    lib: Library,
    key: Option<Key>,
    state: KeyState,
    key_unused: bool,
    index: Mutex<Index>,
    /// Serialises read-modify-write of Mezzotint's own files (`prefs.json` has two writers).
    own_lock: Mutex<()>,
    /// What the window's listings show now (`shown.rs`); memory only.
    pub(crate) shown: Mutex<Shown>,
    /// The marks in `labels.json` couldn't be read into the index (`mirror_labels`): nothing shows but under a
    /// reveal, until they read again (ADR 0019: hiding fails closed).
    pub(crate) marks_unknown: std::sync::atomic::AtomicBool,
    /// Bumped by `set_shown` and every marks read: a listing that started before can tell it is stale.
    pub(crate) sight_generation: std::sync::atomic::AtomicU64,
    /// Where arrivals are published for rules (`rules::events`); none unless the window set one.
    pub(crate) rules_bus: Mutex<Option<std::sync::Arc<crate::rules::events::Bus>>>,
    /// The decoder plugins the window set (M25); none in the CLI. Memory only.
    decoders: std::sync::RwLock<Option<std::sync::Arc<dyn crate::decoders::Decoders>>>,
    /// `face-blur.json` as read, once per open (`looks::face_blur`); memory only.
    pub(crate) face_blur: Mutex<Option<crate::looks::face_blur::Held>>,
}

fn names(gallery: &str, file: &str) -> Result<(), LibraryError> {
    if gallery_name(gallery) && picture_name(file) {
        Ok(())
    } else {
        Err(LibraryError::BadName(format!("{gallery}/{file}")))
    }
}

/// Mezzotint's own files are flat, lower-case `.json` names: nothing can climb out of `<data>/mezzotint/`.
fn own_name(name: &str) -> Result<(), LibraryError> {
    match name.strip_suffix(".json") {
        Some(stem) if !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') => Ok(()),
        _ => Err(LibraryError::BadName(name.to_string())),
    }
}

fn gallery(name: &str) -> Result<(), LibraryError> {
    if gallery_name(name) {
        Ok(())
    } else {
        Err(LibraryError::BadName(name.to_string()))
    }
}

impl OpenLibrary {
    /// Reads `key-check` once: a sealed library with a missing or wrong key is `Locked` and nothing is opened or
    /// written. A key with a library that isn't encrypted is not used at all (`key_unused`): Mezzotint never starts
    /// encrypting a library, so nothing gets sealed into a plain one.
    pub fn open(
        data_dir: PathBuf,
        env: &impl Fn(&str) -> Option<String>,
        key: Option<Key>,
    ) -> Result<OpenLibrary, LibraryError> {
        if !data_dir.is_dir() {
            return Err(LibraryError::NotFound(data_dir));
        }
        // first: a half-converted library is never opened, and nothing (not even the plain index) is touched
        crate::paths::refuse_converting(&data_dir)?;
        // a Start over cut short is finished before the key is asked about: what it keeps (passphrase.json) may be
        // what opens the library
        crate::start_over::finish_interrupted(&data_dir)?;
        let state = key_state(&data_dir, key.as_ref());
        refuse_locked(&data_dir, state)?;
        let key_unused = state == KeyState::Off && key.is_some();
        let key = if key_unused { None } else { key };
        let lib = Library::locate_unlocked(data_dir, env)?;
        let index = Mutex::new(Index::open_unlocked(&lib, key.as_ref())?);
        crate::regroup::clear_staging_now(&lib.images_dir);
        let lib = OpenLibrary {
            lib,
            key,
            state,
            key_unused,
            index,
            own_lock: Mutex::new(()),
            shown: Mutex::new(Shown::default()),
            marks_unknown: std::sync::atomic::AtomicBool::new(false),
            sight_generation: std::sync::atomic::AtomicU64::new(0),
            rules_bus: Mutex::new(None),
            decoders: std::sync::RwLock::new(None),
            face_blur: Mutex::new(None),
        };
        // the label and seen tables are a cache: one that won't fill (an own file that won't open) is emptied, so no
        // stale label shows, and reading or changing that file reports the error itself; with the marks unknown
        // nothing lists (`marks_unknown`)
        let _ = lib.mirror_labels();
        if lib.mirror_seen().is_err() {
            lib.index().clear_seen().ok();
        }
        Ok(lib)
    }

    #[must_use]
    pub fn paths(&self) -> &Library {
        &self.lib
    }

    #[must_use]
    pub fn key_state(&self) -> KeyState {
        self.state
    }

    /// A key was given but the library isn't encrypted: it is used plain, and the user should be told.
    #[must_use]
    pub fn key_unused(&self) -> bool {
        self.key_unused
    }

    pub(crate) fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }

    /// Whether no one holds the index lock now, for a test.
    #[cfg(test)]
    pub(crate) fn index_free(&self) -> bool {
        self.index.try_lock().is_ok()
    }

    pub(crate) fn index(&self) -> MutexGuard<'_, Index> {
        // a panic while holding the lock leaves only a cache behind; the files stay the truth
        self.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every gallery in step with its files.
    // fields skipped: names and queries never reach a profile
    #[tracing::instrument(level = "debug", skip_all)]
    pub fn sync(&self) -> Result<SyncReport, LibraryError> {
        self.index().sync(&self.lib, self.key())
    }

    /// One gallery in step with its files.
    pub fn sync_gallery(&self, name: &str) -> Result<(), LibraryError> {
        gallery(name)?;
        self.index().sync_gallery(&self.lib, self.key(), name)
    }

    /// The galleries shown now (`shown`), as indexed (no sync), newest first.
    // fields skipped: names and queries never reach a profile
    #[tracing::instrument(level = "debug", skip_all)]
    pub fn galleries(&self) -> Result<Vec<GallerySummary>, LibraryError> {
        self.index().galleries(self.view())
    }

    /// Every gallery as indexed, out of sight or not: the engine's view (which addresses the library holds). Never
    /// for a list the window draws.
    pub fn every_gallery(&self) -> Result<Vec<GallerySummary>, LibraryError> {
        self.index().galleries(Shown {
            reveal: true,
            safe_only: false,
        })
    }

    /// A gallery's pictures as indexed (no sync), in gallery order, hidden ones left out. A gallery out of sight
    /// (`shown`) is `OutOfSight`, as one that isn't there, with no name or path in it.
    // fields skipped: names and queries never reach a profile
    #[tracing::instrument(level = "debug", skip_all)]
    pub fn pictures(&self, name: &str) -> Result<Vec<Picture>, LibraryError> {
        gallery(name)?;
        let index = self.index();
        if !index.in_sight(self.view(), name)? {
            return Err(LibraryError::OutOfSight);
        }
        let mut pictures = index.pictures(name)?;
        pictures.retain(|p| !p.hidden);
        Ok(pictures)
    }

    /// Every starred picture with its gallery: galleries newest first, each in gallery order, a file name once (from
    /// its newest gallery). Hidden ones are left out after that.
    pub fn starred(&self) -> Result<Vec<(String, Picture)>, LibraryError> {
        let mut seen = HashSet::new();
        let mut rows = self.index().starred(self.view())?;
        rows.retain(|(_, p)| seen.insert(p.file.clone()) && !p.hidden);
        Ok(rows)
    }

    /// The starred galleries shown now (`starred:yes` through the one evaluator), newest first: Starred's first row.
    pub fn starred_galleries(&self) -> Result<Vec<GallerySummary>, LibraryError> {
        let q = crate::query::parse("starred:yes").expect("a fixed query parses");
        // one lock for both reads, so a sync can't land between them
        let index = self.index();
        let view = self.view();
        let keep = index.galleries_where(view, &galleries_sql(&q, &jiff::ZonedDateTime::now()))?;
        let mut all = index.galleries(view)?;
        all.retain(|g| keep.contains(&g.name));
        Ok(all)
    }

    /// The pictures of a slideshow across galleries, with their galleries, hidden ones left out. `None` is every
    /// gallery newest first; `Some(names)` is those galleries in the order given, a name given twice played once.
    /// Each gallery plays in its own order. A name that isn't a gallery name is `BadName`; one that isn't indexed is
    /// left out: it may have gone (a download, the purge) since it was picked.
    pub fn play(&self, galleries: Option<&[String]>) -> Result<Vec<(String, Picture)>, LibraryError> {
        if let Some(names) = galleries {
            names.iter().try_for_each(|n| gallery(n))?;
        }
        // one lock for the whole list, so a sync can't land halfway through it
        let index = self.index();
        let known: Vec<String> = index.galleries(self.view())?.into_iter().map(|g| g.name).collect();
        let order: Vec<&String> = match galleries {
            None => known.iter().collect(),
            Some(names) => {
                let mut seen = HashSet::new();
                names.iter().filter(|n| known.contains(n) && seen.insert(*n)).collect()
            }
        };
        let mut out = Vec::new();
        for name in order {
            out.extend(
                index
                    .pictures(name)?
                    .into_iter()
                    .filter(|p| !p.hidden)
                    .map(|p| (name.clone(), p)),
            );
        }
        Ok(out)
    }

    /// Folder names of the galleries `q` matches (an empty query: all).
    // fields skipped: names and queries never reach a profile
    #[tracing::instrument(level = "debug", skip_all)]
    pub fn galleries_matching(&self, q: &Query, now: &jiff::ZonedDateTime) -> Result<HashSet<String>, LibraryError> {
        self.index().galleries_where(self.view(), &galleries_sql(q, now))
    }

    /// The pictures `q` matches in `scope` as (gallery, file), hidden ones left out, in the order `pictures` /
    /// `starred` / `play(None)` list them (Starred: a file once, from its newest gallery, as `starred` has it). Only
    /// the ids: the grids hold every picture's details already and keep those that match.
    // fields skipped: names and queries never reach a profile
    #[tracing::instrument(level = "debug", skip_all)]
    pub fn pictures_matching(
        &self,
        scope: &PictureScope,
        q: &Query,
        now: &jiff::ZonedDateTime,
    ) -> Result<Vec<(String, String)>, LibraryError> {
        if let PictureScope::Gallery(name) = scope {
            gallery(name)?;
        }
        let sql = pictures_sql(q, scope, now);
        let shown = self.view();
        let index = self.index();
        let rows = index.pictures_where(shown, &sql)?;
        if *scope != PictureScope::Starred {
            return Ok(rows);
        }
        // `starred`'s list, then the matches in it: which copy of a file shows is decided before the query
        let matching: HashSet<(String, String)> = rows.into_iter().collect();
        let mut seen = HashSet::new();
        Ok(index
            .starred(shown)?
            .into_iter()
            .filter(|(_, p)| seen.insert(p.file.clone()) && !p.hidden)
            .map(|(g, p)| (g, p.file))
            .filter(|id| matching.contains(id))
            .collect())
    }

    /// Every site of the galleries shown with their count, most galleries first (the filter bar's Site chip).
    pub fn sites(&self) -> Result<Vec<(String, usize)>, LibraryError> {
        self.index().sites(self.view())
    }

    /// A picture of another gallery than `except` downloaded from `src`, as indexed
    /// (sync first to see the latest), so an address saved elsewhere isn't downloaded twice.
    pub fn picture_from(&self, src: &str, except: &str) -> Result<Option<(String, String)>, LibraryError> {
        self.index().picture_from(src, except)
    }

    /// The first gallery (newest first) with a source that is the same gallery as `url` (`same_gallery`: one
    /// gallery at two addresses counts). Syncs first, so a gallery just written counts.
    pub fn gallery_with_source(&self, url: &str) -> Result<Option<String>, LibraryError> {
        self.sync()?;
        Ok(self
            .every_gallery()?
            .into_iter()
            .find(|g| g.sources.iter().any(|s| crate::ports::naming::same_gallery(s, url)))
            .map(|g| g.name))
    }

    /// Stars or unstars a picture (`starred.json`), and its index row, so `pictures()` shows it at
    /// once.
    pub fn set_starred(&self, gallery: &str, file: &str, on: bool) -> Result<(), LibraryError> {
        // under the lock, so a sync can't read the old starred.json between the write and the row update
        let mut index = self.index();
        write_star(&self.lib, self.key(), gallery, file, on)?;
        index.set_starred(gallery, file, on)
    }

    /// The thumbnail's WebP bytes, made and saved when needed. Doesn't touch the index. A picture only a decoder
    /// plugin reads gets one only while such a decoder is set; without it nothing is written, so turning the plugin
    /// on later makes one.
    pub fn thumbnail(&self, gallery: &str, file: &str, size: Size) -> Result<Vec<u8>, LibraryError> {
        let decoders = self.decoders();
        make_thumbnail(&self.lib, self.key(), decoders.as_deref(), gallery, file, size)
    }

    /// The thumbnail's WebP bytes when it was made already; never makes one (a gallery's covers taking turns show
    /// only what is there).
    pub fn existing_thumbnail(&self, gallery: &str, file: &str, size: Size) -> Result<Option<Vec<u8>>, LibraryError> {
        names(gallery, file)?;
        match read_stored(&crate::thumbs::thumb_path(&self.lib, gallery, file, size), self.key()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.not_found() => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Whether the thumbnail was made already (a look at the folder, nothing read).
    #[must_use]
    pub fn has_thumbnail(&self, gallery: &str, file: &str, size: Size) -> bool {
        names(gallery, file).is_ok() && crate::thumbs::thumb_path(&self.lib, gallery, file, size).is_file()
    }

    /// The cover the owner chose (`cover.json`) while that picture is still there; none when the gallery shows its
    /// first picture.
    pub fn pinned_cover(&self, name: &str) -> Result<Option<String>, LibraryError> {
        gallery(name)?;
        let dir = self.lib.images_dir.join(name);
        let pinned: serde_json::Value = read_stored_json(&dir.join("cover.json"), self.key(), serde_json::Value::Null)?;
        Ok(pinned
            .get("file")
            .and_then(serde_json::Value::as_str)
            .filter(|f| picture_name(f) && dir.join(f).is_file())
            .map(String::from))
    }

    /// A picture's first 64 KiB, plain (its headers: whether it animates); none when it can't be read.
    #[must_use]
    pub fn picture_head(&self, gallery: &str, file: &str) -> Option<Vec<u8>> {
        names(gallery, file).ok()?;
        crate::gallery::head_bytes(&self.lib.images_dir.join(gallery).join(file), self.key())
    }

    /// Sets (or with `None` drops) the decoder plugins the window offers (M25). The port must not hold this library.
    pub fn set_decoders(&self, decoders: Option<std::sync::Arc<dyn crate::decoders::Decoders>>) {
        *self.decoders.write().unwrap_or_else(std::sync::PoisonError::into_inner) = decoders;
    }

    /// The decoder plugins set now, if any.
    #[must_use]
    pub fn decoders(&self) -> Option<std::sync::Arc<dyn crate::decoders::Decoders>> {
        self.decoders
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The full-size picture, plain.
    pub fn picture_bytes(&self, gallery: &str, file: &str) -> Result<Vec<u8>, LibraryError> {
        Ok(read_stored(&self.picture_path(gallery, file)?, self.key())?)
    }

    /// Where the picture is on disk (sealed in an encrypted library).
    pub fn picture_path(&self, gallery: &str, file: &str) -> Result<PathBuf, LibraryError> {
        names(gallery, file)?;
        Ok(self.lib.images_dir.join(gallery).join(file))
    }

    /// Writes one of Mezzotint's own files in `<data>/mezzotint/` (sealed when a key is in use). The folder is made
    /// with `create_dir`, so a data folder that vanished is never recreated around it.
    pub fn save_own_json(&self, name: &str, value: &impl Serialize) -> Result<(), LibraryError> {
        let json = serde_json::to_vec(value).map_err(std::io::Error::other)?;
        self.save_own_bytes(name, &json)
    }

    /// `save_own_json` for bytes the caller made (and zeroizes after: `rebuild.json` holds a key).
    pub(crate) fn save_own_bytes(&self, name: &str, bytes: &[u8]) -> Result<(), LibraryError> {
        own_name(name)?;
        match std::fs::create_dir(&self.lib.own_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        Ok(write_stored(&self.lib.own_dir.join(name), bytes, self.key())?)
    }

    /// Changes one of Mezzotint's own files in place under one lock: reads it (missing, bad JSON or not an object is
    /// `{}`; a sealed file that won't open is an error), lets `f` change it, writes it back. Every writer of a shared
    /// file (`prefs.json`) goes through this and touches only its own keys.
    pub fn update_own_json(&self, name: &str, f: impl FnOnce(&mut serde_json::Value)) -> Result<(), LibraryError> {
        own_name(name)?;
        let _guard = self.own_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = self.lib.own_dir.join(name);
        let mut value = read_stored_json(&path, self.key(), serde_json::Value::Null)?;
        if !value.is_object() {
            value = serde_json::json!({});
        }
        f(&mut value);
        self.write_own(&path, &value)
    }

    /// As `update_own_json` for a file whose edits undo (labels, tag groups, smart folders): a file that isn't JSON
    /// or isn't `shaped` is an error and is never replaced (missing is `{}`), and a change that changes nothing
    /// writes nothing.
    pub fn update_own_json_strict(
        &self,
        name: &str,
        shaped: fn(&serde_json::Value) -> bool,
        f: impl FnOnce(&mut serde_json::Value),
    ) -> Result<(), LibraryError> {
        own_name(name)?;
        let _guard = self.own_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = self.lib.own_dir.join(name);
        let mut value = crate::organise::read_json(&path, self.key(), shaped)?.unwrap_or_else(|| serde_json::json!({}));
        let before = value.clone();
        f(&mut value);
        if value == before {
            return Ok(());
        }
        self.write_own(&path, &value)
    }

    /// One of Mezzotint's own files as `update_own_json_strict` reads it: `None` when missing, an error for one that
    /// won't open, isn't JSON or isn't `shaped`.
    pub fn read_own_json_strict(
        &self,
        name: &str,
        shaped: fn(&serde_json::Value) -> bool,
    ) -> Result<Option<serde_json::Value>, LibraryError> {
        own_name(name)?;
        crate::organise::read_json(&self.lib.own_dir.join(name), self.key(), shaped)
    }

    fn write_own(&self, path: &std::path::Path, value: &serde_json::Value) -> Result<(), LibraryError> {
        match std::fs::create_dir(&self.lib.own_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        let json = serde_json::to_vec(value).map_err(std::io::Error::other)?;
        Ok(write_stored(path, &json, self.key())?)
    }

    /// An installed plugin's component, `<data>/mezzotint/plugins/<id>.wasm` (ADR 0023), unsealed: `None` when
    /// missing, an error for one that won't open (never a default).
    pub fn read_plugin_file(&self, id: &str) -> Result<Option<Vec<u8>>, LibraryError> {
        match read_stored(&self.plugin_path(id)?, self.key()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.not_found() => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes a plugin's component atomically, sealed when a key is in use. The folders are made with `create_dir`
    /// (a vanished data folder is never recreated), and a `plugins` that is a symbolic link is refused.
    pub fn write_plugin_file(&self, id: &str, bytes: &[u8]) -> Result<(), LibraryError> {
        let path = self.plugin_path(id)?;
        for dir in [&self.lib.own_dir, &self.lib.own_dir.join(PLUGINS_DIR)] {
            match std::fs::create_dir(dir) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
                _ => {}
            }
        }
        Ok(write_stored(&path, bytes, self.key())?)
    }

    /// Removes a plugin's component (only that one name); `false` when it wasn't there.
    pub fn remove_plugin_file(&self, id: &str) -> Result<bool, LibraryError> {
        match std::fs::remove_file(self.plugin_path(id)?) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// `plugins/<id>.wasm` for a manifest's id (a-z, 0-9 and -, at most 40): nothing climbs out of the folder.
    fn plugin_path(&self, id: &str) -> Result<PathBuf, LibraryError> {
        let ok = (1..=40).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !ok {
            return Err(LibraryError::BadName(id.to_string()));
        }
        let dir = self.lib.own_dir.join(PLUGINS_DIR);
        if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(LibraryError::BadName(PLUGINS_DIR.to_string()));
        }
        Ok(dir.join(format!("{id}.wasm")))
    }

    /// Reads one of Mezzotint's own files: `fallback` when it is missing or isn't JSON, an error otherwise.
    pub fn read_own_json<T: DeserializeOwned>(&self, name: &str, fallback: T) -> Result<T, LibraryError> {
        own_name(name)?;
        Ok(read_stored_json(&self.lib.own_dir.join(name), self.key(), fallback)?)
    }
}
