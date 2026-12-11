//! Where the library is. Finds folders; creates nothing (but finishes a Start over cut short: `start_over.rs`).

use crate::key::{Key, KeyState, key_state};
use crate::stored::StoredError;
use std::path::{Path, PathBuf};

#[derive(thiserror::Error, Debug)]
pub enum LibraryError {
    /// A gallery out of sight (hidden, or not safe in safe mode) or gone, asked for by name: it carries neither the
    /// name nor a path, so no message names a gallery the window doesn't show.
    #[error("this gallery isn't available")]
    OutOfSight,
    /// The data folder isn't there (missing or mistyped): reported, never created.
    #[error("no library at {0}")]
    NotFound(PathBuf),
    /// A custom images or thumbnails folder that isn't there (an unplugged drive): reported, never recreated.
    #[error("the folder {0} is not available")]
    Unplugged(PathBuf),
    /// The library is sealed and the key is missing or wrong: nothing is read or written.
    #[error("the library is encrypted and its recovery key or passphrase is {}", locked_words(*.0))]
    Locked(crate::key::KeyState),
    /// Not a gallery or picture name the library format allows (also keeps paths inside the library).
    #[error("not a valid name: {0}")]
    BadName(String),
    /// A value out of its range (a rating above 5): the field, never the value.
    #[error("not a valid {0}")]
    BadValue(String),
    /// A video (or anything the image decoder can't read): no thumbnail is made, the caller shows a stand-in.
    #[error("no preview for {0}")]
    NoPreview(String),
    /// The download archive (`<data>/mezzotint/archive/`) has a segment that won't open or is cut off: the engine
    /// doesn't start, since a default would let deleted pictures come back.
    #[error("the download archive: {0}")]
    Archive(String),
    /// A conversion (encrypting the library or changing its key) is unfinished (`<data>/mezzotint/convert.json`):
    /// nothing opens a half-converted library; only the conversion goes on.
    #[error("the library is being converted")]
    Converting,
    /// Mezzotint's own index (a database error; an index that won't open is rebuilt, not reported).
    #[error("index: {0}")]
    Index(#[from] rusqlite::Error),
    /// Find by look (searches, the duplicate finder): plain words the window shows as they are, never a picture's
    /// name or the words typed.
    #[error("{0}")]
    Looks(String),
    /// A backup or restore refused or failed (`backup.rs`).
    #[error(transparent)]
    Backup(#[from] crate::backup::BackupError),
    #[error(transparent)]
    Stored(#[from] StoredError),
    /// Shown in plain words (`io_words`), never the system's code.
    #[error("{}", io_words(.0))]
    Io(#[from] std::io::Error),
}

/// An I/O error in plain words for the owner (M32 Task 12): what happened to the disk or the folder, never the
/// system's "(os error 28)". Lower case, to follow "Couldn't …:" or "It stopped early:".
#[must_use]
pub fn io_words(e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    // EIO is 5 on Linux and macOS alike; std has no kind of its own for it
    const EIO: i32 = 5;
    match e.kind() {
        K::StorageFull | K::QuotaExceeded | K::FileTooLarge => "the disk is full".into(),
        K::ReadOnlyFilesystem => "the drive is read-only".into(),
        K::PermissionDenied => "Mezzotint isn't allowed to change that folder (it may be read-only)".into(),
        K::NotFound => "a file it needed isn't there any more".into(),
        _ if e.raw_os_error() == Some(EIO) => {
            "the drive couldn't read or write a file (it may be failing, or was unplugged)".into()
        }
        _ => {
            let text = e.to_string();
            let text = text.find(" (os error").map_or(text.as_str(), |at| &text[..at]);
            let mut c = text.chars();
            c.next()
                .map_or_else(String::new, |f| format!("{}{}", f.to_lowercase(), c.as_str()))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub data_dir: PathBuf,
    pub images_dir: PathBuf,
    pub thumbs_dir: PathBuf,
    /// `<data>/mezzotint`, created on first write, never here.
    pub own_dir: PathBuf,
}

/// Mezzotint's own folder in the data folder.
pub const OWN_DIR: &str = "mezzotint";

/// `MEZZOTINT_DATA_DIR`, else `DATA_DIR`. Empty counts as unset.
pub fn data_dir_from_env(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    var(env, "MEZZOTINT_DATA_DIR").or_else(|| var(env, "DATA_DIR"))
}

fn var(env: &impl Fn(&str) -> Option<String>, name: &str) -> Option<PathBuf> {
    env(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// A sealed library with a missing or wrong key opens nothing. A plain index left from before the library was
/// encrypted is removed first: it holds the library's titles in the clear.
pub(crate) fn unlocked_at(data_dir: &Path, key: Option<&Key>) -> Result<(), LibraryError> {
    refuse_locked(data_dir, key_state(data_dir, key))
}

/// `Converting` while a conversion's journal exists. Reads one name, writes nothing.
pub(crate) fn refuse_converting(data_dir: &Path) -> Result<(), LibraryError> {
    if crate::convert::journal_path(data_dir).exists() {
        return Err(LibraryError::Converting);
    }
    Ok(())
}

/// `unlocked_at` for a key state already read.
pub(crate) fn refuse_locked(data_dir: &Path, state: KeyState) -> Result<(), LibraryError> {
    match state {
        s @ (KeyState::Missing | KeyState::Wrong) => {
            crate::index::remove_plain(&data_dir.join(OWN_DIR).join("index.db"))?;
            Err(LibraryError::Locked(s))
        }
        _ => Ok(()),
    }
}

impl Library {
    pub fn locate(
        data_dir: PathBuf,
        env: &impl Fn(&str) -> Option<String>,
        key: Option<&Key>,
    ) -> Result<Library, LibraryError> {
        if !data_dir.is_dir() {
            return Err(LibraryError::NotFound(data_dir));
        }
        refuse_converting(&data_dir)?;
        // a Start over cut short is finished first (`start_over::finish_interrupted`), before the key check: what it
        // keeps (passphrase.json) may be what opens the library
        crate::start_over::finish_interrupted(&data_dir)?;
        unlocked_at(&data_dir, key)?;
        Self::locate_unlocked(data_dir, env)
    }

    /// `locate` once the key is known to open the library (or there is no encryption): where its folders are.
    pub(crate) fn locate_unlocked(
        data_dir: PathBuf,
        env: &impl Fn(&str) -> Option<String>,
    ) -> Result<Library, LibraryError> {
        if !data_dir.is_dir() {
            return Err(LibraryError::NotFound(data_dir));
        }
        let custom = var(env, "MEZZOTINT_IMAGES_DIR").or_else(|| var(env, "IMAGES_DIR"));
        let images_dir = match custom {
            Some(p) if p.is_dir() => p,
            Some(p) => return Err(LibraryError::Unplugged(p)),
            None => data_dir.join("images"),
        };
        Ok(Library {
            thumbs_dir: var(env, "MEZZOTINT_THUMBS_DIR")
                .or_else(|| var(env, "THUMBS_DIR"))
                .unwrap_or_else(|| data_dir.join("thumbs")),
            own_dir: data_dir.join(OWN_DIR),
            images_dir,
            data_dir,
        })
    }
}

impl Library {
    /// A custom galleries folder (anything but `<data>/images`) that isn't
    /// a folder any more (an unplugged drive) is `Unplugged`. The default folder is simply made on first use.
    pub fn assert_available(&self) -> Result<(), LibraryError> {
        if self.images_dir != self.data_dir.join("images") && !self.images_dir.is_dir() {
            return Err(LibraryError::Unplugged(self.images_dir.clone()));
        }
        Ok(())
    }

    /// Every folder made inside the galleries folder goes through here, so a
    /// recursive mkdir never quietly makes an unplugged drive's folder again on the system disk.
    pub fn mkdir_in_library(&self, dir: &Path) -> Result<(), LibraryError> {
        self.assert_available()?;
        Ok(crate::fsio::create_dir_all(dir)?)
    }
}

/// The one file Mezzotint keeps outside the data folder: which data folder was used last. It holds a path, not library
/// content, so it is plain. None when there is no home to put it in.
fn remembered_file(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(config_dir(env)?.join(OWN_DIR).join("data-dir"))
}

/// The OS's per-user settings folder (Mezzotint's own per-user files go in its `mezzotint/`).
pub fn config_dir(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let home = var(env, "HOME");
    if cfg!(target_os = "macos") {
        Some(home?.join("Library/Application Support"))
    } else {
        var(env, "XDG_CONFIG_HOME").or_else(|| home.map(|h| h.join(".config")))
    }
}

/// The data folder used last, if one was remembered. A missing or empty file is none.
pub fn remembered_data_dir(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let read = |file: &Path| {
        let text = std::fs::read_to_string(file).ok()?;
        let path = text.trim_end_matches(['\n', '\r']);
        (!path.is_empty()).then(|| PathBuf::from(path))
    };
    read(&remembered_file(env)?)
}

/// Remembers `data_dir` as the one used last (atomic, plain text, one path).
pub fn remember_data_dir(env: &impl Fn(&str) -> Option<String>, data_dir: &Path) -> std::io::Result<()> {
    let file = remembered_file(env).ok_or_else(|| std::io::Error::other("no HOME to remember the data folder in"))?;
    let text = data_dir
        .to_str()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "the data folder's path isn't UTF-8"))?;
    std::fs::create_dir_all(file.parent().expect("the file is inside mezzotint/"))?;
    crate::stored::write_stored(&file, format!("{text}\n").as_bytes(), None).map_err(|e| match e {
        StoredError::Io(e) => e,
        e => std::io::Error::other(e),
    })
}

/// Start over's last step (ADR 0028): forgets the remembered data folder, only when it names `data_dir` (as written or
/// as the same real folder), then Mezzotint's per-user folder when that leaves it empty. True when it was forgotten.
/// This library's row in the recent libraries goes first, whatever is remembered (the file with its last row).
pub fn forget_data_dir(env: &impl Fn(&str) -> Option<String>, data_dir: &Path) -> std::io::Result<bool> {
    crate::recents::forget(env, data_dir)?;
    let Some(file) = remembered_file(env) else {
        return Ok(false);
    };
    let Some(named) = remembered_data_dir(env) else {
        return Ok(false);
    };
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    if named != data_dir && (real(&named).is_none() || real(&named) != real(data_dir)) {
        return Ok(false);
    }
    match crate::fsio::remove_file(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        r => r?,
    }
    let folder = file.parent().expect("the file is inside mezzotint/");
    match crate::fsio::remove_dir(folder) {
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::DirectoryNotEmpty | std::io::ErrorKind::NotFound
            ) => {}
        r => r?,
    }
    Ok(true)
}

/// `Locked`'s state in words: the CLI prints it (ADR 0016, amended 2026-12-22: "recovery key" to people).
fn locked_words(state: crate::key::KeyState) -> &'static str {
    match state {
        crate::key::KeyState::Wrong => "wrong",
        _ => "missing",
    }
}

/// Why a remembered library isn't where it was left: moved (renamed or deleted too), or on a removable drive
/// that isn't plugged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Moved,
    Unplugged,
}

/// Removable-drive mounts and how many components after each name the mount point (`/media/<user>/<disk>`).
const MOUNTS: &[(&str, usize)] = &[("/run/media", 2), ("/media", 2), ("/mnt", 1), ("/Volumes", 1)];

/// `Unplugged` only when `path` is inside a removable-drive mount whose mount point doesn't exist; anything else
/// is `Moved`. `exists` is passed in so tests need no drives; it is asked about the mount point only.
pub fn why_missing(path: &Path, exists: &impl Fn(&Path) -> bool) -> Missing {
    for &(prefix, depth) in MOUNTS {
        let Ok(rest) = path.strip_prefix(prefix) else {
            continue;
        };
        let parts: Vec<_> = rest.components().take(depth).collect();
        // the mount point itself (a library at a drive's top) or inside it; the folder above holds no drive
        if parts.len() == depth {
            let mount = parts[..depth].iter().fold(PathBuf::from(prefix), |p, c| p.join(c));
            if !exists(&mount) {
                return Missing::Unplugged;
            }
        }
        return Missing::Moved;
    }
    Missing::Moved
}
