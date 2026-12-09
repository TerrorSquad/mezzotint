//! One engine per user (ADR 0005), the client half: the runtime folder and its socket, handing addresses to the
//! Mezzotint already running there, and the library's lock. A later window launch and `mezzotint-cli download` both
//! hand off through `hand_off`; the listening half is the window's (`mezzotint-app`'s `instance::listen`). There is
//! no TCP port and no local web server.
//!
//! The socket is trusted no further than that: a message over `MAX_TEXT`, slower than `TIMEOUT`, without the version
//! line, or (on Linux) from another user is dropped without an answer. Messages are never logged.

use crate::paths::OWN_DIR;
pub use crate::send::MAX_TEXT;
use std::fs::{self, DirBuilder};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a write, a read or a whole message may take, on either side.
pub const TIMEOUT: Duration = Duration::from_secs(2);
/// The first line of a message: the wire format's version.
pub const HELLO: &str = "mezzotint 1\n";
/// The listener's whole answer to a message it took.
pub const OK: &[u8] = b"ok\n";
/// `sun_path`'s size, the trailing NUL included: a socket path must be shorter.
const SUN_PATH: usize = if cfg!(target_os = "macos") { 104 } else { 108 };

#[derive(Debug)]
pub enum InstanceError {
    /// The runtime folder isn't the user's alone.
    Unsafe(String),
    /// Another Mezzotint is on the socket (answering, or hung).
    Running,
    Io(std::io::Error),
}

impl From<std::io::Error> for InstanceError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl std::fmt::Display for InstanceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsafe(why) => write!(f, "{why}"),
            Self::Running => write!(f, "Mezzotint is already running"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// The folder the socket lives in: `MEZZOTINT_RUNTIME_DIR` (tests), else `$XDG_RUNTIME_DIR`, else the fallback
/// (`fallback_dir`). Whichever it is, it must be a real folder (not a link), ours, and 0700, else `Unsafe`: someone else
/// able to open it could read what is sent or plant a socket of their own. A shared temp folder could hold one someone
/// else made first.
pub fn runtime_dir(env: &impl Fn(&str) -> Option<String>) -> Result<PathBuf, InstanceError> {
    let set = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let uid = rustix::process::getuid().as_raw();
    let dir = set("MEZZOTINT_RUNTIME_DIR")
        .or_else(|| set("XDG_RUNTIME_DIR"))
        .map_or_else(|| fallback_dir(env, uid), Ok)?;
    // bind would fail with a bare "invalid argument"; this says why
    let socket = socket_path(&dir);
    if socket.as_os_str().len() >= SUN_PATH {
        return Err(InstanceError::Unsafe(format!(
            "the socket path {} is longer than the system allows ({} bytes)",
            socket.display(),
            SUN_PATH - 1
        )));
    }
    let mut builder = DirBuilder::new();
    // the macOS fallback's parents (~/Library/Caches) may be missing in a bare home
    builder.mode(0o700).recursive(cfg!(target_os = "macos"));
    let existed = fs::symlink_metadata(&dir).is_ok();
    match builder.create(&dir) {
        // made here: 0700 whatever the umask did to it
        Ok(()) if !existed => fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?,
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    // ponytail: checked here, bound later; on a temp folder without the sticky bit someone could swap the folder in
    // between. Every usual temp folder is sticky; an fd-relative bind (bindat) would close it if one isn't.
    // not followed: a link someone else planted would point the socket wherever they like
    let m = fs::symlink_metadata(&dir)?;
    if !m.is_dir() || m.uid() != uid || m.mode() & 0o777 != 0o700 {
        return Err(InstanceError::Unsafe(format!(
            "{} isn't a folder only this user can open",
            dir.display()
        )));
    }
    Ok(dir)
}

/// Without a runtime folder from the session: on Linux `<temp>/mezzotint-<uid>`. On macOS a fixed folder in the
/// user's caches (`~/Library/Caches/mezzotint`), since `$TMPDIR` can differ between a Terminal launch and one from
/// macOS's launch service, and the two must find the same socket.
fn fallback_dir(env: &impl Fn(&str) -> Option<String>, uid: u32) -> Result<PathBuf, InstanceError> {
    let set = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        let home = set("HOME")
            .filter(|h| h.is_absolute())
            .ok_or_else(|| InstanceError::Unsafe("HOME isn't set, so there is no folder for the socket".into()))?;
        return Ok(home.join("Library/Caches/mezzotint"));
    }
    Ok(set("TMPDIR")
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("mezzotint-{uid}")))
}

#[must_use]
pub fn socket_path(dir: &Path) -> PathBuf {
    dir.join("mezzotint.sock")
}

#[derive(Debug, PartialEq, Eq)]
pub enum HandOff {
    /// The running Mezzotint has the addresses.
    Delivered,
    /// Nothing listens: this launch is the one.
    NotRunning,
    /// Something accepted but didn't answer in time: a hung Mezzotint, which must not get a second engine beside it.
    NoAnswer,
}

/// The message `hand_off` sends for `args`, and how many of them it carries. Arguments with a newline can't be framed
/// and are left out; the listener drops a message over `MAX_TEXT` whole, so the ones after the first that wouldn't
/// fit are left out instead.
#[must_use]
pub fn message(args: &[String]) -> (String, usize) {
    let mut msg = String::from(HELLO);
    let mut n = 0;
    for a in args.iter().filter(|a| !a.contains('\n')) {
        if msg.len() + a.len() + 1 > MAX_TEXT {
            break;
        }
        msg.push_str(a);
        msg.push('\n');
        n += 1;
    }
    (msg, n)
}

/// Sends `args` to the Mezzotint listening in `dir`. Arguments with a newline can't be framed and are left out.
#[must_use]
pub fn hand_off(dir: &Path, args: &[String]) -> HandOff {
    let path = socket_path(dir);
    // a socket someone else made isn't Mezzotint: nothing is sent to it
    if fs::symlink_metadata(&path).is_ok_and(|m| m.uid() != rustix::process::getuid().as_raw()) {
        return HandOff::NotRunning;
    }
    // ponytail: connect has no timeout; a listener whose backlog is full could hold it. A non-blocking connect
    // polled for TIMEOUT would bound it if that ever shows up.
    let Ok(mut s) = UnixStream::connect(&path) else {
        // no socket, a stale one (refused), or one we can't open: nobody to hand to
        return HandOff::NotRunning;
    };
    let (msg, _) = message(args);
    let sent = s.set_write_timeout(Some(TIMEOUT)).is_ok()
        && s.write_all(msg.as_bytes()).is_ok()
        && s.shutdown(std::net::Shutdown::Write).is_ok();
    if !sent || s.set_read_timeout(Some(TIMEOUT)).is_err() {
        return HandOff::NoAnswer;
    }
    let mut answer = Vec::new();
    match s.take(OK.len() as u64 + 1).read_to_end(&mut answer) {
        Ok(_) if answer == OK => HandOff::Delivered,
        _ => HandOff::NoAnswer,
    }
}

/// Shown, or printed, when another Mezzotint process holds the library.
pub const LIBRARY_BUSY: &str = "This library is open in another Mezzotint window";

/// Another Mezzotint process holds the library's lock.
#[derive(Debug, PartialEq, Eq)]
pub struct LibraryBusy;

/// The library's advisory lock, `<data>/stillroom/lock` (empty: the lock is the point), held as long as the library is
/// open so two processes never run an engine on it, even when the socket couldn't be used or two launches raced for a
/// stale one. `Ok(None)`: the folder can't take locks (some network drives), so it opens unguarded rather than not at
/// all. Called only once the key has opened the library: a locked one gets nothing written. `stillroom/` is made with
/// `create_dir`, so a data folder that vanished is never recreated around it.
pub fn lock_library(data_dir: &Path) -> Result<Option<fs::File>, LibraryBusy> {
    let own = data_dir.join(OWN_DIR);
    if let Err(e) = fs::create_dir(&own)
        && e.kind() != ErrorKind::AlreadyExists
    {
        eprintln!("mezzotint: the library can't be locked against a second Mezzotint: {e}");
        return Ok(None);
    }
    let opened = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(own.join("lock"));
    let file = match opened {
        Ok(f) => f,
        Err(e) => {
            eprintln!("mezzotint: the library can't be locked against a second Mezzotint: {e}");
            return Ok(None);
        }
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Err(LibraryBusy),
        Err(fs::TryLockError::Error(e)) => {
            eprintln!("mezzotint: the library can't be locked against a second Mezzotint: {e}");
            Ok(None)
        }
    }
}

/// Whether another process holds `data_dir`'s lock, looked at without writing anything: no lock file means nobody.
#[must_use]
pub fn library_busy(data_dir: &Path) -> bool {
    fs::File::open(data_dir.join(OWN_DIR).join("lock"))
        .is_ok_and(|f| matches!(f.try_lock(), Err(fs::TryLockError::WouldBlock)))
}
