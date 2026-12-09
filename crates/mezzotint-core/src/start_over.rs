//! Start over (ADR 0028): Mezzotint forgets this library and itself. The third deletion, beside the 30-day purge and a
//! conversion, and like them by shape only, never through a link, every removal through `fsio`.
//!
//! What goes: `<data>/stillroom/` whole except what stays (the owner's `sites/` unless asked, and for an encrypted
//! library whose galleries stay and whose key isn't forgotten, `passphrase.json` and `library-id.json`), the
//! thumbnails folder's thumbnail-shaped files (anything else there is listed and left: a custom `THUMBS_DIR` may be
//! shared, so there only the folders named after this library's galleries count), and, only with `Options::galleries`, gallery-shaped folders (a `gallery.json` that parses),
//! `images/.trash/`, `images/.staging/`, `collections.json` and `key-check`. The steps outside the data folder (the
//! keychain, `desktop.json`, start at login) are the window's; the remembered folder is `paths::forget_data_dir`.
//!
//! With the key lost (`plan_key_lost`, ADR 0028 amended 2026-12-22) the same walk and `carry_out` run with no key at
//! all: `KEY_LOST`'s options, and a gallery is told by its `gallery.json`'s sealed magic, never by what it holds.
//!
//! No journal: one rename of `<data>/stillroom/` to `<data>/.mezzotint-start-over-<ms>/` is the cut. Before it
//! nothing in the data folder has changed; after it a crash leaves that folder, which `finish_interrupted` (called by
//! `OpenLibrary::open`, `Library::locate` and the next Start over) removes. What stays is renamed back into a fresh
//! `<data>/stillroom/` right after the cut, then an empty `KEPT_MOVED` file is written into the cut folder: a cut
//! folder without it was cut by a run that stopped before the kept things were moved back, so `finish_interrupted`
//! moves `sites/`, `passphrase.json` and `library-id.json` back first (keeping too much is the safe side: a Start over
//! must never be the way someone loses their pictures to a forgotten key).

use crate::key::Key;
use crate::paths::{Library, LibraryError, OWN_DIR, io_words};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The cut folder's name before its time in ms: `.mezzotint-start-over-<ms>`.
pub const CUT_PREFIX: &str = ".mezzotint-start-over-";

/// Written into the cut folder once what stays has been moved back out of it.
const KEPT_MOVED: &str = ".kept-moved";

/// What a cut folder may hold that a Start over could keep: moved back when a run stopped before it did that itself.
const KEEPABLE: [&str; 3] = [SITES, PASSPHRASE, LIBRARY_ID];

const SITES: &str = "sites";
const PASSPHRASE: &str = "passphrase.json";
const LIBRARY_ID: &str = "library-id.json";
const KEY_CHECK: &str = "key-check";
const COLLECTIONS: &str = "collections.json";
const TRASH: &str = ".trash";
const STAGING: &str = ".staging";

/// The owner's choices in the dialog (all off by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// **Also remove the galleries**: gallery-shaped folders, the trash, `collections.json` and `key-check`.
    pub galleries: bool,
    /// **Also remove my site definitions** (`<data>/stillroom/sites/`).
    pub site_definitions: bool,
    /// **Forget the key too**: an encrypted library's `passphrase.json` and `library-id.json` go (the window removes
    /// the keychain entries). Implied by `galleries`.
    pub forget_key: bool,
}

/// Key needed's **Delete this library…** (the key lost): the galleries and the key's places go, since without the key
/// there is nothing left to keep them for. The owner's site definitions stay: plain files of their own work, readable
/// without any key, as Start over keeps them unless asked.
pub const KEY_LOST: Options = Options {
    galleries: true,
    site_definitions: false,
    forget_key: true,
};

/// One thing named in the dialog: a file or folder, with the bytes and files it holds (a link counts as a file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
}

/// Why something stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The galleries folder and what belongs to it (`collections.json`, `key-check`).
    Galleries,
    /// An encrypted library's key places: `passphrase.json`, `library-id.json`.
    Key,
    /// The owner's site definitions.
    SiteDefinitions,
    /// Not Mezzotint's: something it reads but never makes, or doesn't know (listed and left).
    NotOurs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub entry: Entry,
    pub why: Why,
}

/// What a Start over would do, read without changing anything.
#[derive(Clone, Debug)]
pub struct Plan {
    /// What goes. The thumbnails are one entry (the folder, counting only thumbnail-shaped files), the galleries one
    /// entry per gallery folder.
    pub remove: Vec<Entry>,
    pub keep: Vec<Kept>,
    /// Links where it would remove: while there is one, nothing is removed (`StartOverError::Links`).
    pub refused: Vec<PathBuf>,
    /// The bytes `remove` holds.
    pub bytes: u64,
    /// Gallery folders that go.
    pub galleries: usize,
    /// This library's own id (`library-id.json` made for this folder), read before anything goes: the window names
    /// the keychain entries it removes by it (`stillroom://library-key/<id>`, `…-next/<id>`) and by nothing else, so
    /// the shared entry and other libraries' are never touched. None: no entry of this library to remove.
    pub library_id: Option<String>,
    lib: Library,
    options: Options,
    /// Gallery folders by name, as `plan` found them (`carry_out` has no key to read `gallery.json` with).
    gallery_dirs: Vec<String>,
    encrypted: bool,
}

impl Plan {
    #[must_use]
    pub fn options(&self) -> Options {
        self.options
    }

    /// Whether the key's places go: the window's keychain step runs only then (an encrypted library, with the
    /// galleries or **Forget the key too**).
    #[must_use]
    pub fn forgets_key(&self) -> bool {
        self.encrypted && (self.options.galleries || self.options.forget_key)
    }
}

#[derive(thiserror::Error, Debug)]
pub enum StartOverError {
    /// A conversion's journal exists: only the conversion goes on.
    #[error("the library is being converted; Start over can wait until that is done")]
    Converting,
    /// Another Mezzotint process (the CLI) holds the library's lock.
    #[error("{}", crate::instance::LIBRARY_BUSY)]
    Busy,
    /// A link where it would remove: nothing is removed.
    #[error("Mezzotint won't remove through a link: remove these yourself")]
    Links(Vec<PathBuf>),
    /// The thumbnails folder (or, with the galleries, the galleries folder) overlaps the library's other folders:
    /// removing by shape there could take what isn't a thumbnail.
    #[error("the thumbnails or galleries folder overlaps the library's own folders")]
    Overlap,
    #[error("{}", io_words(.0))]
    Io(#[from] std::io::Error),
    /// The library's folders couldn't be worked out without the key (a sealed `settings.json`).
    #[error("{0}")]
    Library(#[from] LibraryError),
}

/// What a Start over with `options` would remove and keep. Reads only: walks with `symlink_metadata`, never through
/// a link. `key` reads an encrypted library's `gallery.json` files (a gallery-shaped folder is one whose file parses).
pub fn plan(lib: &Library, key: Option<&Key>, options: Options) -> Result<Plan, StartOverError> {
    planned(lib, key, options, true)
}

/// `plan`, read by the window that has the library open and so holds its lock itself: every refusal but
/// `StartOverError::Busy`, which `carry_out` looks for again once the window has let its lock go.
pub fn plan_while_open(lib: &Library, key: Option<&Key>, options: Options) -> Result<Plan, StartOverError> {
    planned(lib, key, options, false)
}

fn planned(lib: &Library, key: Option<&Key>, options: Options, busy: bool) -> Result<Plan, StartOverError> {
    let parses = |dir: &Path| {
        crate::stored::read_stored(&dir.join("gallery.json"), key)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .is_some_and(|v| v.is_object())
    };
    survey(lib, options, busy, &|name, dir| parses(dir).then(|| name.to_string()))
}

/// What Start over would remove with the key lost (`KEY_LOST`), read with no key: a gallery-shaped folder is one
/// whose `gallery.json` (a file, not a link) is sealed (`STILLRM1`) or, plain, parses; nothing sealed is opened.
/// Refused like `plan` (a conversion, another process, overlapping folders, a link where it would remove); a sealed
/// `settings.json` refuses it too, since where the galleries are can't be read then. The window offers it only on
/// Key needed when nothing opened the library at start, never after a lock.
pub fn plan_key_lost(data_dir: &Path, env: &impl Fn(&str) -> Option<String>) -> Result<Plan, StartOverError> {
    let lib = Library::locate_unlocked(data_dir.to_path_buf(), env, None)?;
    let shaped = |dir: &Path| {
        let file = dir.join("gallery.json");
        std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
            && std::fs::read(&file).is_ok_and(|b| {
                crate::sealed::is_sealed(&b)
                    || serde_json::from_slice::<serde_json::Value>(&b).is_ok_and(|v| v.is_object())
            })
    };
    survey(&lib, KEY_LOST, true, &|name, dir| shaped(dir).then(|| name.to_string()))
}

/// The plan, with `gallery` saying which folders of the galleries folder are galleries.
fn survey(
    lib: &Library,
    options: Options,
    busy: bool,
    gallery: &dyn Fn(&str, &Path) -> Option<String>,
) -> Result<Plan, StartOverError> {
    refuse(lib, options, busy)?;
    let data = &lib.data_dir;
    let own = &lib.own_dir;
    let encrypted = std::fs::symlink_metadata(data.join(KEY_CHECK)).is_ok();
    let keep_key = encrypted && !options.galleries && !options.forget_key;
    let mut p = Plan {
        remove: Vec::new(),
        keep: Vec::new(),
        refused: Vec::new(),
        bytes: 0,
        galleries: 0,
        library_id: crate::backup::read_library_id(data).ok().flatten(),
        lib: lib.clone(),
        options,
        gallery_dirs: Vec::new(),
        encrypted,
    };

    // cut folders a run left: they go first
    for cut in cut_folders(data) {
        p.go(&cut);
    }

    // Mezzotint's own folder
    match std::fs::symlink_metadata(own) {
        Ok(m) if m.file_type().is_symlink() => p.refused.push(own.clone()),
        Ok(m) if m.is_dir() => {
            for e in sorted(own)? {
                let name = e.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if name == SITES && !options.site_definitions {
                    p.stay(&e, Why::SiteDefinitions);
                } else if keep_key && (name == PASSPHRASE || name == LIBRARY_ID) {
                    p.stay(&e, Why::Key);
                } else {
                    p.go(&e);
                }
            }
        }
        _ => {}
    }

    // the thumbnails folder: thumbnail-shaped files only
    thumbs_survey(&mut p)?;

    // the galleries folder
    let images = &lib.images_dir;
    if options.galleries {
        match std::fs::symlink_metadata(images) {
            Ok(m) if m.file_type().is_symlink() => p.refused.push(images.clone()),
            Ok(m) if m.is_dir() => {
                for e in sorted(images)? {
                    let name = e.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let real_dir = std::fs::symlink_metadata(&e).is_ok_and(|m| m.is_dir());
                    if real_dir && (name == TRASH || name == STAGING) {
                        p.go(&e);
                    } else if real_dir
                        && crate::gallery::gallery_name(&name)
                        && let Some(g) = gallery(&name, &e)
                    {
                        p.go(&e);
                        p.galleries += 1;
                        p.gallery_dirs.push(g);
                    } else {
                        p.stay(&e, Why::NotOurs);
                    }
                }
            }
            _ => {}
        }
        for f in [COLLECTIONS, KEY_CHECK] {
            let path = data.join(f);
            if std::fs::symlink_metadata(&path).is_ok() {
                p.go(&path);
            }
        }
    } else {
        for path in [images.clone(), data.join(COLLECTIONS), data.join(KEY_CHECK)] {
            if std::fs::symlink_metadata(&path).is_ok() {
                p.stay(&path, Why::Galleries);
            }
        }
    }

    // anything else in the data folder: settings.json, profiles.json, sessions/, cookies.txt, a .env, the owner's own
    let named = [
        own.clone(),
        images.clone(),
        lib.thumbs_dir.clone(),
        data.join(COLLECTIONS),
        data.join(KEY_CHECK),
    ];
    for e in sorted(data)? {
        let cut = e
            .file_name()
            .is_some_and(|n| cut_name(&n.to_string_lossy()) && is_real_dir(&e));
        if !named.contains(&e) && !cut {
            p.stay(&e, Why::NotOurs);
        }
    }
    p.bytes = p.remove.iter().map(|e| e.bytes).sum();
    Ok(p)
}

/// The refusals that need no walk: a conversion, another process, folders that overlap.
fn refuse(lib: &Library, options: Options, busy: bool) -> Result<(), StartOverError> {
    if crate::convert::journal_path(&lib.data_dir).exists() {
        return Err(StartOverError::Converting);
    }
    if busy && crate::instance::library_busy(&lib.data_dir) {
        return Err(StartOverError::Busy);
    }
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (thumbs, images, data) = (real(&lib.thumbs_dir), real(&lib.images_dir), real(&lib.data_dir));
    let own = data.join(OWN_DIR);
    let thumbs_overlap = thumbs.starts_with(&images)
        || images.starts_with(&thumbs)
        || data.starts_with(&thumbs)
        || thumbs.starts_with(&own);
    let images_overlap = data.starts_with(&images) || images.starts_with(&own);
    if thumbs_overlap || (options.galleries && images_overlap) {
        return Err(StartOverError::Overlap);
    }
    Ok(())
}

/// Whether the thumbnails folder's entry `name` is Mezzotint's: in the default `<data>/thumbs` everything is; in a
/// custom `THUMBS_DIR`, which may be shared with other programs or another library, only the folders named after
/// this library's galleries (in the galleries folder or its Trash), and no loose file (review 2026-12-02: another
/// program's `.webp` pictures there went with the thumbnails).
fn thumbs_ours(lib: &Library, name: &str, is_dir: bool) -> bool {
    if lib.thumbs_dir == lib.data_dir.join("thumbs") {
        return true;
    }
    if !is_dir {
        return false;
    }
    if is_real_dir(&lib.images_dir.join(name)) && !name.starts_with('.') {
        return true;
    }
    // a gallery in the Trash: `.trash/<ms>-<name>/`
    std::fs::read_dir(lib.images_dir.join(TRASH)).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .split_once('-')
                .is_some_and(|(_, n)| n == name)
        })
    })
}

/// The thumbnails folder: in each gallery's (real) folder its thumbnail files go and the folder when that empties
/// it; loose files a file browser leaves go too; anything else is listed and left (`thumbs_ours`). A link in a
/// gallery's folder refuses; the folder itself a link refuses.
fn thumbs_survey(p: &mut Plan) -> Result<(), StartOverError> {
    let thumbs = p.lib.thumbs_dir.clone();
    match std::fs::symlink_metadata(&thumbs) {
        Ok(m) if m.file_type().is_symlink() => {
            p.refused.push(thumbs);
            return Ok(());
        }
        Ok(m) if m.is_dir() => {}
        _ => return Ok(()),
    }
    let mut ours = Entry {
        path: thumbs.clone(),
        bytes: 0,
        files: 0,
    };
    for e in sorted(&thumbs)? {
        let m = std::fs::symlink_metadata(&e)?;
        let name = e.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !thumbs_ours(&p.lib, &name, m.is_dir()) {
            p.stay(&e, Why::NotOurs);
        } else if m.is_dir() {
            for f in sorted(&e)? {
                let fm = std::fs::symlink_metadata(&f)?;
                let fname = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if fm.file_type().is_symlink() {
                    p.refused.push(f);
                } else if fm.is_file() && crate::convert::thumb_file(&fname) {
                    ours.bytes += fm.len();
                    ours.files += 1;
                } else {
                    p.stay(&f, Why::NotOurs);
                }
            }
        } else if m.is_file() && crate::convert::junk(&name) {
            ours.bytes += m.len();
            ours.files += 1;
        } else {
            p.stay(&e, Why::NotOurs);
        }
    }
    p.remove.push(ours);
    Ok(())
}

impl Plan {
    /// `path` goes: its size, and every link under it refused.
    fn go(&mut self, path: &Path) {
        let entry = measure(path, &mut self.refused);
        self.remove.push(entry);
    }

    fn stay(&mut self, path: &Path, why: Why) {
        let entry = measure(path, &mut Vec::new());
        self.keep.push(Kept { entry, why });
    }
}

/// Bytes and files under `path`, never through a link (links are collected instead). Delete now (`trash.rs`) asks
/// it whether a Trash entry holds a link.
pub(crate) fn measure(path: &Path, links: &mut Vec<PathBuf>) -> Entry {
    let mut entry = Entry {
        path: path.to_path_buf(),
        bytes: 0,
        files: 0,
    };
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(m) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if m.file_type().is_symlink() {
            links.push(p);
            entry.files += 1;
        } else if m.is_dir() {
            stack.extend(std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()));
        } else {
            entry.bytes += m.len();
            entry.files += 1;
        }
    }
    entry
}

/// A folder's entries' paths, sorted; a missing folder has none.
fn sorted(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = rd.map(|e| e.map(|e| e.path())).collect::<std::io::Result<Vec<_>>>()?;
    out.sort();
    Ok(out)
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// `.mezzotint-start-over-<ms>`: digits only after the prefix.
fn cut_name(name: &str) -> bool {
    name.strip_prefix(CUT_PREFIX)
        .is_some_and(|ms| !ms.is_empty() && ms.bytes().all(|b| b.is_ascii_digit()))
}

/// The cut folders in the data folder: real folders of exactly that shape, sorted.
fn cut_folders(data: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| cut_name(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .filter(|p| is_real_dir(p))
        .collect();
    out.sort();
    out
}

/// Carries a plan out (after the window has closed the library and done the keychain and its per-user files): the
/// refusals again, a fresh walk for links, the cut, what stays moved back, the cut folder removed, the thumbnails,
/// then the galleries when chosen. A failure stops with the error; running it again (or opening the library)
/// finishes what the cut started, and nothing outside the plan is removed.
pub fn carry_out(plan: &Plan, now_ms: u64) -> Result<(), StartOverError> {
    let lib = &plan.lib;
    // the walk again, without a key: a gallery is one the plan found, still holding its gallery.json
    let fresh = survey(lib, plan.options, true, &|name, dir| {
        (plan.gallery_dirs.iter().any(|g| g == name) && std::fs::symlink_metadata(dir.join("gallery.json")).is_ok())
            .then(|| name.to_string())
    })?;
    if !fresh.refused.is_empty() {
        return Err(StartOverError::Links(fresh.refused));
    }
    // held to the end, so the CLI can't open the library halfway
    let _lock = crate::instance::lock_library(&lib.data_dir).map_err(|_| StartOverError::Busy)?;

    finish_interrupted(&lib.data_dir)?;
    let own = &lib.own_dir;
    if is_real_dir(own) {
        let mut ms = now_ms;
        let cut = loop {
            let cut = lib.data_dir.join(format!("{CUT_PREFIX}{ms}"));
            match crate::trash::rename_new(own, &cut) {
                Ok(()) => break cut,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => ms += 1,
                Err(e) => return Err(e.into()),
            }
        };
        for k in fresh
            .keep
            .iter()
            .filter(|k| matches!(k.why, Why::SiteDefinitions | Why::Key))
        {
            let name = k.entry.path.file_name().expect("an entry of the own folder");
            make_own(own)?;
            crate::trash::rename_new(&cut.join(name), &own.join(name))?;
        }
        drop(crate::fsio::create(&cut.join(KEPT_MOVED))?);
        remove_cut(&cut)?;
    }

    clear_thumbs(lib)?;

    if plan.options.galleries {
        let images = &lib.images_dir;
        let trash = images.join(TRASH);
        if !fresh.gallery_dirs.is_empty() {
            make_dir(&trash)?;
        }
        // each gallery leaves the listing in one rename (a purge's own shape, which the purge finishes), then goes
        let ms = now_ms.max(crate::trash::FLOOR_MS);
        for g in &fresh.gallery_dirs {
            let to = trash.join(format!(".purging-{ms:013}-{g}"));
            match crate::trash::rename_new(&images.join(g), &to) {
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                r => r?,
            }
        }
        remove_tree(&trash)?;
        remove_tree(&images.join(STAGING))?;
        // `key-check` last: until then the library is still the encrypted one it was
        for f in [COLLECTIONS, KEY_CHECK] {
            remove_tree(&lib.data_dir.join(f))?;
        }
        remove_if_empty(images)?;
    }
    Ok(())
}

/// Removes the cut folders a Start over left (`<data>/.mezzotint-start-over-<ms>/`, real folders of exactly that
/// shape, nothing else). One cut before what stays was moved back (no `KEPT_MOVED` in it) first gets `sites/`,
/// `passphrase.json` and `library-id.json` moved back into `<data>/stillroom/`, each only where that has none.
/// Never through a link: links inside are removed as links, and with `<data>/stillroom/` a link the cut is left.
pub fn finish_interrupted(data_dir: &Path) -> std::io::Result<()> {
    let own = data_dir.join(OWN_DIR);
    for cut in cut_folders(data_dir) {
        if std::fs::symlink_metadata(cut.join(KEPT_MOVED)).is_err() {
            if std::fs::symlink_metadata(&own).is_ok_and(|m| !m.is_dir()) {
                continue;
            }
            for name in KEEPABLE {
                let (from, to) = (cut.join(name), own.join(name));
                if std::fs::symlink_metadata(&from).is_ok() && std::fs::symlink_metadata(&to).is_err() {
                    make_own(&own)?;
                    crate::trash::rename_new(&from, &to)?;
                }
            }
        }
        remove_cut(&cut)?;
    }
    Ok(())
}

/// A cut folder: everything in it, the `KEPT_MOVED` mark last, then the folder.
fn remove_cut(cut: &Path) -> std::io::Result<()> {
    for e in sorted(cut)? {
        if e.file_name().is_some_and(|n| n != KEPT_MOVED) {
            remove_tree(&e)?;
        }
    }
    remove_tree(&cut.join(KEPT_MOVED))?;
    remove_tree(cut)
}

/// Removes `path` and everything under it, one file and one empty folder at a time through `fsio`. A link is removed
/// as a link, never followed. Gone already is fine.
pub(crate) fn remove_tree(path: &Path) -> std::io::Result<()> {
    let m = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let r = if m.is_dir() {
        for e in sorted(path)? {
            remove_tree(&e)?;
        }
        crate::fsio::remove_dir(path)
    } else {
        crate::fsio::remove_file(path)
    };
    match r {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// The thumbnails folder emptied of what Mezzotint made there, as `plan` describes; the folder goes when that
/// empties it.
fn clear_thumbs(lib: &Library) -> std::io::Result<()> {
    let thumbs = &lib.thumbs_dir;
    if !is_real_dir(thumbs) {
        return Ok(());
    }
    for e in sorted(thumbs)? {
        let m = std::fs::symlink_metadata(&e)?;
        let name = e.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !thumbs_ours(lib, &name, m.is_dir()) {
            // not Mezzotint's: left as it is
        } else if m.is_dir() {
            for f in sorted(&e)? {
                let fm = std::fs::symlink_metadata(&f)?;
                let fname = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if fm.is_file() && crate::convert::thumb_file(&fname) {
                    remove_tree(&f)?;
                }
            }
            remove_if_empty(&e)?;
        } else if m.is_file() && crate::convert::junk(&name) {
            remove_tree(&e)?;
        }
    }
    remove_if_empty(thumbs)
}

/// Removes a real folder when it is empty; one that isn't, or isn't there, stays as it is.
fn remove_if_empty(dir: &Path) -> std::io::Result<()> {
    if !is_real_dir(dir) {
        return Ok(());
    }
    match crate::fsio::remove_dir(dir) {
        Err(e) if matches!(e.kind(), ErrorKind::DirectoryNotEmpty | ErrorKind::NotFound) => Ok(()),
        r => r,
    }
}

/// `<data>/stillroom/` made anew (never through a link: `create_dir` refuses whatever is there).
fn make_own(own: &Path) -> std::io::Result<()> {
    if is_real_dir(own) {
        return Ok(());
    }
    crate::fsio::create_dir(own)
}

fn make_dir(dir: &Path) -> std::io::Result<()> {
    match crate::fsio::create_dir(dir) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists && is_real_dir(dir) => Ok(()),
        r => r,
    }
}
