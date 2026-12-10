//! Help can't lie: every Show me target is drawn on its topic's screen and ringed there, every label a topic names
//! (`**Label**`) is on that screen, and every name in the source resolves.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Bounds, Entity, Focusable as _, Pixels, TestAppContext, VisualTestContext, px, size};
use mezzotint_app::actions::{ACTIONS, Group, ShowMe, cheat_rows};
use mezzotint_app::app::{KEY_UNUSED, MezzotintApp, Screen};
use mezzotint_app::help::{self, Place, TOPICS};
use mezzotint_app::showme::{Anchors, NOT_ON_SCREEN, Placed, RING_FOR};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use serde_json::{Value, json};
use std::collections::BTreeSet;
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

/// A plain library with one gallery, open, its engine started.
fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(
        view.read_with(cx, |app, _| app.downloads_view.is_some()),
        "the engine started"
    );
    (view, cx)
}

fn show_me(cx: &mut VisualTestContext, topic: &str) {
    let action = ShowMe { topic: topic.into() };
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    frames(cx);
}

fn placed(cx: &mut VisualTestContext, id: &str) -> Option<Placed> {
    cx.update(|_, cx| cx.try_global::<Anchors>().and_then(|a| a.placed.get(id).copied()))
}

fn ring(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.update(|_, cx| cx.try_global::<Anchors>().and_then(|a| a.ring))
}

fn in_window(cx: &mut VisualTestContext, b: Bounds<Pixels>) -> bool {
    let window = cx.update(|window, _| Bounds::new(gpui_kit::point(px(0.), px(0.)), window.viewport_size()));
    b.size.width > px(0.) && b.size.height > px(0.) && window.contains(&b.origin) && window.contains(&b.bottom_right())
}

/// Topics whose controls only an encrypted library draws: checked on a keyed library.
const KEYED: &[&str] = &["passphrase", "change-key", "auto-lock"];

/// A library with one gallery, open: keyed (under K1, from `MEZZOTINT_KEY`) or plain.
fn open_lib<'a>(
    cx: &'a mut TestAppContext,
    d: &Path,
    keyed: bool,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(d, keyed.then_some(K1), &[("alpha", 2)]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if keyed {
        vars.push(("MEZZOTINT_KEY", K1));
    }
    let (view, cx) = start(cx, env(d, &vars));
    frames(cx);
    assert!(
        view.read_with(cx, |app, _| app.downloads_view.is_some()),
        "the engine started"
    );
    (view, cx)
}

/// Every Show me of the topics checked on this kind of library: drawn on its place, in the window, ringed.
fn show_me_targets(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, keyed: bool) -> usize {
    let mut shown = 0;
    for t in TOPICS.iter().filter(|t| KEYED.contains(&t.id) == keyed) {
        let Some(id) = t.show_me else { continue };
        let place = t.place.unwrap_or_else(|| panic!("{}: a Show me needs a place", t.id));
        // from Help, as the Show me button is pressed
        view.update(cx, |app, cx| app.go(Screen::Help(Some(t.id.into())), cx));
        frames(cx);
        show_me(cx, t.id);
        let on = view.read_with(cx, |app, _| app.screen.clone());
        if place == mezzotint_app::help::Place::Gallery {
            // "a gallery": the first listed
            assert_eq!(on, Screen::Gallery("alpha".into()), "{}", t.id);
            frames(cx);
        } else {
            assert_eq!(on, place.screen(), "{}", t.id);
        }
        let p = placed(cx, id).unwrap_or_else(|| panic!("{}: {id} isn't drawn", t.id));
        assert!(in_window(cx, p.visible), "{}: {id} at {p:?}", t.id);
        assert!(ring(cx).is_some(), "{}: ringed", t.id);
        assert!(view.read_with(cx, |app, _| app.notice.is_none()), "{}", t.id);
        shown += 1;
    }
    shown
}

#[gpui_kit::test]
fn show_me_targets_drawn(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_lib(cx, d.path(), false);
    // the colour button shows only with Search by look on
    view.update(cx, |app, cx| app.set_looks(true, cx));
    // a card draws stars only once rated: Show me for ratings points at the first card's
    view.update(cx, |app, cx| {
        app.apply_edit(
            mezzotint_core::edits::Edit::Ratings(vec![(mezzotint_core::labels::Rated::Gallery("alpha".into()), 3)]),
            cx,
        );
    });
    frames(cx);
    assert!(
        show_me_targets(&view, cx, false) >= 5,
        "the topics have Show me targets"
    );
    // Show me for Sites opens the section it points into
    let sites = view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).sites.clone()
    });
    assert!(sites.read_with(cx, |s, _| s.open));
    // milestone 20's targets, each drawn where its topic says (Sites opened for the first two)
    for (topic, id) in [
        ("site-editor", "site-editor"),
        ("site-health", "site-health"),
        ("speed-and-hours", "speed-limit"),
    ] {
        assert_eq!(help::topic(topic).unwrap().show_me, Some(id), "{topic}");
    }
    // milestone 22's targets: each topic points at its own control (drawn by the loop above)
    for (topic, id) in [
        ("themes", "theme-import"),
        ("accent-colour", "accent-custom"),
        ("keys", "keys-section"),
        ("toolbars", "toolbars-section"),
        ("sidebar", "sidebar-section"),
        ("start-screen", "start-screen"),
        ("grid-layouts", "picture-view"),
    ] {
        assert_eq!(help::topic(topic).unwrap().show_me, Some(id), "{topic}");
    }
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Downloads, cx);
    });
    frames(cx);
    // below the fold, beside the speed limit (whose Show me scrolls to it): drawn
    assert!(
        placed(cx, "download-hours").is_some(),
        "the hours' row is drawn on Settings"
    );
}

#[gpui_kit::test]
fn show_me_targets_drawn_keyed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_lib(cx, d.path(), true);
    assert!(show_me_targets(&view, cx, true) >= 2);
}

/// Labels a topic names that the screens of a plain library with one gallery don't draw, each with where it is.
/// Each must still be a label of its topic, so this list can't outlive the text.
const ELSEWHERE: &[(&str, &str, &str)] = &[
    (
        "log",
        "Show log",
        "a download's row on Downloads (show_log_filters_to_one_download, tests/log.rs)",
    ),
    (
        "history",
        "Download again",
        "a History row, with addresses listed (rows_search_and_filters, tests/history.rs)",
    ),
    (
        "history",
        "Find again",
        "a History row of a folder (rows_search_and_filters, tests/history.rs)",
    ),
    (
        "history",
        "Open",
        "a History row whose gallery is in the library (rows_search_and_filters, tests/history.rs)",
    ),
    (
        "history",
        "Clear all",
        "the Clear history… dialog (clear_asks_first, tests/history.rs)",
    ),
    (
        "sign-ins",
        "Forget",
        "Settings › Sign-ins, on a site's row once the jar holds one (empty_import_list_and_forget, tests/sign_ins.rs)",
    ),
    (
        "start-over",
        "Also remove my site definitions",
        "the Start over dialog (start_over_flow, tests/start_over.rs)",
    ),
    (
        "start-over",
        "Delete every picture in this library",
        "the Start over dialog (wrong_phrase_keeps_button_disabled, tests/start_over.rs)",
    ),
    (
        "start-over",
        "Delete everything",
        "the Start over dialog with its galleries ticked (wrong_phrase_keeps_button_disabled, tests/start_over.rs)",
    ),
    (
        "start-over",
        "Back up…",
        "the Start over dialog (start_over_flow, tests/start_over.rs)",
    ),
    (
        "start-over",
        "Forget the key too",
        "the Start over dialog of an encrypted library (forget_key_needs_the_key_text, tests/start_over.rs)",
    ),
    (
        "about",
        "Check for updates",
        "Settings › About, drawn where the check has an address (check_runs_once_a_day, tests/about.rs)",
    ),
    (
        "galleries",
        "Add sample pictures",
        "the empty Galleries, drawn where the sample pictures have a source (add_samples_then_undo, tests/samples.rs)",
    ),
    (
        "about",
        "Check now",
        "Settings › About, drawn where the check has an address (check_runs_once_a_day, tests/about.rs)",
    ),
    (
        "about",
        "Release notes",
        "the Galleries banner and About, once a check found a newer release (banner_once_per_version, tests/about.rs)",
    ),
    (
        "about",
        "Dismiss",
        "the Galleries banner, once a check found a newer release (dismiss_remembers_version, tests/about.rs)",
    ),
    (
        "rules",
        "When",
        "the rule editor (preview_counts_matches, tests/rules.rs)",
    ),
    (
        "rules",
        "Match",
        "the rule editor (preview_counts_matches, tests/rules.rs)",
    ),
    (
        "rules",
        "Preview",
        "the rule editor (preview_counts_matches, tests/rules.rs)",
    ),
    (
        "rules",
        "Then",
        "the rule editor (preview_counts_matches, tests/rules.rs)",
    ),
    ("rules", "Run now", "a rule's row (run_now_one_batch, tests/rules.rs)"),
    (
        "rules",
        "Delete",
        "a rule's row (rules_screen_fits_at_larger_text, tests/rules.rs)",
    ),
    (
        "rules",
        "Undo",
        "the toast after a rule acts (one_undo_takes_rule_batch, tests/rules.rs)",
    ),
    (
        "tags",
        "Suggested",
        "the tag editor over pictures, with Search by look's model (accept_in_editor_waits_for_done, tests/suggest.rs)",
    ),
    (
        "search-by-look",
        "Suggested",
        "the viewer's details, with Search by look's model (accept_in_details_is_one_edit_and_undoes, tests/suggest.rs)",
    ),
    (
        "plugins",
        "Grant",
        "Plugins, on an installed plugin opened (grant_and_revoke_saved, tests/plugins.rs)",
    ),
    (
        "plugins",
        "Revoke",
        "Plugins, on an installed plugin opened (grant_and_revoke_saved, tests/plugins.rs)",
    ),
    (
        "plugins",
        "Remove",
        "Plugins, on an installed plugin opened (remove_confirms, tests/plugins.rs)",
    ),
    (
        "plugins",
        "Reach these sites:",
        "Plugins, on the install card of a plugin that asks to read pages (install_card_lists_hosts, tests/plugin_sites.rs)",
    ),
    (
        "downloading",
        "Recent",
        "Downloads, once a download has a row (recent_filters_and_clear_finished, finished_row_shows_the_gallery_title, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Open",
        "Downloads, once a download has a row (recent_filters_and_clear_finished, finished_row_shows_the_gallery_title, tests/downloads.rs)",
    ),
    (
        "downloading",
        "All",
        "Downloads, once a download has a row (recent_filters_and_clear_finished, finished_row_shows_the_gallery_title, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Active",
        "Downloads, once a download has a row (recent_filters_and_clear_finished, finished_row_shows_the_gallery_title, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Failed",
        "Downloads, once a download has a row (recent_filters_and_clear_finished, finished_row_shows_the_gallery_title, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Done",
        "Downloads, once a download has a row (recent_filters_and_clear_finished, finished_row_shows_the_gallery_title, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Details",
        "Downloads, on a row with pictures that didn't arrive (details_lists_failed_items, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Retry",
        "Downloads, on a failed row (retry_failed, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Open Sign-ins",
        "Downloads, while a site asked for a check (needs_attention_groups, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Show",
        "Downloads, while a download found no pictures (needs_attention_show, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Show all",
        "Downloads, after Needs attention's Show (needs_attention_show, tests/downloads.rs)",
    ),
    (
        "downloading",
        "Clear finished",
        "Downloads, once a download has a row (recent_filters_and_clear_finished, finished_row_shows_the_gallery_title, tests/downloads.rs)",
    ),
    (
        "archive",
        "Fetch pictures I deleted before",
        "Downloads, under the box's Options (box_options_disclosure, tests/downloads.rs)",
    ),
    (
        "paste-many",
        "Open a list of addresses…",
        "Downloads, under the box's Options (box_options_disclosure, tests/downloads.rs)",
    ),
    (
        "find-galleries",
        "Find its galleries",
        "Downloads, once the box holds a list's address (box_find_only_for_a_list, tests/downloads.rs)",
    ),
    (
        "where-i-was",
        "Continue where I was",
        "a gallery's right-click menu and the palette (continue_opens_the_place, tests/places.rs)",
    ),
    (
        "surprise-me",
        "Surprise me",
        "the More menu on Galleries and the palette (tests/places.rs)",
    ),
    (
        "tray",
        "Plain tray icon",
        "Settings › Desktop, only where a panel shows the tray (desktop_section_where_it_applies, tests/background.rs)",
    ),
    (
        "run-in-background",
        "Keep running in the tray when the window closes",
        "Settings › Desktop, only where a panel shows the tray (desktop_section_where_it_applies, tests/background.rs)",
    ),
    (
        "ratings-and-labels",
        "Set colour label…",
        "a gallery's right-click menu and the bar while picking (colour_label_flow, tests/labels.rs)",
    ),
    (
        "smart-folders",
        "Add a rule",
        "the rule dialog (smart_folder_flow, tests/smart.rs)",
    ),
    (
        "smart-folders",
        "Match all",
        "the rule dialog (smart_folder_flow, tests/smart.rs)",
    ),
    (
        "smart-folders",
        "Match any",
        "the rule dialog (smart_folder_flow, tests/smart.rs)",
    ),
    (
        "smart-folders",
        "Edit as text",
        "the rule dialog (smart_folder_flow, tests/smart.rs)",
    ),
    (
        "tags",
        "Tag…",
        "the bar while picking (bulk_tag_pictures, tests/tags.rs)",
    ),
    (
        "selecting",
        "Play",
        "the bar while picking galleries (picking_title_whole_at_larger_text, tests/galleries.rs)",
    ),
    (
        "selecting",
        "Star",
        "the bar while picking pictures (long_title_keeps_toolbar_actions_on_screen, tests/pictures.rs)",
    ),
    (
        "selecting",
        "Tag…",
        "the bar while picking (picking_title_whole_at_larger_text, tests/galleries.rs)",
    ),
    (
        "selecting",
        "Move to Trash",
        "the bar while picking (picking_title_whole_at_larger_text, tests/galleries.rs)",
    ),
    (
        "notes-and-covers",
        "Use as cover",
        "a picture's right-click menu and the viewer's (cover_from_viewer, tests/tags.rs)",
    ),
    (
        "collections",
        "Add to collection…",
        "the bar and the right-click menu while picking galleries (collection_flow, tests/collections.rs)",
    ),
    (
        "collections",
        "New collection",
        "Add to collection…'s picker (collection_flow, tests/collections.rs)",
    ),
    (
        "collections",
        "Remove from collection",
        "a collection's bar while picking (collection_flow, tests/collections.rs)",
    ),
    (
        "rename-merge-split",
        "Rename…",
        "a gallery's right-click menu and the bar (rename_merge_split_flow, tests/organise.rs)",
    ),
    (
        "rename-merge-split",
        "Merge into…",
        "a gallery's right-click menu and the bar (rename_merge_split_flow, tests/organise.rs)",
    ),
    (
        "rename-merge-split",
        "Move to new gallery…",
        "a picture's right-click menu and the bar (rename_merge_split_flow, tests/organise.rs)",
    ),
    (
        "site-editor",
        "Save",
        "the definition editor (editor_flow, tests/site_editor.rs)",
    ),
    (
        "import-definition",
        "Add",
        "the import preview, once a file is picked (import_flow, tests/site_editor.rs)",
    ),
    (
        "source-tags",
        "Save the source's tags",
        "a row of Sites you download from, after a download (sites_health_rows, tests/sites_health.rs)",
    ),
    (
        "repair",
        "Repair",
        "a gallery's right-click menu and the bar while picking (repair_menu_flow, tests/downloads.rs)",
    ),
    (
        "import-definition",
        "Open in editor",
        "the import preview, once a file is picked (import_flow, tests/site_editor.rs)",
    ),
    (
        "galleries",
        "Play all",
        "in the More menu, once open (play_all_opens_mix_grid, tests/play.rs)",
    ),
    (
        "galleries",
        "Show pictures",
        "in the More menu, once open (show_pictures_library_wide, tests/search.rs)",
    ),
    (
        "slideshow",
        "Play all",
        "in the More menu, once open (play_all_opens_mix_grid, tests/play.rs)",
    ),
    (
        "search-syntax",
        "Show pictures",
        "in the More menu, once open (show_pictures_library_wide, tests/search.rs)",
    ),
    (
        "starring",
        "Starred only",
        "the filter bar, once open (chip_writes_query and starred_toggle_is_the_query, tests/filter.rs and tests/search.rs)",
    ),
    ("filter", "Starred only", "the filter bar, once open (tests/filter.rs)"),
    (
        "filter",
        "Clear",
        "the filter bar, once open (clear_keeps_words, tests/filter.rs)",
    ),
    // the select's menu draws its choices where neither painted text nor accessible names reach a test
    ("galleries", "Largest", "the sort's menu, while open"),
    ("galleries", "Most pictures", "the sort's menu, while open"),
    ("galleries", "Name", "the sort's menu, while open"),
    (
        "galleries",
        "Go to Downloads",
        "the empty Galleries screen (empty_guides_named_in_help)",
    ),
    (
        "galleries",
        "Import pictures…",
        "the empty Galleries screen (empty_guides_named_in_help)",
    ),
    (
        "downloading",
        "Paste addresses",
        "the empty Downloads screen with Sites closed (empty_guides_named_in_help)",
    ),
    (
        "find-galleries",
        "Read before",
        "after a folder has been read (tests/find.rs)",
    ),
    (
        "watching",
        "Watch",
        "a finished download's row (watch_hint_after_a_finished_download, tests/watching.rs)",
    ),
    ("watching", "Watch this folder", "the Find panel (tests/find.rs)"),
    (
        "trash",
        "Restore",
        "a row of the Trash, once something is set aside (tests/trash.rs)",
    ),
    (
        "trash",
        "Delete now…",
        "a row of the Trash, once something is set aside (delete_now_asks_then_deletes, tests/trash.rs)",
    ),
    (
        "trash",
        "Done",
        "the Trash's picking bar, once a row is ticked (ticked_restore_is_one_undo, tests/trash.rs)",
    ),
    (
        "source-page",
        "Open the source page",
        "the viewer's menu and the bar while picking (open_source_one_click_only, tests/select.rs)",
    ),
    ("duplicates", "Stop", "the Duplicates screen while it finds"),
    (
        "duplicates",
        "Compare",
        "a pair on the Duplicates screen (tests/compare.rs)",
    ),
    ("duplicates", "Side by side", "the compare view (tests/compare.rs)"),
    ("duplicates", "Overlay", "the compare view (tests/compare.rs)"),
    ("duplicates", "Split", "the compare view in Overlay (tests/compare.rs)"),
    ("duplicates", "Fade", "the compare view in Overlay (tests/compare.rs)"),
    ("duplicates", "Back", "the compare view (tests/compare.rs)"),
    (
        "duplicates",
        "Keep left",
        "a pair on the Duplicates screen (tests/duplicates.rs)",
    ),
    (
        "duplicates",
        "Keep right",
        "a pair on the Duplicates screen (tests/duplicates.rs)",
    ),
    (
        "duplicates",
        "Keep both",
        "a pair on the Duplicates screen (tests/duplicates.rs)",
    ),
    (
        "duplicates",
        "Not the same",
        "a pair on the Duplicates screen (tests/duplicates.rs)",
    ),
    (
        "watching",
        "Watching",
        "a watched download's row (watch_hint_after_a_finished_download, tests/watching.rs)",
    ),
    (
        "passphrase",
        "Key needed",
        "the start screen of a keyed library (placeless_labels_on_screen)",
    ),
    (
        "passphrase",
        "Change passphrase…",
        "once a passphrase is set (passphrase_settings_flow, tests/passphrase.rs)",
    ),
    (
        "passphrase",
        "Show the recovery key…",
        "once a passphrase is set (show_recovery_key_asks_passphrase, tests/passphrase.rs)",
    ),
    (
        "passphrase",
        "Use the recovery key",
        "Key needed of a library with a passphrase (recovery_key_link_switches_field, tests/passphrase.rs)",
    ),
    (
        "encrypt-library",
        "I saved it",
        "Encrypt's recovery key step (encrypt_asks_passphrase_not_key, tests/convert.rs)",
    ),
    (
        "encrypt-library",
        "Skip",
        "Encrypt's recovery key step (recovery_key_skip_warns, tests/convert.rs)",
    ),
    (
        "change-key",
        "I saved it",
        "Rotate's recovery key step (rotate_with_passphrase, tests/convert.rs)",
    ),
    (
        "passphrase",
        "Remove",
        "once a passphrase is set (passphrase_settings_flow, tests/passphrase.rs)",
    ),
    ("verify", "Stop", "while it runs (tests/backup.rs)"),
    (
        "verify",
        "Move to Trash",
        "a damaged picture's row (verify_lists_and_sets_aside, tests/backup.rs)",
    ),
    (
        "verify",
        "Open gallery",
        "a damaged picture's row (verify_lists_and_sets_aside, tests/backup.rs)",
    ),
    (
        "backup",
        "Restore",
        "the backup's gallery list (restore_from_settings, tests/backup.rs)",
    ),
    (
        "import",
        "Import a folder",
        "in the More menu, once open (import_from_more_menu, tests/import_export.rs)",
    ),
    (
        "import",
        "Import from…",
        "in the More menu, once open (import_from_lists_builtin_and_plugins, tests/plugins.rs)",
    ),
    (
        "export",
        "Export to…",
        "in the More menu, once open (export_plugin_writes_only_picked_folder, tests/plugins.rs)",
    ),
    (
        "plugins",
        "Import from…",
        "in Galleries' More menu, once open (import_from_lists_builtin_and_plugins, tests/plugins.rs)",
    ),
    (
        "plugins",
        "Export to…",
        "in Galleries' More menu, once open (export_plugin_writes_only_picked_folder, tests/plugins.rs)",
    ),
    (
        "import",
        "Choose folder…",
        "the Import screen (import_flow, tests/import_export.rs)",
    ),
    (
        "import",
        "Copy",
        "the Import screen once a folder is picked (import_flow, tests/import_export.rs)",
    ),
    (
        "import",
        "Move",
        "the Import screen once a folder is picked (import_move_says_so, tests/import_export.rs)",
    ),
    (
        "import",
        "Import",
        "the Import screen once a folder is picked (import_flow, tests/import_export.rs)",
    ),
    (
        "export",
        "Export…",
        "the bar while picking galleries (tests/import_export.rs)",
    ),
    (
        "export",
        "Export gallery…",
        "in a gallery's More menu, once open (export_plain_no_warning, tests/import_export.rs)",
    ),
    (
        "themes",
        "Remove",
        "once an imported theme is chosen (remove_falls_back, tests/themes.rs)",
    ),
    (
        "themes",
        "Use",
        "the import preview, once a file is picked (tests/themes.rs)",
    ),
    (
        "themes",
        "Cancel",
        "the import preview, once a file is picked (tests/themes.rs)",
    ),
    ("keys", "Change", "a row of the opened Keys list (tests/keys.rs)"),
    ("keys", "Reset", "a row of the opened Keys list (tests/keys.rs)"),
    (
        "keys",
        "Use here instead",
        "a clash shown under a row of the Keys list (use_here_instead_moves_key, tests/keys.rs)",
    ),
    (
        "keys",
        "Reset all keys",
        "the foot of the opened Keys list (tests/keys.rs)",
    ),
    ("grid-layouts", "Size", "the View menu, while open (tests/layouts.rs)"),
    ("grid-layouts", "Layout", "the View menu, while open (tests/layouts.rs)"),
    (
        "grid-layouts",
        "Use the defaults",
        "the View menu of a gallery, while open (use_defaults_clears, tests/layouts.rs)",
    ),
    (
        "export",
        "Export anyway",
        "the Export dialog of an encrypted library (tests/import_export.rs)",
    ),
    (
        "hidden-galleries",
        "Hide",
        "a gallery's right-click menu (hide_and_reveal_flow, tests/out_of_sight.rs)",
    ),
    (
        "hidden-galleries",
        "Hidden galleries shown",
        "the sidebar while hidden galleries are revealed (hide_and_reveal_flow, tests/out_of_sight.rs)",
    ),
    (
        "hidden-galleries",
        "Hide again",
        "the sidebar while hidden galleries are revealed (hide_and_reveal_flow, tests/out_of_sight.rs)",
    ),
    (
        "hidden-galleries",
        "Unhide",
        "a revealed hidden gallery's right-click menu (hide_and_reveal_flow, tests/out_of_sight.rs)",
    ),
    (
        "quick-hide",
        "Quick-hide",
        "the sidebar's Privacy popover (privacy_popover_rows, tests/out_of_sight.rs)",
    ),
    (
        "safe-mode",
        "Safe mode",
        "the sidebar's Privacy popover (safe_mode_flow, tests/out_of_sight.rs)",
    ),
    (
        "pause-everything",
        "Pause downloads",
        "the sidebar while something downloads or a site is watched (pause_shown_only_when_relevant, tests/pause.rs)",
    ),
    (
        "pause-everything",
        "Downloads paused",
        "the sidebar while downloads are paused (pause_shown_only_when_relevant, tests/pause.rs)",
    ),
    (
        "pause-everything",
        "Resume",
        "the sidebar while downloads are paused (pause_shown_only_when_relevant, tests/pause.rs)",
    ),
    (
        "safe-mode",
        "Mark as safe",
        "a gallery's right-click menu (safe_mode_flow, tests/out_of_sight.rs)",
    ),
    (
        "safe-mode",
        "Unmark as safe",
        "a gallery's right-click menu (safe_mode_flow, tests/out_of_sight.rs)",
    ),
    (
        "copy-picture",
        "Copy picture",
        "the viewer's and a picture's right-click menus (copy_picture_in_menus, tests/clipboard.rs)",
    ),
];

/// Labels a topic names that this system doesn't draw (each row is only where the system allows it): skipped here,
/// checked on the other system's CI.
#[cfg(target_os = "macos")]
const NOT_HERE: &[(&str, &str)] = &[("auto-lock", "Lock when the screen locks")];
#[cfg(not(target_os = "macos"))]
const NOT_HERE: &[(&str, &str)] = &[("screen-sharing", "Hide from screen sharing")];

/// Labels drawn on a screen other than the topic's place.
fn other_screen(topic: &str, label: &str) -> Option<Screen> {
    match (topic, label) {
        ("slideshow" | "statistics" | "surprise-me" | "toolbars" | "plugins" | "rules", "More" | "Galleries") => {
            Some(Screen::Galleries)
        }
        ("where-i-was", "Clear what I've seen" | "Settings") => Some(Screen::Settings),
        ("export", "More") | ("tags", "Edit tags…" | "Edit note") => Some(Screen::Gallery("alpha".into())),
        _ => None,
    }
}

/// Every text painted and every accessible name, placeholder and value on `screen`, with Downloads' Sites section
/// and Send to Mezzotint card open.
fn on_screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, screen: &Screen) -> BTreeSet<String> {
    view.update(cx, |app, cx| app.go(screen.clone(), cx));
    frames(cx);
    if *screen == Screen::Downloads {
        let sites = view.read_with(cx, |app, cx| {
            app.downloads_view.as_ref().unwrap().read(cx).sites.clone()
        });
        sites.update(cx, mezzotint_app::sites::SitesSection::toggle);
        cx.update(|window, cx| window.click("send-help", cx));
        // the Sites list is read off the UI thread
        for _ in 0..50 {
            frames(cx);
            if sites.read_with(cx, |s, _| s.view.is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        frames(cx);
    }
    if matches!(screen, Screen::Gallery(_)) {
        // the gallery lists its pictures off the UI thread
        for _ in 0..50 {
            frames(cx);
            if view.read_with(cx, |app, cx| {
                app.pictures.as_ref().is_some_and(|p| !p.read(cx).items.is_empty())
            }) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        frames(cx);
    }
    if *screen == Screen::Settings {
        // Customise's More-menu rows open, as the owner opens them to move a button
        view.update(cx, |app, _| {
            app.more_open = mezzotint_app::customise::Place::ALL.to_vec();
        });
        // one page at a time: every page's labels, each drawn in turn
        let mut all = BTreeSet::new();
        for c in mezzotint_app::settings::Category::ALL {
            view.update(cx, |app, cx| app.set_settings_category(c, cx));
            frames(cx);
            all.extend(drawn(cx));
        }
        return all;
    }
    drawn(cx)
}

/// Every text painted in the last frame and every accessible name, placeholder and value.
fn drawn(cx: &mut VisualTestContext) -> BTreeSet<String> {
    cx.update(|window, _| {
        let mut all: BTreeSet<String> = texts(window).iter().map(|t| t.text().to_string()).collect();
        for e in window.elements() {
            all.extend(
                [e.label(), e.placeholder(), e.value()]
                    .into_iter()
                    .flatten()
                    .map(str::to_string),
            );
        }
        all
    })
}

/// Topics whose labels are the viewer's own: checked on an open viewer with its View menu out.
const VIEWER_TOPICS: &[&str] = &["viewer", "animated-pictures", "rotate-and-flip", "strip-and-spread"];

/// A topic with no screen of its own that names the viewer's keys is about the viewer: its labels are checked
/// where they are drawn, on an open viewer, not on the startup screens.
#[test]
fn viewer_topics_listed() {
    for t in TOPICS
        .iter()
        .filter(|t| t.place.is_none() && t.body.contains("{key:viewer."))
    {
        assert!(VIEWER_TOPICS.contains(&t.id), "{} is a viewer topic", t.id);
    }
}

#[gpui_kit::test]
fn viewer_labels_on_screen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    crate::common::add_picture(&data, "alpha", include_bytes!("fixtures/details.jpg"), "jpg", (16, 12));
    let (view, cx) = open(cx, &data, d.path());
    cx.update(|window, _| window.activate_window());
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()));
    click(cx, "viewer-mode");
    let mut found = drawn(cx);
    // the details panel's own labels, on a picture that carries camera data, a prompt and a place
    click(cx, "viewer-mode");
    let v = view.read_with(cx, |app, _| app.viewer.clone()).unwrap();
    v.update(cx, |v, cx| {
        v.go_to(3, cx);
        v.set_details(true, cx);
    });
    frames(cx);
    found.extend(drawn(cx));
    let mut named = 0;
    for id in VIEWER_TOPICS {
        for label in help::labels(help::topic(id).unwrap().body) {
            assert!(found.contains(label), "{id}: \"{label}\" isn't drawn: {found:?}");
            named += 1;
        }
    }
    assert!(named >= 5);
}

/// Topics with no screen of their own name labels on the startup screens, the welcome and the sidebar: all drawn.
#[gpui_kit::test]
fn placeless_labels_on_screen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let keyed = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", keyed.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    let mut found = drawn(cx);
    // what Lost the key? shows when it is open
    view.update(cx, MezzotintApp::toggle_key_lost);
    frames(cx);
    found.extend(drawn(cx));
    let d2 = tempfile::tempdir().unwrap();
    let plain = library(d2.path(), None, &[("alpha", 1)]);
    view.update(cx, |app, cx| app.open(plain.clone(), cx));
    frames(cx);
    assert!(exists(cx, "welcome"));
    found.extend(drawn(cx));
    view.update(cx, |app, cx| {
        app.go(
            Screen::ChooseFolder {
                suggestion: plain.clone(),
            },
            cx,
        );
    });
    frames(cx);
    found.extend(drawn(cx));
    // a first start's own choices: a suggested folder with no library in it yet
    view.update(cx, |app, cx| {
        app.go(
            Screen::ChooseFolder {
                suggestion: d2.path().join("new"),
            },
            cx,
        );
    });
    frames(cx);
    found.extend(drawn(cx));
    let mut named = 0;
    for t in TOPICS
        .iter()
        .filter(|t| t.place.is_none() && !VIEWER_TOPICS.contains(&t.id))
    {
        for label in help::labels(t.body) {
            assert!(found.contains(label), "{}: \"{label}\" isn't drawn: {found:?}", t.id);
            named += 1;
        }
    }
    assert!(named >= 5, "getting-started and encryption name labels");
}

#[gpui_kit::test]
fn named_labels_on_screen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.set_looks(true, cx));
    let mut screens = std::collections::HashMap::new();
    for t in TOPICS.iter().filter(|t| !KEYED.contains(&t.id)) {
        let Some(place) = t.place else { continue };
        for label in help::labels(t.body) {
            if ELSEWHERE.iter().any(|&(topic, l, _)| topic == t.id && l == label) || NOT_HERE.contains(&(t.id, label)) {
                continue;
            }
            let screen = other_screen(t.id, label).unwrap_or(place.screen());
            let found = screens
                .entry(format!("{screen:?}"))
                .or_insert_with(|| on_screen(&view, cx, &screen));
            assert!(
                found.contains(label),
                "{}: \"{label}\" isn't on {screen:?}: {found:?}",
                t.id
            );
        }
    }
    for &(topic, label) in NOT_HERE {
        assert!(
            help::labels(help::topic(topic).unwrap().body).contains(&label),
            "{topic} no longer names {label}"
        );
    }
    let sorts = mezzotint_app::listing::GallerySort::ALL.map(mezzotint_app::listing::GallerySort::label);
    for &(topic, label, at) in ELSEWHERE {
        let t = help::topic(topic).unwrap();
        assert!(help::labels(t.body).contains(&label), "{topic} no longer names {label}");
        if at.starts_with("the sort's menu") {
            assert!(sorts.contains(&label), "{label} isn't a sort: {sorts:?}");
        }
    }
}

/// The topics only an encrypted library's screens show, on a keyed library.
#[gpui_kit::test]
fn named_labels_on_screen_keyed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_lib(cx, d.path(), true);
    let mut named = 0;
    for t in TOPICS.iter().filter(|t| KEYED.contains(&t.id)) {
        let found = on_screen(&view, cx, &t.place.unwrap().screen());
        for label in help::labels(t.body) {
            if ELSEWHERE.iter().any(|&(topic, l, _)| topic == t.id && l == label) || NOT_HERE.contains(&(t.id, label)) {
                continue;
            }
            assert!(found.contains(label), "{}: \"{label}\" isn't drawn: {found:?}", t.id);
            named += 1;
        }
    }
    assert!(named >= 4);
}

#[test]
fn help_links_in_source_resolve() {
    let all = source();
    let anchors: Vec<&str> = regex::Regex::new(r#"anchor\(\s*"([^"]+)""#)
        .unwrap()
        .captures_iter(&all)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    for (i, id) in anchors.iter().enumerate() {
        assert!(!anchors[..i].contains(id), "anchor {id} twice");
    }
    for t in TOPICS {
        if let Some(id) = t.show_me {
            assert!(anchors.contains(&id), "{}'s Show me {id} isn't an anchor", t.id);
        }
    }
    let mut links = 0;
    for c in regex::Regex::new(r#"(help_link|open_help|learn_more)\(\s*"([^"]+)""#)
        .unwrap()
        .captures_iter(&all)
    {
        let id = c.get(2).unwrap().as_str();
        assert!(help::topic(id).is_some(), "{}({id}) names no topic", &c[1]);
        links += 1;
    }
    assert!(links >= 10, "the ? links are found: {links}");
}

/// Every `.rs` file under `src/`, folders too, as one text.
fn source() -> String {
    fn read(dir: &Path, all: &mut String) {
        for f in std::fs::read_dir(dir).unwrap() {
            let path = f.unwrap().path();
            if path.is_dir() {
                read(&path, all);
            } else if path.extension().is_some_and(|e| e == "rs") {
                all.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut all = String::new();
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
    all
}

/// The text of each call to `name(` in `all`, up to its closing parenthesis.
fn calls<'a>(all: &'a str, name: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut rest = all;
    let open = format!("{name}(");
    while let Some(at) = rest.find(&open) {
        let start = at + open.len();
        let mut depth = 1;
        let end = rest[start..]
            .char_indices()
            .find_map(|(i, c)| {
                depth += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                (depth == 0).then_some(start + i)
            })
            .unwrap();
        // not the definition itself
        if !rest[..at].ends_with("fn ") {
            found.push(&rest[start..end]);
        }
        rest = &rest[end..];
    }
    found
}

#[test]
fn registry_buttons_use_registry_tooltips() {
    let all = source();
    let literal = regex::Regex::new(r#""([^"]*)""#).unwrap();
    let labels: Vec<&str> = ACTIONS.iter().map(|d| d.label).collect();
    let icon_buttons = calls(&all, "icon_button");
    assert!(icon_buttons.len() >= 5, "icon buttons are found");
    for call in icon_buttons {
        for c in literal.captures_iter(call) {
            assert!(
                !labels.contains(&&c[1]),
                "icon_button({call}) names the registry's \"{}\": use action_button",
                &c[1]
            );
        }
    }
    let mut actions = calls(&all, "action_button");
    actions.extend(calls(&all, "action_toggle"));
    assert!(actions.len() >= 8, "action buttons are found");
    // `action_toggle` hands its id on to `action_button`: a call with no literal at all forwards one
    for call in actions.into_iter().filter(|c| c.contains('"')) {
        let id = literal
            .captures_iter(call)
            .map(|c| c.get(1).unwrap().as_str())
            .find(|s| s.contains('.'))
            .unwrap_or_else(|| panic!("action_button({call}) names an action id"));
        assert!(mezzotint_app::actions::find(id).is_some(), "{id} isn't in the table");
    }
}

#[gpui_kit::test]
fn ring_drawn_then_gone(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    show_me(cx, "archive");
    let target = placed(cx, "archive").unwrap();
    let r = ring(cx).expect("ringed");
    assert!(
        r.contains(&target.bounds.origin) && r.contains(&target.bounds.bottom_right()) && r != target.bounds,
        "{r:?} wraps {target:?}"
    );
    cx.executor().advance_clock(RING_FOR);
    frames(cx);
    assert_eq!(ring(cx), None, "gone after RING_FOR");
    assert!(view.read_with(cx, |app, _| app.ring.is_none()));
    // a click takes it away sooner
    show_me(cx, "archive");
    assert!(ring(cx).is_some());
    cx.update(|window, cx| window.click("box-ignore-archive", cx));
    frames(cx);
    assert_eq!(ring(cx), None, "gone on a click");
    // and so does a key
    show_me(cx, "archive");
    assert!(ring(cx).is_some());
    cx.simulate_keystrokes("a");
    frames(cx);
    assert_eq!(ring(cx), None, "gone on a key");
}

#[gpui_kit::test]
fn ring_scrolls_settings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    cx.simulate_resize(size(px(900.), px(280.)));
    // on its own page, below the fold
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Privacy, cx);
    });
    frames(cx);
    let before = placed(cx, "quick-hide-key").unwrap();
    assert!(
        !in_window(cx, before.visible),
        "below the fold to start with: {before:?}"
    );
    // and from another page: Show me opens Privacy first
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Appearance, cx);
    });
    frames(cx);
    assert!(placed(cx, "quick-hide-key").is_none(), "not on Appearance");
    show_me(cx, "quick-hide");
    let after = placed(cx, "quick-hide-key").unwrap();
    assert!(in_window(cx, after.bounds), "scrolled into the window: {after:?}");
    assert!(ring(cx).is_some());
    assert!(view.read_with(cx, |app, _| app.notice.is_none()));
}

#[gpui_kit::test]
fn ring_not_drawn_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    show_me(cx, "blur");
    assert!(ring(cx).is_some());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(ring(cx), None, "only the cover");
    assert!(placed(cx, "blur").is_none(), "nothing named under the cover");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let r = ring(cx).expect("still placed");
    assert_eq!(
        r,
        placed(cx, "blur").unwrap().bounds.dilate(px(4.)),
        "at this frame's bounds"
    );
    // expired under the cover: nothing when it comes down
    view.update(cx, MezzotintApp::toggle_hidden);
    cx.executor().advance_clock(RING_FOR);
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(ring(cx), None);
}

#[gpui_kit::test]
fn missing_target_says_so(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.show(Place::Galleries, "no-such-control", cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Galleries);
    assert!(view.read_with(cx, |app, _| app.notice.is_some()));
    assert_eq!(ring(cx), None);
    assert!(view.read_with(cx, |app, _| app.ring.is_none()));
    assert_eq!(
        view.read_with(cx, |app, _| app.notice.clone()).as_deref(),
        Some(NOT_ON_SCREEN)
    );
    // the next Show me takes the notice away
    show_me(cx, "galleries");
    assert!(view.read_with(cx, |app, _| app.notice.is_none()));
}

/// A Show me miss doesn't take the place of the key warning, which is said once a session.
#[gpui_kit::test]
fn missing_target_keeps_key_warning(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    let notice = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |app, _| app.notice.clone()).map(|n| n.to_string())
    };
    assert_eq!(notice(&view, cx).as_deref(), Some(KEY_UNUSED));
    view.update(cx, |app, cx| app.show(Place::Galleries, "no-such-control", cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.ring.is_none()));
    assert_eq!(notice(&view, cx).as_deref(), Some(KEY_UNUSED));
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

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frames(cx);
}

/// `secondary-<key>` as the test platform types it.
fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        gpui_kit::OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

fn help_search_focused(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> bool {
    let input = view
        .read_with(cx, |app, _| app.help.as_ref().map(|s| s.input.clone()))
        .expect("Help is up");
    cx.update(|window, cx| input.read(cx).focus_handle(cx).is_focused(window))
}

/// A click in the middle of the control named `id` for Show me, as the pointer would.
fn click_anchor(cx: &mut VisualTestContext, id: &str) {
    let at = placed(cx, id).unwrap_or_else(|| panic!("{id} drawn")).visible.center();
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    frames(cx);
}

#[gpui_kit::test]
fn help_opens_and_searches(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "f1");
    assert_eq!(screen(&view, cx), Screen::Help(None));
    assert!(
        painted(cx).contains("keeps your galleries in a library"),
        "getting-started"
    );
    assert_eq!(
        cx.update(|window, _| window.find("help-topic-getting-started").selected()),
        Some(true)
    );
    assert!(help_search_focused(&view, cx), "the search has the keyboard on open");
    frames(cx);
    assert!(help_search_focused(&view, cx), "and keeps it");
    cx.simulate_input("archive");
    frames(cx);
    let top: Vec<(&str, Pixels)> = TOPICS
        .iter()
        .filter_map(|t| {
            let id: &'static str = Box::leak(format!("help-topic-{}", t.id).into_boxed_str());
            cx.update(|window, _| window.try_find(id))
                .map(|e| (t.id, e.bounds().top()))
        })
        .collect();
    let first = top.iter().min_by(|a, b| a.1.partial_cmp(&b.1).unwrap()).unwrap();
    assert_eq!(first.0, "archive", "{top:?}");
    assert!(help_search_focused(&view, cx), "typing kept it");
    click(cx, "help-topic-archive");
    assert_eq!(screen(&view, cx), Screen::Help(Some("archive".into())));
    assert!(painted(cx).contains("Mezzotint remembers every picture it ever saved"));
    assert!(
        help_search_focused(&view, cx),
        "a topic click leaves the keyboard in the search"
    );
}

#[gpui_kit::test]
fn help_back_returns(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    keys(cx, "f1");
    click(cx, "help-topic-galleries");
    click(cx, "help-back");
    assert_eq!(screen(&view, cx), Screen::Downloads);
    // the sidebar's Help button, then Esc from the focused search
    click(cx, "nav-help");
    assert_eq!(screen(&view, cx), Screen::Help(None));
    assert!(help_search_focused(&view, cx));
    keys(cx, "escape");
    assert_eq!(screen(&view, cx), Screen::Downloads);
}

#[gpui_kit::test]
fn show_me_from_help(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "f1");
    cx.simulate_input("archive");
    frames(cx);
    click(cx, "help-topic-archive");
    click(cx, "help-show-me");
    assert_eq!(screen(&view, cx), Screen::Downloads);
    let target = cx.update(|window, _| window.find("box-ignore-archive").bounds());
    let r = ring(cx).expect("ringed");
    assert!(
        r.contains(&target.origin) && r.contains(&target.bottom_right()),
        "{r:?} over {target:?}"
    );
}

#[gpui_kit::test]
fn help_link_opens_topic(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(help::links(help::topic("downloading").unwrap().body).contains(&"pace"));
    view.update(cx, |app, cx| app.go(Screen::Help(Some("downloading".into())), cx));
    frames(cx);
    cx.update(|window, cx| mezzotint_app::help_screen::follow_link("help:pace", window, cx));
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Help(Some("pace".into())));
    assert!(painted(cx).contains("Mezzotint asks each site politely"));
}

#[gpui_kit::test]
fn outside_link_ignored(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Help(Some("downloading".into())), cx));
    frames(cx);
    for url in [
        "https://example.org",
        "help:no-such-topic",
        "file:///etc/passwd",
        "mailto:a@example.org",
    ] {
        cx.update(|window, cx| mezzotint_app::help_screen::follow_link(url, window, cx));
        frames(cx);
        assert_eq!(screen(&view, cx), Screen::Help(Some("downloading".into())), "{url}");
    }
    assert_eq!(cx.opened_url(), None, "nothing opened");
}

#[gpui_kit::test]
fn help_before_unlock_is_static(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    // a click into the key field and some typing, then Help
    click(cx, "key-field");
    cx.simulate_input("half a key");
    frames(cx);
    assert_eq!(
        view.read_with(cx, |app, cx| app.key_input().read(cx).value().to_string()),
        "half a key"
    );
    click(cx, "help-encryption");
    assert_eq!(screen(&view, cx), Screen::Help(Some("encryption".into())));
    assert!(!exists(cx, "sidebar"), "Help alone, no sidebar");
    assert!(painted(cx).contains("What the key protects"));
    // a topic with a Show me shows no button before a library opens (one near the list's top, so it's on screen)
    click(cx, "help-topic-galleries");
    assert!(!exists(cx, "help-show-me"));
    assert!(!painted(cx).contains("alpha"), "nothing of the library");
    click(cx, "help-back");
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    assert_eq!(
        view.read_with(cx, |app, cx| app.key_input().read(cx).value().to_string()),
        "",
        "the field is empty"
    );
    // the quiet Help link opens Help too
    click(cx, "startup-help");
    assert_eq!(screen(&view, cx), Screen::Help(None));
}

#[gpui_kit::test]
fn cheat_sheet_this_screen_first(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "?");
    assert!(exists(cx, "cheat-sheet"));
    let search_keys = cx.update(|window, _| {
        cheat_rows(Group::Galleries, "", window)
            .into_iter()
            .find(|r| r.1 == "Search galleries")
            .unwrap()
            .0
    });
    assert!(painted(cx).lines().any(|l| l == search_keys), "{search_keys} shown");
    let (here, everywhere) = cx.update(|window, _| {
        (
            window.find("cheat-Galleries").bounds().top(),
            window.find("cheat-Everywhere").bounds().top(),
        )
    });
    assert!(here < everywhere, "this screen's keys first");
    // a click into the sheet's search, then typing
    click(cx, "cheat-search");
    cx.simulate_input("star");
    frames(cx);
    assert!(!exists(cx, "cheat-Galleries"));
    let shown = painted(cx);
    assert!(
        shown.lines().any(|l| l == "Starred") && !shown.lines().any(|l| l == "Quit"),
        "{shown}"
    );
    keys(cx, "escape");
    assert!(!exists(cx, "cheat-sheet"));
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet));
    assert_eq!(screen(&view, cx), Screen::Galleries);
    // `?` again closes it too, and it opens empty
    keys(cx, "?");
    assert!(view.read_with(cx, |app, cx| {
        app.cheat.as_ref().unwrap().input.read(cx).value().is_empty()
    }));
    keys(cx, "?");
    assert!(!exists(cx, "cheat-sheet"));
}

/// The galleries grid has the keyboard (Select, then Done), as M13 makes the rule: the sheet still takes Esc, keys
/// don't reach the screen under it, and closing hands the keyboard back to the grid.
#[gpui_kit::test]
fn cheat_sheet_takes_the_keyboard(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = view.read_with(cx, |app, _| app.galleries.clone()).unwrap();
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::StartSelect), cx));
    frames(cx);
    click(cx, "select-done");
    let grid_focused = |cx: &mut VisualTestContext| cx.update(|window, cx| grid.read(cx).focus.is_focused(window));
    assert!(grid_focused(cx), "the grid has the keyboard");
    keys(cx, "?");
    assert!(exists(cx, "cheat-sheet"));
    // Ctrl+F would put the cursor in the galleries search behind the card
    let find = secondary("f", cx);
    keys(cx, &find);
    let search = grid.read_with(cx, |g, _| g.search.clone());
    assert!(!cx.update(|window, cx| search.read(cx).focus_handle(cx).is_focused(window)));
    keys(cx, "escape");
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet), "Esc closed it");
    assert!(!exists(cx, "cheat-sheet"));
    assert!(grid_focused(cx), "the keyboard went back to the grid");
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

/// A short window: the card fits inside it and scrolls, title and search in view.
#[gpui_kit::test]
fn cheat_sheet_fits_a_short_window(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (_view, cx) = open(cx, &data, d.path());
    cx.simulate_resize(size(px(1000.), px(480.)));
    keys(cx, "?");
    let search = cx.update(|window, _| window.find("cheat-search").bounds());
    assert!(in_window(cx, search), "{search:?}");
    let card = cx.update(|window, _| window.find("cheat-sheet").bounds());
    assert!(in_window(cx, card), "{card:?}");
}

#[gpui_kit::test]
fn cheat_sheet_click_outside_goes_no_further(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "?");
    let (tile, card) = cx.update(|window, _| {
        (
            window.find(("gallery-card", 0usize)).bounds().center(),
            window.find("cheat-sheet").bounds(),
        )
    });
    assert!(!card.contains(&tile), "the gallery card is beside the sheet");
    cx.simulate_click(tile, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet));
    assert_eq!(
        screen(&view, cx),
        Screen::Galleries,
        "the click didn't open the gallery"
    );
}

#[gpui_kit::test]
fn cheat_sheet_closes_on_a_click_outside(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "?");
    let (inside, outside) = cx.update(|window, _| {
        let card = window.find("cheat-sheet").bounds();
        (card.center(), gpui_kit::point(card.left() / 2., card.top() + px(10.)))
    });
    cx.simulate_click(inside, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(exists(cx, "cheat-sheet"), "a click on the card keeps it");
    cx.simulate_click(outside, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(
        !view.read_with(cx, |app, _| app.cheat_sheet),
        "a click beside it closes it"
    );
    assert!(!exists(cx, "cheat-sheet"));
}

#[gpui_kit::test]
fn f1_from_a_text_field(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    // into the paste box, above its Options
    let at = cx.update(|window, _| window.find("box-options").bounds().center()) - gpui_kit::point(px(0.), px(60.));
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    frames(cx);
    cx.simulate_input("abc");
    frames(cx);
    keys(cx, "f1");
    assert_eq!(screen(&view, cx), Screen::Help(None));
}

#[gpui_kit::test]
fn cheat_sheet_before_unlock_only_everywhere(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    keys(cx, "?");
    assert!(view.read_with(cx, |app, _| app.cheat_sheet));
    assert!(exists(cx, "cheat-Everywhere"));
    for group in ["cheat-Galleries", "cheat-Downloads", "cheat-The viewer"] {
        assert!(!exists(cx, group), "{group}");
    }
    // only keys that do something before unlock: Help's, not the screens'
    let shown = painted(cx);
    assert!(shown.lines().any(|l| l == "Help"), "{shown}");
    for label in ["Galleries", "Starred", "Downloads", "Settings"] {
        assert!(!shown.lines().any(|l| l == label), "{label} listed: {shown}");
    }
}

#[gpui_kit::test]
fn cheat_sheet_shows_chosen_hide_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let hide =
        |cx: &mut VisualTestContext| cx.update(|window, _| cheat_rows(Group::Everywhere, "hide", window)[0].0.clone());
    assert_eq!(hide(cx), "`");
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Privacy, cx);
    });
    frames(cx);
    click(cx, "hide-key-f9");
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    keys(cx, "?");
    assert_eq!(hide(cx), "F9");
    assert!(painted(cx).lines().any(|l| l == "F9"), "the Hide now row says F9");
}

#[gpui_kit::test]
fn cheat_sheet_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "?");
    assert!(exists(cx, "cheat-sheet"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!exists(cx, "cheat-sheet"), "only the cover");
    // F1, Settings' key and `?` do nothing under the cover
    keys(cx, "f1");
    let settings = secondary(",", cx);
    keys(cx, &settings);
    keys(cx, "?");
    assert!(view.read_with(cx, |app, _| app.cheat_sheet), "`?` didn't reach it");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries, "nothing changed behind the cover");
    assert!(exists(cx, "cheat-sheet"), "back as it was");
    // Help under the cover: neither its screen nor its search shows
    keys(cx, "escape");
    keys(cx, "f1");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!exists(cx, "help-search") && !painted(cx).contains("keeps your galleries"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(help_search_focused(&view, cx), "the search has the keyboard again");
}

#[gpui_kit::test]
fn text_fields_take_typing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    click_anchor(cx, "galleries-search");
    cx.simulate_input("al?");
    frames(cx);
    let grid = view.read_with(cx, |app, _| app.galleries.clone()).unwrap();
    assert_eq!(grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string()), "al?");
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet), "`?` typed");
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    click_anchor(cx, "downloads-box");
    cx.simulate_input("https://example.org/g/1?");
    frames(cx);
    let input = view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).input.clone()
    });
    assert_eq!(
        input.read_with(cx, |s, _| s.value().to_string()),
        "https://example.org/g/1?"
    );
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet));
    assert_eq!(screen(&view, cx), Screen::Downloads);
}

#[gpui_kit::test]
fn viewer_key_panel_from_registry(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(
        !cx.update(|_, cx| gpui_kit::component::ActiveTheme::theme(cx).is_dark()),
        "the Light theme"
    );
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, cx| {
            app.pictures.as_ref().is_some_and(|p| !p.read(cx).items.is_empty())
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()));
    keys(cx, "?");
    assert!(exists(cx, "viewer-key-list"));
    assert!(!exists(cx, "cheat-sheet"), "the viewer keeps its own list");
    let shown = painted(cx);
    let rows = cx.update(|window, _| cheat_rows(Group::Viewer, "", window));
    for def in ACTIONS
        .iter()
        .filter(|d| d.group == Group::Viewer && !d.keys.is_empty())
    {
        let (keys, _, _) = rows
            .iter()
            .find(|r| r.1 == def.label)
            .unwrap_or_else(|| panic!("{} has a row", def.id));
        assert!(shown.lines().any(|l| l == def.description), "{}'s row", def.id);
        assert!(shown.lines().any(|l| l == keys), "{}'s keys {keys}", def.id);
    }
    // the panel's colours are the viewer's fixed dark ones (look.rs), whatever the theme: tests/smoke.rs checks the
    // pixels of viewer-keys.png in Light
}

/// An empty plain library, open, its engine started.
fn open_empty<'a>(cx: &'a mut TestAppContext, d: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(d, None, &[]);
    open(cx, &data, d)
}

/// What a registry button's tooltip shows: its text (the button's description) and the key its `Kbd` finds, found
/// the way gpui-kit's tooltip finds it. The tooltip itself draws through gpui-kit's Root, which these tests don't
/// wrap the app in, so it is read from the same parts rather than hovered.
fn tooltip(cx: &mut VisualTestContext, id: &'static str, action: &str) -> (Option<String>, String) {
    let def = mezzotint_app::actions::find(action).unwrap();
    cx.update(|window, _| {
        let text = window.find(id).description().map(str::to_string);
        let bound = gpui_kit::component::kbd::Kbd::binding_for_action(&*(def.make)(), def.context, window);
        assert!(bound.is_some(), "{action} has a key for the tooltip's Kbd");
        let keys = cheat_rows(def.group, "", window)
            .into_iter()
            .find(|r| r.1 == def.label)
            .unwrap()
            .0;
        (text, keys)
    })
}

#[gpui_kit::test]
fn tooltip_shows_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let (text, keys) = tooltip(cx, "nav-settings", "app.settings");
    assert_eq!(text.as_deref(), Some("Settings"));
    let want = match cx.update(|_, cx| cx.platform_info().os) {
        gpui_kit::OperatingSystem::Mac => "⌘,",
        _ => "Ctrl+,",
    };
    assert_eq!(keys, want);
    assert_eq!(
        cx.update(|window, _| window.find("nav-settings").label().map(str::to_string))
            .as_deref(),
        Some("Settings"),
        "named from the table too"
    );
    // the viewer's star still says P
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, cx| {
            app.pictures.as_ref().is_some_and(|p| !p.read(cx).items.is_empty())
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()));
    let (text, keys) = tooltip(cx, "viewer-star", "viewer.star");
    assert_eq!((text.as_deref(), keys.as_str()), (Some("Star"), "P"));
}

/// Blur's switch is in the sidebar's Privacy popover, named from the action table and showing whether it is on.
#[gpui_kit::test]
fn blur_switch_in_privacy(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let state = |cx: &mut VisualTestContext| cx.update(|window, _| window.find("blur-toggle-quick").checked());
    click(cx, "privacy");
    assert_eq!(state(cx), Some(false));
    click(cx, "blur-toggle-quick");
    assert!(view.read_with(cx, |app, _| app.prefs.blur));
    assert_eq!(state(cx), Some(true), "the popover stays open on a switch");
}

#[gpui_kit::test]
fn help_links_open_topics(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    // the archive tick and its ? sit under the box's Options
    click(cx, "box-options");
    frames(cx);
    assert_eq!(
        cx.update(|window, _| window.find("help-archive").label().map(str::to_string))
            .as_deref(),
        Some("Help: Fetching pictures you deleted before")
    );
    click(cx, "help-archive");
    assert_eq!(screen(&view, cx), Screen::Help(Some("archive".into())));
    click(cx, "help-back");
    assert_eq!(screen(&view, cx), Screen::Downloads);
    // Settings: Privacy, Slideshow and Security have theirs, each on its page; auto-lock's only in a keyed library
    for (category, id) in [
        (mezzotint_app::settings::Category::Privacy, "help-quick-hide"),
        (mezzotint_app::settings::Category::Viewer, "help-slideshow"),
        (mezzotint_app::settings::Category::Security, "help-encryption"),
    ] {
        view.update(cx, |app, cx| app.open_settings(category, cx));
        frames(cx);
        assert!(exists(cx, id), "{id}");
    }
    assert!(!exists(cx, "help-auto-lock"), "a plain library has no auto-lock");
    // below Security's rows
    common::settings_into_view(cx, "help-encryption");
    click(cx, "help-encryption");
    assert_eq!(screen(&view, cx), Screen::Help(Some("encryption".into())));
}

#[gpui_kit::test]
fn help_auto_lock_in_a_keyed_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Security, cx);
    });
    frames(cx);
    click(cx, "help-auto-lock");
    assert_eq!(screen(&view, cx), Screen::Help(Some("auto-lock".into())));
}

#[gpui_kit::test]
fn empty_guides_offer_one_step(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_empty(cx, d.path());
    assert!(exists(cx, "empty-galleries"));
    click(cx, "go-downloads");
    assert_eq!(screen(&view, cx), Screen::Downloads);
    // Downloads' button puts the cursor in the box
    assert!(exists(cx, "empty-downloads"));
    let input = view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).input.clone()
    });
    click(cx, "empty-paste");
    assert!(cx.update(|window, cx| input.read(cx).focus_handle(cx).is_focused(window)));
    assert!(!exists(cx, "watch-hint"), "nothing finished, so nothing to watch");
    click(cx, "learn-downloading");
    assert_eq!(screen(&view, cx), Screen::Help(Some("downloading".into())));
    // Starred's opens Galleries
    view.update(cx, |app, cx| app.go(Screen::Starred, cx));
    frames(cx);
    for _ in 0..50 {
        if exists(cx, "empty-starred") {
            break;
        }
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(cx, "open-galleries");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    // with Sites open the empty Downloads keeps one quiet line, which Show me's Watching rings
    show_me(cx, "sites");
    show_me(cx, "watching");
    assert!(exists(cx, "empty-downloads-short") && !exists(cx, "empty-downloads"));
    assert!(placed(cx, "watching").is_some(), "Watching's Show me has a target");
    assert!(view.read_with(cx, |app, _| app.notice.is_none()));
    // Sites with no files of the owner's says where they go
    for _ in 0..50 {
        if exists(cx, "sites-none-own") {
            break;
        }
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Watching's ring scrolled the column past Sites: back to its top, where Sites sits
    let column = view.read_with(cx, |a, cx| {
        a.downloads_view.as_ref().unwrap().read(cx).column_scroll.clone()
    });
    column.set_offset(gpui_kit::point(px(0.), px(0.)));
    frames(cx);
    click(cx, "sites-own-help");
    assert_eq!(screen(&view, cx), Screen::Help(Some("sites".into())));
}

/// Each empty screen's button is a label of that screen's topic, and on the empty screen.
#[gpui_kit::test]
fn empty_guides_named_in_help(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_empty(cx, d.path());
    for (topic, label, screen) in [
        ("galleries", "Go to Downloads", Screen::Galleries),
        ("galleries", "Import pictures…", Screen::Galleries),
        ("starring", "Open Galleries", Screen::Starred),
        ("downloading", "Paste addresses", Screen::Downloads),
    ] {
        assert!(
            help::labels(help::topic(topic).unwrap().body).contains(&label),
            "{topic} names {label}"
        );
        view.update(cx, |app, cx| app.go(screen.clone(), cx));
        let mut found = BTreeSet::new();
        for _ in 0..50 {
            frames(cx);
            found = cx.update(|window, _| {
                let mut all: BTreeSet<String> = texts(window).iter().map(|t| t.text().to_string()).collect();
                all.extend(window.elements().iter().filter_map(|e| e.label().map(str::to_string)));
                all
            });
            if found.contains(label) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(found.contains(label), "{label} on {screen:?}: {found:?}");
    }
}

#[gpui_kit::test]
fn ring_cleared_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, _| app.downloads_view.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    show_me(cx, "blur");
    assert!(view.read_with(cx, |app, _| app.ring.is_some()));
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(
        matches!(screen(&view, cx), Screen::KeyNeeded { .. }),
        "locked: {:?}",
        screen(&view, cx)
    );
    assert!(
        view.read_with(cx, |app, _| app.ring.is_none()),
        "nothing of the library rings after a lock"
    );
    assert_eq!(ring(cx), None);
}

/// `prefs.json` as saved, read raw (sealed with `key` when given), once the background save has `done`.
fn saved_prefs(data: &Path, key: Option<&str>, cx: &mut VisualTestContext, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..100 {
        cx.run_until_parked();
        let key = key.map(|k| Key::parse(k).unwrap());
        let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, key).unwrap();
        let raw: Value = lib.read_own_json("prefs.json", Value::Null).unwrap();
        if done(&raw) {
            return raw;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("prefs.json never reached the state");
}

/// A plain library with one gallery whose `prefs.json` holds `prefs`.
fn with_prefs(dir: &Path, prefs: &str) -> std::path::PathBuf {
    let data = library(dir, None, &[("alpha", 2)]);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(data.join("mezzotint/prefs.json"), prefs).unwrap();
    data
}

fn reopen(view: &Entity<MezzotintApp>, data: &Path, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| app.open(data.to_path_buf(), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some() && !app.busy));
}

const WELCOME: &str = "Welcome to Mezzotint";

#[gpui_kit::test]
fn welcome_only_after_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    assert!(!exists(cx, "welcome") && !painted(cx).contains(WELCOME));
    // Help before the key: still no welcome
    click(cx, "startup-help");
    assert!(!exists(cx, "welcome"));
    click(cx, "help-back");
    click(cx, "key-field");
    cx.simulate_input(K1);
    frames(cx);
    click(cx, "try-again");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert!(exists(cx, "welcome") && painted(cx).contains(WELCOME));
}

#[gpui_kit::test]
fn welcome_skip_remembered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    {
        let lib = OpenLibrary::open(data.clone(), &|_: &str| None, Some(Key::parse(K1).unwrap())).unwrap();
        let other = json!({ "sites": { "example.com": { "pace": 9 } }, "appearance": { "theme": "dark" } });
        lib.save_own_json("prefs.json", &other).unwrap();
    }
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    assert!(exists(cx, "welcome"));
    click(cx, "welcome-skip");
    assert!(!exists(cx, "welcome"), "gone at once");
    assert_eq!(screen(&view, cx), Screen::Galleries, "Skip stays put");
    let raw = saved_prefs(&data, Some(K1), cx, |v| v["welcomed"] == json!(true));
    assert_eq!(
        raw["sites"],
        json!({ "example.com": { "pace": 9 } }),
        "the engine's key kept"
    );
    assert_eq!(raw["appearance"]["theme"], json!("dark"));
    assert_eq!(
        raw["whatsNewSeen"],
        json!(help::WHATS_NEW[0].date),
        "the first run's date with it"
    );
    assert!(mezzotint_core::sealed::is_sealed(
        &std::fs::read(data.join("mezzotint/prefs.json")).unwrap()
    ));
    reopen(&view, &data, cx);
    assert!(!exists(cx, "welcome") && !exists(cx, "whats-new-notice"));
    // Take the tour starts the first look, and counts as seen too
    let d2 = tempfile::tempdir().unwrap();
    let plain = library(d2.path(), None, &[("alpha", 1)]);
    reopen(&view, &plain, cx);
    click(cx, "welcome-tour");
    assert_eq!(
        view.read_with(cx, |a, _| a.tour.as_ref().map(|t| t.tour.id)),
        Some("first-look")
    );
    assert!(!exists(cx, "welcome"));
    saved_prefs(&plain, None, cx, |v| v["welcomed"] == json!(true));
}

#[gpui_kit::test]
fn welcome_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(exists(cx, "welcome"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        !exists(cx, "welcome") && !painted(cx).contains(WELCOME),
        "only the cover"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(exists(cx, "welcome"), "back as it was");
}

#[gpui_kit::test]
fn welcome_names_chosen_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    // the key is a keycap beside the words, never a backtick lost in the sentence
    assert!(exists(cx, "welcome-hide-key"));
    let text = painted(cx);
    assert!(text.contains("to cover the window at once"), "{text}");
    assert!(!text.contains("Press the ` key"), "{text}");
    let d2 = tempfile::tempdir().unwrap();
    let f9 = with_prefs(d2.path(), r#"{"hideKey":"F9"}"#);
    reopen(&view, &f9, cx);
    assert!(exists(cx, "welcome-hide-key"));
    assert!(painted(cx).contains("F9"), "{}", painted(cx));
}

/// The cover key on the welcome is a keycap at least 2 rem wide, named ("Backtick" and the key), never a 2 px tick
/// in a sentence (M32 review finding 3).
#[gpui_kit::test]
fn welcome_hide_key_readable(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (_view, cx) = open(cx, &data, d.path());
    let (cap, rem) = cx.update(|window, cx| {
        window.render_frame(cx);
        (window.find("welcome-key-0").bounds(), window.rem_size())
    });
    assert!(cap.size.width >= rem * 2., "{cap:?}");
    assert!(painted(cx).contains("Backtick (`)"), "{}", painted(cx));
}

/// The cover says how to lift it with the key drawn as a keycap, named, at least 2 rem wide: the one moment the key
/// matters (first five minutes, finding 5).
#[gpui_kit::test]
fn cover_key_readable(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let (cap, rem) = cx.update(|window, cx| {
        window.render_frame(cx);
        (window.find("cover-key").bounds(), window.rem_size())
    });
    assert!(cap.size.width >= rem * 2., "{cap:?}");
    let text = painted(cx);
    assert!(
        text.contains("Backtick (`)") && text.contains("to show Mezzotint"),
        "{text}"
    );
}

/// The welcome has one primary button (review 2026-12-02): no Import pictures… of its own (the empty Galleries under
/// it has one), and while it shows the empty state's Go to Downloads is drawn outline (`WelcomeUp`).
#[gpui_kit::test]
fn welcome_has_one_primary(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_empty(cx, d.path());
    frames(cx);
    assert!(exists(cx, "welcome") && exists(cx, "go-downloads"));
    assert!(!exists(cx, "welcome-import"));
    assert!(cx.update(|_, cx| mezzotint_app::chrome::welcome_up(cx)));
    click(cx, "welcome-skip");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.prefs.welcomed));
    assert!(!cx.update(|_, cx| mezzotint_app::chrome::welcome_up(cx)));
}

/// The empty Galleries screen's Import pictures… goes to the Import screen.
#[gpui_kit::test]
fn empty_galleries_import(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_empty(cx, d.path());
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    click(cx, "import-pictures");
    assert_eq!(screen(&view, cx), Screen::Import);
}

#[gpui_kit::test]
fn whats_new_once(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = with_prefs(d.path(), r#"{"welcomed":true,"whatsNewSeen":"2000-01-01","blur":true}"#);
    let (view, cx) = open(cx, &data, d.path());
    assert!(exists(cx, "whats-new-notice") && painted(cx).contains("Mezzotint has been updated."));
    assert!(!exists(cx, "welcome"));
    click(cx, "whats-new-dismiss");
    assert!(!exists(cx, "whats-new-notice"));
    let newest = json!(help::WHATS_NEW[0].date);
    let raw = saved_prefs(&data, None, cx, |v| v["whatsNewSeen"] == newest);
    assert_eq!(raw["blur"], json!(true));
    reopen(&view, &data, cx);
    assert!(!exists(cx, "whats-new-notice"), "once");
    // its button opens What's new, and counts as seen
    let d2 = tempfile::tempdir().unwrap();
    let older = with_prefs(d2.path(), r#"{"welcomed":true,"whatsNewSeen":"2000-01-01"}"#);
    reopen(&view, &older, cx);
    click(cx, "whats-new-open");
    assert_eq!(screen(&view, cx), Screen::Help(Some("whats-new".into())));
    saved_prefs(&older, None, cx, |v| v["whatsNewSeen"] == newest);
    // the first run shows nothing and holds the newest date, written with the next save
    let d3 = tempfile::tempdir().unwrap();
    let first = with_prefs(d3.path(), r#"{"welcomed":true}"#);
    reopen(&view, &first, cx);
    assert!(!exists(cx, "whats-new-notice"));
    assert_eq!(
        view.read_with(cx, |app, _| app.prefs.whats_new_seen.clone()).as_deref(),
        Some(help::WHATS_NEW[0].date)
    );
    view.update(cx, MezzotintApp::toggle_blur);
    saved_prefs(&first, None, cx, |v| v["whatsNewSeen"] == newest);
}

#[gpui_kit::test]
fn welcome_before_whats_new(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = with_prefs(d.path(), r#"{"whatsNewSeen":"2000-01-01"}"#);
    let (view, cx) = open(cx, &data, d.path());
    assert!(exists(cx, "welcome") && !exists(cx, "whats-new-notice"));
    click(cx, "welcome-skip");
    assert!(!exists(cx, "whats-new-notice"), "waits for the next open");
    let raw = saved_prefs(&data, None, cx, |v| v["welcomed"] == json!(true));
    assert_eq!(raw["whatsNewSeen"], json!("2000-01-01"), "not seen yet");
    reopen(&view, &data, cx);
    assert!(exists(cx, "whats-new-notice") && !exists(cx, "welcome"));
}

/// Help says what milestone 15's regrouping really does: a search's drag keeps hidden pictures' places, a merge
/// carries notes, order and collections, a split's gallery joins no collection.
#[test]
fn organising_help_says_what_happens() {
    let body = |id: &str| mezzotint_app::help::TOPICS.iter().find(|t| t.id == id).unwrap().body;
    let order = body("picture-order");
    assert!(order.contains("With a search") && order.contains("keeps its place"));
    let regroup = body("rename-merge-split");
    for words in [
        "notes",
        "in their own order",
        "joins their collections",
        "joins no collection",
        "arrow keys",
    ] {
        assert!(regroup.contains(words), "{words}");
    }
}

/// The Locked screen's one link answers its one question: the passphrase topic, not Help's front page. Only a
/// library with a passphrase shows it (without one, the recovery key opens it: there is no passphrase to forget).
#[gpui_kit::test]
fn locked_forgot_passphrase(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    {
        let (view, cx) = start(
            cx,
            env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
        );
        frames(cx);
        view.update(cx, MezzotintApp::lock);
        frames(cx);
        assert!(!exists(cx, "forgot-passphrase"), "no passphrase, no link");
    }
    let fast = mezzotint_core::passphrase::Params { m_kib: 64, t: 1, p: 1 };
    let key = mezzotint_core::key::Key::parse(K1).unwrap();
    mezzotint_core::passphrase::set(&data, &key, "a passphrase to forget", fast).unwrap();
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(!exists(cx, "startup-help"));
    // a link button: its label, as drawn and read out
    assert_eq!(
        cx.update(|window, _| window.find("forgot-passphrase").label().map(str::to_string))
            .as_deref(),
        Some("Forgot your passphrase?")
    );
    click(cx, "forgot-passphrase");
    assert_eq!(screen(&view, cx), Screen::Help(Some("passphrase".into())));
}

/// The threat model (docs/security/threat-model.md) is the long form of the Encryption page: the facts they share
/// read the same in both, and match the code. One changing alone is the likely failure (ADR 0027).
#[test]
fn threat_model_matches_help() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let model = std::fs::read_to_string(root.join("docs/security/threat-model.md")).unwrap();
    let body = help::topic("encryption").unwrap().body;
    let p = mezzotint_core::passphrase::DEFAULT;
    let argon = format!("Argon2id (m {} MiB, t {}, p {})", p.m_kib / 1024, p.t, p.p);
    let magic = std::str::from_utf8(mezzotint_core::sealed::SEALED_MAGIC).unwrap();
    let shared = [
        argon.as_str(),
        "AES-256-GCM",
        magic,
        "no reset and no back door",
        "A forgotten passphrase can't be recovered",
        "how many files it holds",
        "swap",
        "SSDs especially",
        "can try passphrases against it",
        "a new passphrase is at least 12 characters",
    ];
    // Help's lines wrap with a trailing `\`, the model's with a newline: compare with spaces folded
    let fold = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (model, body) = (fold(&model), fold(body));
    for fact in shared {
        assert!(body.contains(fact), "Help's encryption topic lacks {fact:?}");
        assert!(model.contains(fact), "the threat model lacks {fact:?}");
    }
    // no outside links: Help's links are `help:` only, and the model says so
    for link in body.split("](").skip(1) {
        assert!(link.starts_with("help:"), "Help links outside the app: {link}");
    }
    assert!(model.contains("Help never links outside the app"));
}
