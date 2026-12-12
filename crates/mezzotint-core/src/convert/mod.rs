//! Encrypting a plain library and changing an encrypted library's key: one engine, gallery by gallery, with a
//! journal (`<data>/mezzotint/convert.json`) that makes every step resumable after a crash or a stop (ADR 0016).
//!
//! `begin` checks, writes `key-check-next` (sealed with the new key) and the journal, and drops the index: from then
//! on `OpenLibrary::open` refuses (`LibraryError::Converting`). `resume` converts each gallery into
//! `images/.converting/` and swaps it in (`gallery.rs`), then Mezzotint's own files (`own.rs`), then commits:
//! `key-check-next` replaces `key-check`. The journal stays until the window has put the new key in the old one's
//! places and calls `finish_commit`, so a crash in between comes back to the Converting screen, which finds the new key
//! (`next_key_fits` takes `key-check` once `key-check-next` is gone) and puts it in its places again.
//! A gallery's originals are removed only after its converted copy was read back, moved into place and recorded.

mod gallery;
pub mod journal;
pub(crate) mod own;

pub use own::FOLDER_REFS;

use crate::key::{Key, KeyState, key_state};
use crate::paths::{Library, OWN_DIR};
use crate::sealed::{SealedError, is_sealed, unseal};
use crate::stored::{StoredError, write_stored};
use journal::{Journal, Own};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The sealed check of the new key, beside `key-check` until the commit renames it over.
pub const KEY_CHECK_NEXT: &str = "key-check-next";
/// Where a gallery is built, and its original kept until recorded, inside the galleries folder.
pub const CONVERTING: &str = ".converting";
/// Free space wanted beyond the largest gallery's size (plus a tenth of it).
const SPARE_BYTES: u64 = 100_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A plain library sealed with a new key.
    Encrypt,
    /// An encrypted library sealed again with another key.
    Rotate,
}

/// What a running conversion has done, read by the UI; `stop` asks it to stop after the current step.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    /// Galleries recorded as converted, and how many there are: "Gallery 12 of 300".
    pub galleries_done: AtomicUsize,
    pub galleries: AtomicUsize,
    /// Files that were unreadable before the conversion (sealed, and neither key opens them): carried over byte for
    /// byte under their old names, never a reason to stop. Paths under the galleries folder or `<data>/mezzotint/`.
    pub unreadable: std::sync::Mutex<Vec<String>>,
    pub stop: AtomicBool,
    /// Tests: stop (as a crash would, leaving everything as it is) right after this many steps; 0 never.
    #[cfg(feature = "test-hooks")]
    pub stop_at: AtomicUsize,
}

impl Progress {
    /// Notes a file carried over unread (once).
    fn carried(&self, path: String) {
        let mut l = self
            .unreadable
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !l.contains(&path) {
            l.push(path);
        }
    }

    #[must_use]
    pub fn unreadable(&self) -> Vec<String> {
        self.unreadable
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// One step done (a file written, a folder renamed, a journal line); `true` when the conversion should stop.
    fn step(&self) -> bool {
        let n = self.done.fetch_add(1, Ordering::SeqCst) + 1;
        #[cfg(feature = "test-hooks")]
        let at = self.stop_at.load(Ordering::SeqCst);
        #[cfg(not(feature = "test-hooks"))]
        let at = 0;
        self.stop.load(Ordering::SeqCst) || (at != 0 && n >= at)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    Finished,
    Stopped,
}

/// No error carries a key, a title or a file name: they may reach a log.
#[derive(Debug, thiserror::Error)]
pub enum ConvertError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("a file couldn't be read or written: {0}")]
    Sealed(#[from] StoredError),
    #[error("not enough free space: {need} bytes needed, {free} free")]
    Space { need: u64, free: u64 },
    /// The new key doesn't open `key-check-next`.
    #[error("that isn't the new key this conversion was started with")]
    KeyMismatch,
    /// The old key doesn't open the library (a rotation), or the library isn't in the state the kind needs.
    #[error("the library's current key is missing or wrong")]
    Locked,
    #[error("the library is already encrypted")]
    AlreadyEncrypted,
    #[error("a conversion is already under way")]
    InProgress,
    #[error("no conversion is under way")]
    NotConverting,
    #[error("the conversion's journal is damaged")]
    Journal,
    /// A converted file didn't read back as written: nothing of its gallery was swapped in.
    #[error("a converted file didn't read back the same")]
    ReadBack,
    /// The library holds a symbolic link where a gallery or picture should be: never followed or removed.
    #[error("the library holds a symbolic link; move it out and start again")]
    Symlink,
    /// Something left from an earlier conversion is in the way (`images/.converting` without a journal).
    #[error("an earlier conversion left images/.converting behind")]
    Leftover,
    /// Loose files or folders at the top of the galleries folder (or in its trash) that the library format doesn't
    /// make: they would stay as they are, readable. Their names are for the window only, never in the message.
    #[error("the galleries folder holds {} things Mezzotint didn't make; move them out and start again", .0.len())]
    Unknown(Vec<String>),
    /// Things in the thumbnails folder that aren't Mezzotint's thumbnails (a shared or custom `THUMBS_DIR`): never
    /// removed. Their names are for the window only.
    #[error("the thumbnails folder holds {} things Mezzotint didn't make; move them out and start again", .0.len())]
    UnknownThumbs(Vec<String>),
    /// The thumbnails folder is (or holds) the galleries folder or the data folder: emptying the cache would remove
    /// the library.
    #[error("the thumbnails folder overlaps the library's own folders")]
    ThumbsOverlap,
    #[error(transparent)]
    Library(#[from] crate::paths::LibraryError),
}

impl From<SealedError> for ConvertError {
    fn from(e: SealedError) -> Self {
        ConvertError::Sealed(StoredError::Unseal(e))
    }
}

/// `<data>/mezzotint/convert.json`.
#[must_use]
pub fn journal_path(data_dir: &Path) -> PathBuf {
    data_dir.join(OWN_DIR).join(journal::FILE)
}

/// The kind of the unfinished conversion, if there is one (a damaged journal still counts as one: `Rotate`, the
/// kind that needs both keys, so the owner is asked for everything).
#[must_use]
pub fn in_progress(data_dir: &Path) -> Option<Kind> {
    match Journal::read(&data_dir.join(OWN_DIR)) {
        Ok(j) => j.map(|j| j.kind),
        Err(_) => Some(Kind::Rotate),
    }
}

/// `new` opens `key-check-next` (resume asks for the right key). In the commit's window, after `key-check-next` was
/// renamed over `key-check` and before the journal went, the new key is the one `key-check` takes.
#[must_use]
pub fn next_key_fits(data_dir: &Path, new: &Key) -> bool {
    match std::fs::read(data_dir.join(KEY_CHECK_NEXT)) {
        Ok(b) => new.opens_check(&b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => key_state(data_dir, Some(new)) == KeyState::Ok,
        Err(_) => false,
    }
}

/// A file that was unreadable before (sealed, and the key it needs doesn't open it): it is carried over as it is.
fn unreadable(e: &ConvertError) -> bool {
    matches!(e, ConvertError::Sealed(StoredError::Unseal(_) | StoredError::Sealed))
}

/// Free space on the drive holding `path`; a folder not made yet (a new library's galleries folder) is measured at
/// its nearest existing ancestor, where it will be made.
fn free_space(path: &Path) -> std::io::Result<u64> {
    let near = path.ancestors().find(|a| a.exists()).unwrap_or(path);
    let s = rustix::fs::statvfs(near)?;
    Ok(s.f_bavail.saturating_mul(s.f_frsize))
}

/// The environment a conversion reads the custom folders from (`MEZZOTINT_IMAGES_DIR`, `IMAGES_DIR`,
/// `MEZZOTINT_THUMBS_DIR`, `THUMBS_DIR`), exactly as opening the library does.
pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// What `begin` would refuse, checked without writing anything; the free space it needs when it wouldn't. The window
/// asks before it writes the new key anywhere.
pub fn check(data_dir: &Path, env: Env<'_>, kind: Kind, old: Option<&Key>) -> Result<u64, ConvertError> {
    preflight(data_dir, env, kind, old, &free_space).map(|p| p.need)
}

struct Preflight {
    lib: Library,
    galleries: Vec<String>,
    need: u64,
}

/// `begin`'s refusals, in order, before anything changes.
fn preflight(
    data_dir: &Path,
    env: Env<'_>,
    kind: Kind,
    old: Option<&Key>,
    free: &dyn Fn(&Path) -> std::io::Result<u64>,
) -> Result<Preflight, ConvertError> {
    if Journal::read(&data_dir.join(OWN_DIR))?.is_some() {
        return Err(ConvertError::InProgress);
    }
    let old = match (kind, key_state(data_dir, old)) {
        (Kind::Encrypt, KeyState::Off) => None,
        (Kind::Encrypt, _) => return Err(ConvertError::AlreadyEncrypted),
        (Kind::Rotate, KeyState::Ok) => old,
        (Kind::Rotate, _) => return Err(ConvertError::Locked),
    };
    // the folders the library uses, custom ones included: never a different folder than the one it opens
    let lib = Library::locate(data_dir.to_path_buf(), &|k: &str| env(k), old)?;
    lib.assert_available()?;
    if thumbs_overlap(&lib) {
        return Err(ConvertError::ThumbsOverlap);
    }
    // the data folder's sealed file is sealed again in place: a link would reach outside it
    if std::fs::symlink_metadata(data_dir.join("collections.json")).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(ConvertError::Symlink);
    }
    // a link among the own files would stop the own pass after every gallery was done: refused now instead
    own::check_links(&lib.own_dir)?;
    // emptying the thumbnails cache removes only what Mezzotint made there
    let strangers = thumbs_unknown(&lib.thumbs_dir)?;
    if !strangers.is_empty() {
        return Err(ConvertError::UnknownThumbs(strangers));
    }
    if lib.images_dir.join(CONVERTING).exists() {
        return Err(ConvertError::Leftover);
    }
    let mut unknown = gallery::unknown(&lib.images_dir)?;
    let galleries = gallery::list(&lib.images_dir)?;
    if kind == Kind::Encrypt {
        // a folder an encryption can't give an id would keep its plain name in the encrypted library
        unknown.extend(gallery::plain_named(&galleries));
    }
    if !unknown.is_empty() {
        return Err(ConvertError::Unknown(unknown));
    }
    let largest = galleries
        .iter()
        .map(|g| gallery::tree_bytes(&lib.images_dir.join(g)))
        .try_fold(0u64, |m, b| b.map(|b| m.max(b)))?;
    let need = largest + largest / 10 + SPARE_BYTES;
    // galleries are built inside the galleries folder, which may be on another drive than the data folder
    let free = free(&lib.images_dir)?;
    if free < need {
        return Err(ConvertError::Space { need, free });
    }
    Ok(Preflight { lib, galleries, need })
}

/// The thumbnails folder is the galleries folder, inside it, holds it, or holds the data folder.
fn thumbs_overlap(lib: &Library) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (thumbs, images, data) = (real(&lib.thumbs_dir), real(&lib.images_dir), real(&lib.data_dir));
    thumbs.starts_with(&images) || images.starts_with(&thumbs) || data.starts_with(&thumbs)
}

/// Starts a conversion: refuses when a journal exists, when `old` doesn't open the library (Rotate) or it is already
/// encrypted (Encrypt), when the galleries folder holds things the library format doesn't make, or when free space is
/// under the largest gallery's size + 10 % + 100 MB. Writes `key-check-next` sealed with `new` and the journal, then
/// drops `index.db` (a cache, built again on open). Converts nothing yet.
pub fn begin(data_dir: &Path, env: Env<'_>, kind: Kind, old: Option<&Key>, new: &Key) -> Result<(), ConvertError> {
    begin_with(data_dir, env, kind, old, new, &free_space)
}

/// `begin` with another free-space reading, so a test can be a full drive.
#[doc(hidden)]
pub fn begin_with(
    data_dir: &Path,
    env: Env<'_>,
    kind: Kind,
    old: Option<&Key>,
    new: &Key,
    free: &dyn Fn(&Path) -> std::io::Result<u64>,
) -> Result<(), ConvertError> {
    let own_dir = data_dir.join(OWN_DIR);
    let Preflight { lib, galleries, .. } = preflight(data_dir, env, kind, old, free)?;
    // a restore's partial build left by a crash: its files (plain in a plain library) must not outlive the encryption
    crate::backup::clear_restoring(&lib.images_dir)?;
    // a merge's or split's staged links left by a crash: extra names of pictures, never converted
    crate::regroup::clear_staging_now(&lib.images_dir);
    // galleries an interrupted purge renamed for deletion: due already, and their plain names must not survive
    crate::trash::finish_purging(&lib.images_dir)?;
    let map = gallery::new_names(kind, &galleries, &lib.images_dir);
    // the new key's check first, read back: a journal never exists without a way to check the key it needs
    write_stored(&data_dir.join(KEY_CHECK_NEXT), &new.sealed_check(), None)?;
    sync_dir(data_dir)?;
    if !next_key_fits(data_dir, new) {
        return Err(ConvertError::ReadBack);
    }
    make_dir(&own_dir)?;
    Journal {
        v: 1,
        kind,
        started: jiff::Timestamp::now().as_millisecond(),
        galleries: map,
        done: Vec::new(),
        own: Own::Pending,
        unreadable: Vec::new(),
    }
    .write(&own_dir)?;
    // once the journal is on disk the conversion has begun: a failure here is no refusal (the window would forget the
    // new key's places), and `resume` drops the index again
    let _ = drop_index(&own_dir);
    Ok(())
}

/// The index holds titles and names under the old key (or plain): a cache, built again on the first open. Dropped
/// by `begin`, and again by `resume` in case a crash came between the journal and the drop.
fn drop_index(own_dir: &Path) -> Result<(), ConvertError> {
    for e in std::fs::read_dir(own_dir)?.flatten() {
        if e.file_name().to_string_lossy().starts_with("index.db") && e.file_type()?.is_file() {
            std::fs::remove_file(e.path())?;
        }
    }
    Ok(())
}

/// Converts what the journal says is left, gallery by gallery, then the own files, then commits. Safe to call again
/// after any crash or stop. `old` is None for Encrypt.
#[allow(clippy::too_many_lines)] // one journaled sequence, read top to bottom
pub fn resume(
    data_dir: &Path,
    env: Env<'_>,
    old: Option<&Key>,
    new: &Key,
    progress: &Progress,
) -> Result<Done, ConvertError> {
    let own_dir = data_dir.join(OWN_DIR);
    let mut j = Journal::read(&own_dir)?.ok_or(ConvertError::NotConverting)?;
    own::clear_stray_temps(&own_dir);
    let next = data_dir.join(KEY_CHECK_NEXT);
    if !next.exists() {
        // the commit renamed it over `key-check`: only `finish_commit` is left, after the window's places
        if key_state(data_dir, Some(new)) == KeyState::Ok {
            return Ok(Done::Finished);
        }
        // lost before the commit (the old key, or none, still opens `key-check`): written again when nothing
        // converted so far says `new` is the wrong key
        let before = match j.kind {
            Kind::Encrypt => KeyState::Off,
            Kind::Rotate => KeyState::Ok,
        };
        if key_state(data_dir, old) != before {
            return Err(ConvertError::KeyMismatch);
        }
        let images = Library::locate_unlocked(data_dir.to_path_buf(), &|k: &str| env(k))?.images_dir;
        if !gallery::new_key_fits(&images, &j, new) {
            return Err(ConvertError::KeyMismatch);
        }
        write_stored(&next, &new.sealed_check(), None)?;
        sync_dir(data_dir)?;
    }
    if !next_key_fits(data_dir, new) {
        return Err(ConvertError::KeyMismatch);
    }
    let old = match (j.kind, key_state(data_dir, old)) {
        (Kind::Encrypt, KeyState::Off) => None,
        (Kind::Rotate, KeyState::Ok) => old,
        _ => return Err(ConvertError::Locked),
    };
    let lib = Library::locate_unlocked(data_dir.to_path_buf(), &|k: &str| env(k))?;
    lib.assert_available()?;
    if thumbs_overlap(&lib) {
        return Err(ConvertError::ThumbsOverlap);
    }
    drop_index(&own_dir)?;
    let folders = j.galleries.clone();
    let c = Ctx {
        lib: &lib,
        old,
        new,
        kind: j.kind,
        progress,
        folders: &folders,
    };
    // each gallery's place in the journal names its entries under `.converting`, so no two can collide
    let slots: BTreeMap<String, usize> = j.galleries.keys().cloned().zip(0..).collect();
    let left: Vec<(String, String)> = j
        .galleries
        .iter()
        .filter(|(g, _)| !j.done.contains(g))
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect();
    for p in j.unreadable.clone() {
        progress.carried(p);
    }
    progress.galleries.store(j.galleries.len(), Ordering::SeqCst);
    progress.galleries_done.store(j.done.len(), Ordering::SeqCst);
    progress.total.store(
        progress.done.load(Ordering::SeqCst) + gallery::steps(&lib.images_dir, &left) + 3,
        Ordering::SeqCst,
    );
    // galleries recorded before a stop may still have their originals under `.converting`
    for g in j.done.clone() {
        gallery::finish(&c, slots[&g], &g)?;
    }
    for (g, to) in left {
        match gallery::convert(&c, slots[&g], &g, &to)? {
            gallery::Swap::Stopped => return Ok(Done::Stopped),
            gallery::Swap::Swapped => {}
        }
        j.done.push(g.clone());
        j.unreadable = progress.unreadable();
        j.write(&own_dir)?;
        progress.galleries_done.store(j.done.len(), Ordering::SeqCst);
        if progress.step() {
            return Ok(Done::Stopped);
        }
        gallery::finish(&c, slots[&g], &g)?;
        if progress.step() {
            return Ok(Done::Stopped);
        }
    }
    if j.own == Own::Pending {
        if own::convert(&c, &j.galleries)? == Done::Stopped {
            return Ok(Done::Stopped);
        }
        // every folder the own files were written into reaches the disk before the journal says they are done
        own::sync_written(&lib)?;
        j.own = Own::Done;
        j.unreadable = progress.unreadable();
        j.write(&own_dir)?;
        if progress.step() {
            return Ok(Done::Stopped);
        }
    }
    // every thumbnail goes (a cache, made again on demand): galleries gone since, trashed ones, anything named or
    // sealed the old way
    empty_thumbs(&lib.thumbs_dir)?;
    // the commit: from the rename on, only the new key opens the library
    match std::fs::remove_dir(lib.images_dir.join(CONVERTING)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    own::forget_names(&own_dir)?;
    sync_dir(data_dir)?;
    std::fs::rename(&next, data_dir.join("key-check"))?;
    sync_dir(data_dir)?;
    Ok(Done::Finished)
}

/// The end of a conversion, once the window has put the new key in the old one's places: the journal goes and the
/// library opens again. Refused (`NotConverting`) unless the commit is done: `key-check-next` gone and `new` opening
/// `key-check`.
pub fn finish_commit(data_dir: &Path, new: &Key) -> Result<(), ConvertError> {
    let path = journal_path(data_dir);
    if !path.exists() {
        return Ok(());
    }
    if data_dir.join(KEY_CHECK_NEXT).exists() || key_state(data_dir, Some(new)) != KeyState::Ok {
        return Err(ConvertError::NotConverting);
    }
    std::fs::remove_file(path)?;
    sync_dir(&data_dir.join(OWN_DIR))
}

/// A thumbnail file of the library format: `<stem>[@2x|@lqip].webp`, an AVIF one (libraries made before Mezzotint
/// keep some), or a write's temp file (`.<name>.….tmp`).
#[allow(clippy::case_sensitive_file_extension_comparisons)] // names as the format writes them: lower case
pub(crate) fn thumb_file(name: &str) -> bool {
    name.ends_with(".webp")
        || name.ends_with(".avif")
        || (name.starts_with('.') && name.ends_with(".tmp"))
        || junk(name)
}

/// A file a desktop's file browser leaves in any folder it shows (folder view settings, its own thumbnail cache):
/// removed with the thumbnails rather than refusing over it.
pub(crate) fn junk(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
}

/// A gallery's thumbnails folder: a real folder holding only thumbnail files.
fn thumb_folder(e: &std::fs::DirEntry) -> std::io::Result<bool> {
    if !e.file_type()?.is_dir() {
        return Ok(false);
    }
    for f in std::fs::read_dir(e.path())? {
        let f = f?;
        if !f.file_type()?.is_file() || !thumb_file(&f.file_name().to_string_lossy()) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The thumbnails folder's entries that aren't a gallery's thumbnails folder (sorted names).
fn thumbs_unknown(dir: &Path) -> Result<Vec<String>, ConvertError> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for e in rd {
        let e = e?;
        let loose_junk = e.file_type()?.is_file() && junk(&e.file_name().to_string_lossy());
        if !loose_junk && !thumb_folder(&e)? {
            out.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    Ok(out)
}

/// A gallery's thumbnails folder: its thumbnail files go, then the folder when that left it empty (anything else
/// in it stays, with the folder). Never through a symbolic link.
fn empty_thumb_folder(dir: &Path) -> Result<(), ConvertError> {
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    for f in std::fs::read_dir(dir)? {
        let f = f?;
        if f.file_type()?.is_file() && thumb_file(&f.file_name().to_string_lossy()) {
            std::fs::remove_file(f.path())?;
        }
    }
    match std::fs::remove_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => Ok(()),
        r => Ok(r?),
    }
}

/// A `key-check-next` with no journal beside it (a Start that failed or crashed before the journal was written) goes:
/// no conversion needs it. Refused (`InProgress`) while a journal exists.
pub fn forget_orphan_next(data_dir: &Path) -> Result<(), ConvertError> {
    if Journal::read(&data_dir.join(OWN_DIR))?.is_some() {
        return Err(ConvertError::InProgress);
    }
    match std::fs::remove_file(data_dir.join(KEY_CHECK_NEXT)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Empties the thumbnails folder of what Mezzotint made there (never the folder itself, never anything else: the
/// folder may be shared). Thumbnail files go one by one, then their folder if that left it empty. A symbolic link
/// is never followed.
fn empty_thumbs(dir: &Path) -> Result<(), ConvertError> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for e in rd {
        let e = e?;
        let t = e.file_type()?;
        if t.is_dir() {
            empty_thumb_folder(&e.path())?;
        } else if t.is_file() && junk(&e.file_name().to_string_lossy()) {
            std::fs::remove_file(e.path())?;
        }
    }
    sync_dir(dir)
}

/// What every step of a conversion needs.
struct Ctx<'a> {
    lib: &'a Library,
    old: Option<&'a Key>,
    new: &'a Key,
    kind: Kind,
    progress: &'a Progress,
    /// Every gallery's folder and the one it becomes, for gallery files that name another gallery.
    folders: &'a BTreeMap<String, String>,
}

/// A folder's entries reach the disk: after a rename or a new file in it, before anything relies on them.
fn sync_dir(dir: &Path) -> Result<(), ConvertError> {
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    let _ = dir;
    Ok(())
}

/// Makes a folder, never its parents.
fn make_dir(d: &Path) -> std::io::Result<()> {
    match std::fs::create_dir(d) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

/// A stored file's plain bytes when they aren't sealed with `new` yet (plain, or sealed with `old`); `None` when
/// `new` opens it already (converted before a stop). A sealed file neither key opens is an error.
fn read_unconverted(path: &Path, old: Option<&Key>, new: &Key) -> Result<Option<Vec<u8>>, ConvertError> {
    let raw = std::fs::read(path)?;
    if !is_sealed(&raw) {
        return Ok(Some(raw));
    }
    if unseal(&raw, new.content()).is_ok() {
        return Ok(None);
    }
    let old = old.ok_or(StoredError::Sealed)?;
    Ok(Some(unseal(&raw, old.content())?))
}

/// Applies `map` to every object key and every string value that equals one of its keys exactly.
fn map_json(v: &mut serde_json::Value, map: &BTreeMap<String, String>) {
    use serde_json::Value;
    match v {
        Value::String(s) => {
            if let Some(n) = map.get(s.as_str()) {
                s.clone_from(n);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| map_json(x, map)),
        Value::Object(o) => {
            let old = std::mem::take(o);
            for (k, mut x) in old {
                map_json(&mut x, map);
                o.insert(map.get(&k).cloned().unwrap_or(k), x);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::map_json;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn json_names_mapped_exactly() {
        let map: BTreeMap<String, String> = [("aaaaaaaaaaaa.jpg", "bbbbbbbbbbbb.jpg")]
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let mut v = json!({"aaaaaaaaaaaa.jpg": 5, "files": [{"file": "aaaaaaaaaaaa.jpg", "was": "aaaaaaaaaaaa.jpgx"}],
            "n": 1, "other": "aaaaaaaaaaaa"});
        map_json(&mut v, &map);
        assert_eq!(
            v,
            json!({"bbbbbbbbbbbb.jpg": 5, "files": [{"file": "bbbbbbbbbbbb.jpg", "was": "aaaaaaaaaaaa.jpgx"}],
                "n": 1, "other": "aaaaaaaaaaaa"})
        );
    }
}
