//! M31 T8: the first five minutes made plain (`drafting-table/mezzotint/qa/first-five-minutes-2026-12-19.md`): Choose folder's two
//! choices, Key needed's field first, the one-sentence welcome, the floating toast, empty states that explain, Lock
//! now, a plain library's Passphrase row, and Surprise me greyed with nothing to pick.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_core::edits::Edit;
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            // the app isn't inside gpui-kit's Root, which would forget the last frame's text
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

/// Every text painted in the last frame, one per line.
fn painted(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn exists(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

/// A control's accessible name (a button's label).
fn label(cx: &mut VisualTestContext, id: &'static str) -> Option<String> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).label().map(str::to_string)
    })
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

/// A library at `data`, open, its engine started.
fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(
        view.read_with(cx, |app, _| app.downloads_view.is_some()),
        "the engine started"
    );
    (view, cx)
}

/// A first start offers two plain choices: **Start a new library** makes the suggested folder (which doesn't exist
/// yet) and opens it, and **Open a library…** is the picker; the card says what a library is and never assumes one
/// (first five minutes, findings 1 and 2). A folder that already holds a library is offered as one to open.
#[gpui_kit::test]
fn choose_folder_offers_new_and_existing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let e = env(d.path(), &[]);
    let (view, cx) = start(cx, e.clone());
    let suggestion = d.path().join("Pictures/Mezzotint");
    assert!(!suggestion.exists());
    assert!(matches!(screen(&view, cx), Screen::Start(s) if s.suggestion == suggestion));
    frames(cx);
    let text = painted(cx);
    for words in ["Your library", mezzotint_app::screens::LIBRARY_IS] {
        assert!(text.contains(words), "{words}: {text}");
    }
    assert_eq!(label(cx, "start-new").as_deref(), Some("Start a new library"));
    assert_eq!(label(cx, "start-open").as_deref(), Some("Open a library\u{2026}"));
    assert!(
        !text.contains("images/") && !text.contains("Where is your library"),
        "{text}"
    );
    assert!(exists(cx, "start-open") && !exists(cx, "start-this"));
    click(cx, "start-new");
    assert!(suggestion.is_dir(), "the suggested folder was made");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert!(view.read_with(cx, |a, _| a.welcome_shown()), "a new library's welcome");
    assert_eq!(
        mezzotint_core::paths::remembered_data_dir(&|k: &str| e(k)),
        Some(suggestion.clone())
    );
    // the same folder offered again (as after Start over): it holds a library now, so it is one to open
    view.update(cx, |a, cx| {
        let s = a.start(None, true, suggestion.clone());
        a.go(s, cx);
    });
    frames(cx);
    assert!(exists(cx, "start-this") && !exists(cx, "start-new"));
    assert_eq!(label(cx, "start-this").as_deref(), Some("Open this library"));
    // and a folder that can't be made says so plainly, on the problem card
    let blocked = d.path().join("blocked");
    std::fs::write(&blocked, b"a file, not a folder").unwrap();
    view.update(cx, |a, cx| a.start_new_library(blocked.join("Mezzotint"), cx));
    frames(cx);
    assert!(
        matches!(screen(&view, cx), Screen::Problem(ref t) if t.starts_with("Mezzotint couldn't make the folder")),
        "{:?}",
        screen(&view, cx)
    );
}

/// Key needed leads with the field and what to type in it; where Mezzotint looked for a key (`MEZZOTINT_KEY`, the
/// `.env`, the keychain) waits under **Where Mezzotint looked** (M32 review finding 7).
#[gpui_kit::test]
fn key_needed_leads_with_field(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    let text = painted(cx);
    assert!(text.contains(mezzotint_app::screens::RECOVERY_LEAD), "{text}");
    assert!(!text.contains("MEZZOTINT_KEY") && !text.contains(".env"), "{text}");
    let (lead, field, places) = cx.update(|window, _| {
        (
            window.find("key-lead").bounds(),
            window.find("key-field").bounds(),
            window.find("key-places").bounds(),
        )
    });
    assert!(
        lead.bottom() <= field.top() && field.bottom() <= places.top(),
        "the field first"
    );
    click(cx, "key-places");
    assert!(exists(cx, "key-places-list"));
    let text = painted(cx);
    assert!(text.contains("MEZZOTINT_KEY") && text.contains("keychain"), "{text}");
    assert!(text.contains("found no key"), "{text}");
    click(cx, "key-places");
    assert!(!exists(cx, "key-places-list"), "folds away again");
    // typing the key still opens it
    click(cx, "key-field");
    cx.simulate_input(K1);
    frames(cx);
    click(cx, "try-again");
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

/// The welcome shows the defaults (onboarding design 2026-12-11): Light or dark, Encrypt this library for a plain
/// one, how downloads behave and Search by look (off), then quick-hide's key as a keycap and Take the tour and Start.
#[gpui_kit::test]
fn welcome_shows_the_defaults(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (_view, cx) = open(cx, &data, d.path());
    assert!(exists(cx, "welcome"));
    for (id, words) in [
        ("welcome-tour", "Take the tour"),
        ("welcome-start", "Start"),
        ("welcome-encrypt", "Encrypt this library\u{2026}"),
        ("welcome-downloads", "Change\u{2026}"),
        ("welcome-theme-light", "Light"),
        ("welcome-theme-dark", "Dark"),
    ] {
        assert_eq!(label(cx, id).as_deref(), Some(words), "{id}");
    }
    let text = painted(cx);
    for words in [
        mezzotint_app::screens::WELCOME_DEFAULTS,
        "Light or dark",
        "How downloads behave",
        "Polite: at most 30 pages a minute from each site, any time of day",
        "Search by look",
        mezzotint_app::screens::WELCOME_LEAD,
        mezzotint_app::screens::WELCOME_TAIL,
    ] {
        assert!(text.contains(words), "{words}: {text}");
    }
    assert!(exists(cx, "welcome-looks"), "Search by look's switch");
    assert!(exists(cx, "welcome-key-0"), "the key as a keycap");
    let no_key = mezzotint_app::screens::WELCOME_NO_KEY;
    assert_eq!(no_key.matches(['.', '!', '?']).count(), 1, "{no_key}");
}

/// The toast floats over the screen's foot: the content under it doesn't move as it comes and goes, Undo still
/// works, and it never shows under the cover (M31 decision 1, the owner's note).
#[gpui_kit::test]
fn toast_floats(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    let card = |cx: &mut VisualTestContext| cx.update(|window, _| window.find(("gallery-card", 0usize)).bounds());
    let before = card(cx);
    let galleries = view.read_with(cx, |a, cx| {
        a.galleries
            .as_ref()
            .unwrap()
            .read(cx)
            .list
            .iter()
            .map(|g| g.name.clone())
            .collect::<Vec<_>>()
    });
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::Hide(vec![(galleries[1].clone(), true)]), cx);
    });
    frames(cx);
    assert!(exists(cx, "toast") && exists(cx, "toast-undo"));
    assert_eq!(card(cx).origin, before.origin, "the grid didn't move");
    let (toast, window_height) = cx.update(|window, _| (window.find("toast").bounds(), window.viewport_size().height));
    assert!(
        toast.bottom() <= window_height && toast.top() > before.bottom(),
        "at the foot: {toast:?}"
    );
    click(cx, "toast-undo");
    let hidden = view.read_with(cx, |a, cx| a.galleries.as_ref().unwrap().read(cx).list.len());
    assert_eq!(hidden, 2, "Undo took the hide back");
    assert_eq!(card(cx).origin, before.origin);
    no_toast_under_cover(&view, cx);
}

/// A toast goes with the cover and an edit landing under it leaves none for after.
fn no_toast_under_cover(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update(cx, |a, cx| a.show_toast("Something happened".into(), false, cx));
    frames(cx);
    assert!(exists(cx, "toast"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!exists(cx, "toast") && !painted(cx).contains("Something happened"));
    view.update(cx, |a, cx| a.show_toast("Under the cover".into(), false, cx));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!exists(cx, "toast"), "nothing waited behind the cover");
}

/// The screens a newcomer meets on an empty library each draw an empty state that says what the screen is for
/// and offers a next step: a button or Learn more (M31 decision 6).
#[gpui_kit::test]
fn every_empty_state_explains(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    // screens with a list that an empty library leaves empty; Statistics (its zeros are the answer), Import (its
    // first view is the picker's explanation), Help and Settings have no empty state to draw
    let screens = [
        Screen::Galleries,
        Screen::Starred,
        Screen::Downloads,
        Screen::Trash,
        Screen::Duplicates,
        Screen::Rules,
        #[cfg(feature = "plugins")]
        Screen::Plugins,
    ];
    let mut failures = Vec::new();
    for s in screens {
        view.update(cx, |a, cx| a.go(s.clone(), cx));
        for _ in 0..20 {
            frames(cx);
            if !mezzotint_app::qa::empties().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let empties = mezzotint_app::qa::empties();
        if empties.is_empty() {
            failures.push(format!("{s:?}: no empty state"));
        }
        for e in empties {
            if e.title.trim().is_empty() || e.body.trim().is_empty() || e.actions == 0 {
                failures.push(format!("{s:?}: {e:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Surprise me is greyed out (the menus) and left out (the palette) with no gallery to pick, and
/// offered again once one is there (the owner's note of 2026-12-01).
#[gpui_kit::test]
fn surprise_greyed_without_galleries(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path());
    let available = |cx: &mut VisualTestContext| -> Vec<&'static str> {
        cx.update(|window, cx| {
            mezzotint_app::actions::available(window, cx)
                .iter()
                .map(|d| d.id)
                .collect()
        })
    };
    let now = available(cx);
    assert!(!now.contains(&"library.surprise"), "{now:?}");
    let d2 = tempfile::tempdir().unwrap();
    let full = library(d2.path(), None, &[("alpha", 1)]);
    view.update(cx, |a, cx| a.open(full.clone(), cx));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |a, cx| {
            a.galleries.as_ref().is_some_and(|g| !g.read(cx).list.is_empty())
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let now = available(cx);
    assert!(now.contains(&"library.surprise"), "{now:?}");
}

/// **Lock now** locks an encrypted library at once, and is greyed out (left out of the palette) for a plain one,
/// which has no key to forget (first five minutes, finding 4).
#[gpui_kit::test]
fn lock_now_locks_and_greys_when_plain(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let plain = library(d.path(), None, &[("alpha", 1)]);
    let d2 = tempfile::tempdir().unwrap();
    let keyed = library(d2.path(), Some(K1), &[("alpha", 1)]);
    // the key in the environment opens the keyed library once it is chosen; the plain one has no use for it
    let vars = [("DATA_DIR", plain.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()));
    let listed = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            mezzotint_app::actions::available(window, cx)
                .iter()
                .any(|d| d.id == "app.lock")
        })
    };
    assert!(!listed(cx), "greyed out for a plain library");
    assert!(!cx.update(|window, cx| mezzotint_app::actions::run("app.lock", window, cx)));
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "still open");
    view.update(cx, |a, cx| a.open(keyed.clone(), cx));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |a, _| a.library.is_some() && !a.busy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(view.read_with(cx, |a, _| a.encrypted()), "{:?}", screen(&view, cx));
    assert!(listed(cx));
    assert!(cx.update(|window, cx| mezzotint_app::actions::run("app.lock", window, cx)));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()));
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { after_lock: true, .. }));
}

/// A plain library's Security page has a Passphrase row saying it comes with encrypting, whose button opens the
/// Encrypt dialog with the passphrase ticked; Search settings finds it (first five minutes, finding 3). Its Locking
/// section says plainly that locking needs an encrypted library (finding 7).
#[gpui_kit::test]
fn plain_library_offers_passphrase(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let found = view.read_with(cx, |a, _| {
        mezzotint_app::settings::matching("passphrase", |o| a.settings_row_shown(o))
            .iter()
            .map(|e| e.label)
            .collect::<Vec<_>>()
    });
    assert!(found.contains(&"Passphrase"), "{found:?}");
    view.update(cx, |a, cx| {
        a.go(Screen::Settings, cx);
        a.set_settings_category(mezzotint_app::settings::Category::Security, cx);
    });
    frames(cx);
    let text = painted(cx);
    assert!(
        text.contains("Passphrase") && text.contains(mezzotint_app::security_settings::PASSPHRASE_PLAIN),
        "{text}"
    );
    assert!(text.contains(mezzotint_app::settings::LOCK_NOTE_PLAIN), "{text}");
    assert!(!text.contains(".env"), "no jargon on a plain library: {text}");
    // one Encrypt button on the page, the Encryption row's: the Passphrase row only says where one comes from
    assert!(!exists(cx, "passphrase-encrypt"), "no second Encrypt button");
    click(cx, "convert-encrypt");
    for _ in 0..20 {
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        exists(cx, "convert-pass-new") && exists(cx, "convert-pass-again"),
        "the dialog is out, asking for the passphrase"
    );
}

/// A plain library's empty Galleries says it isn't encrypted and offers **Encrypt this library…**, which opens the
/// dialog Settings › Security opens; an encrypted library's doesn't (the owner's report: encryption wasn't
/// mentioned at the first start).
#[gpui_kit::test]
fn empty_galleries_offers_encryption(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(
        painted(cx).contains(mezzotint_app::galleries::NOT_ENCRYPTED),
        "{}",
        painted(cx)
    );
    assert_eq!(
        label(cx, "empty-encrypt").as_deref(),
        Some("Encrypt this library\u{2026}")
    );
    // the QA tools see its buttons: each noted in the control registry, and named
    let noted: Vec<String> = cx.update(|window, cx| {
        window.render_frame(cx);
        mezzotint_app::qa::noted().iter().map(|c| c.id.to_string()).collect()
    });
    for id in ["go-downloads", "import-pictures", "empty-encrypt"] {
        assert!(noted.iter().any(|n| n == id), "{id} isn't noted: {noted:?}");
        assert!(label(cx, id).is_some_and(|l| !l.is_empty()), "{id} has no name");
    }
    click(cx, "empty-encrypt");
    for _ in 0..20 {
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(screen(&view, cx), Screen::Settings);
    assert!(
        exists(cx, "convert-next") && exists(cx, "convert-pass-new"),
        "Settings' Encrypt dialog is open"
    );
}

#[gpui_kit::test]
fn encrypted_library_offers_no_encryption(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[]);
    let (_view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    assert!(exists(cx, "empty-galleries"));
    assert!(!exists(cx, "empty-encrypt"));
    assert!(
        exists(cx, "welcome") && !exists(cx, "welcome-encrypt"),
        "nor does the welcome"
    );
    assert!(!painted(cx).contains(mezzotint_app::galleries::NOT_ENCRYPTED));
}

/// The welcome's **Encrypt this library…** is the one Encrypt flow: Settings › Security with its dialog asking for
/// the passphrase, as the empty Galleries' button opens it. The welcome stays until Start.
#[gpui_kit::test]
fn welcome_encrypt_opens_the_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path());
    click(cx, "welcome-encrypt");
    for _ in 0..20 {
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(screen(&view, cx), Screen::Settings);
    assert!(
        exists(cx, "convert-next") && exists(cx, "convert-pass-new"),
        "Settings' Encrypt dialog is open"
    );
    assert!(exists(cx, "welcome"));
}

/// The welcome's own controls change only prefs: Dark, Search by look on and Change… (Settings › Downloads) make no
/// request (no model, no job, no read), and Start puts it away for good.
#[gpui_kit::test]
fn welcome_changes_and_requests_nothing(cx: &mut TestAppContext) {
    use mezzotint_core::looks::model::{FILES_FOR_TESTS, ModelFile};
    // were anything fetched, it would ask a loopback address the private-network guard refuses, never the internet
    *FILES_FOR_TESTS.write().unwrap() = Some(&[ModelFile {
        name: "model.onnx",
        url: "http://127.0.0.1:9/model.onnx",
        bytes: 1,
        sha256: "0000000000000000000000000000000000000000000000000000000000000000",
    }]);
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path());
    click(cx, "welcome-theme-dark");
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.appearance.theme),
        mezzotint_app::look::ThemePref::Dark
    );
    click(cx, "welcome-looks");
    assert!(view.read_with(cx, |a, _| a.prefs.looks));
    click(cx, "welcome-downloads");
    assert_eq!(screen(&view, cx), Screen::Settings);
    assert_eq!(
        view.read_with(cx, |a, _| a.settings_category),
        mezzotint_app::settings::Category::Downloads
    );
    for _ in 0..10 {
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let own = data.join("mezzotint");
    let empty = |dir: &str| std::fs::read_dir(own.join(dir)).map_or(true, |mut d| d.next().is_none());
    assert!(!own.join("models").exists(), "no model fetched");
    assert!(empty("jobs") && empty("favourites"), "no download, no read");
    click(cx, "welcome-start");
    assert!(!exists(cx, "welcome"));
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(own.join("prefs.json")).unwrap()).unwrap();
    assert_eq!(saved["welcomed"], serde_json::json!(true));
    assert_eq!(saved["appearance"]["theme"], serde_json::json!("dark"));
}

/// A window past the welcome on a plain library with one gallery of three pictures.
fn past_welcome<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext, std::path::PathBuf) {
    let data = library(home, None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, home);
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    (view, cx, data)
}

fn go(view: &Entity<MezzotintApp>, to: Screen, cx: &mut VisualTestContext) {
    view.update(cx, |a, cx| a.go(to, cx));
    frames(cx);
}

fn hint(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<&'static str> {
    view.read_with(cx, |a, _| a.hint_shown().map(|h| h.id))
}

/// Each first-time hint shows on its screen until **Got it**, which is saved in `hintsSeen`; the others still show.
#[gpui_kit::test]
fn hints_show_once_then_remembered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data) = past_welcome(cx, d.path());
    assert!(!exists(cx, "hint"), "none on Galleries");
    go(&view, Screen::Downloads, cx);
    assert_eq!(hint(&view, cx), Some("downloads"));
    assert!(exists(cx, "hint") && exists(cx, "hint-show-me"));
    assert!(painted(cx).contains("Paste gallery addresses here"), "{}", painted(cx));
    click(cx, "hint-got-it");
    assert!(!exists(cx, "hint"), "gone at once");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(data.join("mezzotint/prefs.json")).unwrap()).unwrap();
    assert_eq!(saved["hintsSeen"], serde_json::json!(["downloads"]));
    go(&view, Screen::Galleries, cx);
    go(&view, Screen::Downloads, cx);
    assert!(!exists(cx, "hint"), "remembered");
    // each screen has its own, and its Show me control is drawn there
    for (to, id) in [
        (Screen::Find, "find"),
        (Screen::Trash, "trash"),
        (Screen::Duplicates, "duplicates"),
    ] {
        go(&view, to, cx);
        assert_eq!(hint(&view, cx), Some(id));
        let anchor = view.read_with(cx, |a, _| a.hint_shown().unwrap().anchor);
        assert!(
            cx.update(|_, cx| cx
                .try_global::<mezzotint_app::showme::Anchors>()
                .is_some_and(|a| a.placed.contains_key(anchor))),
            "{anchor} isn't drawn on {id}"
        );
    }
    // the viewer's, over a gallery's picture; its grid has none
    go(&view, Screen::Gallery("alpha".into()), cx);
    assert_eq!(hint(&view, cx), None);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert_eq!(hint(&view, cx), Some("viewer"));
    assert!(exists(cx, "hint"));
}

/// **Show me** rings the hint's control where it stands; the hint stays until Got it.
#[gpui_kit::test]
fn hint_show_me_rings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _data) = past_welcome(cx, d.path());
    go(&view, Screen::Downloads, cx);
    click(cx, "hint-show-me");
    assert_eq!(view.read_with(cx, |a, _| a.ring.map(|r| r.id)), Some("downloads-box"));
    assert_eq!(screen(&view, cx), Screen::Downloads);
    assert!(
        cx.update(|_, cx| cx
            .try_global::<mezzotint_app::showme::Anchors>()
            .is_some_and(|a| a.ring.is_some())),
        "the ring is painted"
    );
    assert!(exists(cx, "hint"), "still there");
}

/// A hint never shows under the cover, during a tour, or while the welcome is up; the cover coming down brings it
/// back as it was.
#[gpui_kit::test]
fn hints_never_under_the_cover_or_a_tour(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path());
    go(&view, Screen::Downloads, cx);
    assert!(exists(cx, "welcome") && !exists(cx, "hint"), "the welcome first");
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    assert!(exists(cx, "hint"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!exists(cx, "hint") && hint(&view, cx).is_none());
    assert!(!painted(cx).contains("Paste gallery addresses here"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(exists(cx, "hint"), "back as it was");
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(mezzotint_app::actions::StartTour { id: "download".into() }),
            cx,
        );
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.tour.is_some()));
    assert!(!exists(cx, "hint"), "not during a tour");
}

/// Locked, nothing of the library shows, a hint neither; it comes back once the key opens it again.
#[gpui_kit::test]
fn hints_never_while_locked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[]);
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    view.update(cx, MezzotintApp::welcome_done);
    go(&view, Screen::Downloads, cx);
    assert!(exists(cx, "hint"));
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()));
    assert!(!exists(cx, "hint") && hint(&view, cx).is_none());
}

/// Settings › About's **Show tips again** brings every hint back.
#[gpui_kit::test]
fn show_tips_again(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _data) = past_welcome(cx, d.path());
    go(&view, Screen::Trash, cx);
    click(cx, "hint-got-it");
    assert!(!exists(cx, "hint"));
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::About, cx);
    });
    frames(cx);
    assert_eq!(label(cx, "about-show-tips").as_deref(), Some("Show tips again"));
    click(cx, "about-show-tips");
    assert!(view.read_with(cx, |a, _| a.prefs.hints_seen.is_empty()));
    go(&view, Screen::Trash, cx);
    assert!(exists(cx, "hint"), "back");
}
