//! Hidden galleries and safe mode in the window (ADR 0019): hiding from the picks, a reveal by key or after the
//! passphrase, the reveal dropped by the cover and a lock, safe mode remembered across opens, and a hidden gallery's
//! title drawn nowhere (Galleries, Downloads, Watching, the Trash, the Restore list, Verify's list).
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::backup_settings::WAITS_FOR_RUN;
use mezzotint_app::downloads::DownloadsView;
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::out_of_sight::{HIDDEN_GALLERY, NO_SAFE, SHOWN_LABEL, WRONG_PASSPHRASE};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::edits::Edit;
use mezzotint_core::labels::Rated;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::passphrase::{Params, set};
use mezzotint_core::smart::{Match, SmartFolder};
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const PASS: &str = "a passphrase I remember";
const FAST: Params = Params { m_kib: 64, t: 1, p: 1 };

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
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn drawn(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect()
    })
}

/// No drawn text holds `word` (any case).
fn nowhere(cx: &mut VisualTestContext, word: &str, place: &str) {
    let all = painted(cx);
    let word = word.to_lowercase();
    assert!(
        !all.iter().any(|t| t.to_lowercase().contains(&word)),
        "{place}: {word} is drawn: {all:?}"
    );
}

fn secondary_shift(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => format!("cmd-shift-{key}"),
        _ => format!("ctrl-shift-{key}"),
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    vars: &[(&str, &str)],
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut all = vec![("DATA_DIR", data.to_str().unwrap())];
    all.extend_from_slice(vars);
    let (view, cx) = start(cx, env(home, &all));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    // the first run's welcome would cover the screens
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    view.read_with(cx, |a, _| a.galleries.clone()).unwrap()
}

/// The titles the Galleries grid shows, sorted.
fn titles(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    let g = grid(view, cx);
    let mut t: Vec<String> = g.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].title.clone()).collect());
    t.sort();
    t
}

/// The folder name of the gallery titled `title` (with a key it is only an id).
fn folder(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, title: &str) -> String {
    lib(view, cx)
        .every_gallery()
        .unwrap()
        .into_iter()
        .find(|g| g.title == title)
        .unwrap()
        .name
}

/// Picks the galleries titled `these` on Galleries, the grid holding the keyboard.
fn pick(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, these: &[&str]) {
    let g = grid(view, cx);
    g.update_in(cx, |g, window, cx| {
        g.set_selecting(false, cx);
        g.start_selecting(window, cx);
        let at: Vec<usize> = (0..g.shown.len())
            .filter(|&i| these.contains(&g.list[g.shown[i]].title.as_str()))
            .collect();
        for i in at {
            g.pick(i, cx);
        }
    });
    frames(cx);
}

fn run(id: &str, cx: &mut VisualTestContext) -> bool {
    let ran = cx.update(|window, cx| mezzotint_app::actions::run(id, window, cx));
    frames(cx);
    ran
}

#[gpui_kit::test]
fn hide_and_reveal_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    // a star in alpha, for Starred
    let l = lib(&view, cx);
    let first = l.pictures("alpha").unwrap()[0].file.clone();
    l.set_starred("alpha", &first, true).unwrap();
    drop(l);

    pick(&view, cx, &["alpha", "beta"]);
    assert!(run("selection.hide", cx), "Hide acts on the picks");
    assert_eq!(titles(&view, cx), ["gamma"], "gone from Galleries");
    // Starred, Play all, a search and Statistics
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    let pictures = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    assert!(
        pictures.read_with(cx, |p, _| p.items.is_empty()),
        "nothing starred shows"
    );
    let g = grid(&view, cx);
    g.update(cx, GalleriesView::play_all);
    frames(cx);
    let pictures = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    assert!(pictures.read_with(cx, |p, _| p.items.iter().all(|(g, _)| g == "gamma")));
    let g = grid(&view, cx);
    g.update_in(cx, |g, window, cx| g.set_search("alpha", window, cx));
    frames(cx);
    assert!(g.read_with(cx, |g, _| g.shown.is_empty()), "a search finds nothing");
    g.update_in(cx, GalleriesView::clear_search);
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Statistics, cx);
    });
    frames(cx);
    let stats = view.read_with(cx, |a, _| a.stats.clone()).unwrap();
    let count = stats.read_with(cx, |s, _| s.stats.as_ref().unwrap().as_ref().unwrap().galleries);
    assert_eq!(count, 1, "Statistics count only what shows");
    // the palette lists what the grid lists
    view.update_in(cx, MezzotintApp::toggle_palette);
    frames(cx);
    let entries: Vec<String> = view.read_with(cx, |a, _| {
        a.palette
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .filter(|e| matches!(e, mezzotint_app::palette::Entry::Gallery { .. }))
            .map(mezzotint_app::palette::Entry::text)
            .collect()
    });
    assert_eq!(entries, ["gamma"]);
    view.update_in(cx, MezzotintApp::close_palette);

    // undo brings them back
    view.update(cx, MezzotintApp::undo_last);
    frames(cx);
    assert_eq!(titles(&view, cx), ["alpha", "beta", "gamma"]);
    view.update(cx, MezzotintApp::redo_last);
    frames(cx);
    assert_eq!(titles(&view, cx), ["gamma"]);

    // a plain library: the key reveals at once, with the chip and the eye-off mark
    let key = secondary_shift("h", cx);
    cx.simulate_keystrokes(&key);
    frames(cx);
    assert_eq!(titles(&view, cx), ["alpha", "beta", "gamma"]);
    assert!(painted(cx).iter().any(|t| t == SHOWN_LABEL));
    let marked = (0..3)
        .filter(|i| {
            cx.debug_bounds(Box::leak(format!("gallery-hidden-{i}").into_boxed_str()))
                .is_some()
        })
        .count();
    assert_eq!(marked, 2, "each hidden card says so");
    // Hide again
    click(cx, "hide-again");
    assert_eq!(titles(&view, cx), ["gamma"]);
    assert!(!painted(cx).iter().any(|t| t == SHOWN_LABEL));

    // a smart folder holding alpha and gamma shows gamma alone, and both under a reveal
    let rated = vec![(Rated::Gallery("alpha".into()), 5), (Rated::Gallery("gamma".into()), 5)];
    view.update(cx, |a, cx| a.apply_edit(Edit::Ratings(rated), cx));
    frames(cx);
    let folder = SmartFolder {
        id: "rated001".into(),
        name: "Rated".into(),
        matches: Match::All,
        query: "rating>=1".into(),
        place: mezzotint_core::smart::Place::Galleries,
    };
    view.update(cx, |a, cx| a.apply_edit(Edit::SmartFolders(vec![folder]), cx));
    frames(cx);
    let smart = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.update(cx, |a, cx| a.go(Screen::SmartFolder("rated001".into()), cx));
        frames(cx);
        let g = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
        let mut t: Vec<String> = g.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].title.clone()).collect());
        t.sort();
        t
    };
    assert_eq!(smart(&view, cx), ["gamma"], "the smart folder leaves alpha out");
    assert!(run("library.reveal_hidden", cx));
    assert_eq!(smart(&view, cx), ["alpha", "gamma"]);
}

/// Another open of the library (as after a lock, or choosing it again) starts with hidden galleries hidden.
#[gpui_kit::test]
fn another_open_drops_reveal(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    pick(&view, cx, &["alpha"]);
    assert!(run("selection.hide", cx));
    assert!(run("library.reveal_hidden", cx));
    assert_eq!(titles(&view, cx), ["alpha", "beta"]);
    view.update(cx, |a, cx| a.open(data.clone(), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "open again");
    assert!(!lib(&view, cx).shown().reveal);
    assert_eq!(titles(&view, cx), ["beta"], "hidden again");
}

#[gpui_kit::test]
fn revealed_then_unhidden(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    pick(&view, cx, &["alpha"]);
    assert!(!run("selection.unhide", cx), "nothing hidden to unhide");
    assert!(run("selection.hide", cx));
    assert!(run("library.reveal_hidden", cx));
    pick(&view, cx, &["alpha"]);
    assert!(run("selection.unhide", cx), "unhide while revealed");
    assert!(run("library.hide_again", cx));
    assert_eq!(titles(&view, cx), ["alpha", "beta"], "unhidden for good");
}

#[gpui_kit::test]
fn lock_hides_again(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    pick(&view, cx, &["alpha"]);
    assert!(run("selection.hide", cx));
    // a key and no passphrase: the key reveals at once
    assert!(run("library.reveal_hidden", cx));
    assert_eq!(titles(&view, cx), ["alpha", "beta"]);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "unlocked");
    assert_eq!(titles(&view, cx), ["beta"], "hidden again after a lock");
}

/// Closing the window while Mezzotint runs on in the tray (`detach`) hides the galleries again and drops the reveal's
/// passphrase prompt: the tray's Open asks nothing, so a reveal ends with the window, as it did when closing quit.
#[gpui_kit::test]
fn detach_drops_the_reveal(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1), ("beta", 1)]);
    set(&data, &mezzotint_core::key::Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let alpha = folder(&view, cx, "alpha");
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![(alpha, true)]), cx));
    frames(cx);
    view.update(cx, |a, cx| a.set_reveal(true, cx));
    assert!(lib(&view, cx).shown().reveal);
    view.update(cx, MezzotintApp::detach);
    assert!(!lib(&view, cx).shown().reveal, "hidden again with the window gone");
    // the window back, and the reveal asked for: its prompt goes with the window too
    view.update_in(cx, MezzotintApp::attach);
    frames(cx);
    assert!(run("library.reveal_hidden", cx));
    assert!(view.read_with(cx, |a, _| a.reveal_prompt.is_some()), "it asks");
    view.update(cx, MezzotintApp::detach);
    view.read_with(cx, |a, _| {
        assert!(a.reveal_prompt.is_none(), "the prompt went with the window");
        assert!(!a.library.as_ref().unwrap().shown().reveal);
    });
}

#[gpui_kit::test]
fn reveal_asks_passphrase(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1), ("beta", 1)]);
    set(&data, &mezzotint_core::key::Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let alpha = folder(&view, cx, "alpha");
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![(alpha, true)]), cx));
    frames(cx);
    assert_eq!(titles(&view, cx), ["beta"]);
    assert!(run("library.reveal_hidden", cx));
    assert!(drawn(cx, "reveal-passphrase"), "it asks");
    let field = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, text: &str| {
        view.update_in(cx, |a, window, cx| {
            let input = a.reveal_prompt.as_ref().unwrap().input.clone();
            input.update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
        });
    };
    field(&view, cx, "not the passphrase at all");
    click(cx, "reveal-show");
    assert!(painted(cx).iter().any(|t| t == WRONG_PASSPHRASE));
    assert_eq!(titles(&view, cx), ["beta"], "still hidden");
    let left = view.read_with(cx, |a, cx| {
        a.reveal_prompt.as_ref().unwrap().input.read(cx).value().to_string()
    });
    assert!(left.is_empty(), "the field is made anew");
    field(&view, cx, PASS);
    click(cx, "reveal-show");
    assert!(!drawn(cx, "reveal-passphrase"));
    assert_eq!(titles(&view, cx), ["alpha", "beta"]);
}

/// A passphrase check that lands after the cover went up, or after Cancel, reveals nothing: the answer belongs to a
/// prompt that is gone.
#[gpui_kit::test]
fn check_landing_late_never_reveals(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1), ("beta", 1)]);
    set(&data, &mezzotint_core::key::Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let alpha = folder(&view, cx, "alpha");
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![(alpha, true)]), cx));
    frames(cx);
    let submit = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        assert!(run("library.reveal_hidden", cx));
        // typed and sent in one update: the check runs off the UI thread, landing at the next park
        view.update_in(cx, |a, window, cx| {
            let input = a.reveal_prompt.as_ref().unwrap().input.clone();
            input.update(cx, |i, cx| i.set_value(PASS.to_string(), window, cx));
            a.submit_reveal(window, cx);
        });
    };
    // the cover goes up while it checks
    submit(&view, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!lib(&view, cx).shown().reveal, "covered before the answer: no reveal");
    assert_eq!(titles(&view, cx), ["beta"]);
    // Cancel while it checks
    submit(&view, cx);
    view.update_in(cx, MezzotintApp::close_reveal_prompt);
    frames(cx);
    assert!(!lib(&view, cx).shown().reveal, "cancelled before the answer: no reveal");
    // cancelled, then asked again: the first answer isn't the second prompt's
    submit(&view, cx);
    view.update_in(cx, MezzotintApp::close_reveal_prompt);
    assert!(run("library.reveal_hidden", cx));
    assert!(
        !lib(&view, cx).shown().reveal,
        "an old answer opens no new prompt's way"
    );
    assert!(drawn(cx, "reveal-passphrase"), "the new prompt still asks");
    // the right one sent, Cancel, asked again and a wrong one sent, all before the first lands: the new prompt is
    // checking too, so only the first answer's ticket tells it isn't this prompt's. The test executor runs ready
    // tasks in a random order, so the race goes several ways: the first answer lands after the second was sent in
    // some of these rounds
    for round in 0..12 {
        view.update_in(cx, MezzotintApp::close_reveal_prompt);
        frames(cx);
        submit(&view, cx);
        view.update_in(cx, MezzotintApp::close_reveal_prompt);
        cx.update(|window, cx| assert!(mezzotint_app::actions::run("library.reveal_hidden", window, cx)));
        // step only until the new prompt is up (it asks whether there is a passphrase first, off the UI thread)
        while view.read_with(cx, |a, _| a.reveal_prompt.is_none()) {
            assert!(cx.executor().tick(), "the prompt never came");
        }
        view.update_in(cx, |a, window, cx| {
            let input = a.reveal_prompt.as_ref().unwrap().input.clone();
            input.update(cx, |i, cx| i.set_value("not the passphrase".to_string(), window, cx));
            a.submit_reveal(window, cx);
        });
        frames(cx);
        assert!(
            !lib(&view, cx).shown().reveal,
            "round {round}: the first answer reveals nothing for the second prompt"
        );
    }
}

/// One way the view narrows.
type Narrow = fn(&Entity<MezzotintApp>, &mut VisualTestContext);

/// What was opened under a reveal (Rename, the tag editor, Export, Add to collection's picker, the palette) closes
/// when the view narrows, whichever way: the cover, Hide again, Safe mode on.
#[gpui_kit::test]
fn narrowing_closes_what_the_reveal_opened(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    pick(&view, cx, &["alpha"]);
    assert!(run("selection.hide", cx));
    let open_ones = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |a, _| {
            [
                ("rename", a.regroup.is_some()),
                ("tags", a.tag_editor.is_some()),
                ("export", a.export.is_some()),
                ("collection", a.collection_picker.is_some()),
                ("palette", a.palette.is_some()),
            ]
            .into_iter()
            .filter(|(_, open)| *open)
            .map(|(n, _)| n)
            .collect::<Vec<_>>()
        })
    };
    let narrowings: [(&str, Narrow); 3] = [
        ("the cover", |view, cx| {
            view.update(cx, MezzotintApp::toggle_hidden);
            frames(cx);
            view.update(cx, MezzotintApp::toggle_hidden);
        }),
        ("Hide again", |_, cx| assert!(run("library.hide_again", cx))),
        ("safe mode", |view, cx| {
            view.update(cx, MezzotintApp::toggle_safe_mode);
            frames(cx);
            view.update(cx, MezzotintApp::toggle_safe_mode);
        }),
    ];
    let overlays = [
        ("galleries.rename", "rename"),
        ("selection.tag", "tags"),
        ("galleries.export", "export"),
        ("collections.add", "collection"),
        ("app.palette", "palette"),
    ];
    for (how, narrow) in narrowings {
        for (action, name) in overlays {
            assert!(run("library.reveal_hidden", cx));
            pick(&view, cx, &["alpha"]);
            assert!(run(action, cx), "{action} runs");
            assert_eq!(open_ones(&view, cx), [name], "{action} opened");
            narrow(&view, cx);
            frames(cx);
            assert!(open_ones(&view, cx).is_empty(), "{how} closes {name}");
            if lib(&view, cx).shown().reveal {
                assert!(run("library.hide_again", cx));
            }
        }
    }
}

/// Look results that name a gallery out of sight leave its pictures out, with no problem naming it; a look search
/// that lands after the cover went up shows nothing; Statistics read under one view never land under another.
#[gpui_kit::test]
fn late_and_looked_up_name_nothing(cx: &mut TestAppContext) {
    use mezzotint_app::looks_view::{Asked, LookResults};
    use mezzotint_core::looks::LookSearch;
    use mezzotint_core::shown::Shown;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let l = lib(&view, cx);
    let first = |g: &str| l.pictures(g).unwrap()[0].file.clone();
    let hits = vec![
        ("alpha".to_string(), first("alpha")),
        ("beta".to_string(), first("beta")),
    ];
    pick(&view, cx, &["alpha"]);
    assert!(run("selection.hide", cx));
    let results = Arc::new(LookResults {
        asked: Asked::Colour([0, 0, 0]),
        hits,
        still: 0,
    });
    view.update(cx, |a, cx| a.go(Screen::Looks(results), cx));
    frames(cx);
    let pictures = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    pictures.read_with(cx, |p, _| {
        assert_eq!(p.problem, None);
        assert_eq!(p.items.len(), 1, "beta's only");
    });
    nowhere(cx, "alpha", "look results");

    // revealed, a search started, then the cover: it lands nowhere
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    assert!(run("library.reveal_hidden", cx));
    view.update(cx, |a, cx| {
        a.look_search(LookSearch::Colour([0, 0, 0]), cx);
    });
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        !matches!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Looks(_)),
        "the search landed nowhere"
    );

    // Statistics: a read the view changed under is dropped
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Statistics, cx);
    });
    frames(cx);
    let stats = view.read_with(cx, |a, _| a.stats.clone()).unwrap();
    assert!(stats.read_with(cx, |s, _| s.stats.is_some()));
    stats.update(cx, |s, cx| {
        s.stats = None;
        s.read(l.clone(), cx);
    });
    l.set_shown(Shown {
        safe_only: true,
        ..l.shown()
    });
    cx.run_until_parked();
    assert!(
        stats.read_with(cx, |s, _| s.stats.is_none()),
        "read under the old view: dropped"
    );
}

/// A redo that hides the gallery the viewer shows closes the viewer, as hiding it from the menu would.
#[gpui_kit::test]
fn redo_that_hides_closes_viewer(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    pick(&view, cx, &["alpha"]);
    assert!(run("selection.hide", cx));
    assert!(run("edit.undo", cx));
    assert_eq!(titles(&view, cx), ["alpha", "beta"]);
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    click(cx, ("picture-tile", 0usize));
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "the viewer");
    assert!(run("edit.redo", cx));
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "closed with the hide");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
}

/// A gallery hidden when the backup was made stays out of the Restore list though the library has it no more (and
/// its own marks no longer name it); a reveal lists it.
#[gpui_kit::test]
fn restore_list_keeps_the_backups_marks(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("secret", 1), ("open", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2600.)));
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("secret".into(), true)]), cx));
    frames(cx);
    let dest = d.path().join("drive");
    std::fs::create_dir(&dest).unwrap();
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Backup, cx);
    });
    frames(cx);
    click(cx, "backup-choose");
    let to = dest.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![to]));
    frames(cx);
    click(cx, "backup-run");
    assert!(view.read_with(cx, |a, _| a.prefs.backup.last_ok));
    // unhidden, then gone from the library
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("secret".into(), false)]), cx));
    frames(cx);
    std::fs::remove_dir_all(data.join("images/secret")).unwrap();
    lib(&view, cx).sync().unwrap();
    let restore_list = |cx: &mut VisualTestContext| {
        click(cx, "backup-restore");
        let from = dest.clone();
        cx.simulate_path_prompt_response(move |_| Some(vec![from]));
        frames(cx);
        painted(cx)
    };
    let all = restore_list(cx);
    assert!(all.iter().any(|t| t == "open"), "the list is up: {all:?}");
    nowhere(cx, "secret", "the Restore list");
    // the backup's marks that don't read: nothing is listed, and it says why
    let marks = dest.join("mezzotint/labels.json");
    std::fs::write(&marks, "not json").unwrap();
    let all = restore_list(cx);
    assert!(
        all.iter().any(|t| t == mezzotint_app::backup_settings::NONE_SHOWN),
        "{all:?}"
    );
    nowhere(cx, "secret", "the Restore list, marks unread");
    assert!(run("library.reveal_hidden", cx));
    let all = restore_list(cx);
    assert!(all.iter().any(|t| t == "secret"), "revealed, it is listed: {all:?}");
}

#[gpui_kit::test]
fn cover_drops_reveal(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    pick(&view, cx, &["alpha"]);
    assert!(run("selection.hide", cx));
    assert!(run("library.reveal_hidden", cx));
    // the hidden gallery's own screen, revealed
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!lib(&view, cx).shown().reveal, "the cover drops the reveal");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Galleries,
        "the gallery left"
    );
    assert!(
        painted(cx).iter().any(|t| t == "beta"),
        "card titles are among the painted text"
    );
    nowhere(cx, "alpha", "after the cover");
    // a stale route to it is not available, and names it nowhere
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    let pictures = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    let problem = pictures.read_with(cx, |p, _| p.problem.clone());
    assert_eq!(problem.as_deref(), Some(mezzotint_app::out_of_sight::NOT_AVAILABLE));
    nowhere(cx, "alpha", "a stale route");
}

#[gpui_kit::test]
fn safe_mode_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    // the switch is in the Privacy popover; the chip at the foot shows only while it is on
    assert!(!drawn(cx, "safe-mode"), "in the popover, closed");
    click(cx, "privacy");
    assert!(!drawn(cx, "safe-mode-on"));
    click(cx, "safe-mode");
    assert!(drawn(cx, "empty-safe"), "{NO_SAFE}");
    assert!(drawn(cx, "safe-mode-on"), "the chip says so");
    click(cx, "safe-mode");
    pick(&view, cx, &["beta"]);
    assert!(run("selection.mark_safe", cx));
    click(cx, "safe-mode");
    assert_eq!(titles(&view, cx), ["beta"], "only the safe one");
    assert!(view.read_with(cx, |a, _| a.prefs.safe_mode));
    // saved, and applied at the next open (after a lock, as after a restart)
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    let lib2 = OpenLibrary::open(data.clone(), &|_| None, mezzotint_core::key::Key::parse(K1).ok()).unwrap();
    assert!(mezzotint_app::prefs::Prefs::load(&lib2).safe_mode, "in prefs.json");
    drop(lib2);
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    assert!(lib(&view, cx).shown().safe_only, "applied at open");
    assert_eq!(titles(&view, cx), ["beta"]);
    assert!(drawn(cx, "safe-mode-on"), "the chip after the open");
    // one click off
    if !drawn(cx, "safe-mode") {
        click(cx, "privacy");
    }
    click(cx, "safe-mode");
    assert!(!drawn(cx, "safe-mode-on"));
    assert_eq!(titles(&view, cx), ["alpha", "beta"]);
    // safe mode wins over a reveal: a hidden safe gallery stays out
    pick(&view, cx, &["beta"]);
    assert!(run("selection.hide", cx));
    assert!(run("library.reveal_hidden", cx));
    click(cx, "safe-mode");
    assert_eq!(titles(&view, cx), Vec::<String>::new());
}

/// The Privacy popover lists blur, quick-hide, screen sharing where the system has it, Safe mode, and Reveal hidden
/// galleries or Hide again, whichever applies; each a registry row with its label.
#[gpui_kit::test]
fn privacy_popover_rows(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert!(!drawn(cx, "privacy-popover"));
    click(cx, "privacy");
    assert!(drawn(cx, "privacy-popover"));
    let mut want = vec!["app.toggle_blur", "app.quick_hide"];
    if mezzotint_app::sharing::AVAILABLE {
        want.push("app.hide_from_sharing");
    }
    want.extend(["library.safe_mode", "library.reveal_hidden"]);
    assert_eq!(view.read_with(cx, |a, _| a.privacy_rows()), want);
    let text = painted(cx);
    for id in &want {
        assert!(
            drawn(cx, gpui_kit::SharedString::from(format!("privacy-{id}"))),
            "{id} drawn"
        );
        let def = mezzotint_app::actions::find(id).unwrap();
        assert!(text.iter().any(|t| t == def.label), "{} labelled", def.label);
        assert!(def.icon.is_some(), "{id} has an icon, as its neighbours do");
    }
    // every switch sits inside the popover, however long its row's label ("Hide from screen sharing" once pushed
    // its switch out past the edge)
    let bounds = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
            window.find(id).bounds()
        })
    };
    let pop = bounds(cx, "privacy-popover");
    let mut switches = vec!["blur-toggle-quick", "safe-mode"];
    if mezzotint_app::sharing::AVAILABLE {
        switches.push("privacy-app.hide_from_sharing-switch");
    }
    for id in switches {
        let b = bounds(cx, id);
        assert!(
            b.right() <= pop.right() && b.left() >= pop.left(),
            "{id} inside the popover: {b:?} in {pop:?}"
        );
    }
    // a row runs its action and closes the popover
    click(cx, "privacy-library.reveal_hidden");
    assert!(lib(&view, cx).shown().reveal);
    assert!(!drawn(cx, "privacy-popover"));
    click(cx, "privacy");
    assert_eq!(
        view.read_with(cx, |a, _| a.privacy_rows()).last(),
        Some(&"library.hide_again"),
        "Hide again while revealed"
    );
    click(cx, "privacy-library.hide_again");
    assert!(!lib(&view, cx).shown().reveal);
}

/// The Privacy popover is wider than the sidebar it opens from and is drawn over the main area beside it, not under
/// it (the owner saw the sidebar's edge run through its switches and the grid cover its right side): a click on one
/// of its rows where a gallery's card lies under it reaches the row, and not the card.
#[gpui_kit::test]
fn privacy_popover_over_the_main_area(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // enough galleries that the grid's cards reach down beside the sidebar's foot, under the popover's right side
    let names: Vec<String> = (0..60).map(|i| format!("g{i:02}")).collect();
    let galleries: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = library(d.path(), None, &galleries);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    // the narrowest sidebar, so the popover (at least 16 rem) reaches well into the main area
    view.update(cx, |a, cx| {
        a.set_sidebar_width(*mezzotint_app::customise::SIDEBAR_REM.start(), cx);
    });
    frames(cx);
    click(cx, "privacy");
    let (sidebar, row, card) = cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        let row = window.find("privacy-library.reveal_hidden").bounds();
        let card = gpui_kit::test::TestQueryExt::elements(window)
            .into_iter()
            .filter(|e| {
                e.path()
                    .last()
                    .is_some_and(|id| format!("{id:?}").contains("gallery-card"))
            })
            .map(|e| e.bounds())
            .find(|b| b.top() <= row.center().y && b.bottom() >= row.center().y && b.left() < row.right());
        (window.find("sidebar").bounds(), row, card)
    });
    let card = card.expect("a gallery's card under the popover's row");
    let x = (card.left().max(sidebar.right()) + row.right()) / 2.;
    assert!(
        x > sidebar.right() && x > card.left() && x < row.right(),
        "{sidebar:?} {row:?} {card:?}"
    );
    cx.update(|window, cx| {
        let offset = gpui_kit::point(x - row.left(), row.size.height / 2.);
        window.click_at("privacy-library.reveal_hidden", offset, cx);
    });
    frames(cx);
    assert!(lib(&view, cx).shown().reveal, "the click reached the row");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Galleries,
        "and not the card under it"
    );
}

/// A library with galleries `secret` and `hush` (hidden), `open`, a download into a gallery that gets hidden, and
/// the fake site.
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
    let data = library(d.path(), None, &[("secret", 2), ("hush", 1), ("open", 1)]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    Fixture { site, data, d, _rt: rt }
}

#[gpui_kit::test]
#[allow(clippy::too_many_lines)] // one walk through every screen, then the same under a reveal
fn hidden_nowhere_on_screen(cx: &mut TestAppContext) {
    let f = fixture();
    let vars = [("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1")];
    let (view, cx) = open(cx, &f.data, f.d.path(), &vars);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2600.)));
    // a backup made while everything showed
    let dest = f.d.path().join("drive");
    std::fs::create_dir(&dest).unwrap();
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Backup, cx);
    });
    frames(cx);
    click(cx, "backup-choose");
    cx.simulate_path_prompt_response({
        let dest = dest.clone();
        move |_| Some(vec![dest])
    });
    frames(cx);
    click(cx, "backup-run");
    assert!(view.read_with(cx, |a, _| a.prefs.backup.last_ok));

    // a download, and a watch on it
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    let url = f.site.url("/g/a-3-800-0");
    dl.add(std::slice::from_ref(&url));
    assert!(dl.wait_idle(Duration::from_secs(10)));
    let job = dl.snapshot()[0].clone();
    let made = dl.job(&job.id).unwrap().name.unwrap();
    view.update(cx, |a, cx| a.go(Screen::Downloads, cx));
    frames(cx);
    let screen = view.read_with(cx, |a, _| a.downloads_view.clone()).unwrap();
    screen.update(cx, |v, cx| v.watch(url.clone(), cx));
    frames(cx);
    screen.update(cx, DownloadsView::refresh);
    frames(cx);
    let all = painted(cx);
    assert!(
        all.iter().any(|t| t == &job.title),
        "drawn before it is hidden: {all:?} {job:?}"
    );
    // shown, its rows offer the address; hidden (below), neither
    assert_eq!(
        common::menu_rows(cx, ("job", 0usize)),
        ["Open in browser", "Copy address"]
    );
    assert_eq!(
        common::menu_rows(cx, ("watch", 0usize)),
        ["Open in browser", "Copy address"]
    );

    // hidden: secret, hush and the downloaded one; hush to the Trash, a picture of secret set aside, one damaged
    let l = lib(&view, cx);
    let names =
        |l: &OpenLibrary, g: &str| -> Vec<String> { l.pictures(g).unwrap().into_iter().map(|p| p.file).collect() };
    let secret_pictures = names(&l, "secret");
    view.update(cx, |a, cx| {
        a.apply_edit(
            Edit::Hide(vec![
                ("secret".into(), true),
                ("hush".into(), true),
                (made.clone(), true),
            ]),
            cx,
        );
    });
    frames(cx);
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::TrashGalleries(vec!["hush".into()]), cx);
        a.apply_edit(Edit::SetAside(vec![("secret".into(), secret_pictures[0].clone())]), cx);
    });
    frames(cx);
    let damaged = f.data.join("images/secret").join(&secret_pictures[1]);
    let mut raw = std::fs::read(&damaged).unwrap();
    let last = raw.len() - 1;
    raw[last] ^= 0xff;
    std::fs::write(&damaged, raw).unwrap();
    drop(l);
    let words = ["secret", "hush", job.title.as_str(), &made, "a-3-800-0"];
    let none = |cx: &mut VisualTestContext, place: &str| {
        for w in words {
            nowhere(cx, w, place);
        }
    };

    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    none(cx, "Galleries");
    view.update(cx, |a, cx| a.go(Screen::Downloads, cx));
    frames(cx);
    screen.update(cx, DownloadsView::refresh);
    frames(cx);
    none(cx, "Downloads and Watching");
    let hidden = painted(cx).iter().filter(|t| *t == HIDDEN_GALLERY).count();
    assert_eq!(hidden, 2, "the job row and the Watching row say Hidden gallery");
    assert!(
        common::menu_rows(cx, ("job", 0usize)).is_empty(),
        "no address to open or copy"
    );
    assert!(
        common::menu_rows(cx, ("watch", 0usize)).is_empty(),
        "no address to open or copy"
    );
    view.update(cx, |a, cx| a.go(Screen::Trash, cx));
    frames(cx);
    none(cx, "Trash");
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Security, cx);
    });
    frames(cx);
    click(cx, "verify-run");
    frames(cx);
    let all = painted(cx);
    assert!(
        all.iter().any(|t| t == HIDDEN_GALLERY),
        "Verify lists the damage, unnamed: {all:?}"
    );
    assert!(!drawn(cx, ("verify-open", 0usize)), "nothing to open");
    none(cx, "Settings: Verify");
    click(cx, "settings-cat-backup");
    click(cx, "backup-restore");
    let again = dest.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![dest]));
    frames(cx);
    let all = painted(cx);
    assert!(all.iter().any(|t| t == "open"), "the restore list is up: {all:?}");
    none(cx, "Settings: the Restore list");

    // both lists made again under a reveal name it; Hide again takes them away
    assert!(run("library.reveal_hidden", cx));
    click(cx, "settings-cat-security");
    click(cx, "verify-run");
    assert!(
        painted(cx).iter().any(|t| t.contains("secret")),
        "revealed, Verify names it"
    );
    click(cx, "settings-cat-backup");
    click(cx, "backup-restore");
    cx.simulate_path_prompt_response(move |_| Some(vec![again]));
    frames(cx);
    assert!(
        painted(cx).iter().any(|t| t.contains("secret")),
        "revealed, the Restore list names it"
    );
    assert!(run("library.hide_again", cx));
    none(cx, "Settings' Backup after Hide again");
    click(cx, "settings-cat-security");
    none(cx, "Settings' Security after Hide again");
}

/// What narrowing means: something leaves the view. A hide while revealed, or a safe mark taken off outside safe
/// mode, leaves it as it was.
#[test]
fn narrows_only_when_something_leaves() {
    use mezzotint_app::out_of_sight::narrows;
    use mezzotint_core::shown::Shown;
    let usual = Shown::default();
    let revealed = Shown {
        reveal: true,
        safe_only: false,
    };
    let safe = Shown {
        reveal: false,
        safe_only: true,
    };
    let safe_revealed = Shown {
        reveal: true,
        safe_only: true,
    };
    assert!(narrows(usual, true, false), "a hide");
    assert!(!narrows(revealed, true, false), "a hide under a reveal: it still shows");
    assert!(narrows(safe_revealed, true, false), "safe mode shows no hidden gallery");
    assert!(narrows(safe, false, true), "a safe mark off in safe mode");
    assert!(!narrows(usual, false, true), "a safe mark off outside safe mode");
    assert!(!narrows(revealed, false, false));
}

/// A hide made while revealed takes nothing out of view: the viewer, Settings' lists and the rest stay as they are.
#[gpui_kit::test]
fn hide_under_reveal_is_no_narrowing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert!(run("library.reveal_hidden", cx));
    let before = view.read_with(cx, |a, _| a.narrowings);
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("alpha".into(), true)]), cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.narrowings), before);
    assert!(run("library.hide_again", cx));
    assert_eq!(
        view.read_with(cx, |a, _| a.narrowings),
        before + 1,
        "Hide again narrows"
    );
}

/// Narrowing while a backup and Verify run stops neither: the backup ends well, and Verify's list comes, with the
/// gallery now out of sight unnamed.
#[gpui_kit::test]
fn narrowing_keeps_settings_runs(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("secret", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("secret".into(), true)]), cx));
    frames(cx);
    let secret = std::fs::read_dir(data.join("images/secret"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e != "json"))
        .unwrap();
    let mut raw = std::fs::read(&secret).unwrap();
    let last = raw.len() - 1;
    raw[last] ^= 0xff;
    std::fs::write(&secret, raw).unwrap();
    assert!(run("library.reveal_hidden", cx));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2600.)));
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Backup, cx);
    });
    frames(cx);
    let dest = d.path().join("drive");
    std::fs::create_dir(&dest).unwrap();
    click(cx, "backup-choose");
    cx.simulate_path_prompt_response(move |_| Some(vec![dest]));
    frames(cx);
    // both started, and the view narrows before either ends (nothing has run off the UI thread yet)
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.click("backup-run", cx);
    });
    // Verify is on Security's page: drawn there without a frame's worth of waiting
    view.update(cx, |a, cx| {
        a.set_settings_category(mezzotint_app::settings::Category::Security, cx);
    });
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.click("verify-run", cx);
    });
    view.update(cx, |a, cx| a.set_reveal(false, cx));
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
    });
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.prefs.backup.last_ok),
        "the backup ended well"
    );
    let all = painted(cx);
    assert!(!all.iter().any(|t| t == "Stopped."), "not stopped: {all:?}");
    assert!(
        all.iter().any(|t| t == HIDDEN_GALLERY),
        "its list came, unnamed: {all:?}"
    );
    nowhere(cx, "secret", "Verify after narrowing");
}

/// The view narrows while a backup runs with the Restore list up: a line says the list comes back, and it does,
/// filtered, once the backup ends.
#[gpui_kit::test]
fn restore_list_waits_for_a_running_backup(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("secret", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("secret".into(), true)]), cx));
    frames(cx);
    assert!(run("library.reveal_hidden", cx));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2600.)));
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Backup, cx);
    });
    frames(cx);
    let dest = d.path().join("drive");
    std::fs::create_dir(&dest).unwrap();
    click(cx, "backup-choose");
    let to = dest.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![to]));
    frames(cx);
    click(cx, "backup-run");
    click(cx, "backup-restore");
    cx.simulate_path_prompt_response(move |_| Some(vec![dest]));
    frames(cx);
    assert!(painted(cx).iter().any(|t| t == "secret"), "revealed: listed");
    // a second backup starts and the view narrows before it ends (nothing has run off the UI thread yet)
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.click("backup-run", cx);
    });
    view.update(cx, |a, cx| a.set_reveal(false, cx));
    let now = painted(cx);
    assert!(now.iter().any(|t| t == WAITS_FOR_RUN), "said: {now:?}");
    assert!(!now.iter().any(|t| t == "secret"));
    frames(cx);
    let after = painted(cx);
    assert!(after.iter().any(|t| t == "beta"), "back, filtered: {after:?}");
    assert!(!after.iter().any(|t| t == "secret" || t == WAITS_FOR_RUN));
}

/// A look search lands only under the view it started in, with the cover down: its own landing check, apart from
/// the stop that narrowing makes.
#[gpui_kit::test]
fn look_search_lands_only_where_it_started(cx: &mut TestAppContext) {
    use mezzotint_core::looks::LookSearch;
    use mezzotint_core::shown::Shown;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let search = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.update(cx, |a, cx| {
            a.go(Screen::Galleries, cx);
            a.look_search(LookSearch::Colour([0, 0, 0]), cx);
            assert!(a.looking.is_some(), "a search started");
        });
    };
    let on_looks = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        matches!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Looks(_))
    };
    // left alone, it lands
    search(&view, cx);
    frames(cx);
    assert!(on_looks(&view, cx), "a search lands");
    // the cover goes up while it runs (nothing was revealed, so nothing stops it): it lands nowhere
    search(&view, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    assert!(
        view.read_with(cx, |a, _| a.looking.is_some()),
        "still running under the cover"
    );
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!on_looks(&view, cx), "landed under the cover");
    // the view changes under it without the window's narrowing: it lands nowhere
    search(&view, cx);
    let l = lib(&view, cx);
    l.set_shown(Shown {
        safe_only: true,
        ..l.shown()
    });
    frames(cx);
    assert!(!on_looks(&view, cx), "landed under another view");
}

/// The sidebar's chip says **Hidden galleries shown** whole at the default width, not cut short.
#[gpui_kit::test]
fn shown_chip_reads_whole(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("secret", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("secret".into(), true)]), cx));
    frames(cx);
    assert!(run("library.reveal_hidden", cx));
    let all = painted(cx);
    assert!(all.iter().any(|t| t == SHOWN_LABEL), "{all:?}");
    let chip = cx.update(|window, _| window.find("hidden-shown").bounds());
    let label = cx.update(|window, _| texts(window).iter().find(|t| t.text() == SHOWN_LABEL).unwrap().bounds());
    let button = cx.update(|window, _| window.find("hide-again").bounds());
    assert!(label.right() <= chip.right(), "inside the chip: {label:?} in {chip:?}");
    // the label has the chip's width to itself: Hide again sits under it, not beside it
    assert!(button.top() >= label.bottom(), "{button:?} under {label:?}");
}

/// The right-click menu shows the half of each on/off pair that can change a pick (both for a mixed pick), never
/// one greyed out beside the other.
#[gpui_kit::test]
fn menu_shows_the_half_that_applies(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let rows = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        let g = grid(view, cx);
        g.read_with(cx, |g, _| g.menu_ids())
    };
    let has = |rows: &[&str], id: &str| rows.contains(&id);
    pick(&view, cx, &["beta"]);
    let r = rows(&view, cx);
    assert!(has(&r, "selection.hide") && !has(&r, "selection.unhide"), "{r:?}");
    assert!(
        has(&r, "selection.mark_safe") && !has(&r, "selection.unmark_safe"),
        "{r:?}"
    );
    assert!(run("selection.mark_safe", cx));
    pick(&view, cx, &["beta"]);
    let r = rows(&view, cx);
    assert!(
        has(&r, "selection.unmark_safe") && !has(&r, "selection.mark_safe"),
        "marked: {r:?}"
    );
    // a mixed pick can go either way
    pick(&view, cx, &["alpha", "beta"]);
    let r = rows(&view, cx);
    assert!(
        has(&r, "selection.unmark_safe") && has(&r, "selection.mark_safe"),
        "mixed: {r:?}"
    );
    // hidden and revealed: only Unhide
    pick(&view, cx, &["alpha"]);
    assert!(run("selection.hide", cx));
    assert!(run("library.reveal_hidden", cx));
    pick(&view, cx, &["alpha"]);
    let r = rows(&view, cx);
    assert!(
        has(&r, "selection.unhide") && !has(&r, "selection.hide"),
        "hidden: {r:?}"
    );
    // Repair stays the last row
    assert_eq!(r.last(), Some(&"gallery.repair"));
}

/// The sidebar's foot at its narrowest with Larger text, with everything paused, Safe mode on and a reveal: every row
/// and button inside the sidebar's edges. Then the reveal's row alone (Safe mode wins over a reveal, so the two rows
/// never show together).
#[gpui_kit::test]
fn foot_fits_narrowest_sidebar(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1024.), gpui_kit::px(700.)));
    cx.update(|window, cx| {
        let look = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    view.update(cx, |a, cx| {
        a.set_sidebar_width(*mezzotint_app::customise::SIDEBAR_REM.start(), cx);
        a.set_pause_everything(true, cx);
        a.set_reveal(true, cx);
    });
    assert!(run("library.safe_mode", cx));
    let fits = |cx: &mut VisualTestContext, ids: &[&'static str]| {
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
            let side = window.find("sidebar").bounds();
            let mut ids = ids.to_vec();
            if window.try_find(mezzotint_app::app_menu::BUTTON).is_some() {
                ids.push(mezzotint_app::app_menu::BUTTON);
            }
            for id in ids {
                let b = window.find(id).bounds();
                assert!(
                    b.left() >= side.left() && b.right() <= side.right(),
                    "{id} past the sidebar's edge: {b:?} in {side:?}"
                );
                assert!(b.size.width > gpui_kit::px(12.), "{id} squeezed: {b:?}");
            }
        });
    };
    let buttons = ["palette-hint", "privacy", "hide-now", "nav-help", "nav-settings"];
    let mut ids = vec!["downloads-paused", "pause-everything", "safe-mode-on"];
    ids.extend(buttons);
    fits(cx, &ids);
    assert!(!drawn(cx, "hidden-shown"), "Safe mode wins over a reveal");
    assert!(run("library.safe_mode", cx));
    let mut ids = vec!["hidden-shown", "hide-again"];
    ids.extend(buttons);
    fits(cx, &ids);
}
