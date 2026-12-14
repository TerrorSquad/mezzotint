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

/// The shared picker and import (`pick_and_import`) still serve Settings: its button picks, imports and toasts.
#[gpui_kit::test]
fn settings_import_still_works(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), None);
    import(cx, cookies_txt(d.path()));
    let text = painted(&view, cx);
    assert!(text.contains("Imported 3 cookies for 2 sites."), "{text}");
    assert!(text.contains("a.example") && text.contains("b.example"), "{text}");
    // a cancelled picker changes nothing and leaves the button usable
    click(cx, "sign-ins-import-button");
    cx.simulate_path_prompt_response(|_| None);
    frames(cx);
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    assert_eq!(dl.sign_ins().len(), 2);
    import(cx, cookies_txt(d.path()));
}

/// A lock while the picker is up: the picker holds no engine (it goes with the lock), and the file picked after
/// imports nothing into the closed library.
#[gpui_kit::test]
fn lock_while_picking_imports_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), Some(K1));
    let file = cookies_txt(d.path());
    let jar = d.path().join("data/mezzotint/cookies.json");
    let before = std::fs::read(&jar).ok();
    let engine = std::sync::Arc::downgrade(&view.read_with(cx, |a, _| a.downloads.clone()).unwrap());
    click(cx, "sign-ins-import-button");
    assert!(cx.did_prompt_for_paths(), "a file picker");
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(engine.upgrade().is_none(), "the pending picker holds no engine");
    cx.simulate_path_prompt_response(move |_| Some(vec![file]));
    frames(cx);
    assert_eq!(
        std::fs::read(&jar).ok(),
        before,
        "nothing written into the locked library"
    );
    assert!(!painted(&view, cx).contains("Imported"), "no toast");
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

/// **Forget all expired**: disabled with nothing expired, asks in its row with counts only, then takes the expired
/// cookies (a site left with none goes) and keeps live and session ones.
#[gpui_kit::test]
fn forget_all_expired(cx: &mut TestAppContext) {
    use mezzotint_app::sign_ins_view::FORGET_EXPIRED;
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    let data = library(home, None, &[("alpha", 1)]);
    let now = mezzotint_app::undo::now_ms() / 1000;
    let c = |name: &str, domain: &str, expires: i64| {
        serde_json::json!({ "name": name, "value": SECRET, "domain": domain, "path": "/", "expires": expires,
                            "httpOnly": false, "secure": false, "sameSite": "Lax" })
    };
    #[allow(clippy::cast_possible_wrap)]
    let (past, later) = (now as i64 - 60, now as i64 + 30 * 86_400);
    let jar = serde_json::json!({
        "a.example": { "cookies": [c(NAME, ".a.example", past), c("x", ".a.example", past)] },
        "b.example": { "cookies": [c(NAME, ".b.example", past), c("live", ".b.example", later), c("s", ".b.example", -1)] },
        "c.example": { "cookies": [c(NAME, ".c.example", -1)] },
    });
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(data.join("mezzotint/cookies.json"), jar.to_string()).unwrap();
    let vars = [("DATA_DIR", data.to_str().unwrap())];
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(1600.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-sign-ins");
    let text = painted(&view, cx);
    assert!(text.contains("3 expired cookies from 2 sites"), "{text}");
    let label = cx.update(|window, _| window.find("sign-ins-forget-expired").label().map(String::from));
    assert_eq!(label.as_deref(), Some(FORGET_EXPIRED));

    // asks in the row; Cancel keeps everything
    click(cx, "sign-ins-forget-expired");
    let text = painted(&view, cx);
    assert!(text.contains("Forget 3 expired cookies from 2 sites?"), "{text}");
    assert!(!text.contains(SECRET) && !text.contains(NAME), "counts only");
    click(cx, "sign-ins-expired-cancel");
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    assert_eq!(dl.sign_ins().len(), 3);

    click(cx, "sign-ins-forget-expired");
    click(cx, "sign-ins-expired-confirm");
    let left: Vec<(String, usize)> = dl.sign_ins().into_iter().map(|s| (s.site, s.cookies)).collect();
    assert_eq!(left, [("b.example".to_string(), 2), ("c.example".to_string(), 1)]);
    let text = painted(&view, cx);
    assert!(
        text.contains("No cookie has expired") && !text.contains("a.example"),
        "{text}"
    );
    // nothing expired: the button is there but does nothing
    click(cx, "sign-ins-forget-expired");
    assert!(!painted(&view, cx).contains("Forget 0"), "disabled");
}
