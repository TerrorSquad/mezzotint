//! Tag groups and smart folders on screen (ADR 0017): Settings › Tag groups colouring chips, each change undone;
//! the sidebar's Smart folders, the rule dialog's rows and text, a folder refilling as ratings change, rename,
//! edit as text and delete each undone; nothing of them before the library opens; a folder whose text no longer
//! reads saying why.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::actions::{DeleteSmartFolder, EditSmartFolder, NewSmartFolder, RenameSmartFolder};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::look;
use mezzotint_app::smart_view::{RuleField, SmartDialog};
use mezzotint_core::edits::Edit;
use mezzotint_core::labels::{Colour, Rated};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::smart::{Match, Place, SmartFolder};
use std::path::Path;
use std::sync::Arc;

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

fn keys(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    frames(cx);
}

fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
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

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn edit(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, e: Edit) {
    view.update(cx, |a, cx| a.apply_edit(e, cx));
    frames(cx);
}

fn grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.read_with(cx, |a, _| a.galleries.clone()).unwrap()
}

fn shown(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    let g = grid(view, cx);
    let mut v: Vec<String> = g.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect());
    v.sort();
    v
}

fn dialog(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<SmartDialog> {
    view.read_with(cx, |a, _| a.smart_dialog.as_ref().map(|(d, _)| d.clone()))
        .expect("the rule dialog is open")
}

fn dispatch(cx: &mut VisualTestContext, action: Box<dyn gpui_kit::Action>) {
    cx.update(|window, cx| window.dispatch_action(action, cx));
    frames(cx);
}

fn folders(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<SmartFolder> {
    lib(view, cx).smart_folders().unwrap()
}

/// Settings at Browsing, in a window tall enough to show Tag groups without scrolling.
fn settings(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(3000.)));
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Browsing, cx);
    });
    frames(cx);
}

fn undo(cx: &mut VisualTestContext) {
    let u = secondary("z", cx);
    keys(cx, &u);
}

#[gpui_kit::test]
fn tag_group_colours_chips(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    edit(
        &view,
        cx,
        Edit::Tags(vec![("alpha".into(), vec!["zebra".into(), "monet".into()])]),
    );
    assert_eq!(painted(cx).iter().filter(|t| *t == "zebra").count(), 1);
    settings(&view, cx);
    assert!(drawn(cx, "tag-groups"));
    // Add group: "New group", its name field open
    click(cx, "tag-group-new");
    assert!(view.read_with(cx, |a, _| a.tag_group_naming.is_some()));
    let field = view.read_with(cx, |a, _| a.tag_group_naming.as_ref().unwrap().1.clone());
    cx.update(|window, cx| field.update(cx, |s, cx| s.set_value("artist", window, cx)));
    keys(cx, "enter");
    click(cx, "tag-group-0-colour-blue");
    // its tags through the tag editor
    click(cx, "tag-group-0-tags");
    cx.simulate_input("monet");
    keys(cx, "enter");
    click(cx, "tag-done");
    let groups = lib(&view, cx).tag_groups().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(
        (groups[0].name.as_str(), groups[0].colour, groups[0].tags.as_slice()),
        ("artist", Colour::Blue, ["monet".to_string()].as_slice())
    );

    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    let blue = cx.update(|_, cx| look::mark(look::LABEL_BLUE, gpui_kit::component::ActiveTheme::theme(cx).is_dark()));
    let colour = cx.update(|_, cx| mezzotint_app::tag_groups_settings::chip_colour("monet", cx));
    assert_eq!(colour, Some(blue), "a grouped tag's chip takes its group's colour");
    assert_eq!(
        cx.update(|_, cx| mezzotint_app::tag_groups_settings::chip_colour("zebra", cx)),
        None
    );
    // grouped first, then by name: monet leads the card although it was tagged second
    let t = painted(cx);
    let (m, z) = (
        t.iter().position(|x| x == "monet").unwrap(),
        t.iter().position(|x| x == "zebra").unwrap(),
    );
    assert!(m < z, "{t:?}");
}

#[gpui_kit::test]
fn tag_groups_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    settings(&view, cx);
    click(cx, "tag-group-new");
    keys(cx, "escape");
    let lib = lib(&view, cx);
    assert_eq!(lib.tag_groups().unwrap().len(), 1);
    click(cx, "tag-group-0-colour-red");
    assert_eq!(lib.tag_groups().unwrap()[0].colour, Colour::Red);
    undo(cx);
    assert_eq!(lib.tag_groups().unwrap()[0].colour, Colour::Blue, "the colour undone");
    assert!(
        view.read_with(cx, |a, _| a.tag_groups.as_ref().unwrap()[0].colour == Colour::Blue),
        "the screen reads it back"
    );
    click(cx, "tag-group-0-remove");
    assert_eq!(lib.tag_groups().unwrap(), Vec::new());
    undo(cx);
    assert_eq!(lib.tag_groups().unwrap().len(), 1, "the removal undone");
    undo(cx);
    assert!(lib.tag_groups().unwrap().is_empty(), "the group's adding undone");
    assert!(!drawn(cx, "tag-group-0"));
}

#[gpui_kit::test]
fn smart_folder_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("a", 1), ("b", 1), ("c", 1), ("d", 1), ("e", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    edit(&view, cx, Edit::Ratings(vec![(Rated::Gallery("a".into()), 4)]));
    edit(&view, cx, Edit::ColourLabels(vec![("b".into(), Some(Colour::Red))]));
    assert!(drawn(cx, "smart-folders"), "the section shows with none yet");

    // New smart folder: rating at least 4, any, colour label is red
    click(cx, "smart-new");
    let dlg = dialog(&view, cx);
    assert!(drawn(cx, "smart-dialog"));
    cx.update(|window, cx| {
        dlg.update(cx, |d, cx| {
            d.name.update(cx, |s, cx| s.set_value("Best", window, cx));
            assert_eq!(d.rows.len(), 1, "a new folder starts with a row");
            assert_eq!(d.rows[0].field, RuleField::Rating);
            d.rows[0].value.update(cx, |s, cx| s.set_value("4", window, cx));
            d.add_rule(
                &mezzotint_app::smart_view::Rule {
                    field: RuleField::Label,
                    op: 0,
                    value: "red".into(),
                },
                window,
                cx,
            );
        });
    });
    click(cx, "smart-match-any");
    click(cx, "smart-save");
    let problem = view.read_with(cx, |a, cx| {
        a.smart_dialog.as_ref().and_then(|(d, _)| d.read(cx).problem.clone())
    });
    assert!(
        view.read_with(cx, |a, _| a.smart_dialog.is_none()),
        "saved and closed: {problem:?}"
    );
    let f = folders(&view, cx);
    assert_eq!(f.len(), 1);
    assert_eq!(
        (f[0].name.as_str(), f[0].matches, f[0].query.as_str()),
        ("Best", Match::Any, "rating>=4 label:red")
    );
    let id = f[0].id.clone();
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::SmartFolder(id.clone())
    );
    assert!(drawn(cx, "smart-0"));
    assert_eq!(shown(&view, cx), ["a", "b"], "two of five");

    // rate a third 5: it appears
    edit(&view, cx, Edit::Ratings(vec![(Rated::Gallery("c".into()), 5)]));
    assert_eq!(shown(&view, cx), ["a", "b", "c"]);

    // the grid's own search narrows it further
    let g = grid(&view, cx);
    g.update_in(cx, |g, window, cx| g.set_search("label:red", window, cx));
    frames(cx);
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    frames(cx);
    assert_eq!(shown(&view, cx), ["b"], "both sets intersect");
    g.update_in(cx, |g, window, cx| g.set_search("", window, cx));
    frames(cx);

    // Rename, undone
    dispatch(cx, Box::new(RenameSmartFolder { id: id.clone() }));
    let dlg = dialog(&view, cx);
    assert!(dlg.read_with(cx, |d, _| d.rename_only));
    cx.update(|window, cx| dlg.update(cx, |d, cx| d.name.update(cx, |s, cx| s.set_value("Top", window, cx))));
    click(cx, "smart-save");
    assert_eq!(folders(&view, cx)[0].name, "Top");
    assert_eq!(
        folders(&view, cx)[0].query,
        "rating>=4 label:red",
        "a rename keeps the rules"
    );
    undo(cx);
    assert_eq!(folders(&view, cx)[0].name, "Best");

    // Edit as text, undone
    dispatch(cx, Box::new(EditSmartFolder { id: id.clone() }));
    let dlg = dialog(&view, cx);
    assert_eq!(dlg.read_with(cx, |d, _| d.rows.len()), 2, "the rules as rows");
    click(cx, "smart-as-text");
    let text = dlg.read_with(cx, |d, cx| d.text.read(cx).value().to_string());
    assert_eq!(text, "rating>=4 label:red", "the text itself");
    cx.update(|window, cx| {
        dlg.update(cx, |d, cx| {
            d.text.update(cx, |s, cx| s.set_value("label:red", window, cx));
        });
    });
    click(cx, "smart-save");
    assert_eq!(folders(&view, cx)[0].query, "label:red");
    assert_eq!(shown(&view, cx), ["b"], "it fills again from the new rules");
    undo(cx);
    assert_eq!(folders(&view, cx)[0].query, "rating>=4 label:red");
    assert_eq!(shown(&view, cx), ["a", "b", "c"]);

    // Delete, undone
    dispatch(cx, Box::new(DeleteSmartFolder { id: id.clone() }));
    assert_eq!(folders(&view, cx), Vec::new());
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Galleries,
        "off its screen"
    );
    assert!(!drawn(cx, "smart-0"));
    undo(cx);
    assert_eq!(folders(&view, cx).len(), 1);
    assert!(drawn(cx, "smart-0"));
}

#[gpui_kit::test]
fn smart_needs_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    assert!(!drawn(cx, "smart-folders"));
    assert!(!drawn(cx, "smart-new"));
    assert_eq!(view.read_with(cx, |a, _| a.smart_read), 0, "the file isn't read");
    assert_eq!(view.read_with(cx, |a, _| a.tag_groups_read), 0);
    dispatch(cx, Box::new(NewSmartFolder));
    assert!(view.read_with(cx, |a, _| a.smart_dialog.is_none()));
}

#[gpui_kit::test]
fn smart_bad_query_says_why(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let bad = SmartFolder {
        id: "abcdefgh".into(),
        name: "Broken".into(),
        matches: Match::All,
        query: "sitee:example.com".into(),
        place: Place::Galleries,
    };
    edit(&view, cx, Edit::SmartFolders(vec![bad]));
    frames(cx);
    view.update(cx, |a, cx| a.go(Screen::SmartFolder("abcdefgh".into()), cx));
    frames(cx);
    assert!(shown(&view, cx).is_empty(), "holds nothing");
    assert!(drawn(cx, "empty-smart"));
    let why = grid(&view, cx).read_with(cx, |g, _| g.smart.as_ref().and_then(|s| s.why.clone()));
    assert_eq!(why.as_deref(), Some("There's no sitee: field, did you mean site:?"));
    // Edit conditions opens on the text, saying why
    dispatch(cx, Box::new(EditSmartFolder { id: "abcdefgh".into() }));
    let dlg = dialog(&view, cx);
    assert!(dlg.read_with(cx, |d, _| d.as_text && d.problem.is_some()));
}

#[gpui_kit::test]
fn smart_dialog_esc_closes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    click(cx, "smart-new");
    let dlg = dialog(&view, cx);
    cx.update(|window, cx| {
        dlg.update(cx, |d, cx| {
            d.name.update(cx, |s, cx| {
                s.set_value("Best", window, cx);
                s.focus(window, cx);
            });
        });
    });
    frames(cx);
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.smart_dialog.is_none()), "Esc closes it");
    assert!(!drawn(cx, "smart-dialog"));
    assert_eq!(folders(&view, cx), Vec::new(), "nothing written");
}

#[gpui_kit::test]
fn tag_group_name_esc_keeps_name(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    settings(&view, cx);
    click(cx, "tag-group-new");
    keys(cx, "escape");
    let lib = lib(&view, cx);
    let before = lib.tag_groups().unwrap()[0].name.clone();
    click(cx, "tag-group-0-name");
    assert!(view.read_with(cx, |a, _| a.tag_group_naming.is_some()), "naming");
    let input = view.read_with(cx, |a, _| a.tag_group_naming.as_ref().unwrap().1.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.set_value("Renamed", window, cx)));
    keys(cx, "escape");
    assert!(
        view.read_with(cx, |a, _| a.tag_group_naming.is_none()),
        "Esc ends the naming"
    );
    assert_eq!(lib.tag_groups().unwrap()[0].name, before, "nothing changed");
}

/// The own folder made read-only (and back with `false`); none when the write would still work (run as root).
#[cfg(unix)]
fn read_only(data: &Path, on: bool) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    let own = data.join("mezzotint");
    let mode = if on { 0o555 } else { 0o755 };
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(mode)).unwrap();
    if on && std::fs::write(own.join("probe"), b"").is_ok() {
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
        return false;
    }
    true
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

/// A new folder from the dialog: named, rated at least `rating`.
fn new_folder(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, name: &str, rating: &str) {
    click(cx, "smart-new");
    let dlg = dialog(view, cx);
    cx.update(|window, cx| {
        dlg.update(cx, |d, cx| {
            d.name.update(cx, |s, cx| s.set_value(name, window, cx));
            d.rows[0].value.update(cx, |s, cx| s.set_value(rating, window, cx));
        });
    });
    click(cx, "smart-save");
}

/// A smart folder whose write fails: the sidebar shows what the file holds, and the next change doesn't write the
/// failed one after all.
#[cfg(unix)]
#[gpui_kit::test]
fn failed_smart_folder_matches_file(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    if !read_only(&data, true) {
        return;
    }
    new_folder(&view, cx, "Failed", "4");
    read_only(&data, false);
    frames(cx);
    let t = toast(&view, cx);
    assert!(t.as_deref().is_some_and(|t| t.starts_with("Couldn't")), "{t:?}");
    assert_eq!(
        view.read_with(cx, |a, _| a.smart_folders.clone()),
        Some(folders(&view, cx)),
        "as the file has it"
    );
    assert!(!drawn(cx, "smart-0"));
    new_folder(&view, cx, "Second", "5");
    let names: Vec<String> = folders(&view, cx).into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["Second"], "the failed one never written");
}

/// A tag group whose write fails: Settings shows what the file holds, and the chips keep no failed colour.
#[cfg(unix)]
#[gpui_kit::test]
fn failed_tag_group_matches_file(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    settings(&view, cx);
    if !read_only(&data, true) {
        return;
    }
    click(cx, "tag-group-new");
    keys(cx, "escape");
    read_only(&data, false);
    frames(cx);
    let t = toast(&view, cx);
    assert!(t.as_deref().is_some_and(|t| t.starts_with("Couldn't")), "{t:?}");
    let lib = lib(&view, cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.tag_groups.clone()),
        Some(lib.tag_groups().unwrap()),
        "as the file has it"
    );
    assert!(!drawn(cx, "tag-group-0"));
    click(cx, "tag-group-new");
    keys(cx, "escape");
    assert_eq!(lib.tag_groups().unwrap().len(), 1, "the failed one never written");
}

/// Edit as text on a new folder: its empty first row isn't a dangling clause.
#[gpui_kit::test]
fn new_folder_as_text_is_empty(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    click(cx, "smart-new");
    let dlg = dialog(&view, cx);
    click(cx, "smart-as-text");
    assert_eq!(dlg.read_with(cx, |d, cx| d.text.read(cx).value().to_string()), "");
}

fn folder(i: usize) -> SmartFolder {
    SmartFolder {
        id: format!("f{i:07}"),
        name: format!("Folder {i}"),
        matches: Match::All,
        query: "rating>=1".into(),
        place: Place::Galleries,
    }
}

/// A change that lands while the dialog is open (an undo, another window's edit) stays when it saves.
#[gpui_kit::test]
fn smart_dialog_saves_onto_current_list(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    click(cx, "smart-new");
    let dlg = dialog(&view, cx);
    edit(&view, cx, Edit::SmartFolders(vec![folder(1)]));
    cx.update(|window, cx| {
        dlg.update(cx, |d, cx| {
            d.name.update(cx, |s, cx| s.set_value("Best", window, cx));
            d.rows[0].value.update(cx, |s, cx| s.set_value("4", window, cx));
        });
    });
    click(cx, "smart-save");
    let names: Vec<String> = folders(&view, cx).into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["Folder 1", "Best"]);
}

/// At the most smart folders there can be, Save says why and the dialog stays.
#[gpui_kit::test]
fn smart_dialog_full_says_why(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let full: Vec<SmartFolder> = (0..mezzotint_core::smart::MAX_SMART).map(folder).collect();
    edit(&view, cx, Edit::SmartFolders(full));
    new_folder(&view, cx, "One more", "4");
    let dlg = dialog(&view, cx);
    let problem = dlg.read_with(cx, |d, _| d.problem.clone()).unwrap_or_default();
    assert!(problem.contains("100"), "{problem:?}");
    assert_eq!(folders(&view, cx).len(), mezzotint_core::smart::MAX_SMART);
}
