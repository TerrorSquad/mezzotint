//! The ☰ menu (ADR 0028): `MENU_BAR` in a popup, opened by the button first in the sidebar's foot or F10, on every
//! system but macOS. These run on a Mac too, through `QaKnobs::menu_button`.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, Modifiers, OperatingSystem, Role, TestAppContext, VisualTestContext};
use mezzotint_app::actions::{self, MENU_BAR};
use mezzotint_app::app::MezzotintApp;
use mezzotint_app::app_menu;
use mezzotint_app::thumbs::QaKnobs;

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// A library open with the ☰ button drawn (`on`) or not, whatever this system is.
fn open(cx: &mut TestAppContext, on: bool) -> (Entity<MezzotintApp>, &mut VisualTestContext, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    cx.update(|_, cx| {
        cx.set_global(QaKnobs {
            menu_button: Some(on),
            ..QaKnobs::default()
        });
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx, d)
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frames(cx);
}

fn is_menu_row(role: Option<Role>) -> bool {
    matches!(
        role,
        Some(Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio)
    )
}

/// The open menu's own rows, by label: its submenus (none while it is closed).
fn top_rows(cx: &mut VisualTestContext) -> Vec<String> {
    let submenu = ElementId::from("submenu");
    cx.update(|window, _| {
        if window.try_find("app-menu-popup").is_none() {
            return Vec::new();
        }
        window
            .within("app-menu-popup")
            .elements()
            .into_iter()
            .filter(|e| is_menu_row(e.role()) && !e.path().contains(&submenu))
            .filter_map(|e| e.label().map(str::to_string))
            .collect()
    })
}

/// One row of an open submenu: its label (none for a separator) and checkmark. gpui-kit's menu rows don't report
/// being greyed to accessibility, so a greyed row is found by clicking it (`click_row`).
#[derive(Debug, Clone, PartialEq)]
struct Row {
    label: Option<String>,
    checked: bool,
}

/// The rows of the open submenu, top to bottom.
fn sub_rows(cx: &mut VisualTestContext) -> Vec<Row> {
    let submenu = ElementId::from("submenu");
    cx.update(|window, _| {
        window
            .within("app-menu-popup")
            .elements()
            .into_iter()
            .filter(|e| is_menu_row(e.role()) && e.path().contains(&submenu))
            .map(|e| Row {
                label: e.label().map(str::to_string),
                checked: e.checked() == Some(true),
            })
            .collect()
    })
}

/// Opens the menu with F10, then the `n`th submenu (from 0) with the arrow keys.
fn open_submenu(cx: &mut VisualTestContext, n: usize) {
    keys(cx, "f10");
    for _ in 0..=n {
        keys(cx, "down");
    }
    keys(cx, "right");
}

/// Clicks the open submenu's row for `id`.
fn click_row(cx: &mut VisualTestContext, id: &str) {
    let want = label(id);
    let at = cx.update(|window, _| window.within("app-menu-popup").find_by_label(&want).bounds().center());
    cx.simulate_click(at, Modifiers::none());
    frames(cx);
}

fn menu_index(name: &str) -> usize {
    MENU_BAR.iter().position(|(m, _)| *m == name).unwrap()
}

fn label(id: &str) -> String {
    actions::find(id).unwrap().label.to_string()
}

fn row<'a>(rows: &'a [Row], id: &str) -> &'a Row {
    let want = label(id);
    rows.iter()
        .find(|r| r.label.as_deref() == Some(want.as_str()))
        .unwrap_or_else(|| panic!("{id} ({want}) isn't in {rows:?}"))
}

/// Every `MENU_BAR` menu is a submenu, in order, and each holds its ids' rows in the same order. Separators are
/// presentational since gpui-kit 0.13, out of the accessibility tree; where they go is `actions::menu_rows`' own test.
#[gpui_kit::test]
fn linux_menu_matches_menu_bar(cx: &mut TestAppContext) {
    let (view, cx, _d) = open(cx, true);
    keys(cx, "f10");
    let names: Vec<String> = MENU_BAR.iter().map(|(m, _)| (*m).to_string()).collect();
    assert_eq!(top_rows(cx), names);
    keys(cx, "f10");
    assert!(view.read_with(cx, |a, _| a.app_menu.is_none()), "F10 again closes it");
    for (n, (name, ids)) in MENU_BAR.iter().enumerate() {
        open_submenu(cx, n);
        let want: Vec<Option<String>> = actions::menu_rows(ids)
            .into_iter()
            .flatten()
            .map(|d| Some(d.label.to_string()))
            .collect();
        let got: Vec<Option<String>> = sub_rows(cx).into_iter().map(|r| r.label).collect();
        assert_eq!(got, want, "the {name} menu");
        keys(cx, "f10");
    }
    // Start over is in the Mezzotint menu, since T6 made it
    assert!(MENU_BAR[0].1.contains(&"app.start_over"));
}

/// In the viewer, what only Galleries or a grid's picks handle is greyed: clicking it does nothing and the menu
/// stays open. The viewer's own rows run, where the keyboard was.
#[gpui_kit::test]
fn linux_menu_greys_unavailable(cx: &mut TestAppContext) {
    let (view, cx, _d) = open(cx, true);
    view.update(cx, |a, cx| {
        a.go(mezzotint_app::app::Screen::Gallery("alpha".into()), cx);
    });
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "the viewer is open");
    let available: Vec<&str> = cx.update(|window, cx| actions::available(window, cx).iter().map(|d| d.id).collect());
    for id in ["galleries.select", "galleries.select_all", "selection.tag"] {
        assert!(!available.contains(&id), "{id} has nothing to act on in the viewer");
        open_submenu(cx, menu_index("Edit"));
        row(&sub_rows(cx), id);
        click_row(cx, id);
        assert!(
            view.read_with(cx, |a, _| a.app_menu.is_some()),
            "{id} is greyed: the menu stays open"
        );
        assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "{id} did nothing");
        keys(cx, "f10");
    }
    let before = view.read_with(cx, |a, cx| a.viewer.as_ref().unwrap().read(cx).index);
    open_submenu(cx, menu_index("Picture"));
    click_row(cx, "viewer.next");
    assert!(
        view.read_with(cx, |a, _| a.app_menu.is_none()),
        "a row that runs closes the menu"
    );
    let after = view.read_with(cx, |a, cx| a.viewer.as_ref().unwrap().read(cx).index);
    assert_eq!(after, before + 1, "Next picture ran in the viewer");
}

/// The switches that are on show a checkmark, as in the Mac's menu bar; the ones that are off don't.
#[gpui_kit::test]
fn linux_menu_checks_switches(cx: &mut TestAppContext) {
    let (view, cx, _d) = open(cx, true);
    open_submenu(cx, menu_index("View"));
    let rows = sub_rows(cx);
    assert!(!row(&rows, "app.toggle_blur").checked, "blur is off: {rows:?}");
    keys(cx, "f10");
    view.update(cx, |a, cx| {
        a.prefs.blur = true;
        cx.notify();
    });
    frames(cx);
    open_submenu(cx, menu_index("View"));
    let rows = sub_rows(cx);
    assert!(row(&rows, "app.toggle_blur").checked, "blur is on: {rows:?}");
    assert!(!row(&rows, "library.safe_mode").checked, "Safe mode is off");
    assert!(!row(&rows, "app.toggle_sidebar").checked, "the sidebar shows");
    keys(cx, "f10");
    view.update(cx, MezzotintApp::toggle_sidebar);
    frames(cx);
    open_submenu(cx, menu_index("View"));
    let rows = sub_rows(cx);
    assert!(row(&rows, "app.toggle_sidebar").checked, "folded away: {rows:?}");
}

/// F10 opens the menu with the keyboard in it, F10 again closes it, and its rows run: View › Zoom in.
#[gpui_kit::test]
fn f10_opens_menu(cx: &mut TestAppContext) {
    let (view, cx, _d) = open(cx, true);
    assert!(view.read_with(cx, |a, _| a.app_menu.is_none()));
    keys(cx, "f10");
    assert!(view.read_with(cx, |a, _| a.app_menu.is_some()), "F10 opens it");
    assert_eq!(top_rows(cx).len(), MENU_BAR.len());
    keys(cx, "f10");
    assert!(view.read_with(cx, |a, _| a.app_menu.is_none()), "and closes it");
    assert_eq!(top_rows(cx), Vec::<String>::new());
    open_submenu(cx, menu_index("View"));
    click_row(cx, "app.zoom_in");
    assert_eq!(view.read_with(cx, |a, _| a.prefs.appearance.zoom.get()), 110);
    assert!(view.read_with(cx, |a, _| a.app_menu.is_none()));
}

/// No button on macOS (its menu bar holds the commands), and `app.menu` has no handler there, so F10 opens nothing
/// and the palette leaves it out.
#[gpui_kit::test]
fn menu_button_absent_on_macos(cx: &mut TestAppContext) {
    assert!(!app_menu::shown_on(OperatingSystem::Mac));
    assert!(app_menu::shown_on(OperatingSystem::Linux));
    let (view, cx, _d) = open(cx, false);
    assert!(cx.update(|window, _| window.try_find(app_menu::BUTTON).is_none()));
    keys(cx, "f10");
    assert!(view.read_with(cx, |a, _| a.app_menu.is_none()));
    let listed = cx.update(|window, cx| actions::available(window, cx).iter().any(|d| d.id == app_menu::ACTION));
    assert!(!listed, "the palette leaves Menu out");
    // the knob on: the button is drawn first in the foot's bottom row, before Privacy
    cx.update(|_, cx| {
        cx.set_global(QaKnobs {
            menu_button: Some(true),
            ..QaKnobs::default()
        });
    });
    frames(cx);
    let (menu, hint, privacy, settings, sidebar) = cx.update(|window, _| {
        (
            window.find(app_menu::BUTTON).bounds(),
            window.find("palette-hint").bounds(),
            window.find("privacy").bounds(),
            window.find("nav-settings").bounds(),
            window.find("sidebar").bounds(),
        )
    });
    assert!(
        menu.top() >= hint.bottom(),
        "{menu:?} in the bottom row, under Find anything {hint:?}"
    );
    assert!(menu.left() <= privacy.left(), "first in the foot");
    assert!(
        hint.right() <= sidebar.right() && settings.right() <= sidebar.right(),
        "the foot fits"
    );
}

/// The window's own title bar (Linux with client-side decorations): the ☰ button sits in it, above the sidebar and
/// out of its foot, and opens the menu; under the cover the bar keeps only the name and the window's buttons.
#[gpui_kit::test]
fn menu_button_in_the_title_bar(cx: &mut TestAppContext) {
    let (view, cx, _d) = open(cx, true);
    cx.update(|_, cx| {
        cx.set_global(QaKnobs {
            menu_button: Some(true),
            title_bar: Some(true),
            ..QaKnobs::default()
        });
    });
    frames(cx);
    let (menu, sidebar, hint) = cx.update(|window, _| {
        (
            window.find(app_menu::BUTTON).bounds(),
            window.find("sidebar").bounds(),
            window.find("palette-hint").bounds(),
        )
    });
    assert!(menu.bottom() <= sidebar.top(), "{menu:?} above the sidebar {sidebar:?}");
    assert!(menu.bottom() < hint.top(), "not in the foot");
    cx.update(|window, cx| window.click(app_menu::BUTTON, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.app_menu.is_some()), "it opens the menu");
    keys(cx, "escape");
    view.update(cx, MezzotintApp::cover);
    frames(cx);
    assert!(
        cx.update(|window, _| window.try_find(app_menu::BUTTON).is_none()),
        "none under the cover"
    );
}

/// Esc closes the menu opened from its button and gives the keyboard back to the button.
#[gpui_kit::test]
fn esc_closes_menu(cx: &mut TestAppContext) {
    let (view, cx, _d) = open(cx, true);
    cx.update(|window, cx| window.click(app_menu::BUTTON, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.app_menu.is_some()), "the button opens it");
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.app_menu.is_none()), "Esc closes it");
    let back = view.read_with(cx, |a, _| a.menu_focus.clone());
    assert!(
        cx.update(|window, _| back.is_focused(window)),
        "the button has the keyboard"
    );
    // the button again: it opens, and a second click closes it
    cx.update(|window, cx| window.click(app_menu::BUTTON, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.app_menu.is_some()));
    cx.update(|window, cx| window.click(app_menu::BUTTON, cx));
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.app_menu.is_none()),
        "a second click closes it"
    );
}

/// Folded away, the ☰ sits beside the unfold button at the toolbar's start: F10 and the button open the menu there,
/// below it, and Esc gives the keyboard back to it.
#[gpui_kit::test]
fn f10_menu_while_folded(cx: &mut TestAppContext) {
    let (view, cx, _d) = open(cx, true);
    view.update(cx, MezzotintApp::toggle_sidebar);
    frames(cx);
    let at = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find(id).bounds()
        })
    };
    assert!(cx.update(|window, _| window.try_find("sidebar").is_none()), "folded");
    let (button, title) = (at(cx, app_menu::BUTTON), at(cx, "toolbar-title"));
    assert!(
        button.right() <= title.left() && (button.center().y - title.center().y).abs() < gpui_kit::px(4.),
        "the ☰ is in the toolbar, before the title: {button:?}, {title:?}"
    );
    keys(cx, "f10");
    assert!(view.read_with(cx, |a, _| a.app_menu.is_some()), "F10 opens it");
    assert_eq!(top_rows(cx).len(), MENU_BAR.len());
    let popup = at(cx, "app-menu-popup");
    assert!(
        popup.top() >= button.bottom() && (popup.left() - button.left()).abs() < gpui_kit::px(9.),
        "it opens under the button: {popup:?} under {button:?}"
    );
    keys(cx, "f10");
    assert!(view.read_with(cx, |a, _| a.app_menu.is_none()), "and closes");
    // the button itself, then Esc back to it
    cx.update(|window, cx| window.click(app_menu::BUTTON, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.app_menu.is_some()), "the button opens it");
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.app_menu.is_none()));
    let back = view.read_with(cx, |a, _| a.menu_focus.clone());
    assert!(
        cx.update(|window, _| back.is_focused(window)),
        "the button has the keyboard"
    );
}
