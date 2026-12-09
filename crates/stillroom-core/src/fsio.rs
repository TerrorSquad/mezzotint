//! The library's file writes (and the picture reads a thumbnail or a download makes), in one place (M32, decision
//! 5). Each is the `std::fs` call it names and nothing more: atomicity, sealing and every other rule stay with the
//! callers (`stored.rs`, `download/store.rs`, `download/fetch.rs`, `regroup.rs`, `trash.rs`, `thumbs.rs`,
//! `start_over.rs`).
//!
//! With the `test-hooks` feature, which only dev-dependencies (and stillroom-app's test-only `test-support`) turn on
//! (`fsio_faults_test_only`), a test can set `Faults` for paths under a folder of its own: the disk full, an I/O
//! error, a slow disk, or the file gone just before the call. Without it `check` is empty and inlined away, so a
//! shipped build calls `std::fs` exactly as before.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// What a call does, for a fault to pick its calls by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Opening a file to write it (create, truncate or append).
    Open,
    /// Bytes written into an open file (`Out::write`).
    Write,
    Rename,
    Link,
    /// Making a folder.
    Mkdir,
    /// Copying a file.
    Copy,
    /// Reading a whole file (a picture for its thumbnail, a stored file).
    Read,
    /// Removing a file or an empty folder (Start over, ADR 0028).
    Remove,
}

/// A file opened through `fsio`: writes go through `check` too, so a disk can fill mid-file.
#[derive(Debug)]
pub struct Out {
    file: File,
    #[cfg(feature = "test-hooks")]
    path: std::path::PathBuf,
}

impl Out {
    fn new(file: File, path: &Path) -> Out {
        #[cfg(not(feature = "test-hooks"))]
        let _ = path;
        Out {
            file,
            #[cfg(feature = "test-hooks")]
            path: path.to_path_buf(),
        }
    }

    /// `File::sync_all`: on disk before a rename, so a power cut never leaves a cut-off file under the real name.
    pub fn sync_all(&self) -> io::Result<()> {
        self.file.sync_all()
    }

    #[must_use]
    pub fn file(&self) -> &File {
        &self.file
    }
}

/// A zip's writer seeks back to fill in sizes (`export.rs`); a seek writes nothing, so no fault applies.
impl io::Seek for Out {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(feature = "test-hooks")]
        check(Op::Write, &self.path)?;
        self.file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// `options.open(path)`, for writing.
pub fn open(path: &Path, options: &OpenOptions) -> io::Result<Out> {
    check(Op::Open, path)?;
    options.open(path).map(|f| Out::new(f, path))
}

/// `File::create(path)`.
pub fn create(path: &Path) -> io::Result<Out> {
    open(path, OpenOptions::new().write(true).create(true).truncate(true))
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    check(Op::Rename, from)?;
    std::fs::rename(from, to)
}

pub fn hard_link(from: &Path, to: &Path) -> io::Result<()> {
    check(Op::Link, from)?;
    std::fs::hard_link(from, to)
}

pub fn create_dir(dir: &Path) -> io::Result<()> {
    check(Op::Mkdir, dir)?;
    std::fs::create_dir(dir)
}

pub fn create_dir_all(dir: &Path) -> io::Result<()> {
    check(Op::Mkdir, dir)?;
    std::fs::create_dir_all(dir)
}

pub fn copy(from: &Path, to: &Path) -> io::Result<u64> {
    check(Op::Copy, from)?;
    std::fs::copy(from, to)
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    check(Op::Read, path)?;
    std::fs::read(path)
}

/// Removes one file, or a symbolic link itself: the system call never follows a link, so nothing it points at goes.
pub fn remove_file(path: &Path) -> io::Result<()> {
    check(Op::Remove, path)?;
    std::fs::remove_file(path)
}

/// Removes a folder only when it is empty (`DirectoryNotEmpty` otherwise): never a tree.
pub fn remove_dir(dir: &Path) -> io::Result<()> {
    check(Op::Remove, dir)?;
    std::fs::remove_dir(dir)
}

/// The check every call here makes, for a caller that must make its system call itself (`trash::rename_new`'s
/// rename that never replaces).
pub fn before(op: Op, path: &Path) -> io::Result<()> {
    check(op, path)
}

/// A shipped build: no faults, nothing to look up.
#[cfg(not(feature = "test-hooks"))]
#[inline(always)]
#[allow(clippy::unnecessary_wraps, clippy::inline_always)] // the same shape as the test build's
fn check(_op: Op, _path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(feature = "test-hooks")]
use faults::check;
#[cfg(feature = "test-hooks")]
pub use faults::{Fault, Faults};

/// Tests only: faults set per folder, for every thread (the engine writes on tokio's and its own threads).
#[cfg(feature = "test-hooks")]
mod faults {
    use super::Op;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::Duration;

    /// What a matching call does instead of (or before) its work.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Fault {
        /// `ENOSPC`: the disk is full.
        Full,
        /// `EIO`: the drive failed.
        Io,
        /// The call waits this long, then runs.
        Slow(Duration),
        /// The file (the source of a rename, link or copy) is removed just before the call, which then runs.
        Vanish,
        /// The call fails with this OS error number (`EXDEV`, `EPERM`: a link a mount refuses).
        Errno(i32),
    }

    #[derive(Debug)]
    struct Rule {
        under: PathBuf,
        ops: Vec<Op>,
        /// Matching calls let through before the fault starts.
        skip: usize,
        /// Matching calls the fault still takes (`None`: every one).
        left: Option<usize>,
        fault: Fault,
        hits: usize,
    }

    static RULES: Mutex<Vec<Rule>> = Mutex::new(Vec::new());

    fn rules() -> std::sync::MutexGuard<'static, Vec<Rule>> {
        RULES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A set of faults for paths under one folder (a test's own temp folder, so tests running side by side never
    /// see each other's). They stay until this is dropped.
    #[derive(Debug)]
    pub struct Faults {
        under: PathBuf,
    }

    impl Faults {
        #[must_use]
        pub fn under(dir: &Path) -> Faults {
            Faults {
                under: dir.to_path_buf(),
            }
        }

        /// `fault` for calls of `ops` under the folder, after `skip` of them went through, `times` times (`None`:
        /// for good).
        pub fn add(&self, ops: &[Op], skip: usize, times: Option<usize>, fault: Fault) {
            rules().push(Rule {
                under: self.under.clone(),
                ops: ops.to_vec(),
                skip,
                left: times,
                fault,
                hits: 0,
            });
        }

        /// How many calls each fault of this set has taken, in the order they were added.
        #[must_use]
        pub fn hits(&self) -> Vec<usize> {
            rules()
                .iter()
                .filter(|r| r.under == self.under)
                .map(|r| r.hits)
                .collect()
        }

        /// Drops this set's faults now, as dropping it does.
        pub fn clear(&self) {
            rules().retain(|r| r.under != self.under);
        }
    }

    impl Drop for Faults {
        fn drop(&mut self) {
            self.clear();
        }
    }

    pub(super) fn check(op: Op, path: &Path) -> std::io::Result<()> {
        let fault = {
            let mut rules = rules();
            let Some(rule) = rules
                .iter_mut()
                .find(|r| path.starts_with(&r.under) && r.ops.contains(&op) && r.left != Some(0))
            else {
                return Ok(());
            };
            if rule.skip > 0 {
                rule.skip -= 1;
                return Ok(());
            }
            if let Some(left) = &mut rule.left {
                *left -= 1;
            }
            rule.hits += 1;
            rule.fault
        };
        match fault {
            Fault::Full => Err(std::io::Error::from_raw_os_error(
                rustix::io::Errno::NOSPC.raw_os_error(),
            )),
            Fault::Io => Err(std::io::Error::from_raw_os_error(rustix::io::Errno::IO.raw_os_error())),
            Fault::Slow(d) => {
                std::thread::sleep(d);
                Ok(())
            }
            Fault::Errno(n) => Err(std::io::Error::from_raw_os_error(n)),
            Fault::Vanish => {
                let _ = std::fs::remove_file(path);
                Ok(())
            }
        }
    }
}
