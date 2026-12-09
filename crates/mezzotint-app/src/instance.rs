//! One running window per user (ADR 0005), the listening half: the window's socket, reading what a later launch or
//! `mezzotint-cli download` hands over. The client half (the runtime folder, `hand_off`, the library's lock) is
//! mezzotint-core's `instance`, re-exported here.
//!
//! The socket is trusted no further than that: a message over `MAX_TEXT`, slower than `TIMEOUT`, without the version
//! line, or (on Linux) from another user is dropped without an answer. Messages are never logged.

pub use mezzotint_core::instance::{
    HELLO, HandOff, InstanceError, LIBRARY_BUSY, LibraryBusy, MAX_TEXT, OK, TIMEOUT, hand_off, library_busy,
    lock_library, runtime_dir, socket_path,
};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Connections read at once; more are dropped, so a flood can't make a thread each.
const MAX_CONNECTIONS: usize = 16;

/// The socket and its accept thread. Dropping it stops the thread and removes the socket file, if it is still the one
/// this listener made (a later instance may have replaced it after this one was taken for stale).
pub struct Listener {
    path: PathBuf,
    inode: (u64, u64),
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if fs::symlink_metadata(&self.path).is_ok_and(|m| (m.dev(), m.ino()) == self.inode) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Whether a Mezzotint listens in `dir`, asked without a message: it doesn't come forward (`--background` at login
/// leaves a running one alone). A connection that sends nothing is dropped unanswered there.
#[must_use]
pub fn running(dir: &Path) -> bool {
    UnixStream::connect(socket_path(dir)).is_ok()
}

/// Listens in `dir`: each message's arguments (after the version line) go to `tx`. A socket that answers means
/// Mezzotint is running (`Running`); one that doesn't is a leftover from a crash, replaced.
pub fn listen(dir: &Path, tx: async_channel::Sender<Vec<String>>) -> Result<Listener, InstanceError> {
    let path = socket_path(dir);
    let socket = match UnixListener::bind(&path) {
        Err(e) if e.kind() == ErrorKind::AddrInUse => {
            // only a socket nobody listens on is a crash's leftover; one that accepts but doesn't answer is a hung
            // Mezzotint, never replaced by a second engine
            // asked without a message, so a window already running isn't brought forward by the probe
            if running(dir) {
                return Err(InstanceError::Running);
            }
            fs::remove_file(&path)?;
            UnixListener::bind(&path)?
        }
        other => other?,
    };
    // set before any accept, whatever the umask made it
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let m = fs::symlink_metadata(&path)?;
    // ponytail: the accept loop polls every 50 ms so Drop can stop it without a wake-up connection
    socket.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::Builder::new()
        .name("mezzotint-instance".into())
        .spawn(move || accept_loop(&socket, &flag, &tx))?;
    Ok(Listener {
        path,
        inode: (m.dev(), m.ino()),
        stop,
        thread: Some(thread),
    })
}

fn accept_loop(socket: &UnixListener, stop: &AtomicBool, tx: &async_channel::Sender<Vec<String>>) {
    let open = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        match socket.accept() {
            Ok((s, _)) => {
                if open.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
                    open.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let (count, tx) = (open.clone(), tx.clone());
                // one thread each, so a client that stalls doesn't hold up the next
                let spawned = std::thread::Builder::new()
                    .name("mezzotint-instance".into())
                    .spawn(move || {
                        if let Some(args) = serve(s) {
                            let _ = tx.send_blocking(args);
                        }
                        count.fetch_sub(1, Ordering::Relaxed);
                    });
                if spawned.is_err() {
                    open.fetch_sub(1, Ordering::Relaxed);
                }
            }
            // nothing waiting (or a passing accept error, such as out of file handles): look again shortly
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Reads one message and answers `ok`; `None` (no answer) for anything over the size or time limits, malformed, or
/// from another user.
fn serve(mut s: UnixStream) -> Option<Vec<String>> {
    // macOS hands the listener's non-blocking mode on to accepted sockets
    s.set_nonblocking(false).ok()?;
    if !same_user(&s) {
        return None;
    }
    let deadline = Instant::now() + TIMEOUT;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16 << 10];
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())?;
        s.set_read_timeout(Some(left)).ok()?;
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > MAX_TEXT {
                    return None;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    let args = parse_message(&buf)?;
    s.set_write_timeout(Some(TIMEOUT)).ok()?;
    // the walkthrough driver's questions, answered here and never handed on (test-support builds only)
    #[cfg(feature = "test-support")]
    if let Some(reply) = crate::qa::socket::answer(&args) {
        s.write_all(reply.as_bytes()).ok()?;
        return None;
    }
    s.write_all(OK).ok()?;
    Some(args)
}

/// The arguments of a version-1 message, one per line.
fn parse_message(buf: &[u8]) -> Option<Vec<String>> {
    let body = std::str::from_utf8(buf).ok()?.strip_prefix(HELLO)?;
    Some(body.split_terminator('\n').map(String::from).collect())
}

/// The folder is the user's alone already; on Linux the peer's uid is checked too, in case it was opened up.
#[cfg(target_os = "linux")]
fn same_user(s: &UnixStream) -> bool {
    rustix::net::sockopt::socket_peercred(s).is_ok_and(|c| c.uid == rustix::process::getuid())
}

#[cfg(not(target_os = "linux"))]
fn same_user(_: &UnixStream) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::parse_message;

    #[test]
    fn messages_parse() {
        assert_eq!(parse_message(b"mezzotint 1\n"), Some(vec![]));
        assert_eq!(
            parse_message(b"mezzotint 1\na\n\nb\n"),
            Some(vec!["a".into(), String::new(), "b".into()])
        );
        assert_eq!(parse_message(b"mezzotint 2\na\n"), None);
        assert_eq!(parse_message(b"a\nb\n"), None);
        assert_eq!(parse_message(b"mezzotint 1\n\xff\n"), None);
    }
}
