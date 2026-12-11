//! Accessibility (M32 decision 4, Task 8): what AccessKit gets, read from the frame's accessibility snapshot (the
//! same facts a screen reader hears), on every route the crawler walks.
//!
//! - `every_control_named`: each noted control has a role and a name (an action's button its registry label), and
//!   every clickable or text element drawn has a name.
//! - `tab_reaches_everything`: Tab alone, from where a route starts, reaches every noted control drawn there.
//! - `focus_visible` lives in `tests/smoke.rs`: it needs the real renderer's pixels (Linux, `mise run screens`).
//!
//! The gaps that stay are listed with their reasons (`NOT_TAB_STOPS`).

use super::crawl::{self, Route, World};
use super::{clickable, frames};
use gpui_kit::base::test_support::{ElementSnapshot, begin_frame, texts};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{ElementId, Role, TestAppContext, VisualTestContext};
use mezzotint_app::actions;
use mezzotint_app::qa::{self, Control, Kind};

/// Controls Tab doesn't stop at, each with its reason. Matched against the control's id with digits taken out.
const NOT_TAB_STOPS: &[(&str, &str)] = &[
    (
        "gallery-card-",
        "a grid of thousands is not a Tab sequence: a card is a named button for a screen reader and opens with a \
         click; arrow keys over the grid are a follow-up (M32 Task 8 report)",
    ),
    (
        "picture-tile-",
        "as gallery-card: the grid's keyboard cursor (Enter opens it) has no arrow keys yet",
    ),
    (
        "picture-star-",
        "the star on a tile shows on hover; the keyboard stars with viewer.star from the viewer",
    ),
    (
        "gallery-star-",
        "as picture-star: the keyboard stars picked galleries with S (selection.toggle_star)",
    ),
    (
        "starred-gallery-",
        "as gallery-card: Starred's cards are the starred galleries Galleries lists, each a named button",
    ),
    (
        "starred-gallery-star-",
        "as gallery-star: S on the gallery's picked card on Galleries does the same",
    ),
    (
        "duplicate-row-",
        "the Duplicates strip is one Tab stop (duplicates-strip): ↑ ↓ move from pair to pair, as a list box does",
    ),
    (
        "find-row-",
        "the Find screen's list of galleries is one Tab stop (find-list): ↑ ↓ move from row to row and Space ticks, as \
         a list box does",
    ),
    ("viewer-prev", "← → do the same; an invisible stop confuses"),
    ("viewer-next", "← → do the same; an invisible stop confuses"),
    (
        "gallery-tag-",
        "a tag on a card searches for it; the filter bar and the search box do the same by keyboard",
    ),
];

/// Roles a person types into: they need a name too.
fn text_field(role: Role) -> bool {
    matches!(
        role,
        Role::TextInput | Role::MultilineTextInput | Role::SearchInput | Role::PasswordInput
    )
}

fn family(id: &ElementId) -> String {
    format!("{id}")
        .trim_matches('"')
        .chars()
        .filter(|c| !c.is_ascii_digit())
        .collect()
}

fn named(e: &ElementSnapshot) -> bool {
    e.label().is_some_and(|l| !l.trim().is_empty())
}

/// The last frame drawn again, with the registry's list and the snapshot.
fn frame(cx: &mut VisualTestContext) -> (Vec<Control>, Vec<ElementSnapshot>) {
    let (noted, drawn, _) = frame_with_text(cx);
    (noted, drawn)
}

/// Text painted, by the path of the element it is in.
type Painted = (Vec<ElementId>, String);

/// `frame`, and the text painted, by the path of the element it is in.
fn frame_with_text(cx: &mut VisualTestContext) -> (Vec<Control>, Vec<ElementSnapshot>, Vec<Painted>) {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        let texts = texts(window)
            .into_iter()
            .map(|t| (t.path().to_vec(), t.text().to_string()))
            .collect();
        (qa::noted(), window.elements(), texts)
    })
}

/// What a screen reader would miss on this frame: a noted control with no role or no name, an action's button not
/// named by its registry label, a clickable or text element with no name.
fn unnamed(cx: &mut VisualTestContext) -> Vec<String> {
    let (noted, drawn, texts) = frame_with_text(cx);
    let mut out = Vec::new();
    for c in noted
        .iter()
        .filter(|c| !matches!(c.kind, Kind::Anchor | Kind::MenuItem))
    {
        let Some(e) = drawn.iter().find(|e| e.path().last() == Some(&c.id)) else {
            // a row or field wrapper may be drawn plain; a button that is noted and not observed is a gap
            if matches!(
                c.kind,
                Kind::Button | Kind::Toggle | Kind::Link | Kind::Menu | Kind::Navigates
            ) {
                out.push(format!("{:?} {} drawn with no accessible element", c.kind, c.id));
            }
            continue;
        };
        if e.role().is_none() {
            // a wrapper (a row, a field's box) speaks through the control inside it; a row with none is a container
            let inside = drawn
                .iter()
                .any(|d| d.path().len() > e.path().len() && d.path().starts_with(e.path()) && d.role().is_some());
            if !inside && c.kind != Kind::Row {
                out.push(format!("{:?} {} has no role", c.kind, c.id));
            }
            continue;
        }
        if !named(e) {
            out.push(format!("{:?} {} ({:?}) has no name", c.kind, c.id, e.role()));
            continue;
        }
        if let Some(def) = c.action.and_then(actions::find)
            && matches!(c.kind, Kind::Button | Kind::Toggle)
            && !e.label().is_some_and(|l| l.starts_with(def.label))
            // a control that shows its words is named by them (WCAG 2.5.3, label in name)
            && !texts
                .iter()
                .any(|(p, t)| p.starts_with(e.path()) && e.label() == Some(t.as_str()))
        {
            out.push(format!(
                "{} is named {:?}, not its registry label {:?}",
                c.id,
                e.label(),
                def.label
            ));
        }
    }
    for e in &drawn {
        let needs = e.role().is_some_and(|r| clickable(r) || text_field(r));
        if needs && !named(e) {
            out.push(format!("{:?} {:?} has no name", e.role().unwrap(), e.path().last()));
        }
    }
    out
}

/// Every route of the crawler, in its groups.
fn routes() -> Vec<Route> {
    [
        crawl::galleries_routes(),
        crawl::viewer_routes(),
        crawl::settings_routes(),
        crawl::downloads_routes(),
        crawl::plugins_rules_routes(),
        crawl::tour_routes(),
        crawl::dialog_routes(),
    ]
    .concat()
}

/// Runs `check` on every route, then on the closed screens (Locked; Key needed with Lost the key? open, and its
/// Delete this library… dialog), and fails with what it found.
fn on_every_route(cx: &mut TestAppContext, routes: &[Route], check: fn(&mut World, &Route) -> Vec<String>) {
    let _trail = crawl::Trail;
    let dir = tempfile::tempdir().unwrap();
    let mut w = crawl::open_world(cx, dir.path(), Some(crawl::K1));
    let mut found = Vec::new();
    for r in routes {
        w.enter(r);
        found.extend(check(&mut w, r).into_iter().map(|f| format!("{}: {f}", r.name)));
    }
    // Locked: the library locked itself, only a typed key or passphrase opens it
    w.view.update(w.cx, mezzotint_app::app::MezzotintApp::lock);
    frames(w.cx);
    let locked = crawl::route("locked", |_| {});
    found.extend(check(&mut w, &locked).into_iter().map(|f| format!("locked: {f}")));
    drop(w);
    // Key needed at a start with no key anywhere: Lost the key? open, then its Delete this library… dialog
    let dir = tempfile::tempdir().unwrap();
    let mut w = crawl::key_needed_world(cx, dir.path());
    crawl::open_key_lost(&mut w);
    let key_needed = crawl::route("key needed", |_| {});
    found.extend(
        check(&mut w, &key_needed)
            .into_iter()
            .map(|f| format!("key needed: {f}")),
    );
    crawl::open_delete_library(&mut w);
    let delete = crawl::route("delete this library", |_| {});
    found.extend(
        check(&mut w, &delete)
            .into_iter()
            .map(|f| format!("delete this library: {f}")),
    );
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Each noted control has a role and a name (an icon button's is its registry label), and nothing clickable or
/// typed into is drawn without a name: what a screen reader announces is never "button" alone.
#[gpui_kit::test]
fn every_control_named(cx: &mut TestAppContext) {
    on_every_route(cx, &routes(), |w, _| {
        frames(w.cx);
        unnamed(w.cx)
    });
}

/// An action's button is announced by its registry label in full ("Import a definition…", not "Import…"), whatever
/// shorter words it shows (M32 review finding 4); a switch's may add its state ("Blur thumbnails (on)").
fn misnamed(cx: &mut VisualTestContext) -> Vec<String> {
    let (noted, drawn) = frame(cx);
    noted
        .iter()
        .filter(|c| matches!(c.kind, Kind::Button | Kind::Toggle))
        .filter_map(|c| {
            let def = c.action.and_then(actions::find)?;
            let e = drawn.iter().find(|e| e.path().last() == Some(&c.id))?;
            let label = e.label().unwrap_or_default();
            (!label.starts_with(def.label)).then(|| format!("{} is named {label:?}, not {:?}", c.id, def.label))
        })
        .collect()
}

#[gpui_kit::test]
fn action_buttons_named_by_registry(cx: &mut TestAppContext) {
    on_every_route(cx, &routes(), |w, _| {
        frames(w.cx);
        misnamed(w.cx)
    });
}

/// The deepest element that has the keyboard now, by path.
fn focused(drawn: &[ElementSnapshot]) -> Option<Vec<ElementId>> {
    drawn
        .iter()
        // read through `Debug`: `focused()` panics on a focus-capable element whose binding the snapshot missed
        // (gpui-kit's own components among them), which says nothing about where the keyboard is
        .filter(|e| format!("{e:?}").contains("focused: Some(true)"))
        .max_by_key(|e| e.path().len())
        .map(|e| e.path().to_vec())
}

/// Tab stops in a row before the pass gives up: Settings' longest page has some 150.
const MAX_TABS: usize = 400;

/// Tabs round the whole sequence and gives back where the keyboard went, in order. The test window has no gpui-kit
/// `Root` (`common::start` adds the view alone), so Tab is what the Root's binding runs: `focus_next`. A guided
/// tour's card keeps Tab inside itself (`tour_view::tab_within`): there the Tab key itself is pressed.
fn tab_round(cx: &mut VisualTestContext, key: bool) -> Vec<Vec<ElementId>> {
    let mut stops: Vec<Vec<ElementId>> = Vec::new();
    for _ in 0..MAX_TABS {
        if key {
            cx.simulate_keystrokes("tab");
        } else {
            cx.update(gpui_kit::Window::focus_next);
        }
        let (_, drawn) = frame(cx);
        let Some(at) = focused(&drawn) else { continue };
        if stops.first() == Some(&at) {
            break;
        }
        if !stops.contains(&at) {
            stops.push(at);
        }
    }
    stops
}

/// The noted controls drawn in the window, enabled, that no Tab stop is on or inside.
fn unreached(w: &mut World) -> Vec<String> {
    let (noted, drawn) = frame(w.cx);
    let size = w.cx.update(|window, _| window.viewport_size());
    let touring = w.view.read_with(w.cx, |a, _| a.tour.is_some());
    let stops = tab_round(w.cx, touring);
    // Import from… / Export to…'s chooser holds the keyboard over a backdrop, and a tour's card over its scrim:
    // what is behind them waits
    let choosers: [ElementId; 3] = ["import-from".into(), "export-to".into(), "tour-card".into()];
    let chooser = choosers
        .into_iter()
        .find(|c| drawn.iter().any(|e| e.path().contains(c)));
    let mut out = Vec::new();
    if touring {
        let card: ElementId = "tour-card".into();
        out.extend(
            stops
                .iter()
                .filter(|s| !s.contains(&card))
                .map(|s| format!("Tab left the tour's card for {:?}", s.last())),
        );
    }
    for c in noted
        .iter()
        .filter(|c| !matches!(c.kind, Kind::Anchor | Kind::MenuItem | Kind::Row))
    {
        let fam = family(&c.id);
        if NOT_TAB_STOPS.iter().any(|(n, _)| fam == *n) {
            continue;
        }
        let Some(e) = drawn.iter().find(|e| e.path().last() == Some(&c.id)) else {
            continue;
        };
        let at = e.bounds().center();
        let shown = e.visible() && at.x >= gpui_kit::px(0.) && at.y >= gpui_kit::px(0.) && at.x <= size.width;
        if !shown || e.disabled() == Some(true) {
            continue;
        }
        let path = e.path();
        if chooser.as_ref().is_some_and(|c| !path.contains(c)) {
            continue;
        }
        // on the control, inside it (a select's field) or on its wrapper's control
        let reached = stops
            .iter()
            .any(|s| s.starts_with(path) || (path.starts_with(s) && c.kind == Kind::Field));
        if !reached {
            out.push(format!("{:?} {} ({:?} {:?})", c.kind, c.id, e.role(), e.label()));
        }
    }
    out
}

/// From where each route starts, Tab alone reaches every control drawn there (each Settings page, each dialog,
/// Locked): nothing needs the pointer to be reached. Grids are the listed exception.
#[gpui_kit::test]
fn tab_reaches_everything(cx: &mut TestAppContext) {
    on_every_route(cx, &routes(), |w, _| unreached(w));
}

/// The palette's search field is named for what it is, not by its placeholder (gpui-kit 0.13's `Command::aria_label`).
#[gpui_kit::test]
fn palette_field_named(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut w = crawl::open_world(cx, dir.path(), None);
    let palette = crawl::dialog_routes()
        .into_iter()
        .find(|r| r.name == "palette")
        .unwrap();
    w.enter(&palette);
    let (_, drawn) = frame(w.cx);
    let field = drawn
        .iter()
        .find(|e| e.role().is_some_and(text_field) && e.path().iter().any(|id| family(id) == "palette"))
        .expect("the palette's field");
    assert!(named(field));
    assert_eq!(field.label(), Some(mezzotint_app::palette_view::FIELD_NAME));
}
