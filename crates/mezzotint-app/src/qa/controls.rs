//! The control registry (M32 decision 1): every clickable control notes its id, kind and registry action as it is
//! built, Show me's anchors their bounds as they prepaint, and the root starts each frame with the screen's name.
//! A test joins the list with the frame's accessibility snapshot for the labels and bounds of the rest
//! (`tests/qa`), and `every_clickable_noted` fails on a focusable control nothing noted: a clickable control goes
//! through a `chrome` helper or calls `note` itself.
//!
//! With `test-support` off each function is an empty `#[inline]` one and no list exists.

use crate::app::Screen;
use gpui_kit::{Bounds, ElementId, Pixels};

/// What a noted control is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A button that acts where it is.
    Button,
    /// An on/off button.
    Toggle,
    /// A `?` or Learn more: opens Help.
    Link,
    /// A row of a list (a boxed list's row, a sidebar entry that acts).
    Row,
    /// A button that opens a menu.
    Menu,
    /// Goes somewhere else (sidebar rows, Back): the crawler checks it lands with no overlay open.
    Navigates,
    /// A text field, picker or slider: takes input rather than a click.
    Field,
    /// A row of a popup menu: noted by its label, since the menu draws the row (`note_menu`).
    MenuItem,
    /// A Show me anchor: a named control's bounds (the control itself is noted on its own too).
    Anchor,
}

/// The screen's name in the registry: an exhaustive match, so a new `Screen` doesn't compile until it has one.
#[must_use]
pub fn screen_name(screen: &Screen) -> &'static str {
    match screen {
        Screen::Start(_) => "start",
        Screen::KeyNeeded { .. } => "key-needed",
        Screen::Problem(_) => "problem",
        Screen::Galleries => "galleries",
        Screen::Home => "home",
        Screen::NewPictures => "new pictures",
        Screen::Gallery(_) => "gallery",
        Screen::Starred => "starred",
        Screen::Overview => "overview",
        Screen::Play(_) => "play",
        Screen::Search(_) => "search",
        Screen::Downloads => "downloads",
        Screen::Sites => "sites",
        Screen::Settings => "settings",
        Screen::Trash => "trash",
        Screen::History => "history",
        Screen::Log => "log",
        Screen::Find => "find",
        Screen::Looks(_) => "looks",
        Screen::Duplicates => "duplicates",
        Screen::Converting => "converting",
        Screen::Import => "import",
        Screen::Collection(_) => "collection",
        Screen::SmartFolder(_) => "smart-folder",
        Screen::Rules => "rules",
        #[cfg(feature = "plugins")]
        Screen::Plugins => "plugins",
        Screen::SiteEditor(_) => "site-editor",
    }
}

/// The name a frame is noted under: "viewer" while the viewer is open over a grid, else the screen's.
#[must_use]
pub fn frame_name(screen: &Screen, viewer_open: bool) -> &'static str {
    if viewer_open { "viewer" } else { screen_name(screen) }
}

#[cfg(feature = "test-support")]
mod imp {
    use super::{Bounds, ElementId, Kind, Pixels};
    use std::cell::RefCell;

    /// One control drawn this frame.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Control {
        pub id: ElementId,
        pub kind: Kind,
        /// Its registry action, when it runs one.
        pub action: Option<&'static str>,
        /// Its accessible name: filled from the frame's snapshot by the test that joins them.
        pub label: Option<String>,
        /// Where it was drawn: an anchor's own, else filled from the snapshot.
        pub bounds: Option<Bounds<Pixels>>,
        /// The screen the frame drew (`screen_name`).
        pub screen: &'static str,
    }

    /// One empty state drawn this frame (`chrome::empty_state`): what it says and how many next steps it offers.
    #[derive(Debug, Clone, PartialEq)]
    pub struct EmptyNote {
        pub title: String,
        pub body: String,
        pub actions: usize,
        pub screen: &'static str,
    }

    #[derive(Default)]
    struct Frame {
        screen: &'static str,
        controls: Vec<Control>,
        empties: Vec<EmptyNote>,
        /// The last menu built: a menu's rows are made once, when it opens, and drawn every frame after.
        menu: Vec<Control>,
    }

    thread_local! {
        static FRAME: RefCell<Frame> = RefCell::new(Frame::default());
    }

    pub fn begin_frame(screen: &'static str) {
        FRAME.with_borrow_mut(|f| {
            f.screen = screen;
            f.controls.clear();
            f.empties.clear();
        });
    }

    pub fn note(id: &ElementId, kind: Kind, action: Option<&'static str>) {
        push(id, kind, action, None);
    }

    pub fn note_at(id: &ElementId, kind: Kind, bounds: Bounds<Pixels>) {
        push(id, kind, None, Some(bounds));
    }

    fn push(id: &ElementId, kind: Kind, action: Option<&'static str>, bounds: Option<Bounds<Pixels>>) {
        FRAME.with_borrow_mut(|f| {
            let screen = f.screen;
            f.controls.push(Control {
                id: id.clone(),
                kind,
                action,
                label: None,
                bounds,
                screen,
            });
        });
    }

    pub fn note_menu(rows: &[(&str, Option<&'static str>)]) {
        FRAME.with_borrow_mut(|f| {
            let screen = f.screen;
            f.menu = rows
                .iter()
                .map(|(label, action)| Control {
                    id: ElementId::from(gpui_kit::SharedString::from(format!("menu:{label}"))),
                    kind: Kind::MenuItem,
                    action: *action,
                    label: Some((*label).to_string()),
                    bounds: None,
                    screen,
                })
                .collect();
        });
    }

    pub fn note_empty(title: &str, body: &str, actions: usize) {
        FRAME.with_borrow_mut(|f| {
            let screen = f.screen;
            f.empties.push(EmptyNote {
                title: title.to_string(),
                body: body.to_string(),
                actions,
                screen,
            });
        });
    }

    /// The empty states the last frame drew.
    #[must_use]
    pub fn empties() -> Vec<EmptyNote> {
        FRAME.with_borrow(|f| f.empties.clone())
    }

    /// What the last frame noted, in the order it was built, then the last menu's rows.
    #[must_use]
    pub fn noted() -> Vec<Control> {
        FRAME.with_borrow(|f| f.controls.iter().chain(&f.menu).cloned().collect())
    }
}

#[cfg(feature = "test-support")]
pub use imp::{Control, EmptyNote, begin_frame, empties, note, note_at, note_empty, note_menu, noted};

/// Starts a frame's list on `screen` (the root, first thing in each render).
#[cfg(not(feature = "test-support"))]
#[inline]
pub fn begin_frame(_screen: &'static str) {}

/// Notes a control built this frame: its id, kind and the registry action it runs.
#[cfg(not(feature = "test-support"))]
#[inline]
pub fn note(_id: &ElementId, _kind: Kind, _action: Option<&'static str>) {}

/// Notes a control with the bounds it was drawn at (Show me's anchors, at prepaint).
#[cfg(not(feature = "test-support"))]
#[inline]
pub fn note_at(_id: &ElementId, _kind: Kind, _bounds: Bounds<Pixels>) {}

/// Notes a popup menu's rows (label, registry action) as it is built.
#[cfg(not(feature = "test-support"))]
#[inline]
pub fn note_menu(_rows: &[(&str, Option<&'static str>)]) {}

/// Notes an empty state drawn this frame: its title, body and how many buttons it offers (`every_empty_state_explains`).
#[cfg(not(feature = "test-support"))]
#[inline]
pub fn note_empty(_title: &str, _body: &str, _actions: usize) {}
