//! "Open with" (M48, ADR 0042): a picture file named on a later launch's command line arrives over the socket as a
//! `file://` line and waits for the plain viewer (`loose_pending`), whatever the library's state, but never under
//! the cover; the window's title never names it.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::send::{Arrival, local_args};
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn open<'a>(
    cx: &'a mut TestAppContext,
    d: &tempfile::TempDir,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = common::library(d.path(), key, &[]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap().to_string())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k.to_string()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (view, cx) = start(cx, env(d.path(), &vars));
    frame(cx);
    (view, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn receive_file(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, path: &str) {
    let a = mezzotint_app::send::parse_args(&[format!("file://{path}")]);
    assert_eq!(a.open.as_deref(), Some(Path::new(path)));
    view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    frame(cx);
}

fn pending(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    view.read_with(cx, |app, _| app.loose_pending.clone())
}

/// A later launch's `file://` line, through the socket's channel as `main` sends it, waits for the plain viewer and
/// adds nothing to the arrivals.
#[gpui_kit::test]
fn socket_file_url_opens_pending(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, &d, None);
    let (tx, rx) = async_channel::unbounded::<Vec<String>>();
    let app = view.clone();
    cx.update(|_, cx| mezzotint_app::app::follow_socket(rx, app, cx));
    tx.send_blocking(vec!["file:///pictures/holiday%201.jpg".into()])
        .unwrap();
    frame(cx);
    assert_eq!(pending(&view, cx), Some(PathBuf::from("/pictures/holiday 1.jpg")));
    assert!(
        view.read_with(cx, |app, _| app.inbox.is_empty()),
        "nothing left waiting"
    );
    assert_eq!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::Galleries,
        "no arrivals panel"
    );
}

/// `main` turns a relative path the file manager passed into its canonical `file://` URL before hand-off; options,
/// links, addresses and text naming no file stay as they are.
#[test]
fn relative_path_made_absolute_before_hand_off() {
    let d = tempfile::tempdir().unwrap();
    let real = std::fs::canonicalize(d.path()).unwrap();
    std::fs::write(real.join("a b.png"), b"x").unwrap();
    std::fs::create_dir(real.join("folder.png")).unwrap();
    // relative to the process's working folder (not the test's to change): up to the root, then down
    let cwd = std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap();
    let up = "../".repeat(cwd.components().count() - 1);
    let rel_from_cwd = format!("./{up}{}", real.join("a b.png").strip_prefix("/").unwrap().display());
    let args: Vec<String> = [
        rel_from_cwd.as_str(),
        "--background",
        "-psn_0_1",
        "https://a.com/g/1",
        "mezzotint://send?urls=x",
        "file:///etc/hosts",
        "missing.png",
        real.join("folder.png").to_str().unwrap(),
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let got = local_args(args.clone());
    let want = url::Url::from_file_path(real.join("a b.png")).unwrap().to_string();
    assert_eq!(got[0], want);
    assert!(
        got[0].starts_with("file:///") && got[0].contains("a%20b.png"),
        "{}",
        got[0]
    );
    assert_eq!(got[1..], args[1..], "the rest unchanged");
    assert_eq!(
        mezzotint_app::send::parse_args(&got[..1]).open,
        Some(real.join("a b.png")),
        "and the window opens it"
    );
}

/// Under quick-hide's cover a picture waits in the inbox like an address; it opens once the cover comes down.
#[gpui_kit::test]
fn open_waits_behind_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, &d, None);
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    receive_file(&view, cx, "/p/a.png");
    assert!(view.read_with(cx, |app, _| app.hidden), "the cover stays up");
    assert_eq!(pending(&view, cx), None, "nothing opens under the cover");
    assert_eq!(
        view.read_with(cx, |app, _| app.inbox.open.clone()),
        Some(PathBuf::from("/p/a.png"))
    );
    receive_file(&view, cx, "/p/b.png");
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert_eq!(pending(&view, cx), Some(PathBuf::from("/p/b.png")), "the newer one");
    assert_eq!(view.read_with(cx, |app, _| app.inbox.open.clone()), None);
}

/// A locked library doesn't hold a picture back: the plain viewer needs no library.
#[gpui_kit::test]
fn open_while_locked_still_shown(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, &d, Some(K1));
    assert!(view.read_with(cx, |app, _| app.library.is_some()), "opened");
    view.update(cx, MezzotintApp::lock);
    frame(cx);
    receive_file(&view, cx, "/p/a.jpg");
    assert_eq!(pending(&view, cx), Some(PathBuf::from("/p/a.jpg")));
    assert!(
        view.read_with(cx, |app, _| matches!(app.screen, Screen::KeyNeeded { .. })
            && app.library.is_none()),
        "still locked"
    );
}

/// The picture's name never reaches the window's title.
#[gpui_kit::test]
fn title_stays_mezzotint(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, &d, None);
    receive_file(&view, cx, "/p/SecretHoliday.png");
    assert!(pending(&view, cx).is_some());
    cx.update(|window, _| assert!(!window.window_title().contains("Secret")));
    assert_eq!(mezzotint_app::privacy::TITLE, "Mezzotint");
    let opened = mezzotint_app::app::window_options().titlebar.and_then(|t| t.title);
    assert_eq!(opened.as_deref(), Some("Mezzotint"));
    // an arrival with nothing else in it isn't "empty": it isn't taken for a plain second launch
    let a = Arrival {
        open: Some(PathBuf::from("/p/x.png")),
        ..Arrival::default()
    };
    assert!(!a.is_empty());
}
