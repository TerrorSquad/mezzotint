//! Paste many (ADR 0018): a block of text pasted into the Downloads box, or a list of addresses opened from a file,
//! goes to the arrivals panel: its addresses once each, those a definition or the page reader recognises ticked,
//! nothing requested until Download. One address alone stays in the box.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::arrivals::ArrivalsView;
use mezzotint_app::downloads::DownloadsView;
use mezzotint_app::send::MAX_TEXT;
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn fixture() -> Fixture {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    Fixture { site, data, d, _rt: rt }
}

fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frame(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    (view, cx)
}

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(TestWindowExt::render_frame);
    }
    cx.run_until_parked();
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<DownloadsView> {
    view.read_with(cx, |app, _| app.downloads_view.clone()).unwrap()
}

fn panel(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<ArrivalsView> {
    let s = screen(view, cx);
    s.read_with(cx, |v, _| v.arrivals.clone())
}

/// The panel's rows as (address, ticked).
fn rows(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<(String, bool)> {
    panel(view, cx).read_with(cx, |p, _| p.rows.iter().map(|r| (r.url.clone(), r.ticked)).collect())
}

fn box_text(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    let input = screen(view, cx).read_with(cx, |v, _| v.input.clone());
    input.read_with(cx, |s, _| s.value().to_string())
}

/// Pastes `text` into the Downloads box as the keyboard does (the clipboard, then ctrl-v / cmd-v).
fn paste(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, text: &str) {
    let input = screen(view, cx).read_with(cx, |v, _| v.input.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" });
    frame(cx);
}

#[gpui_kit::test]
fn paste_opens_arrivals(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    // /gallery/<n> is the page reader's default gallery pattern; /elsewhere isn't any gallery
    let (known, other) = (f.site.url("/gallery/7"), f.site.url("/elsewhere/page"));
    let text = format!("Two I liked: <{known}>, and {other}. Also {known} again.\nThanks!");
    paste(&view, cx, &text);
    assert_eq!(
        rows(&view, cx),
        [(known.clone(), true), (other.clone(), false)],
        "once each, the recognised one ticked"
    );
    assert_eq!(box_text(&view, cx), "", "the paste went to the panel, not the box");
    let header = panel(&view, cx).read_with(cx, |p, _| p.pasted);
    assert!(header);
    assert!(cx.debug_bounds("arrived-header").is_some());
    std::thread::sleep(Duration::from_millis(200));
    assert!(f.site.hits().is_empty(), "nothing requested before Download");

    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("arrived-download", cx);
    });
    frame(cx);
    let dl = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    assert!(dl.wait_idle(Duration::from_secs(20)), "{:?}", dl.snapshot());
    let asked: Vec<String> = f.site.hits().into_iter().map(|h| h.path_and_query).collect();
    assert!(asked.iter().any(|p| p == "/gallery/7"), "{asked:?}");
    assert!(
        !asked.iter().any(|p| p.starts_with("/elsewhere")),
        "unticked stays: {asked:?}"
    );
    assert_eq!(rows(&view, cx), [(other, false)]);

    // one address alone stays in the box, as typed
    paste(&view, cx, &f.site.url("/gallery/8"));
    assert_eq!(box_text(&view, cx), f.site.url("/gallery/8"));
    assert_eq!(rows(&view, cx).len(), 1, "the panel is as it was");
}

#[gpui_kit::test]
fn open_list_file(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let list = f.d.path().join("list.txt");
    let urls: Vec<String> = (1..=3).map(|n| f.site.url(&format!("/gallery/{n}"))).collect();
    std::fs::write(&list, format!("# my list\n{}\nnot an address\n", urls.join("\n"))).unwrap();
    cx.update(TestWindowExt::render_frame);
    cx.update(|window, cx| {
        window.dispatch_action(Box::new(mezzotint_app::actions::OpenAddressList), cx);
    });
    cx.simulate_path_prompt_response(move |o| {
        assert!(o.files && !o.directories && !o.multiple);
        Some(vec![list.clone()])
    });
    frame(cx);
    let want: Vec<(String, bool)> = urls.iter().map(|u| (u.clone(), true)).collect();
    assert_eq!(rows(&view, cx), want);
    assert!(f.site.hits().is_empty(), "nothing requested before Download");

    // a file over the cap is refused whole, and one with no address says so
    let big = f.d.path().join("big.txt");
    std::fs::write(&big, "x".repeat(MAX_TEXT + 1)).unwrap();
    let empty = f.d.path().join("empty.txt");
    std::fs::write(&empty, "nothing here").unwrap();
    for (file, want) in [
        (big, "That file is bigger than 1 MB".to_string()),
        (empty, mezzotint_app::downloads::NO_ADDRESSES.to_string()),
    ] {
        cx.update(|window, cx| {
            window.dispatch_action(Box::new(mezzotint_app::actions::OpenAddressList), cx);
        });
        cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
        frame(cx);
        let problem = screen(&view, cx).read_with(cx, |v, _| v.problem.clone());
        assert_eq!(problem.as_deref(), Some(want.as_str()));
    }
    assert_eq!(rows(&view, cx).len(), 3, "the list stays as it was");
}

/// A paste over a selection keeps the selected text in the box (the box as it was), and a composed character (an
/// IME commit, sent as one edit of the whole text) never moves the addresses already typed.
#[gpui_kit::test]
fn paste_over_selection_and_ime(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let input = screen(&view, cx).read_with(cx, |v, _| v.input.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("keep me");
    frame(cx);
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    let two = format!("{}\n{}", f.site.url("/gallery/1"), f.site.url("/gallery/2"));
    paste(&view, cx, &two);
    assert_eq!(rows(&view, cx).len(), 2);
    assert_eq!(
        box_text(&view, cx),
        "keep me",
        "the selected text is back, as the box was"
    );

    // two addresses typed in the box, then a composed character after them
    let typed = format!("{}\n{}\n", f.site.url("/gallery/3"), f.site.url("/gallery/4"));
    cx.update(|window, cx| {
        input.update(cx, |s, cx| {
            s.set_value(String::new(), window, cx);
            s.focus(window, cx);
        });
    });
    for line in typed.split_inclusive('\n') {
        cx.simulate_input(line);
    }
    frame(cx);
    assert_eq!(box_text(&view, cx), typed);
    cx.update(|window, cx| {
        input.update(cx, |s, cx| {
            s.replace_and_mark_text_in_range(None, "´", None, window, cx);
            s.replace_text_in_range(None, "é", window, cx);
        });
    });
    frame(cx);
    assert_eq!(box_text(&view, cx), format!("{typed}é"), "the box keeps its addresses");
    assert_eq!(rows(&view, cx).len(), 2, "nothing new in the panel");
}
