//! The browser extension's native host: browsers' frames both ways, the two launch shapes and nothing else, only web
//! addresses handed to the running window (never a file), and nothing written but the one answer's frame.
#![allow(clippy::unwrap_used)]

use mezzotint_core::instance::{HELLO, OK, socket_path};
use mezzotint_core::native_host::{
    FIREFOX_ID, FrameError, answer, launched_by_browser, read_frame, serve, write_frame,
};
use mezzotint_core::send::MAX_TEXT;
use serde_json::{Value, json};
use std::io::{Cursor, Read, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;

/// A listener standing in for the running window: the one message it reads, answered `ok`.
fn window(runtime: &Path) -> std::thread::JoinHandle<String> {
    let socket = UnixListener::bind(socket_path(runtime)).unwrap();
    std::thread::spawn(move || {
        let (mut s, _) = socket.accept().unwrap();
        let mut buf = String::new();
        s.read_to_string(&mut buf).unwrap();
        s.write_all(OK).unwrap();
        buf
    })
}

fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    write_frame(&mut out, body).unwrap();
    out
}

fn urls(list: &[&str]) -> Vec<u8> {
    json!({ "urls": list }).to_string().into_bytes()
}

#[test]
fn frames_round_trip() {
    for body in [&b""[..], b"{\"urls\":[]}", &vec![7u8; 70_000]] {
        let framed = frame(body);
        assert_eq!(framed.len(), body.len() + 4);
        assert_eq!(&framed[..4], &u32::try_from(body.len()).unwrap().to_ne_bytes());
        assert_eq!(read_frame(&mut Cursor::new(framed)).unwrap(), body);
    }
    // a frame cut short is an error, never half a message
    let mut short = frame(b"{\"urls\":[]}");
    short.pop();
    assert!(matches!(read_frame(&mut Cursor::new(short)), Err(FrameError::Io(_))));
}

#[test]
fn oversized_frame_refused() {
    let at_cap = vec![b' '; MAX_TEXT];
    assert_eq!(read_frame(&mut Cursor::new(frame(&at_cap))).unwrap().len(), MAX_TEXT);
    // only the length is read: no buffer of the size claimed is ever made
    let claim = u32::try_from(MAX_TEXT + 1).unwrap().to_ne_bytes();
    assert!(matches!(
        read_frame(&mut Cursor::new(claim.to_vec())),
        Err(FrameError::TooBig(n)) if n as usize == MAX_TEXT + 1
    ));
    let mut out = Vec::new();
    assert_eq!(serve(Cursor::new(u32::MAX.to_ne_bytes().to_vec()), &mut out, None), 0);
    let reply: Value = serde_json::from_slice(&read_frame(&mut Cursor::new(out)).unwrap()).unwrap();
    assert_eq!(reply, json!({ "ok": false, "why": "bad-message" }));
}

#[test]
fn launched_by_browser_shapes() {
    let args = |a: &[&str]| a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    // Chrome: the caller's origin alone
    assert!(launched_by_browser(&args(&[
        "chrome-extension://abcdefghijklmnopabcdefghijklmnop/"
    ])));
    // Firefox: the manifest's path, then the extension's id
    assert!(launched_by_browser(&args(&[
        "/home/u/.mozilla/native-messaging-hosts/io.github.terrorsquad.mezzotint.json",
        FIREFOX_ID
    ])));
    for ordinary in [
        args(&[]),
        args(&["mezzotint://send?urls=https%3A%2F%2Fexample.org%2Fg%2F1"]),
        args(&["https://example.org/g/1"]),
        args(&["--background"]),
        args(&["/tmp/a.png"]),
        args(&["chrome-extension://x/", "https://example.org/"]),
        args(&["https://example.org/", "another@extension"]),
        args(&["/x.json", FIREFOX_ID, "more"]),
    ] {
        assert!(!launched_by_browser(&ordinary), "{ordinary:?}");
    }
}

#[test]
fn hands_web_addresses_to_running() {
    let d = tempfile::tempdir().unwrap();
    let got = window(d.path());
    let reply = answer(
        &urls(&[
            "https://example.org/g/1",
            "https://example.org/g/1",
            "http://example.org/g/2",
        ]),
        Some(d.path()),
    );
    assert_eq!(reply, json!({ "ok": true, "sent": 2, "ignored": 0 }));
    assert_eq!(
        got.join().unwrap(),
        format!("{HELLO}https://example.org/g/1\nhttp://example.org/g/2\n")
    );
}

#[test]
fn never_hands_a_file() {
    let d = tempfile::tempdir().unwrap();
    let picture = d.path().join("a.png");
    std::fs::write(&picture, b"png").unwrap();
    let file_url = format!("file://{}", picture.display());
    let got = window(d.path());
    let reply = answer(
        &urls(&[
            &file_url,
            picture.to_str().unwrap(),
            "javascript:alert(1)",
            "https://example.org/g/1",
        ]),
        Some(d.path()),
    );
    assert_eq!(reply, json!({ "ok": true, "sent": 1, "ignored": 3 }));
    assert_eq!(got.join().unwrap(), format!("{HELLO}https://example.org/g/1\n"));
    // nothing but files: each counted, nothing handed on, the socket isn't even opened
    let other = format!("file://{}", d.path().join("b.jpg").display());
    let reply = answer(&urls(&[&file_url, &other]), Some(Path::new("/nonexistent")));
    assert_eq!(reply, json!({ "ok": true, "sent": 0, "ignored": 2 }));
}

#[test]
fn not_running_says_so() {
    let d = tempfile::tempdir().unwrap();
    let msg = urls(&["https://example.org/g/1"]);
    assert_eq!(
        answer(&msg, Some(d.path())),
        json!({ "ok": false, "why": "not-running" })
    );
    assert_eq!(answer(&msg, None), json!({ "ok": false, "why": "no-socket" }));
    // accepted but never answered: a hung window
    let socket = UnixListener::bind(socket_path(d.path())).unwrap();
    let held = std::thread::spawn(move || {
        let (s, _) = socket.accept().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(3));
        drop(s);
    });
    assert_eq!(answer(&msg, Some(d.path())), json!({ "ok": false, "why": "no-answer" }));
    held.join().unwrap();
}

#[test]
fn bad_json_is_bad_message() {
    let d = tempfile::tempdir().unwrap();
    for bad in [
        &b"not json"[..],
        b"",
        b"[]",
        b"{}",
        b"{\"urls\":\"https://example.org/\"}",
        b"{\"urls\":[1]}",
        b"{\"urls\":[],\"cookies\":[]}",
        b"\xff\xfe",
    ] {
        assert_eq!(
            answer(bad, Some(d.path())),
            json!({ "ok": false, "why": "bad-message" }),
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
}

#[test]
fn writes_nothing_but_frames() {
    let d = tempfile::tempdir().unwrap();
    let got = window(d.path());
    let mut out = Vec::new();
    let input = frame(&urls(&["https://example.org/g/1"]));
    assert_eq!(serve(Cursor::new(input), &mut out, Some(d.path())), 0);
    got.join().unwrap();
    let mut cursor = Cursor::new(out);
    let reply: Value = serde_json::from_slice(&read_frame(&mut cursor).unwrap()).unwrap();
    assert_eq!(reply, json!({ "ok": true, "sent": 1, "ignored": 0 }));
    assert_eq!(
        usize::try_from(cursor.position()).unwrap(),
        cursor.get_ref().len(),
        "one frame and nothing after"
    );
    // the browser closed the pipe before a message: nothing written at all
    let mut out = Vec::new();
    assert_eq!(serve(Cursor::new(Vec::new()), &mut out, Some(d.path())), 1);
    assert_eq!(out, Vec::<u8>::new());
}
