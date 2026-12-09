//! `files.export`: an exporter's files, into the folder the owner picked in the Export dialog and nowhere else. A
//! name is one plain file name (no separator, no `..`, no leading dot, no control character); a taken name gets
//! " (2)", " (3)"…, never an overwrite. Each file is written to a `.part` beside it and then linked into place, so a
//! stopped call never leaves half a file under a real name. The plugin never learns the folder's path.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::runtime::Error;

/// The most one file may hold.
pub const MAX_FILE: usize = 128 << 20;
/// The most files one call may write.
pub const MAX_FILES: usize = 10_000;
/// The longest name, in bytes.
const MAX_NAME: usize = 200;

/// The picked folder of one export call.
#[derive(Debug)]
pub struct ExportSink {
    dir: PathBuf,
    written: Mutex<Vec<PathBuf>>,
}

impl ExportSink {
    /// A sink writing into `dir` (which the host has checked is a folder outside the library).
    #[must_use]
    pub fn new(dir: PathBuf) -> ExportSink {
        ExportSink {
            dir,
            written: Mutex::new(Vec::new()),
        }
    }

    /// The files written so far, by their full paths (the window says how many; the plugin never sees them).
    #[must_use]
    pub fn written(&self) -> Vec<PathBuf> {
        self.written
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Writes `bytes` as `name` (or the first free " (n)" variant of it).
    ///
    /// # Errors
    /// `Invalid` for a name that isn't one plain file name, `TooLarge` over the caps, `Denied` when the folder won't
    /// take it.
    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        if !plain_name(name) {
            return Err(Error::Invalid);
        }
        if bytes.len() > MAX_FILE {
            return Err(Error::TooLarge);
        }
        let mut written = self.written.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if written.len() >= MAX_FILES {
            return Err(Error::TooLarge);
        }
        let to = self.write_free(name, bytes).map_err(|_| Error::Denied)?;
        written.push(to);
        Ok(())
    }

    fn write_free(&self, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], &name[i..]),
            _ => (name, ""),
        };
        let part = self.dir.join(format!(".{name}.part"));
        {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&part)?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        let placed = (1..=u32::MAX).find_map(|n| {
            let candidate = if n == 1 {
                name.to_owned()
            } else {
                format!("{stem} ({n}){ext}")
            };
            let to = self.dir.join(candidate);
            // a hard link never replaces what is there: a taken name fails and the next is tried
            match std::fs::hard_link(&part, &to) {
                Ok(()) => Some(Ok(to)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(e)),
            }
        });
        let _ = std::fs::remove_file(&part);
        placed.unwrap_or_else(|| Err(std::io::Error::other("no free name")))
    }
}

/// One plain file name: no separator, no `..`, no leading dot, no control character, not too long.
#[must_use]
pub fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && !name.contains("..")
        && !name.chars().any(char::is_control)
        && Path::new(name).file_name().is_some_and(|n| n == name)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{ExportSink, plain_name};
    use crate::runtime::Error;

    #[test]
    fn names() {
        for ok in ["index.html", "a b.jpg", "README"] {
            assert!(plain_name(ok), "{ok}");
        }
        for bad in ["", ".hidden", "../x", "a/b", "a\\b", "..", "x..y", "c:d", "a\nb"] {
            assert!(!plain_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn taken_names_get_a_number() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("index.html"), b"mine").unwrap();
        let s = ExportSink::new(d.path().to_path_buf());
        s.write("index.html", b"a").unwrap();
        s.write("index.html", b"b").unwrap();
        assert_eq!(std::fs::read(d.path().join("index.html")).unwrap(), b"mine");
        assert_eq!(std::fs::read(d.path().join("index (2).html")).unwrap(), b"a");
        assert_eq!(std::fs::read(d.path().join("index (3).html")).unwrap(), b"b");
        assert_eq!(s.write("../x", b"c"), Err(Error::Invalid));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 3, "no .part left");
    }
}
