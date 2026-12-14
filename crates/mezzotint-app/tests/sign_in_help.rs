//! **Set up sign-in…** (ADR 0040): a failed download's sign-in row opens a card over Downloads with three steps and
//! **Import cookies.txt…**, the same picker and import as Settings › Sign-ins; a row whose site's sign-in has
//! expired says so. The card names no site and never a cookie's name or value, and closes under the cover.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::{DownloadsView, SIGN_IN_EXPIRED};
use mezzotint_app::sign_in_help::{STEPS, TITLE};
use mezzotint_core::download::job::{Counts, FailReason, JobStatus, JobSummary};
use std::path::Path;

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

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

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

fn drawn(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

/// A failed row that needs a sign-in on `site`.
fn sign_in_row(site: &str) -> JobSummary {
    JobSummary {
        id: "s1".into(),
        url: format!("https://{site}/g/s1"),
        title: "s1".into(),
        status: JobStatus::Failed,
        error: None,
        reason: Some(FailReason::Blocked),
        stated: None,
        counts: Counts::default(),
        confirm: None,
        bot_check: Some(format!("https://{site}/login")),
        sign_in: true,
        retry_at: None,
        notes: vec![],
        warnings: vec![],
        updated_at: String::new(),
        repair: false,
    }
}

/// Downloads over a library, with `jar` written first (the sites the jar holds, each with one cookie expiring
/// `expires` seconds from now).
fn open<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    jar: &[(&str, i64)],
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(home, None, &[("alpha", 1)]);
    if !jar.is_empty() {
        #[allow(clippy::cast_possible_wrap)]
        let now = (mezzotint_app::undo::now_ms() / 1000) as i64;
        let jar: serde_json::Map<String, serde_json::Value> = jar
            .iter()
            .map(|(site, expires)| {
                let cookie = serde_json::json!({ "name": NAME, "value": SECRET, "domain": format!(".{site}"),
                    "path": "/", "expires": now + expires, "httpOnly": false, "secure": false, "sameSite": "Lax" });
                ((*site).to_string(), serde_json::json!({ "cookies": [cookie] }))
            })
            .collect();
        std::fs::create_dir_all(data.join("mezzotint")).unwrap();
        std::fs::write(
            data.join("mezzotint/cookies.json"),
            serde_json::Value::Object(jar).to_string(),
        )
        .unwrap();
    }
    let vars = [("DATA_DIR", data.to_str().unwrap())];
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.downloads.is_some()), "engine started");
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(1600.)));
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    (view, cx)
}

fn seed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, rows: Vec<JobSummary>) {
    let screen = view.read_with(cx, |a, _| a.downloads_view.clone()).unwrap();
    screen.update(cx, |v: &mut DownloadsView, cx| {
        v.rows = rows;
        v.recount(true, cx);
    });
    frames(cx);
}

#[gpui_kit::test]
fn card_opens_from_a_sign_in_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), &[]);
    seed(&view, cx, vec![sign_in_row("a.example")]);
    assert!(!painted(&view, cx).contains(TITLE), "closed until asked");
    click(cx, ("row-sign-in", 0usize));
    let page = view.read_with(cx, |a, _| a.screen.clone());
    assert_eq!(page, Screen::Downloads, "not Settings: the card opens over Downloads");
    let text = painted(&view, cx);
    assert!(text.contains(TITLE), "{text}");
    for step in STEPS {
        assert!(text.contains(step), "{step}");
    }
    assert!(!text.contains("a.example"), "no site named");
    assert!(drawn(cx, "sign-in-help-import") && drawn(cx, "learn-sign-ins"));
    // the crawler sees it, so Esc's unwinding is checked over it
    let place = view.read_with(cx, mezzotint_app::qa::walk::place);
    assert!(place.overlays.contains(&"sign-in-help"), "{place:?}");
    // Esc closes it
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(!painted(&view, cx).contains(TITLE), "Esc closes");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Downloads);
    // and so does Close
    click(cx, ("row-sign-in", 0usize));
    click(cx, "sign-in-help-close");
    assert!(!painted(&view, cx).contains(TITLE), "Close closes");
}

#[gpui_kit::test]
fn card_imports_cookies_txt(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), &[]);
    seed(&view, cx, vec![sign_in_row("a.example")]);
    click(cx, ("row-sign-in", 0usize));
    let now = mezzotint_app::undo::now_ms() / 1000;
    let file = d.path().join("cookies.txt");
    std::fs::write(
        &file,
        format!(
            "# Netscape HTTP Cookie File\n.a.example\tTRUE\t/\tTRUE\t{}\t{NAME}\t{SECRET}\n",
            now + 5 * 86_400
        ),
    )
    .unwrap();
    click(cx, "sign-in-help-import");
    assert!(cx.did_prompt_for_paths(), "a file picker");
    cx.simulate_path_prompt_response(move |_| Some(vec![file]));
    frames(cx);
    let text = painted(&view, cx);
    assert!(text.contains("Imported 1 cookie for 1 site."), "{text}");
    assert!(!text.contains(TITLE), "the card closes once the sign-in is in");
    assert!(
        !text.contains(SECRET) && !text.contains(NAME),
        "never a cookie's name or value"
    );
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    assert_eq!(dl.sign_ins().len(), 1);

    // a refused file is said on the card, which stays
    click(cx, ("row-sign-in", 0usize));
    let bad = d.path().join("notes.txt");
    std::fs::write(&bad, "# Netscape HTTP Cookie File\n").unwrap();
    click(cx, "sign-in-help-import");
    cx.simulate_path_prompt_response(move |_| Some(vec![bad]));
    frames(cx);
    let text = painted(&view, cx);
    assert!(
        text.contains(TITLE) && text.contains("No cookies Mezzotint can use"),
        "{text}"
    );
}

#[gpui_kit::test]
fn expired_sign_in_named_on_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // a.example's sign-in ran out a minute ago; b.example's has a month left
    let (view, cx) = open(cx, d.path(), &[("a.example", -60), ("b.example", 30 * 86_400)]);
    let mut b = sign_in_row("b.example");
    b.id = "s2".into();
    seed(&view, cx, vec![sign_in_row("a.example"), b]);
    let text = painted(&view, cx);
    assert_eq!(
        text.lines().filter(|l| *l == SIGN_IN_EXPIRED).count(),
        1,
        "only the row whose site's sign-in expired: {text}"
    );
    assert!(text.contains("Needs a sign-in"), "the other keeps its words: {text}");
    assert!(
        text.contains("2 downloads need a sign-in (1 may have expired)"),
        "{text}"
    );
    assert!(!text.contains(SECRET) && !text.contains(NAME));
    // a gallery out of sight keeps the plain cause words, never the site's state
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frames(cx);
    let text = painted(&view, cx);
    assert!(!text.contains(SIGN_IN_EXPIRED), "out of sight: {text}");
    assert!(
        text.contains("Hidden gallery") || text.contains("Needs a sign-in"),
        "rows still draw, with the plain cause: {text}"
    );
}

#[gpui_kit::test]
fn card_closes_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), &[]);
    seed(&view, cx, vec![sign_in_row("a.example")]);
    click(cx, ("row-sign-in", 0usize));
    assert!(view.read_with(cx, |a, _| a.sign_in_help.is_some()));
    view.update(cx, MezzotintApp::cover);
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.sign_in_help.is_none()),
        "the cover closes it"
    );
    // and it does not open under the cover
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::SignInHelp), cx));
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.sign_in_help.is_none()),
        "nothing opens under the cover"
    );
}
