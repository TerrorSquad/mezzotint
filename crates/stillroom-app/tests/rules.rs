//! Rules in the window (M25 Task 6, ADR 0025): an arriving gallery tagged, rated, filed and hidden by one batch
//! that one Undo takes back; events waiting under the cover and while converting, and dropped on lock; a rule's
//! plugin action run as if clicked (and skipped when the plugin is off); Run now as one batch; Preview's count; the
//! screen at Larger text.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use std::path::Path;
use std::sync::Arc;
use stillroom_app::actions::RunRuleNow;
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::rules_run::RULES_POLL;
use stillroom_core::collections::Collection;
use stillroom_core::edits::Edit;
use stillroom_core::labels::Rated;
use stillroom_core::library::OpenLibrary;
use stillroom_core::rules::events::{Event, How};
use stillroom_core::rules::{Action, Rule, When};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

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

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect()
    })
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    key: Option<&str>,
) -> (Entity<StillroomApp>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("STILLROOM_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn lib(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn rule(name: &str, matches: &str, actions: Vec<Action>) -> Rule {
    let id: String = name
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_lowercase)
        .chain("aaaaaaaa".chars())
        .take(8)
        .collect();
    Rule {
        id,
        name: name.into(),
        on: true,
        when: vec![When::Added],
        matches: matches.into(),
        match_all: true,
        actions,
        created: 1,
    }
}

/// Saves `rules` through the window (an `Edit::Rules`), and waits for them to be read.
fn set_rules(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, rules: Vec<Rule>) {
    view.update(cx, |a, cx| a.change_rules("Rules".into(), rules, cx));
    frames(cx);
    view.update(cx, |a, _| a.undo.clear());
}

fn arrive(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, gallery: &str) {
    view.read_with(cx, |a, _| {
        a.rules.as_ref().unwrap().bus.publish(Event::GalleryAdded {
            gallery: gallery.into(),
            how: How::Download,
            depth: 0,
        });
    });
}

/// One poll of the rules, and what it set going.
fn tick(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(RULES_POLL);
    frames(cx);
    cx.executor().advance_clock(RULES_POLL);
    frames(cx);
}

fn tags(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, g: &str) -> Vec<String> {
    lib(view, cx)
        .every_gallery()
        .unwrap()
        .into_iter()
        .find(|s| s.name == g)
        .map_or_else(Vec::new, |s| s.tags)
}

fn rating(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, g: &str) -> Option<u8> {
    let lib = lib(view, cx);
    (1..=5u8).find(|n| {
        let q = stillroom_core::query::parse(&format!("rating:{n}")).unwrap();
        lib.galleries_matching(&q, &jiff::ZonedDateTime::now())
            .unwrap()
            .contains(g)
    })
}

#[gpui_kit::test]
fn rule_tags_arriving_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    set_rules(
        &view,
        cx,
        vec![rule("Arrivals", "", vec![Action::Tag(vec!["new".into()])])],
    );
    arrive(&view, cx, "alpha");
    tick(cx);
    assert_eq!(tags(&view, cx, "alpha"), ["new"]);
    assert!(tags(&view, cx, "beta").is_empty(), "only the arrival");
    assert!(
        painted(cx).iter().any(|t| t.contains("Rules: Arrivals")),
        "a toast names the rule"
    );
}

#[gpui_kit::test]
fn rule_adds_to_collection_and_rates(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    view.update(cx, |a, cx| {
        a.apply_edit(
            Edit::Collections(vec![Collection {
                id: "favs0000".into(),
                name: "Favourites".into(),
                galleries: Vec::new(),
            }]),
            cx,
        );
    });
    frames(cx);
    set_rules(
        &view,
        cx,
        vec![rule(
            "File",
            "",
            vec![Action::Collection("favs0000".into()), Action::Rate(4)],
        )],
    );
    arrive(&view, cx, "alpha");
    tick(cx);
    let c = lib(&view, cx).collections().unwrap();
    assert_eq!(c[0].galleries, ["alpha"]);
    assert_eq!(rating(&view, cx, "alpha"), Some(4));
}

#[gpui_kit::test]
fn rule_hides_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    set_rules(&view, cx, vec![rule("Away", "", vec![Action::Hide])]);
    arrive(&view, cx, "alpha");
    tick(cx);
    let shown: Vec<String> = lib(&view, cx)
        .galleries()
        .unwrap()
        .into_iter()
        .map(|g| g.name)
        .collect();
    assert_eq!(shown, ["beta"], "alpha is hidden");
}

#[gpui_kit::test]
fn one_undo_takes_rule_batch(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    set_rules(
        &view,
        cx,
        vec![
            rule("Tagger", "", vec![Action::Tag(vec!["new".into()])]),
            rule("Rater", "", vec![Action::Rate(5)]),
        ],
    );
    arrive(&view, cx, "alpha");
    tick(cx);
    assert_eq!(tags(&view, cx, "alpha"), ["new"]);
    assert_eq!(rating(&view, cx, "alpha"), Some(5));
    view.update(cx, StillroomApp::undo_last);
    frames(cx);
    assert_eq!(tags(&view, cx, "alpha"), [] as [String; 0]);
    assert_eq!(rating(&view, cx, "alpha"), None, "one undo took both rules' work");
    assert!(!view.read_with(cx, |a, _| a.undo.can_undo()), "it was one step");
}

#[gpui_kit::test]
fn rules_wait_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    set_rules(
        &view,
        cx,
        vec![rule("Arrivals", "", vec![Action::Tag(vec!["new".into()])])],
    );
    view.update(cx, StillroomApp::cover);
    frames(cx);
    arrive(&view, cx, "alpha");
    tick(cx);
    assert!(tags(&view, cx, "alpha").is_empty(), "nothing acts under the cover");
    assert_eq!(
        view.read_with(cx, |a, _| a.rules.as_ref().unwrap().bus.waiting()),
        1,
        "it waits"
    );
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    tick(cx);
    assert_eq!(tags(&view, cx, "alpha"), ["new"], "and acts once the cover is down");
}

#[gpui_kit::test]
fn rules_dropped_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), Some(K1));
    let g = lib(&view, cx).galleries().unwrap()[0].name.clone();
    set_rules(
        &view,
        cx,
        vec![rule("Arrivals", "", vec![Action::Tag(vec!["new".into()])])],
    );
    view.update(cx, StillroomApp::cover);
    arrive(&view, cx, &g);
    view.update(cx, StillroomApp::lock);
    frames(cx);
    view.read_with(cx, |a, _| {
        assert!(a.library.is_none(), "locked");
        assert!(a.rules.is_none(), "the bus went with the library");
        assert!(a.rules_carried.is_empty(), "nothing carried");
    });
    drop(view.read_with(cx, |a, _| a.retiring()).settle());
    // opened again with the typed key
    view.update(cx, StillroomApp::toggle_hidden);
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "unlocked");
    tick(cx);
    assert_eq!(view.read_with(cx, |a, _| a.rules.as_ref().unwrap().bus.waiting()), 0);
    assert!(tags(&view, cx, &g).is_empty(), "what waited was forgotten");
}

#[gpui_kit::test]
fn rules_hold_while_converting(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    set_rules(
        &view,
        cx,
        vec![rule("Arrivals", "", vec![Action::Tag(vec!["new".into()])])],
    );
    // the Converting screen is up: rules hold
    view.update(cx, |a, _| a.screen = Screen::Converting);
    arrive(&view, cx, "alpha");
    view.update(cx, StillroomApp::drain_rules);
    cx.run_until_parked();
    assert!(tags(&view, cx, "alpha").is_empty(), "nothing acts while converting");
    assert_eq!(view.read_with(cx, |a, _| a.rules.as_ref().unwrap().bus.waiting()), 1);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    tick(cx);
    assert_eq!(tags(&view, cx, "alpha"), ["new"]);
}

#[gpui_kit::test]
fn run_now_one_batch(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    let mut r = rule("Everything", "", vec![Action::Tag(vec!["seen".into()])]);
    r.on = false;
    let id = r.id.clone();
    set_rules(&view, cx, vec![r]);
    view.update(cx, |a, cx| a.go(Screen::Rules, cx));
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(RunRuleNow { id }), cx));
    frames(cx);
    assert_eq!(tags(&view, cx, "alpha"), ["seen"]);
    assert_eq!(tags(&view, cx, "beta"), ["seen"], "an off rule still runs now");
    view.update(cx, StillroomApp::undo_last);
    frames(cx);
    assert!(tags(&view, cx, "alpha").is_empty() && tags(&view, cx, "beta").is_empty());
    assert!(!view.read_with(cx, |a, _| a.undo.can_undo()), "one step");
}

#[gpui_kit::test]
fn preview_counts_matches(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::Ratings(vec![(Rated::Gallery("beta".into()), 4)]), cx);
    });
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(stillroom_app::actions::NewRule), cx));
    frames(cx);
    let screen = view.read_with(cx, |a, _| a.rules_view.as_ref().unwrap().0.clone());
    view.update_in(cx, |_, window, cx| {
        screen.update(cx, |v, cx| {
            let q = v.editor.as_ref().unwrap().query.clone();
            q.update(cx, |i, cx| i.set_value("rating>=4", window, cx));
        });
    });
    cx.update(|window, cx| window.click("rule-preview", cx));
    frames(cx);
    let got = screen.read_with(cx, |v, _| v.editor.as_ref().unwrap().preview.clone());
    assert_eq!(got, Some(Ok(1)));
    assert!(painted(cx).iter().any(|t| t == "Matches 1 gallery now"));
    // saved from the editor: one rule, through an edit
    screen.update_in(cx, |v, window, cx| {
        let n = v.editor.as_ref().unwrap().name.clone();
        n.update(cx, |i, cx| i.set_value("Good ones", window, cx));
        v.editor.as_mut().unwrap().colour = Some(stillroom_core::labels::Colour::Green);
    });
    cx.update(|window, cx| window.click("rule-save", cx));
    frames(cx);
    let saved = lib(&view, cx).rules().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].matches, "rating>=4");
    let listed = cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.try_find(("rule", 0usize)).is_some()
    });
    assert!(listed, "listed");
}

#[gpui_kit::test]
fn rules_screen_fits_at_larger_text(cx: &mut TestAppContext) {
    use stillroom_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    let mut r = rule(
        "A rule with a rather long name for its row",
        "rating>=4 site:example.org",
        vec![Action::Tag(vec!["one".into(), "two".into()]), Action::Rate(3)],
    );
    r.when = vec![When::Added, When::DownloadDone, When::SubscriptionFound];
    set_rules(&view, cx, vec![r]);
    view.update(cx, |a, cx| a.go(Screen::Rules, cx));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1024.), gpui_kit::px(700.)));
    cx.update(|window, cx| {
        let look = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    frames(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let width = window.viewport_size().width;
        for id in ["rules-new", "rule-run", "rule-delete", "rule-on"] {
            let id: gpui_kit::ElementId = match id {
                "rules-new" => id.into(),
                _ => (id, 0usize).into(),
            };
            let b = window.find(id.clone()).bounds();
            assert!(
                b.right() <= width && b.left() >= gpui_kit::px(0.),
                "{id:?} off screen: {b:?}"
            );
        }
    });
}

#[cfg(feature = "plugins")]
mod plugin {
    use super::{arrive, frames, lib, open, painted, rule, set_rules, tick};
    use crate::common::library;
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use std::collections::BTreeSet;
    use std::path::Path;
    use stillroom_app::app::StillroomApp;
    use stillroom_app::plugins::Permission;
    use stillroom_app::plugins::grants;
    use stillroom_core::rules::Action;

    fn install(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) {
        let granted: BTreeSet<Permission> = [
            Permission::UiMenu,
            Permission::LibraryRead,
            Permission::LibraryWrite,
            Permission::PicturesRead,
        ]
        .into_iter()
        .collect();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../stillroom-plugins/tests/fixtures/sample.wasm");
        view.update(cx, |app, _| {
            let host = app.plugin_host().unwrap();
            grants::install(host.runtime(), std::fs::read(sample).unwrap())
                .unwrap()
                .commit(host.library(), &granted, false)
                .unwrap();
        });
        offers_read(view, cx, 1);
    }

    fn offers_read(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, expect: usize) {
        view.update(cx, StillroomApp::refresh_plugin_offers);
        for _ in 0..200 {
            frames(cx);
            if cx.update(|_, cx| stillroom_app::plugin_menus::offers(cx).len()) == expect {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the offers never came");
    }

    fn run_ends(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) {
        for _ in 0..500 {
            tick(cx);
            if view.read_with(cx, |a, _| {
                a.plugin_run.is_none() && !a.undo.busy && a.rules.as_ref().is_none_or(|r| r.plugins.is_empty())
            }) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the run never ended");
    }

    fn landscape() -> Action {
        Action::Plugin {
            plugin: "sample".into(),
            action: "tag-landscape".into(),
        }
    }

    #[gpui_kit::test]
    fn rule_runs_plugin_action(cx: &mut TestAppContext) {
        let d = tempfile::tempdir().unwrap();
        let data = library(d.path(), None, &[("alpha", 2)]);
        let (view, cx) = open(cx, &data, d.path(), None);
        install(&view, cx);
        set_rules(&view, cx, vec![rule("Landscapes", "", vec![landscape()])]);
        arrive(&view, cx, "alpha");
        tick(cx);
        run_ends(&view, cx);
        let tags = lib(&view, cx).picture_tags("alpha").unwrap();
        assert_eq!(tags.len(), 2, "every picture of the gallery: {tags:?}");
        assert!(tags.values().all(|t| t == &["landscape".to_string()]));
    }

    #[gpui_kit::test]
    fn rule_plugin_action_off_skipped(cx: &mut TestAppContext) {
        let d = tempfile::tempdir().unwrap();
        let data = library(d.path(), None, &[("alpha", 1)]);
        let (view, cx) = open(cx, &data, d.path(), None);
        install(&view, cx);
        view.update(cx, |a, _| {
            grants::set_on(a.plugin_host().unwrap().library(), "sample", false).unwrap();
        });
        offers_read(&view, cx, 0);
        set_rules(&view, cx, vec![rule("Landscapes", "", vec![landscape()])]);
        arrive(&view, cx, "alpha");
        tick(cx);
        assert!(view.read_with(cx, |a, _| a.plugin_run.is_none()), "nothing runs");
        assert!(
            lib(&view, cx)
                .picture_tags("alpha")
                .unwrap()
                .values()
                .all(Vec::is_empty)
        );
        assert!(
            painted(cx).iter().any(|t| t.contains("was skipped")),
            "the toast says so"
        );
    }
}
