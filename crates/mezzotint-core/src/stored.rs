//! Reading and writing the library's data files, sealed when a key is loaded.

use crate::key::Key;
use crate::sealed::{CHUNK, SealedError, is_sealed, open_range, plain_size, seal, unseal};
use serde::de::DeserializeOwned;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(thiserror::Error, Debug)]
pub enum StoredError {
    /// The file is sealed and no key is loaded.
    #[error("the file is sealed and no key is loaded")]
    Sealed,
    /// The file is sealed and does not open (wrong key or damaged): never turned into a default.
    /// Plain words for the owner (the viewer shows "This picture didn't open: …"); the kind stays in `Debug`.
    #[error("the file is damaged, or was encrypted with another key")]
    Unseal(#[from] SealedError),
    /// Shown in plain words (`paths::io_words`), never the system's code.
    #[error("{}", crate::paths::io_words(.0))]
    Io(#[from] std::io::Error),
}

impl StoredError {
    pub(crate) fn not_found(&self) -> bool {
        matches!(self, Self::Io(e) if e.kind() == std::io::ErrorKind::NotFound)
    }
}

pub fn read_stored(path: &Path, key: Option<&Key>) -> Result<Vec<u8>, StoredError> {
    open_stored(crate::fsio::read(path)?, key)
}

/// `read_stored` on bytes already read: unsealed when sealed, as they are otherwise.
pub fn open_stored(raw: Vec<u8>, key: Option<&Key>) -> Result<Vec<u8>, StoredError> {
    if !is_sealed(&raw) {
        return Ok(raw);
    }
    let key = key.ok_or(StoredError::Sealed)?;
    Ok(unseal(&raw, key.content())?)
}

/// `fallback` only when the file is missing or isn't JSON; any other failure (a wrong key, a directory) is an
/// error, so a caller never overwrites a real file with a default.
pub fn read_stored_json<T: DeserializeOwned>(path: &Path, key: Option<&Key>, fallback: T) -> Result<T, StoredError> {
    match read_stored(path, key) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or(fallback)),
        Err(e) if e.not_found() => Ok(fallback),
        Err(e) => Err(e),
    }
}

static TMP: AtomicU64 = AtomicU64::new(0);

/// Atomic: a dot-file temp beside the target, then rename. Sealed when `key` is given.
pub fn write_stored(path: &Path, bytes: &[u8], key: Option<&Key>) -> Result<(), StoredError> {
    write_atomic(path, bytes, key, false)
}

/// As `write_stored`, but the temp file is made readable by the owner only (mode 0600) before it is moved in, so
/// the secret is never visible to others, not even for a moment.
pub fn write_stored_private(path: &Path, bytes: &[u8], key: Option<&Key>) -> Result<(), StoredError> {
    write_atomic(path, bytes, key, true)
}

fn write_atomic(path: &Path, bytes: &[u8], key: Option<&Key>, private: bool) -> Result<(), StoredError> {
    let tmp = temp_beside(path);
    let data = key.map_or_else(|| bytes.to_vec(), |k| seal(bytes, k.content()));
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    }
    let _ = private; // only unix has modes
    let result = crate::fsio::open(&tmp, &open)
        .and_then(|mut f| f.write_all(&data).and_then(|()| f.sync_all())) // on disk before the rename: power-cut safe
        .and_then(|()| crate::fsio::rename(&tmp, path));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp); // a half-written temp file isn't left beside it
        return Err(e.into());
    }
    Ok(())
}

/// A picture's write (the reference's `storeImage`): written whole under a dot-temp name, on disk, then linked to
/// its own name, so a full disk or a crash never leaves a cut-off file under it (every later copy would count as a
/// duplicate of it). The link fails when the file is there, even when two downloads race: `Ok(false)`. Sealed when
/// `key` is given. `Ok(true)` when written.
pub fn write_stored_new(path: &Path, bytes: &[u8], key: Option<&Key>) -> Result<bool, StoredError> {
    write_stored_new_with(path, bytes, key, crate::fsio::hard_link)
}

/// `write_stored_new` with another `hard_link`, so a test can be a drive without hard links.
#[doc(hidden)]
pub fn write_stored_new_with(
    path: &Path,
    bytes: &[u8],
    key: Option<&Key>,
    link: impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<bool, StoredError> {
    let tmp = temp_beside(path);
    let data = key.map_or_else(|| bytes.to_vec(), |k| seal(bytes, k.content()));
    let result = crate::fsio::open(&tmp, std::fs::OpenOptions::new().write(true).create_new(true))
        .and_then(|mut f| f.write_all(&data).and_then(|()| f.sync_all()))
        .and_then(|()| match link(&tmp, path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            // a drive without hard links (exFAT, FAT) or a mount that refuses them (a FUSE or portal mount answers
            // EXDEV even within a folder): moved in instead, unless the picture is there
            Err(e) if no_links(&e) => {
                if path.exists() {
                    Ok(false)
                } else {
                    crate::fsio::rename(&tmp, path).map(|()| true)
                }
            }
            Err(e) => Err(e),
        });
    let _ = std::fs::remove_file(&tmp); // always: after a link the name is a second one, after a failure a stray
    Ok(result?)
}

/// EPERM, ENOTSUP, EOPNOTSUPP, ENOSYS or EXDEV from `link`: the drive can't make hard links here.
fn no_links(e: &std::io::Error) -> bool {
    use rustix::io::Errno;
    let errno = Errno::from_io_error(e);
    [Errno::PERM, Errno::NOTSUP, Errno::OPNOTSUPP, Errno::NOSYS, Errno::XDEV]
        .iter()
        .any(|n| errno == Some(*n))
}

fn temp_beside(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        TMP.fetch_add(1, Ordering::Relaxed)
    ))
}

/// The plain size: no key needed, the sealed size is worked out from the length.
pub fn stored_size(path: &Path) -> Result<u64, StoredError> {
    let len = std::fs::metadata(path)?.len();
    let mut head = Vec::new();
    std::fs::File::open(path)?.take(8).read_to_end(&mut head)?;
    if is_sealed(&head) {
        Ok(plain_size(len)?)
    } else {
        Ok(len)
    }
}

/// Feeds a stored file's plain bytes to `f` a piece at a time: a sealed one is opened (every chunk authenticated)
/// chunk by chunk with `key`, so a video is never held whole.
pub(crate) fn each_plain(
    path: &Path,
    key: Option<&Key>,
    mut f: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> Result<(), StoredError> {
    let mut file = std::fs::File::open(path)?;
    let total = file.metadata()?.len();
    let mut head = [0u8; 8];
    let sealed = total >= 8 && {
        file.read_exact(&mut head)?;
        is_sealed(&head)
    };
    if !sealed {
        file.seek(SeekFrom::Start(0))?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                return Ok(());
            }
            f(&buf[..n])?;
        }
    }
    let key = key.ok_or(StoredError::Sealed)?;
    let plain = plain_size(total)?;
    if plain == 0 {
        // open_range skips an empty file's one chunk; this checks its tag
        let mut raw = Vec::new();
        file.seek(SeekFrom::Start(0))?;
        file.read_to_end(&mut raw)?;
        unseal(&raw, key.content())?;
        return Ok(());
    }
    let mut read_at = |at: u64, buf: &mut [u8]| {
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(buf)
    };
    let mut start = 0u64;
    while start < plain {
        let piece = open_range(&mut read_at, total, key.content(), start, start + CHUNK as u64 - 1)?;
        f(&piece)?;
        start += CHUNK as u64;
    }
    Ok(())
}
