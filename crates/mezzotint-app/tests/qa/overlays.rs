//! A dialog or chooser holds the keyboard: while one is open, the keys that move the window elsewhere (Galleries,
//! Starred, Downloads, Trash, Settings, Help) change nothing behind it, as a click on the sidebar changes nothing
//! (found by the monkey: the plugin chooser let secondary-2 and F1 through).

use super::crawl::{Trail, World, dialog_routes, open_world, route};
use gpui_kit::TestAppContext;
use mezzotint_app::actions;
use mezzotint_app::app::Screen;

/// The registry's navigation keys: each would leave the screen under the dialog.
const NAVIGATION_KEYS: &[&str] = &[
    "secondary-1",
    "secondary-2",
    "secondary-3",
    "secondary-4",
    "secondary-,",
    "f1",
];

/// Overlays that let the keys through, by design, each with its reason.
const PASSES_KEYS: &[(&str, &str)] = &[
    (
        "keys",
        "the cheat-sheet is a card of the keys, not a dialog: a key it lists goes where it says, and leaving the \
         screen closes the card (`go`)",
    ),
    (
        "survey",
        "Compare what you picked is a view over the grid, like the viewer, not a dialog: it decides nothing until Move \
         the others to the Trash, so leaving the screen closes it with nothing lost but the comparison",
    ),
];

#[gpui_kit::test]
fn overlays_hold_navigation_keys(cx: &mut TestAppContext) {
    let _trail = Trail;
    let dir = tempfile::tempdir().unwrap();
    let mut w = open_world(cx, dir.path(), None);
    let mut leaks = Vec::new();
    let mut checked = 0;
    let mut held = std::collections::BTreeSet::new();
    let mut routes = dialog_routes();
    // overlays no dialog route opens: Clear what I've seen's question
    routes.push(route("clear seen", clear_seen));
    for route in routes {
        if PASSES_KEYS.iter().any(|(n, _)| *n == route.name) {
            continue;
        }
        for key in NAVIGATION_KEYS {
            w.enter(&route);
            let before = w.place();
            // a dialog that needs a prompt (a folder picker) opens none here: nothing over the screen to hold keys
            if before.overlays.is_empty() {
                continue;
            }
            checked += 1;
            held.insert(route.name);
            w.press(key);
            let after = w.place();
            if after.screen != before.screen || after.overlays != before.overlays {
                leaks.push(format!("{}: {key} moved {before:?} to {after:?}", route.name));
            }
        }
    }
    for name in [
        "import from",
        "export to",
        "palette",
        "clear seen",
        "tag picture",
        "colour label",
        "empty trash",
    ] {
        assert!(held.contains(name), "{name} opened no overlay: {held:?}");
    }
    assert!(checked > 40, "only {checked} overlay and key pairs checked");
    assert!(leaks.is_empty(), "keys leaked past an overlay:\n{}", leaks.join("\n"));
}

fn clear_seen(w: &mut World) {
    w.go(Screen::Galleries);
    w.cx.update(|window, cx| actions::run("settings.clear_seen", window, cx));
    super::frames(w.cx);
}
