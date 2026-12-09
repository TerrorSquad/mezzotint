//! Collections on screen: the sidebar's Collections section (drawn only with a library open), the name field that
//! makes or renames one in place, and Add to collection…'s small picker. Every change is one `Edit::Collections`
//! with the whole new list, so it undoes; the list maths here are pure.

use crate::actions::{self, NewCollection, OpenCollection};
use crate::app::{Screen, StillroomApp};
use crate::chrome;
use crate::look;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, Window, div, rems,
};
use stillroom_core::collections::{Collection, MAX_COLLECTIONS, MAX_NAME, new_collection_id};

/// A name as typed, cleaned: trimmed, at most `MAX_NAME` characters; none when blank.
#[must_use]
pub fn clean_name(raw: &str) -> Option<String> {
    let name: String = raw.trim().chars().take(MAX_NAME).collect();
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// `list` with a new collection `name` holding `galleries` at the end (none past `MAX_COLLECTIONS`).
#[must_use]
pub fn with_new(list: &[Collection], name: &str, galleries: &[String]) -> Option<Vec<Collection>> {
    if list.len() >= MAX_COLLECTIONS {
        return None;
    }
    let mut out = list.to_vec();
    out.push(Collection {
        id: new_collection_id(list),
        name: name.to_string(),
        galleries: galleries.to_vec(),
    });
    Some(out)
}

/// `list` with `galleries` added to collection `id` (those already in it stay where they are); none when nothing
/// changes.
#[must_use]
pub fn with_added(list: &[Collection], id: &str, galleries: &[String]) -> Option<Vec<Collection>> {
    let mut out = list.to_vec();
    let c = out.iter_mut().find(|c| c.id == id)?;
    let before = c.galleries.len();
    for g in galleries {
        if !c.galleries.contains(g) {
            c.galleries.push(g.clone());
        }
    }
    (c.galleries.len() != before).then_some(out)
}

/// `list` with `galleries` taken out of collection `id`; none when nothing changes.
#[must_use]
pub fn with_removed(list: &[Collection], id: &str, galleries: &[String]) -> Option<Vec<Collection>> {
    let mut out = list.to_vec();
    let c = out.iter_mut().find(|c| c.id == id)?;
    let before = c.galleries.len();
    c.galleries.retain(|g| !galleries.contains(g));
    (c.galleries.len() != before).then_some(out)
}

/// `list` with collection `id` named `name`; none when nothing changes.
#[must_use]
pub fn with_name(list: &[Collection], id: &str, name: &str) -> Option<Vec<Collection>> {
    let mut out = list.to_vec();
    let c = out.iter_mut().find(|c| c.id == id)?;
    (c.name != name).then(|| c.name = name.to_string())?;
    Some(out)
}

/// `list` without collection `id`; none when it isn't there.
#[must_use]
pub fn without(list: &[Collection], id: &str) -> Option<Vec<Collection>> {
    let out: Vec<Collection> = list.iter().filter(|c| c.id != id).cloned().collect();
    (out.len() != list.len()).then_some(out)
}

/// The picked galleries on Galleries: add them to a collection, or take them out of the one on screen.
pub enum CollectionsAsk {
    Add(Vec<String>),
    Remove(String, Vec<String>),
}

/// Add to collection…'s picker closed: with the new list and its toast words, or nothing.
pub struct PickerClosed(pub Option<(String, Vec<Collection>)>);

/// Add to collection…: the collections, a click adds the picks to one; or a name and **New collection**.
pub struct CollectionPicker {
    pub galleries: Vec<String>,
    pub collections: Vec<Collection>,
    /// A new collection's name.
    pub input: Entity<InputState>,
    /// The row Up and Down moved to: Enter adds the picks to it (none: Enter makes a new one as named).
    pub highlighted: Option<usize>,
    pub back: Option<FocusHandle>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PickerClosed> for CollectionPicker {}

impl CollectionPicker {
    pub fn new(
        galleries: Vec<String>,
        collections: Vec<Collection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("New collection name"));
        let subscriptions = vec![cx.subscribe(&input, |v: &mut Self, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => match v.highlighted {
                Some(i) => v.add(i, cx),
                None => v.make(cx),
            },
            // typing a name means a new one
            InputEvent::Change => {
                v.highlighted = None;
                cx.notify();
            }
            _ => {}
        })];
        CollectionPicker {
            galleries,
            collections,
            input,
            highlighted: None,
            back: window.focused(cx),
            _subscriptions: subscriptions,
        }
    }

    fn words(&self, name: &str) -> String {
        format!(
            "Added {} to {name}",
            crate::listing::plural(self.galleries.len(), "gallery", "galleries")
        )
    }

    /// Adds the picks to collection `i` of the list.
    pub fn add(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(c) = self.collections.get(i) else { return };
        let words = self.words(&c.name);
        let list = with_added(&self.collections, &c.id, &self.galleries);
        cx.emit(PickerClosed(list.map(|l| (words, l))));
    }

    /// Up and Down through the collections (from the end with none highlighted).
    pub fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let n = self.collections.len();
        if n == 0 {
            return;
        }
        self.highlighted = Some(match (self.highlighted, down) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        });
        cx.notify();
    }

    /// **New collection**: one named as typed, holding the picks.
    pub fn make(&mut self, cx: &mut Context<Self>) {
        let Some(name) = clean_name(self.input.read(cx).value().as_ref()) else {
            return;
        };
        if let Some(list) = with_new(&self.collections, &name, &self.galleries) {
            let words = self.words(&name);
            cx.emit(PickerClosed(Some((words, list))));
        }
    }
}

impl Render for CollectionPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let rows = self.collections.iter().enumerate().map(|(i, c)| {
            div()
                .id(SharedString::from(format!("collection-pick-{i}")))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(rems(0.375))
                .cursor_pointer()
                .when(self.highlighted == Some(i), |d| {
                    d.bg(theme.accent).text_color(theme.accent_foreground)
                })
                .hover(|s| s.bg(theme.accent))
                .on_click(cx.listener(move |v, _, _, cx| v.add(i, cx)))
                .child(Icon::new(IconName::Folder).small())
                .child(div().flex_1().min_w_0().truncate().child(c.name.clone()))
                .test_support()
        });
        let full = self.collections.len() >= MAX_COLLECTIONS;
        div()
            .id("collection-picker-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(PickerClosed(None));
                }),
            )
            .flex()
            .items_start()
            .justify_center()
            .pt(rems(6.))
            .child(
                div()
                    .id("collection-picker")
                    .test_support()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(
                        |v, e: &gpui_kit::KeyDownEvent, _, cx| match e.keystroke.key.as_str() {
                            "escape" => {
                                cx.stop_propagation();
                                cx.emit(PickerClosed(None));
                            }
                            key @ ("up" | "down") => {
                                cx.stop_propagation();
                                v.step(key == "down", cx);
                            }
                            _ => {}
                        },
                    ))
                    .w(rems(24.))
                    .max_w_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(theme.radius_lg)
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .shadow_lg()
                    .child(chrome::section_title("Add to collection", cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .max_h(rems(16.))
                            .id("collection-pick-list")
                            .overflow_y_scroll()
                            .children(rows),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("collection-pick-name")
                                    .flex_1()
                                    .child(Input::new(&self.input))
                                    .test_support(),
                            )
                            .child(
                                Button::new("collection-pick-new")
                                    .label("New collection")
                                    .primary()
                                    .disabled(full)
                                    .on_click(cx.listener(|v, _, _, cx| v.make(cx))),
                            ),
                    ),
            )
    }
}

/// The sidebar's Collections section: a heading with `+` (New collection), then one row per collection; the row of
/// the collection on screen is marked, and a row being named (a new one, or a rename) is a field. Only with a
/// library open and its collections read; never under the cover (the root draws only the cover then).
pub fn section(app: &StillroomApp, window: &mut Window, cx: &mut Context<StillroomApp>) -> Option<AnyElement> {
    app.library.as_ref()?;
    let list = app.collections.as_deref()?;
    let theme = cx.theme();
    let (hover, ring, active) = (theme.sidebar_accent, theme.ring, theme.list_active);
    let height = look::current(cx).metrics().nav_row;
    let folded = app.prefs.sidebar.is_collapsed("collections");
    let field = |id: SharedString, input: &Entity<InputState>, cx: &mut Context<StillroomApp>| {
        div()
            .id(id)
            .h(height)
            .flex()
            .items_center()
            // the field passes its Esc on: it ends the naming, nothing changed
            .on_action(cx.listener(|app, _: &gpui_kit::component::input::Escape, _, cx| {
                app.finish_collection_name(false, cx);
            }))
            .child(Input::new(input).small())
            .into_any_element()
    };
    let naming = app.collection_naming.as_ref();
    let mut rows = Vec::new();
    for (i, c) in list.iter().enumerate() {
        let id = SharedString::from(format!("collection-{i}"));
        if let Some((_, input, _)) = naming.filter(|(r, _, _)| r.as_deref() == Some(c.id.as_str())) {
            rows.push(field(id, input, cx));
            continue;
        }
        let current = app.screen == Screen::Collection(c.id.clone());
        let focus = chrome::keyed_focus(id.clone(), window, cx);
        let (open, menu_id, root) = (c.id.clone(), c.id.clone(), app.root_focus());
        rows.push(
            div()
                .id(id)
                .test_support()
                .track_focus(&focus)
                .tab_index(0)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus_visible(move |st| st.border_color(ring))
                .role(Role::Button)
                .aria_label(c.name.clone())
                .aria_selected(current)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .h(height)
                .rounded(chrome::NAV_RADIUS)
                .when(current, |d| d.bg(active).font_weight(FontWeight::MEDIUM))
                .when(!current, |d| d.hover(move |st| st.bg(hover)))
                .on_click(move |_, window, cx| {
                    window.dispatch_action(Box::new(OpenCollection { id: open.clone() }), cx);
                })
                .child(Icon::new(IconName::Folder).small())
                .child(div().flex_1().min_w_0().truncate().child(c.name.clone()))
                .context_menu(move |menu, _, _| actions::collection_menu(menu, &menu_id, &root))
                .into_any_element(),
        );
    }
    if let Some((None, input, _)) = naming {
        rows.push(field("collection-naming".into(), input, cx));
    }
    if list.is_empty() && naming.is_none() {
        rows.push(chrome::sidebar_hint(
            "collections-empty",
            "Group galleries by hand",
            || Box::new(NewCollection),
            cx,
        ));
    }
    let new = crate::showme::anchor(
        "collection-new",
        chrome::action_button("collection-new", "collections.new")
            .ghost()
            .xsmall()
            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewCollection), cx)),
    );
    Some(
        div()
            .id("collections")
            .test_support()
            .flex()
            .flex_col()
            .gap_1()
            .pt_3()
            .child(crate::customise::heading(
                "collections",
                "Collections",
                folded,
                Some(new.into_any_element()),
                cx.listener(|app, _, _, cx| app.toggle_section("collections", cx)),
                cx,
            ))
            .children((!folded).then_some(rows).into_iter().flatten())
            .into_any_element(),
    )
}

/// The Galleries grid's fixed filter on a collection's screen: its id, name and galleries.
pub type Shown = Option<(String, String, std::collections::HashSet<String>)>;

/// What `Screen::Collection(id)` shows from `list`: that collection, or an empty one while the list is unknown or
/// the collection is gone (never every gallery).
#[must_use]
pub fn shown(screen: &Screen, list: Option<&[Collection]>) -> Shown {
    let Screen::Collection(id) = screen else { return None };
    let c = list.and_then(|l| l.iter().find(|c| &c.id == id));
    Some(match c {
        Some(c) => (c.id.clone(), c.name.clone(), c.galleries.iter().cloned().collect()),
        None => (id.clone(), "Collection".into(), std::collections::HashSet::new()),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{clean_name, with_added, with_name, with_new, with_removed, without};
    use stillroom_core::collections::Collection;

    fn c(id: &str, name: &str, g: &[&str]) -> Collection {
        Collection {
            id: id.into(),
            name: name.into(),
            galleries: g.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[test]
    fn list_maths() {
        let list = vec![c("aaaaaaaa", "Trips", &["a"])];
        let g = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        let added = with_added(&list, "aaaaaaaa", &g(&["a", "b"])).unwrap();
        assert_eq!(added[0].galleries, ["a", "b"], "a stays where it was, b joins");
        assert!(with_added(&list, "aaaaaaaa", &g(&["a"])).is_none(), "nothing new");
        assert!(
            with_added(&list, "zzzzzzzz", &g(&["a"])).is_none(),
            "no such collection"
        );
        assert_eq!(
            with_removed(&added, "aaaaaaaa", &g(&["a"])).unwrap()[0].galleries,
            ["b"]
        );
        assert!(with_removed(&list, "aaaaaaaa", &g(&["b"])).is_none());
        assert_eq!(with_name(&list, "aaaaaaaa", "Walks").unwrap()[0].name, "Walks");
        assert!(with_name(&list, "aaaaaaaa", "Trips").is_none(), "the same name");
        assert_eq!(without(&list, "aaaaaaaa"), Some(Vec::new()));
        assert!(without(&list, "zzzzzzzz").is_none());
        let made = with_new(&list, "Walks", &g(&["c"])).unwrap();
        assert_eq!(made.len(), 2);
        assert_eq!(
            (made[1].name.as_str(), made[1].galleries.as_slice()),
            ("Walks", g(&["c"]).as_slice())
        );
        assert_ne!(made[1].id, "aaaaaaaa");
        assert_eq!(clean_name("  Trips  ").as_deref(), Some("Trips"));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"x".repeat(100)).unwrap().chars().count(), 60);
    }
}
