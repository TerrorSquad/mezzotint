//! The palette overlay (`app.palette`): gpui-kit's `Command` over the current screen, its own filter off and our
//! ranking (`palette::rank`) fed through `on_query`. Its entries are made when it opens (the actions available at
//! that moment, help topics, Settings sections, and the open library's galleries) and dropped when it closes:
//! nothing of what is opened is kept.

use crate::app::StillroomApp;
use crate::palette::{self, Entry, LIMIT};
use gpui_kit::assets::IconName;
use gpui_kit::base::actions::Cancel;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, FocusHandle, InteractiveElement as _, IntoElement, Keystroke,
    MouseButton, ParentElement as _, Styled as _, TestSupportExt as _, WeakEntity, Window, div, rems,
};
use std::rc::Rc;
use stillroom_core::gallery::GallerySummary;
use stillroom_core::searches::SavedSearch;

pub struct Palette {
    pub state: Entity<CommandState>,
    pub entries: Rc<Vec<Entry>>,
    /// Each action entry's keys bound when it opened, by entry index.
    keys: Rc<Vec<Vec<Keystroke>>>,
    pub query: String,
    /// What had the keyboard before, to have it again when the palette closes.
    pub back: Option<FocusHandle>,
    /// The search field takes the keyboard once `Command` has drawn (it installs its model while drawing).
    pub focus_pending: bool,
    /// What the list shows now, as (group heading, entry indexes), so a confirmed `IndexPath` finds its entry.
    pub shown: Vec<(&'static str, Vec<usize>)>,
}

impl Palette {
    /// Made with what is available now: call it before the palette takes the keyboard.
    pub fn open(library: Option<(&[GallerySummary], &[SavedSearch])>, window: &mut Window, cx: &mut App) -> Self {
        let available = crate::actions::available(window, cx);
        #[allow(unused_mut)] // the plugins' rows only with the plugin host
        let mut entries = palette::entries(&available, library);
        #[cfg(feature = "plugins")]
        if available.iter().any(|d| d.id == "plugins.actions") {
            entries.extend(crate::plugin_menus::palette_entries(cx));
        }
        let keys = entries
            .iter()
            .map(|e| match e {
                Entry::Action(d) => crate::actions::keystrokes_now(d, window),
                _ => Vec::new(),
            })
            .collect();
        let mut p = Palette {
            state: cx.new(|cx| CommandState::new(window, cx)),
            entries: Rc::new(entries),
            keys: Rc::new(keys),
            query: String::new(),
            back: window.focused(cx),
            focus_pending: true,
            shown: Vec::new(),
        };
        p.rank();
        p
    }

    /// Ranks for the query and groups the hits, groups in the order of their best hit.
    pub fn rank(&mut self) {
        let mut shown: Vec<(&'static str, Vec<usize>)> = Vec::new();
        for i in palette::rank(&self.query, &self.entries, LIMIT) {
            let group = group_of(&self.entries[i]);
            match shown.iter_mut().find(|(g, _)| *g == group) {
                Some((_, list)) => list.push(i),
                None => shown.push((group, vec![i])),
            }
        }
        self.shown = shown;
    }

    /// The entry a confirmed row is, by its group and row.
    #[must_use]
    pub fn entry_at(&self, section: usize, row: usize) -> Option<usize> {
        self.shown.get(section)?.1.get(row).copied()
    }

    /// The first entry shown: what Enter runs before any arrow key.
    #[must_use]
    pub fn first(&self) -> Option<&Entry> {
        self.entry_at(0, 0).map(|i| &self.entries[i])
    }

    /// The overlay: a centred card over the screen.
    pub fn render(&self, app: &WeakEntity<StillroomApp>, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let groups = self.shown.iter().map(|(heading, list)| {
            let items = list.iter().map(|&i| item(&self.entries, &self.keys, i));
            CommandGroup::new().label(*heading).items(items)
        });
        let (on_query, on_confirm, on_cancel, on_outside) = (app.clone(), app.clone(), app.clone(), app.clone());
        let command = groups
            .fold(Command::new(&self.state), Command::group)
            .filterable(false)
            .aria_label(FIELD_NAME)
            .placeholder(SEARCH_NAME)
            .max_h(rems(24.))
            .on_query(move |query, _, cx| {
                let query = query.to_string();
                let _ = on_query.update(cx, |app, cx| app.palette_query(query, cx));
            })
            .on_confirm(move |path, window, cx| {
                let _ = on_confirm.update(cx, |app, cx| app.palette_run(path.section, path.row, window, cx));
            })
            .empty(|_, _, _| div().p_4().child("Nothing matches."));
        div()
            .id("palette-backdrop")
            .absolute()
            .size_full()
            // nothing under it takes the pointer while the palette is up; a press outside the card closes it
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                let _ = on_outside.update(cx, |app, cx| app.close_palette(window, cx));
            })
            .flex()
            // the card is as tall as its list, not the window
            .items_start()
            .justify_center()
            .pt(rems(6.))
            .child(
                div()
                    .id("palette")
                    .test_support()
                    .occlude()
                    // a press on the card is the card's, not the backdrop's
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // Esc closes it at once, typed text or not (seen before the field's own Esc clears the text)
                    .capture_action(move |_: &Cancel, window, cx| {
                        cx.stop_propagation();
                        let _ = on_cancel.update(cx, |app, cx| app.close_palette(window, cx));
                    })
                    .w(rems(36.))
                    .max_w_full()
                    .h_auto()
                    .rounded(theme.radius_lg)
                    .bg(theme.popover)
                    .shadow_lg()
                    .child(command),
            )
            .into_any_element()
    }
}

/// The palette's search field: its placeholder, and so its accessible name.
/// The search field's accessible name.
pub const FIELD_NAME: &str = "Command palette";
pub const SEARCH_NAME: &str = "Find an action, a help topic, a setting or a gallery";

fn group_of(e: &Entry) -> &'static str {
    match e {
        Entry::Action(_) | Entry::Plugin { .. } => "Actions",
        Entry::Topic(_) => "Help",
        Entry::Setting(_) => "Settings",
        Entry::Gallery { .. } => "Galleries",
        Entry::Search { .. } => "Saved searches",
    }
}

/// One row: an icon, the words, and an action's keys.
fn item(entries: &Rc<Vec<Entry>>, keys: &Rc<Vec<Vec<Keystroke>>>, i: usize) -> CommandItem {
    let e = &entries[i];
    let icon: Icon = match e {
        Entry::Action(d) => d.icon.unwrap_or(IconName::ChevronRight).into(),
        Entry::Topic(_) => IconName::CircleQuestionMark.into(),
        Entry::Setting(_) => IconName::Settings.into(),
        Entry::Gallery { .. } => IconName::Images.into(),
        Entry::Search { .. } => IconName::Search.into(),
        Entry::Plugin { .. } => IconName::Puzzle.into(),
    };
    let text = e.text();
    let strokes = keys[i].clone();
    CommandItem::new().label(text.clone()).child(move |_, cx| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .child(icon.clone().text_color(cx.theme().muted_foreground))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(crate::chrome::text(text.clone())),
            )
            .children(strokes.iter().map(|k| Kbd::new(k.clone())))
    })
}
