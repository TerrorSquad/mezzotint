//! Checking the library: every stored file opens (sealed ones fully authenticated, videos chunk by chunk), every
//! picture's content id is its name, every JSON file parses. Reads only. The file list here is also what a backup
//! copies (`backup.rs`).
#![allow(clippy::case_sensitive_file_extension_comparisons)] // names as the library format writes them: lower case

use crate::gallery::picture_name;
use crate::key::{ContentHasher, Key};
use crate::library::OpenLibrary;
use crate::paths::{Library, LibraryError};
use crate::stored::{StoredError, each_plain};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Sealed and doesn't open: damaged, cut off, or sealed with another key.
    WontOpen,
    /// A picture whose content isn't what its name says.
    WrongName,
    /// A `.json` file that opens but isn't JSON.
    BadJson,
    /// The disk wouldn't give its bytes (or it is a symbolic link, never followed).
    Unreadable,
    /// Plain in an encrypted library, where Mezzotint writes it sealed.
    NotSealed,
    /// At the top of the galleries folder (or in its trash), something the library format doesn't make: a loose
    /// file, a dot-folder, a link. Left alone; a backup or a conversion refuses it.
    Unknown,
}

/// One damaged file: its gallery (`alpha`, or `.trash/<ms>-alpha`) and its path in it, or (no gallery) its path in
/// the data folder (`mezzotint/prefs.json`, `key-check`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Damaged {
    pub gallery: Option<String>,
    pub file: String,
    pub problem: Problem,
}

/// What a long run (verify, backup, check, restore) has done, read by the UI; `stop` asks it to stop between files.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub stop: AtomicBool,
    /// Tests: a backup's (or an import's) read-back sees one byte changed, as a bad drive would show it.
    #[cfg(feature = "test-hooks")]
    pub flip_read_back: AtomicBool,
    /// Tests: an import fails after a gallery's pictures are written, before its `gallery.json`.
    #[cfg(feature = "test-hooks")]
    pub fail_before_meta: AtomicBool,
    /// Tests: a backup removes this file just before its turn, as the library changing meanwhile would.
    #[cfg(feature = "test-hooks")]
    pub vanish: std::sync::Mutex<Option<PathBuf>>,
}

impl Progress {
    /// Tests only (`flip_read_back`): a read-back is made to differ.
    #[allow(clippy::unused_self)] // its field exists only in test builds
    pub(crate) fn flipped(&self) -> bool {
        #[cfg(feature = "test-hooks")]
        return self.flip_read_back.load(Ordering::SeqCst);
        #[cfg(not(feature = "test-hooks"))]
        false
    }

    /// Tests only (`vanish`): removes the file a test named when its turn comes.
    #[allow(clippy::unused_self)] // its field exists only in test builds
    pub(crate) fn before(&self, path: &Path) {
        #[cfg(feature = "test-hooks")]
        if self
            .vanish
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_deref()
            == Some(path)
        {
            let _ = std::fs::remove_file(path);
        }
        let _ = path;
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub(crate) fn step(&self) {
        self.done.fetch_add(1, Ordering::SeqCst);
    }
}

/// One file of the library, as a check or a backup sees it.
pub(crate) struct Item {
    /// Its path in the data folder's layout, with `/` (`images/alpha/0123456789ab.jpg`): a custom galleries folder
    /// counts as `images/`.
    pub rel: String,
    pub path: PathBuf,
    pub gallery: Option<String>,
    /// Its path in its gallery, or `rel` when it has none.
    pub file: String,
    /// A symbolic link: never followed.
    pub link: bool,
}

pub(crate) const TRASH: &str = ".trash";

/// Under `<data>/mezzotint/`, what is neither checked nor backed up: caches (the index, partial downloads), the
/// models, and what only lives while something runs (a conversion's journal and rename lists, the window's lock).
fn own_skipped(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or("");
    rel.starts_with("index.db")
        || ["partial", "models", "convert-names"].contains(&first)
        || rel == crate::convert::journal::FILE
        || rel == "lock"
}

/// A write's dot-temp file (`stored.rs`): it is there only while being written.
fn temp(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".tmp")
}

/// Every file of the library: the galleries and the trash, `key-check`, `collections.json` and the own files; and
/// what is at the top of the galleries folder (or in its trash) that the library format doesn't make.
pub(crate) fn items(lib: &Library) -> std::io::Result<(Vec<Item>, Vec<String>)> {
    let (mut out, mut unknown) = (Vec::new(), Vec::new());
    if lib.images_dir.is_dir() {
        for (name, path, kind) in entries(&lib.images_dir)? {
            match kind {
                Kind::Dir if name == TRASH => {
                    for (t, tp, tk) in entries(&path)? {
                        let rel = format!("{TRASH}/{t}");
                        match tk {
                            Kind::Dir => tree(&tp, &format!("images/{rel}"), Some(&rel), "", &mut out)?,
                            _ => unknown.push(rel),
                        }
                    }
                }
                // a restore's partial build (`backup::RESTORING`): not the library's yet, removed by the next restore
                // a merge's or split's staged links (`regroup::STAGING`): extra names of pictures already listed
                Kind::Dir if name == crate::backup::RESTORING || name == crate::regroup::STAGING => {}
                Kind::Dir if !name.starts_with('.') => {
                    tree(&path, &format!("images/{name}"), Some(&name), "", &mut out)?;
                }
                _ => unknown.push(name),
            }
        }
    }
    for f in ["key-check", "collections.json"] {
        let path = lib.data_dir.join(f);
        if let Ok(m) = std::fs::symlink_metadata(&path) {
            out.push(Item {
                rel: f.into(),
                path,
                gallery: None,
                file: f.into(),
                link: m.file_type().is_symlink(),
            });
        }
    }
    if lib.own_dir.is_dir() {
        let mut own = Vec::new();
        tree(&lib.own_dir, crate::paths::OWN_DIR, None, "", &mut own)?;
        let skip = |i: &Item| own_skipped(&i.rel[crate::paths::OWN_DIR.len() + 1..]);
        out.extend(own.into_iter().filter(|i| !skip(i)));
    }
    Ok((out, unknown))
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    File,
    Dir,
    Link,
}

/// A folder's entries by name, symbolic links told apart (never followed).
fn entries(dir: &Path) -> std::io::Result<Vec<(String, PathBuf, Kind)>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let t = e.file_type()?;
        let kind = if t.is_symlink() {
            Kind::Link
        } else if t.is_dir() {
            Kind::Dir
        } else {
            Kind::File
        };
        out.push((e.file_name().to_string_lossy().into_owned(), e.path(), kind));
    }
    out.sort();
    Ok(out)
}

/// Every file under `dir`, all the way down; `rel` is its path in the data folder's layout, `inner` in its gallery.
fn tree(dir: &Path, rel: &str, gallery: Option<&str>, inner: &str, out: &mut Vec<Item>) -> std::io::Result<()> {
    for (name, path, kind) in entries(dir)? {
        let (rel, inner) = (
            format!("{rel}/{name}"),
            if inner.is_empty() {
                name.clone()
            } else {
                format!("{inner}/{name}")
            },
        );
        match kind {
            Kind::Dir => tree(&path, &rel, gallery, &inner, out)?,
            _ if temp(&name) => {}
            _ => out.push(Item {
                file: if gallery.is_some() { inner } else { rel.clone() },
                rel,
                path,
                gallery: gallery.map(String::from),
                link: kind == Kind::Link,
            }),
        }
    }
    Ok(())
}

/// Written sealed in an encrypted library: every file of a gallery, `key-check`, `collections.json` and the own files
/// Mezzotint seals.
fn should_be_sealed(it: &Item) -> bool {
    it.gallery.is_some()
        || it.rel == "key-check"
        || it.rel == "collections.json"
        || it
            .rel
            .strip_prefix("mezzotint/")
            .is_some_and(crate::convert::own::always_sealed)
}

fn sealed_on_disk(path: &Path) -> bool {
    let mut head = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .is_ok_and(|()| crate::sealed::is_sealed(&head))
}

/// A picture at the top of its gallery, by its name (set aside or not): its content id is checked.
fn named_picture(it: &Item) -> bool {
    it.gallery.is_some() && !it.file.contains('/') && picture_name(it.file.strip_suffix(".deleted").unwrap_or(&it.file))
}

/// What is wrong with one file, if anything.
fn check(it: &Item, key: Option<&Key>) -> Option<Problem> {
    if it.link {
        return Some(Problem::Unreadable);
    }
    if key.is_some() && should_be_sealed(it) && !sealed_on_disk(&it.path) {
        return Some(Problem::NotSealed);
    }
    let mut id = named_picture(it).then(|| ContentHasher::new(key));
    let mut json = it.file.ends_with(".json").then(Vec::new);
    let read = each_plain(&it.path, key, |b| {
        if let Some(h) = id.as_mut() {
            h.update(b);
        }
        if let Some(j) = json.as_mut() {
            j.extend_from_slice(b);
        }
        Ok(())
    });
    match read {
        Err(StoredError::Io(_)) => return Some(Problem::Unreadable),
        Err(_) => return Some(Problem::WontOpen),
        Ok(()) => {}
    }
    if id.is_some_and(|h| h.finish() != it.file[..12]) {
        return Some(Problem::WrongName);
    }
    if json.is_some_and(|j| serde_json::from_slice::<serde::de::IgnoredAny>(&j).is_err()) {
        return Some(Problem::BadJson);
    }
    None
}

impl OpenLibrary {
    /// Every sealed file opens (full authentication, videos chunk by chunk), every picture's content id matches its
    /// name, every JSON file parses; galleries, the trash and the own files. Reads only. None when stopped.
    pub fn verify(&self, progress: &Progress) -> Result<Option<Vec<Damaged>>, LibraryError> {
        let lib = self.paths();
        let (items, unknown) = items(lib)?;
        progress.total.store(items.len(), Ordering::SeqCst);
        // under the galleries folder as it really is: `images/` in the data folder, or a folder moved elsewhere
        let images = lib
            .images_dir
            .strip_prefix(&lib.data_dir)
            .map_or_else(|_| lib.images_dir.display().to_string(), |p| p.display().to_string());
        let mut damaged: Vec<Damaged> = unknown
            .into_iter()
            .map(|file| Damaged {
                gallery: None,
                file: format!("{images}/{file}"),
                problem: Problem::Unknown,
            })
            .collect();
        // every file read, opened and hashed on every core but one (the window's): the work is the decryption and the
        // hashing, which a disk feeds faster than one core does them. Reported in the files' own order
        let key = self.key();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1).max(2));
        let found = crate::par_map(&items, threads, |it| {
            if progress.stopped() {
                return None;
            }
            let problem = check(it, key);
            progress.step();
            Some(problem)
        });
        if progress.stopped() {
            return Ok(None);
        }
        for (it, problem) in items.iter().zip(found) {
            if let Some(Some(problem)) = problem {
                damaged.push(Damaged {
                    gallery: it.gallery.clone(),
                    file: it.file.clone(),
                    problem,
                });
            }
        }
        Ok(Some(damaged))
    }
}
