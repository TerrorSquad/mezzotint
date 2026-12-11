//! Settings › Keys (M22): every action by group with its keys, **Change** and **Reset** per row, **Reset all keys**.
//! A change is saved in `prefs.json` `keys` against the action's id (`MezzotintApp::set_keys`), not an `Edit`: Reset is
//! the way back. Quick-hide's key stays its own choice under Privacy; the panic and reveal keys are never changed.

use crate::actions::{ACTIONS, ActionDef, Group, Overrides, clashes, find, keys_of, same_key, saved_key};
use crate::app::MezzotintApp;
use crate::chrome::{boxed_list, list_row, meta};
use crate::prefs::HideKey;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, Keystroke,
    ParentElement as _, SharedString, Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window, div, rems,
};

/// Quick-hide's own entry: shown, never changed here.
const QUICK_HIDE: &str = "app.quick_hide";

/// One **Change** in progress: waiting for the key, or showing which action already has it.
struct Capture {
    id: &'static str,
    /// The key pressed and the action that has it already, once one clashed.
    clash: Option<(String, &'static str)>,
    /// Takes the next keystroke before any binding sees it; none once a key was pressed.
    _intercept: Option<Subscription>,
}

/// The section's state, kept while Settings shows it.
pub struct KeysSection {
    app: WeakEntity<MezzotintApp>,
    search: Entity<InputState>,
    capture: Option<Capture>,
    ask_reset_all: bool,
    /// The list is long, so it stays folded until asked for.
    open: bool,
    message: Option<SharedString>,
    _watch: Subscription,
}

impl KeysSection {
    fn new(app: WeakEntity<MezzotintApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the actions"));
        let watch = cx.subscribe(&search, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            app,
            search,
            capture: None,
            ask_reset_all: false,
            open: false,
            message: None,
            _watch: watch,
        }
    }

    fn current(&self, cx: &App) -> Overrides {
        self.app.upgrade().map_or_default(|a| a.read(cx).prefs.keys.clone())
    }

    fn save(&self, keys: Overrides, cx: &mut Context<Self>) {
        let _ = self.app.update(cx, |app, cx| app.set_keys(keys, cx));
        cx.notify();
    }

    fn change(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        let watch = cx.intercept_keystrokes(move |event, _, cx| {
            let key = event.keystroke.clone();
            if !key.is_modifier_key() && crate::actions::is_app_key(&saved_key(&key)) {
                // the app's own keys end the capture and go on to their action: quick-hide hides on the first press
                let _ = me.update(cx, |s, cx| {
                    s.capture = None;
                    cx.notify();
                });
                return;
            }
            // the next key is the answer, whatever it is bound to; a modifier alone isn't a key yet
            cx.stop_propagation();
            if !key.is_modifier_key() {
                let _ = me.update(cx, |s, cx| s.pressed(&key, cx));
            }
        });
        self.capture = Some(Capture {
            id,
            clash: None,
            _intercept: Some(watch),
        });
        self.ask_reset_all = false;
        self.message = None;
        cx.notify();
    }

    /// The key pressed for the row being changed: Esc cancels, a field key is refused to an action that works
    /// everywhere, a key another action has in the same place waits for the owner's answer, anything else is saved.
    /// The app's own keys never get here (the capture lets them through).
    fn pressed(&mut self, key: &Keystroke, cx: &mut Context<Self>) {
        let Some(id) = self.capture.as_ref().map(|c| c.id) else {
            return;
        };
        let saved = saved_key(key);
        if saved == "escape" {
            self.capture = None;
        } else if crate::actions::is_field_key(&saved) && find(id).is_some_and(|d| d.context.is_none()) {
            self.capture = None;
            self.message =
                Some("That key edits text in fields, so an action that works everywhere can't have it.".into());
        } else {
            let mut next = self.current(cx);
            next.insert(id.into(), vec![saved.clone()]);
            if let Some(other) = clashes(&next).into_iter().find_map(|c| {
                (c.first == id)
                    .then_some(c.second)
                    .or_else(|| (c.second == id).then_some(c.first))
            }) {
                self.capture = Some(Capture {
                    id,
                    clash: Some((saved, other)),
                    _intercept: None,
                });
            } else {
                // the defaults again need no entry
                if find(id).is_some_and(|d| d.keys.len() == 1 && same_key(d.keys[0], &saved)) {
                    next.remove(id);
                }
                self.capture = None;
                self.save(next, cx);
            }
        }
        cx.notify();
    }

    /// **Use here instead**: the other action loses the key, this one takes it.
    fn use_here(&mut self, cx: &mut Context<Self>) {
        let Some(Capture {
            id,
            clash: Some((key, other)),
            ..
        }) = self.capture.take()
        else {
            return;
        };
        let mut next = self.current(cx);
        if let Some(d) = find(other) {
            let kept = keys_of(d, &next)
                .into_iter()
                .filter(|k| !same_key(k, &key))
                .map(String::from)
                .collect();
            next.insert(other.into(), kept);
        }
        next.insert(id.into(), vec![key]);
        self.save(next, cx);
    }

    fn reset(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let mut next = self.current(cx);
        next.remove(id);
        self.save(next, cx);
    }

    fn reset_all(&mut self, cx: &mut Context<Self>) {
        // an id this version doesn't know belongs to a newer one: kept
        let mut next = self.current(cx);
        next.retain(|id, _| find(id).is_none());
        self.ask_reset_all = false;
        self.save(next, cx);
    }
}

/// Where an action's keys work, for "Also Next picture in the viewer".
fn place(d: &ActionDef) -> String {
    match d.group {
        Group::Everywhere => "everywhere".into(),
        Group::Pictures => "in a gallery".into(),
        Group::Viewer => "in the viewer".into(),
        Group::Selection => "on picked items".into(),
        g => format!("in {}", g.title()),
    }
}

/// A key bound now, as a keycap (a speck of punctuation named beside itself).
fn chip(key: &str, cx: &App) -> Option<gpui_kit::Div> {
    let os = if cfg!(target_os = "macos") {
        gpui_kit::OperatingSystem::Mac
    } else {
        gpui_kit::OperatingSystem::Linux
    };
    Keystroke::parse_with_os(key, os)
        .ok()
        .map(|k| crate::chrome::keycap(&Kbd::format(&k), cx))
}

fn on(
    state: &Entity<KeysSection>,
    f: impl Fn(&mut KeysSection, &mut Context<KeysSection>) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, _, cx| state.update(cx, |s, cx| f(s, cx))
}

#[allow(clippy::too_many_lines)] // the three states of a row: waiting, clashing, resting
fn row(
    state: &Entity<KeysSection>,
    d: &'static ActionDef,
    app: &MezzotintApp,
    cx: &Context<MezzotintApp>,
) -> AnyElement {
    let s = state.read(cx);
    let theme = cx.theme();
    let id = d.id;
    let name = SharedString::from(id);
    let held: Vec<String> = if id == QUICK_HIDE {
        vec![match app.prefs.hide_key {
            HideKey::Backquote => "`".into(),
            HideKey::F9 => "f9".into(),
        }]
    } else {
        keys_of(d, &app.prefs.keys).into_iter().map(String::from).collect()
    };
    let mut right = div().flex().items_center().gap_2();
    let capture = s.capture.as_ref().filter(|c| c.id == id);
    let mut under: Option<SharedString> = None;
    if let Some(Capture {
        clash: Some((_, other)),
        ..
    }) = capture
    {
        let other = find(other).map_or(String::new(), |o| format!("{} {}", o.label, place(o)));
        under = Some(format!("Also {other}").into());
        right = right
            .child(
                Button::new(SharedString::from(format!("key-use-here-{id}")))
                    .label("Use here instead")
                    .primary()
                    .on_click(on(state, KeysSection::use_here)),
            )
            .child(
                Button::new(SharedString::from(format!("key-cancel-{id}")))
                    .label("Cancel")
                    .outline()
                    .on_click(on(state, |s, cx| {
                        s.capture = None;
                        cx.notify();
                    })),
            );
    } else if capture.is_some() {
        right = right
            .child(
                div()
                    .text_size(rems(0.875))
                    .text_color(theme.muted_foreground)
                    .child("Press the new key; Esc cancels"),
            )
            .child(
                Button::new(SharedString::from(format!("key-cancel-{id}")))
                    .label("Cancel")
                    .outline()
                    .on_click(on(state, |s, cx| {
                        s.capture = None;
                        cx.notify();
                    })),
            );
    } else {
        if held.is_empty() {
            right = right.child(
                div()
                    .text_size(rems(0.875))
                    .text_color(theme.muted_foreground)
                    .child("No key"),
            );
        }
        for key in &held {
            right = right.children(chip(key, cx));
        }
        if id == QUICK_HIDE {
            right = right.child(
                div()
                    .text_size(rems(0.875))
                    .text_color(theme.muted_foreground)
                    .child("Set under Privacy"),
            );
        } else if crate::actions::is_fixed(id) {
            // the panic and reveal keys work the same everywhere, in every library
            right = right.child(
                div()
                    .text_size(rems(0.875))
                    .text_color(theme.muted_foreground)
                    .child("Always this key"),
            );
        } else {
            right = right.child(
                Button::new(SharedString::from(format!("key-change-{id}")))
                    .label("Change")
                    .outline()
                    .on_click({
                        let state = state.clone();
                        move |_, window, cx| {
                            // out of the search box: the key pressed next is the answer, and quick-hide's backtick
                            // hides rather than types
                            window.blur(cx);
                            state.update(cx, |s, cx| s.change(id, cx));
                        }
                    }),
            );
            if app.prefs.keys.contains_key(id) {
                right = right.child(
                    Button::new(SharedString::from(format!("key-reset-{id}")))
                        .label("Reset")
                        .ghost()
                        .on_click(on(state, move |s, cx| s.reset(id, cx))),
                );
            }
        }
    }
    let mut el = list_row(name, cx).test_support();
    if capture.is_some() {
        // a click anywhere else ends the capture, so typing in the search box (or anywhere) is never taken as the key
        let state = state.clone();
        el = el.on_mouse_down_out(move |_, _, cx| {
            state.update(cx, |s, cx| {
                s.capture = None;
                cx.notify();
            });
        });
    }
    el.child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(d.label)
            .child(meta(under.unwrap_or_else(|| d.description.into()), cx)),
    )
    .child(right)
    .into_any_element()
}

/// Show me's name for the section, folded or open.
fn keys_anchor(section: impl IntoElement) -> AnyElement {
    crate::showme::anchor("keys-section", section).into_any_element()
}

/// The Keys section; none without an open library.
#[allow(clippy::too_many_lines)] // folded row, then search, lists and the reset
pub fn section(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    app.library.as_ref()?;
    let weak = cx.weak_entity();
    let state = window.use_keyed_state("keys-state", cx, |window, cx| KeysSection::new(weak, window, cx));
    let s = state.read(cx);
    let title = crate::chrome::section_title(crate::settings::Category::Keyboard.label());
    if !s.open {
        let button = Button::new("keys-open")
            .label("Change keys…")
            .outline()
            .on_click(on(&state, |s, cx| {
                s.open = true;
                cx.notify();
            }));
        let row = list_row("row-keys", cx)
            .child(
                div()
                    .flex_1()
                    .child("Keyboard shortcuts")
                    .child(meta("Every action's keys, one at a time", cx)),
            )
            .child(button)
            .into_any_element();
        return Some(
            keys_anchor(
                div()
                    .id("keys-section")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(title)
                    .child(boxed_list(None, [row], cx)),
            )
            .into_any_element(),
        );
    }
    let words: Vec<String> = crate::palette::fold(&s.search.read(cx).value())
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut lists: Vec<AnyElement> = Vec::new();
    for g in Group::ALL {
        let rows: Vec<AnyElement> = ACTIONS
            .iter()
            .filter(|d| d.group == g)
            .filter(|d| {
                let text = crate::palette::fold(&format!("{} {}", d.label, d.description));
                words.iter().all(|w| text.contains(w.as_str()))
            })
            .map(|d| row(&state, d, app, cx))
            .collect();
        if !rows.is_empty() {
            lists.push(boxed_list(Some(g.title()), rows, cx).into_any_element());
        }
    }
    if lists.is_empty() {
        lists.push(meta("No action matches.", cx));
    }
    let reset_all = if s.ask_reset_all {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child("Put every key back to its default?")
            .child(
                Button::new("keys-reset-all-yes")
                    .label("Reset all keys")
                    .primary()
                    .on_click(on(&state, KeysSection::reset_all)),
            )
            .child(
                Button::new("keys-reset-all-no")
                    .label("Cancel")
                    .outline()
                    .on_click(on(&state, |s, cx| {
                        s.ask_reset_all = false;
                        cx.notify();
                    })),
            )
    } else {
        div().flex().child(
            Button::new("keys-reset-all")
                .label("Reset all keys")
                .outline()
                .disabled(!app.prefs.keys.keys().any(|id| find(id).is_some()))
                .on_click(on(&state, |s, cx| {
                    s.capture = None;
                    s.ask_reset_all = true;
                    cx.notify();
                })),
        )
    };
    Some(
        keys_anchor(
            div()
                .id("keys-section")
                .flex()
                .flex_col()
                .gap_2()
                .child(title)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div().w(rems(16.)).child(
                                Input::new(&s.search)
                                    .id("keys-search")
                                    .prefix(Icon::new(gpui_kit::assets::IconName::Search)),
                            ),
                        )
                        .child(
                            Button::new("keys-close")
                                .label("Hide")
                                .ghost()
                                .on_click(on(&state, |s, cx| {
                                    s.open = false;
                                    s.capture = None;
                                    cx.notify();
                                })),
                        ),
                )
                .children(
                    s.message
                        .clone()
                        .map(|m| div().id("keys-message").test_support().child(meta(m, cx))),
                )
                .children(lists)
                .child(reset_all),
        )
        .into_any_element(),
    )
}
