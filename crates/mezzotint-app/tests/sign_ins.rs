//! Settings › Sign-ins: an empty jar says how to add one; **Import cookies.txt…** reads a picked file into the jar
//! and toasts the counts; each site's row shows its cookie count and soonest expiry, never a cookie's name or value;
//! **Forget** asks in its row, then takes that site only. A refused file is said in plain words on the page.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::MezzotintApp;
use mezzotint_app::sign_ins_view::{EMPTY, INTRO};
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const SECRET: &str = "SECRETVALUE7f3a";
const NAME: &str = "sessionNAME9c";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, id: &str) {
    // a row's ids are made from its site; `click` takes a static name
    let id: &'static str = Box::leak(id.to_string().into_boxed_str());
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

/// Every text painted, every accessible name and the toast's.
fn painted(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    let mut all = cx.update(|window, _| {
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    });
    if let Some(t) = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string())) {
        all.push('\n');
        all.push_str(&t);
    }
    all
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(home, key, &[("alpha", 1)]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap().to_string())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k.to_string()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.downloads.is_some()), "engine started");
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(1600.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-sign-ins");
    (view, cx)
}

/// A cookies.txt with two sites (one cookie expiring in 12 days), a malformed line and an expired cookie.
fn cookies_txt(dir: &Path) -> PathBuf {
    let now = mezzotint_app::undo::now_ms() / 1000;
    let soon = now + 12 * 86_400 + 600;
    let later = now + 300 * 86_400;
    let text = [
        "# Netscape HTTP Cookie File".to_string(),
        format!(".a.example\tTRUE\t/\tTRUE\t{later}\t{NAME}\t{SECRET}"),
        format!("www.a.example\tFALSE\t/\tFALSE\t{soon}\tcsrf\t{SECRET}"),
        format!(".b.example\tTRUE\t/\tFALSE\t0\t{NAME}\t{SECRET}"),
        "half a line".to_string(),
        format!(".a.example\tTRUE\t/\tFALSE\t{}\told\t{SECRET}", now - 60),
    ]
    .join("\n");
    let p = dir.join("cookies.txt");
    std::fs::write(&p, text).unwrap();
    p
}

fn import(cx: &mut VisualTestContext, path: PathBuf) {
    click(cx, "sign-ins-import-button");
    assert!(cx.did_prompt_for_paths(), "a file picker");
    cx.simulate_path_prompt_response(move |_| Some(vec![path]));
    frames(cx);
}

#[gpui_kit::test]
fn empty_import_list_and_forget(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), Some(K1));
    let text = painted(&view, cx);
    assert!(text.contains(INTRO) && text.contains(EMPTY), "{text}");

    let file = cookies_txt(d.path());
    let before = std::fs::read(&file).unwrap();
    import(cx, file.clone());
    let text = painted(&view, cx);
    assert!(
        text.contains("Imported 3 cookies for 2 sites. 2 lines weren't cookies Mezzotint could use."),
        "{text}"
    );
    assert!(
        text.contains("a.example") && text.contains("2 cookies · expires in 12 days"),
        "{text}"
    );
    assert!(
        text.contains("b.example") && text.contains("1 cookie · no expiry date"),
        "{text}"
    );
    assert!(!text.contains(EMPTY));
    assert!(
        !text.contains(SECRET) && !text.contains(NAME),
        "never a cookie's name or value on screen"
    );
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "the picked file is never changed"
    );
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    assert_eq!(dl.sign_ins().len(), 2);
    let jar = d.path().join("data/mezzotint/cookies.json");
    assert!(
        !String::from_utf8_lossy(&std::fs::read(&jar).unwrap()).contains(SECRET),
        "sealed with the library's key"
    );

    // Forget asks in the row; Cancel keeps it
    click(cx, "sign-in-forget-a.example");
    assert!(painted(&view, cx).contains("Forget the sign-in for a.example?"));
    click(cx, "sign-in-cancel-a.example");
    assert_eq!(dl.sign_ins().len(), 2);
    // confirmed, that site only goes
    click(cx, "sign-in-forget-a.example");
    click(cx, "sign-in-confirm-a.example");
    let left: Vec<String> = dl.sign_ins().into_iter().map(|s| s.site).collect();
    assert_eq!(left, ["b.example"]);
    let text = painted(&view, cx);
    assert!(!text.contains("a.example") && text.contains("b.example"), "{text}");
    click(cx, "sign-in-forget-b.example");
    click(cx, "sign-in-confirm-b.example");
    assert!(painted(&view, cx).contains(EMPTY), "empty again");
}

#[gpui_kit::test]
fn refused_file_said_plainly(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), None);
    let bad = d.path().join("notes.txt");
    let mut bytes = SECRET.as_bytes().to_vec();
    bytes.extend([0xff, 0xfe, 0x00]);
    std::fs::write(&bad, bytes).unwrap();
    import(cx, bad);
    let text = painted(&view, cx);
    assert!(text.contains("That file isn't a cookies.txt file."), "{text}");
    assert!(!text.contains(SECRET));

    let none = d.path().join("empty.txt");
    std::fs::write(&none, "# Netscape HTTP Cookie File\n").unwrap();
    import(cx, none);
    let text = painted(&view, cx);
    assert!(text.contains("No cookies Mezzotint can use are in that file"), "{text}");
    assert!(view.read_with(cx, |a, _| a.downloads.as_ref().unwrap().sign_ins().is_empty()));
}
