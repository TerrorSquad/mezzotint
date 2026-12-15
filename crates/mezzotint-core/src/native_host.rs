//! The browser extension's native-messaging host (ADR 0042's way in for the extension, M48 decision 6). The host is the
//! `mezzotint` program itself, started by Firefox or Chrome with their own arguments (`launched_by_browser`): it reads
//! one framed message, keeps only its web addresses, hands them to the running window over the one-engine socket
//! (`instance::hand_off`), writes one framed answer and exits. It never opens a window, starts an engine, opens a
//! file or prints anything but frames: stdout is the browser's channel.
//!
//! What arrives is as hostile as a `mezzotint://` link: the frame is capped at `send::MAX_TEXT`, the addresses go
//! through `send::parse_args`, and only its `addresses` are handed on. A local picture it would open (`open`) and
//! anything that isn't `http(s)` are dropped and counted, so nothing from a web page can make the window open a file.

use crate::instance::{self, HandOff};
use crate::send::{self, MAX_TEXT};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::path::Path;

/// The host's name, as the extension asks for it and as the manifests are named (`<name>.json`).
pub const HOST_NAME: &str = "io.github.terrorsquad.mezzotint";
/// The Firefox extension's id: the one extension Firefox's manifest allows, and Firefox's second argument.
pub const FIREFOX_ID: &str = "mezzotint@terrorsquad.github.io";

/// Whether these arguments (the program's name left out) are a browser starting its native host: Chrome passes the
/// caller's origin alone (`chrome-extension://<id>/`), Firefox the manifest's path and then the extension's id. Any
/// other shape (an address, a `mezzotint://` link, `--background`) is an ordinary launch.
#[must_use]
pub fn launched_by_browser(args: &[String]) -> bool {
    match args {
        [origin] => origin.starts_with("chrome-extension://"),
        [_, id] => id == FIREFOX_ID,
        _ => false,
    }
}

#[derive(Debug)]
pub enum FrameError {
    /// The length said more than `MAX_TEXT`: nothing of it was read.
    TooBig(u32),
    Io(io::Error),
}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooBig(n) => write!(f, "a message of {n} bytes is over the {MAX_TEXT} allowed"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// One message as browsers frame them: a 4-byte length in the machine's own byte order, then that many bytes. A
/// length over `MAX_TEXT` is refused before anything is read or allocated.
pub fn read_frame(r: &mut impl Read) -> Result<Vec<u8>, FrameError> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_ne_bytes(len);
    if len as usize > MAX_TEXT {
        return Err(FrameError::TooBig(len));
    }
    let mut body = vec![0u8; len as usize];
    r.read_exact(&mut body)?;
    Ok(body)
}

/// Writes `body` framed as `read_frame` reads it, and flushes.
pub fn write_frame(w: &mut impl Write, body: &[u8]) -> io::Result<()> {
    let len = u32::try_from(body.len()).map_err(|_| io::Error::other("message too long"))?;
    w.write_all(&len.to_ne_bytes())?;
    w.write_all(body)?;
    w.flush()
}

/// What the extension sends: the addresses and nothing else.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    urls: Vec<String>,
}

fn refused(why: &str) -> Value {
    json!({ "ok": false, "why": why })
}

/// The answer to one message: `{"ok":true,"sent":n,"ignored":m}` once the running window has the addresses, else
/// `{"ok":false,"why":…}` with `not-running` (nothing on the socket: the extension falls back to the link, which
/// starts Mezzotint), `no-answer` (a hung window), `no-socket` (no runtime folder, `dir` None) or `bad-message`
/// (not `{"urls":[strings]}`). `ignored` counts what was dropped: not a web address, a local file, over the caps. With
/// no address left nothing is handed on (an empty hand-off would only bring the window forward).
#[must_use]
pub fn answer(msg: &[u8], dir: Option<&Path>) -> Value {
    let Ok(Message { urls }) = serde_json::from_slice::<Message>(msg) else {
        return refused("bad-message");
    };
    let arrival = send::parse_args(&urls);
    // a picture to open comes only from the window's own command line, never from a browser: every one is dropped
    // (parse_args keeps only the last, so they are counted one by one)
    let files = urls
        .iter()
        .filter(|u| send::parse_args(std::slice::from_ref(*u)).open.is_some())
        .count();
    let ignored = arrival.ignored + files;
    let addresses = arrival.addresses;
    if addresses.is_empty() {
        return json!({ "ok": true, "sent": 0, "ignored": ignored });
    }
    let Some(dir) = dir else {
        return refused("no-socket");
    };
    let sent = instance::message(&addresses).1;
    match instance::hand_off(dir, &addresses) {
        HandOff::Delivered => json!({ "ok": true, "sent": sent, "ignored": ignored + addresses.len() - sent }),
        HandOff::NotRunning => refused("not-running"),
        HandOff::NoAnswer => refused("no-answer"),
    }
}

/// The host's whole run: one message read from `input`, one answer written to `output`, nothing else written. The exit
/// code: 0 once an answer is written, 1 when the browser closed the pipe or it couldn't be written.
pub fn serve(mut input: impl Read, mut output: impl Write, dir: Option<&Path>) -> i32 {
    let reply = match read_frame(&mut input) {
        Ok(msg) => answer(&msg, dir),
        Err(FrameError::TooBig(_)) => refused("bad-message"),
        Err(FrameError::Io(_)) => return 1,
    };
    match write_frame(&mut output, reply.to_string().as_bytes()) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}
