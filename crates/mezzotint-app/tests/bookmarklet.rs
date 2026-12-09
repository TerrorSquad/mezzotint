//! The Send to Mezzotint bookmarklet: its script for each pattern, and run on fake pages (by node, through
//! tools/bookmarklet-run.mjs) what it sends, which `send::parse_send` accepts. Plus the Downloads screen's section:
//! Copy bookmarklet, and the pattern remembered.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Focusable as _, TestAppContext, VisualTestContext};
use mezzotint_app::app::Screen;
use mezzotint_app::bookmarklet::{DEFAULT_PATTERN, TARGET, bookmarklet_code, encode_uri_component};
use mezzotint_app::send::parse_send;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The address `code` sends the browser to on a fake page; None (skipped) when node is missing, a failure on CI.
fn run(code: &str, here: &str, hrefs: &str) -> Option<String> {
    if Command::new("node").arg("--version").output().is_err() {
        assert!(std::env::var("CI").is_err(), "CI needs node");
        println!("skipped: node missing");
        return None;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("node")
        .arg(root.join("tools/bookmarklet-run.mjs"))
        .args([code, here, hrefs])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    Some(String::from_utf8(out.stdout).unwrap())
}

/// The script for each pattern (`snapshots/it__bookmarklet__code@<n>.snap`).
#[test]
fn bookmarklet_code_is_fixed() {
    for (n, pattern) in [
        "/gallery/{id}",
        "/gallery/{id}?x",
        "",
        HOSTILE[0],
        HOSTILE[1],
        HOSTILE[2],
    ]
    .into_iter()
    .enumerate()
    {
        let code = bookmarklet_code(pattern);
        assert_eq!(
            code.matches(&encode_uri_component(&format!("\"{TARGET}\""))).count(),
            1,
            "{pattern}"
        );
        insta::assert_snapshot!(format!("code@{n}"), code, pattern);
    }
}

/// Patterns that would break out of the script if they weren't escaped: quotes and a backslash, a JS injection, and
/// non-ASCII text.
const HOSTILE: [&str; 3] = [r#"a"b\c'd/{id}"#, r#""+alert(1)+"/{id}"#, "/galería/{id}/ü"];

/// Our code run on a fake page, then read as a link.
fn sent(code: &str, here: &str, hrefs: &[&str]) -> Option<Vec<String>> {
    let out = run(code, here, &json!(hrefs).to_string())?;
    let arrival = parse_send(&out);
    assert_eq!(arrival.ignored, 0, "{out}");
    Some(arrival.addresses)
}

#[test]
fn bookmarklet_runs() {
    let code = bookmarklet_code("/gallery/{id}");
    let Some(list) = sent(
        &code,
        "https://pics.example/popular?page=2",
        &[
            "/gallery/12",
            "/gallery/7",
            "https://pics.example/gallery/12",
            "/gallery/7#top",
            "/user/5",
            "https://other.example/gallery/99",
            "/gallery/x",
        ],
    ) else {
        return;
    };
    assert_eq!(
        list,
        ["https://pics.example/gallery/12", "https://pics.example/gallery/7"]
    );
    let g = "https://pics.example/gallery/5";
    assert_eq!(sent(&code, g, &["/gallery/6", "/gallery/7"]).unwrap(), [g]);
    let about = "https://pics.example/about";
    assert_eq!(sent(&code, about, &["/contact"]).unwrap(), [about]);
    let folder = "https://pics.example/showfavorites.php?userid=4&folderid=9";
    assert_eq!(sent(&code, folder, &["/gallery/6", "/photo/7"]).unwrap(), [folder]);
    // a hostile pattern stays text: the script runs (the harness has no `alert`, so an injection would throw) and,
    // matching nothing, sends the page itself
    for pattern in HOSTILE {
        let code = bookmarklet_code(pattern);
        let page = "https://pics.example/popular";
        assert_eq!(
            sent(&code, page, &["/gallery/1", "/galería/2/ü"]).unwrap(),
            [page],
            "{pattern}"
        );
    }
    // a pattern of what a link really is still finds it, even with characters a regex treats specially
    let code = bookmarklet_code("/a.b/{id}?x=(1)");
    let list = sent(&code, "https://pics.example/", &["/a.b/3?x=(1)", "/aXb/4?x=(1)"]).unwrap();
    assert_eq!(list, ["https://pics.example/a.b/3?x=(1)"]);
    for organizer in [
        "https://pics.example/organizer/5/my-faves",
        "https://pics.example/organizer/5?page=2",
    ] {
        assert_eq!(
            sent(&code, organizer, &["/gallery/6", "/gallery/7"]).unwrap(),
            [organizer]
        );
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frame(cx);
}

fn on_downloads<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
) -> (
    gpui_kit::Entity<mezzotint_app::app::MezzotintApp>,
    &'a mut VisualTestContext,
) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frame(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    click(cx, "send-help");
    assert!(
        cx.update(|window, _| window.try_find("bookmarklet-copy").is_some()),
        "the section opens"
    );
    (view, cx)
}

#[gpui_kit::test]
fn copy_writes_clipboard(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let (_view, cx) = on_downloads(cx, &data, d.path());
    click(cx, "bookmarklet-copy");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, bookmarklet_code(DEFAULT_PATTERN));
}

#[gpui_kit::test]
fn pattern_remembered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let prefs = data.join("stillroom/prefs.json");
    std::fs::create_dir_all(prefs.parent().unwrap()).unwrap();
    let sites = json!({ "127.0.0.1": { "imageConcurrency": 1 } });
    std::fs::write(&prefs, json!({ "sites": sites, "blur": true }).to_string()).unwrap();
    let (view, cx) = on_downloads(cx, &data, d.path());
    let input = view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).pattern.clone()
    });
    // typed (set_value never says it changed): after the default it was shown with
    cx.update(|window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    cx.simulate_input("?x");
    let mut saved = Value::Null;
    for _ in 0..100 {
        cx.run_until_parked();
        saved = serde_json::from_slice(&std::fs::read(&prefs).unwrap()).unwrap();
        if saved["galleryPattern"] == "/gallery/{id}?x" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(saved["galleryPattern"], "/gallery/{id}?x");
    assert_eq!(saved["sites"], sites, "the engine's keys stay");
    assert_eq!(saved["blur"], true, "so do the other prefs");
    frame(cx);
    click(cx, "bookmarklet-copy");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, bookmarklet_code("/gallery/{id}?x"));
}
