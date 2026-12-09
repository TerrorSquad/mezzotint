//! The Help screen and the keyboard cheat-sheet: a search, the topics it finds, the open topic's text with its Show
//! me, and the keys card. Static text only (`help.rs` and the registry): nothing of the library shows here, so both
//! work before a library opens too.

use crate::actions::{
    BEFORE_UNLOCK, CHEAT_SHEET, Group, OpenHelp, ShowMe, StartTour, cheat_rows, fill_keys, find, key_name, keys_for,
};
use crate::app::{Screen, StillroomApp};
use crate::chrome;
use crate::help::{self, Topic, WHATS_NEW};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, WeakEntity, Window, div, rems,
};
use std::fmt::Write as _;

/// A search field whose every change redraws the app (the Help search, the cheat-sheet's).
pub struct Search {
    pub input: Entity<InputState>,
    _watch: Subscription,
}

impl Search {
    pub fn new(placeholder: &'static str, window: &mut Window, cx: &mut Context<StillroomApp>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let watch = cx.subscribe(&input, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        Self { input, _watch: watch }
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }
}

/// A link in a help body: `help:<id>` opens that topic; every other address does nothing, so help never opens a
/// browser or makes a request.
pub fn follow_link(url: &str, window: &mut Window, cx: &mut App) {
    if let Some(id) = url.strip_prefix("help:")
        && help::topic(id).is_some()
    {
        window.dispatch_action(Box::new(OpenHelp { topic: id.into() }), cx);
    }
}

/// Markdown's punctuation backslashed, so a key like `[` or `` ` `` shows as itself in a table cell.
fn plain(text: &str) -> String {
    text.chars()
        .flat_map(|c| c.is_ascii_punctuation().then_some('\\').into_iter().chain([c]))
        .collect()
}

/// The topic's body: its text with the keys bound now (`{key:…}`), and for `keys` one table per group of the keys bound now, for `whats-new` every
/// entry.
fn body(topic: &Topic, window: &Window) -> String {
    let keys = |id: &str| keys_for(id, window);
    let mut text = fill_keys(topic.body, keys);
    match topic.id {
        "keys" => {
            for group in Group::ALL {
                let rows = cheat_rows(group, "", window);
                if rows.is_empty() {
                    continue;
                }
                let _ = write!(
                    text,
                    "\n\n## {}\n\n| Keys | Action | What it does |\n| --- | --- | --- |\n",
                    group.title()
                );
                for (keys, label, description) in rows {
                    let named: Vec<String> = keys.split_whitespace().map(|k| plain(&key_name(k))).collect();
                    let _ = writeln!(text, "| {} | {label} | {description} |", named.join(" or "));
                }
            }
        }
        "search-syntax" => {
            text.push_str("\n\n");
            text.push_str(&crate::help::syntax_table());
        }
        "whats-new" => {
            for entry in WHATS_NEW {
                let _ = writeln!(text, "\n\n## {}", entry.date);
                for line in entry.lines {
                    let _ = write!(text, "\n- {}", fill_keys(line, keys));
                }
            }
        }
        _ => {}
    }
    text
}

/// Help's topics in the search's order, the open one selected; a click opens one.
fn topic_list(found: &[&'static Topic], topic: &Topic, cx: &mut Context<StillroomApp>) -> AnyElement {
    let theme = cx.theme();
    let (active, muted) = (theme.list_active, theme.muted_foreground);
    let rows: Vec<AnyElement> = found
        .iter()
        .map(|t| {
            let (id, selected) = (t.id, t.id == topic.id);
            chrome::list_row(ElementId::Name(format!("help-topic-{id}").into()), cx)
                .test_support()
                .role(Role::Button)
                .aria_label(t.title)
                .aria_selected(selected)
                .cursor_pointer()
                .when(selected, |d| d.bg(active).font_weight(FontWeight::MEDIUM))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.go(Screen::Help(Some(id.into())), cx);
                    // a press on the row takes the keyboard; it goes back to the search, to type on
                    if let Some(search) = &app.help {
                        search.input.update(cx, |s, cx| s.focus(window, cx));
                    }
                }))
                // a long title wraps rather than running under the list's edge
                .child(div().flex_1().min_w_0().child(t.title))
                .into_any_element()
        })
        .collect();
    if rows.is_empty() {
        div().text_color(muted).child("No topic matches.").into_any_element()
    } else {
        chrome::boxed_list(None, rows, cx).into_any_element()
    }
}

/// Help's **Tours** group, first in its list while a library is open: one row per tour whose title or line holds
/// every word searched for; a click starts it.
fn tours_group(query: &str, window: &mut Window, cx: &mut Context<StillroomApp>) -> Option<AnyElement> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let rows: Vec<AnyElement> = crate::tours::TOURS
        .iter()
        .filter(|t| {
            let text = format!("{} {}", t.title, t.blurb).to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .map(|t| {
            let id = t.id;
            chrome::pressable_row(SharedString::from(format!("help-tour-{id}")), t.title, window, cx)
                .cursor_pointer()
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(StartTour { id: id.into() }), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(chrome::text(t.title))
                        .child(chrome::meta(t.blurb, cx)),
                )
                .into_any_element()
        })
        .collect();
    (!rows.is_empty()).then(|| chrome::boxed_list(Some("Tours"), rows, cx).into_any_element())
}

/// The Help screen at `open` (or the search's first hit).
pub fn render(
    app: &StillroomApp,
    open: Option<&str>,
    window: &mut Window,
    cx: &mut Context<StillroomApp>,
) -> AnyElement {
    let Some(search) = &app.help else {
        return crate::screens::opening();
    };
    let found = help::search(&search.query(cx));
    let topic = open
        .and_then(help::topic)
        .or_else(|| found.first().copied())
        .unwrap_or(&help::TOPICS[0]);
    let list = topic_list(&found, topic, cx);
    // tours go round the library's screens: offered only with one open
    let tours = app
        .library
        .is_some()
        .then(|| tours_group(&search.query(cx), window, cx))
        .flatten();
    let show_me = topic.show_me.filter(|_| app.library.is_some()).map(|_| {
        let id = topic.id;
        Button::new("help-show-me")
            .label("Show me")
            .icon(IconName::Search)
            .outline()
            .on_click(move |_, window, cx| window.dispatch_action(Box::new(ShowMe { topic: id.into() }), cx))
            .into_any_element()
    });
    let take_tour = topic.tour.filter(|_| app.library.is_some()).map(|id| {
        chrome::button("help-take-tour", crate::qa::Kind::Button)
            .label("Take the tour")
            .icon(IconName::Play)
            .outline()
            .on_click(move |_, window, cx| window.dispatch_action(Box::new(StartTour { id: id.into() }), cx))
            .into_any_element()
    });
    let buttons: Vec<AnyElement> = show_me.into_iter().chain(take_tour).collect();
    let page = div()
        .flex()
        .flex_col()
        .gap_3()
        .max_w(rems(44.))
        .child(chrome::section_title(topic.title, cx))
        .child(
            TextView::markdown("help-body", body(topic, window))
                .style(TextViewStyle::default())
                .selectable(true)
                .on_link_click(|url, _, window, cx| follow_link(url, window, cx)),
        )
        .when(!buttons.is_empty(), |d| {
            d.child(div().flex().gap_2().pt_2().children(buttons))
        });
    let back = crate::chrome::button("help-back", crate::qa::Kind::Navigates)
        .icon(IconName::ChevronLeft)
        .label("Back")
        .ghost()
        .on_click(cx.listener(|app, _, _, cx| app.help_back(cx)));
    let field = div().w(rems(16.)).child(
        Input::new(&search.input)
            .id("help-search")
            .prefix(gpui_kit::component::Icon::new(IconName::Search)),
    );
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(chrome::toolbar(
            "Help",
            None,
            [back.into_any_element(), field.into_any_element()],
            cx,
        ))
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("help-topics")
                        .w(rems(17.))
                        .flex_shrink_0()
                        .h_full()
                        .overflow_y_scroll()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .children(tours)
                        .child(list),
                )
                .child(
                    div()
                        .id("help-topic")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .p_6()
                        .child(page),
                ),
        )
        .into_any_element()
}

/// What the cheat-sheet is drawn with.
pub struct Sheet<'a> {
    pub search: &'a Search,
    /// The keyboard while it shows, so the screen under it gets no key.
    pub focus: &'a FocusHandle,
    /// This screen's group, listed first.
    pub group: Option<Group>,
    /// A library is open: before, only the keys that do something then (`BEFORE_UNLOCK`) are listed.
    pub unlocked: bool,
    /// Registry ids this screen doesn't offer, left out (a Play mix has no search).
    pub hidden: &'static [&'static str],
    /// The app, which a press outside the card tells to close it.
    pub app: WeakEntity<StillroomApp>,
}

/// The cheat-sheet: a card in the theme's colours over the screen, with its search, this screen's keys first, then
/// Everywhere. It fits a short window: the card scrolls inside it.
#[allow(clippy::too_many_lines)] // the card, its search and its groups' rows, top to bottom
pub fn cheat_sheet(sheet: Sheet, window: &mut Window, cx: &App) -> AnyElement {
    let Sheet {
        search,
        focus,
        group,
        unlocked,
        hidden,
        app,
    } = sheet;
    let query = search.query(cx);
    let theme = cx.theme();
    let line = window.line_height();
    let groups: Vec<AnyElement> = group
        .into_iter()
        .filter(|g| *g != Group::Everywhere)
        .chain([Group::Everywhere])
        .filter_map(|g| {
            let mut rows = cheat_rows(g, &query, window);
            let named = |ids: &[&str], label: &str| ids.iter().any(|id| find(id).is_some_and(|d| d.label == label));
            rows.retain(|r| (unlocked || named(BEFORE_UNLOCK, r.1)) && !named(hidden, r.1));
            (!rows.is_empty()).then(|| {
                let rows = rows.into_iter().map(|(keys, label, description)| {
                    div()
                        .flex()
                        .gap_3()
                        .px_4()
                        .py_2()
                        .child(
                            div()
                                .w(rems(9.))
                                .flex_shrink_0()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                // the label's line height, so the caps sit on the label's line
                                .min_h(line)
                                .items_center()
                                .children(keys.split_whitespace().map(|k| chrome::keycap(k, cx))),
                        )
                        .child(
                            div().flex().flex_col().min_w_0().child(chrome::text(label)).child(
                                div()
                                    .text_size(rems(0.875))
                                    .text_color(theme.muted_foreground)
                                    .child(description),
                            ),
                        )
                        .into_any_element()
                });
                chrome::boxed_list(Some(g.title()), rows, cx)
                    .id(SharedString::from(format!("cheat-{}", g.title())))
                    .test_support()
                    .into_any_element()
            })
        })
        .collect();
    let empty = groups
        .is_empty()
        .then(|| div().text_color(theme.muted_foreground).child("No key matches."));
    div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .child(
            div()
                .id("cheat-sheet")
                .test_support()
                .track_focus(focus)
                .key_context(CHEAT_SHEET)
                .occlude()
                // a press anywhere outside the card closes it, and doesn't reach what is under it (a gallery card
                // pressed to dismiss the sheet doesn't open)
                .on_mouse_down_out(move |_, _, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.cheat_sheet = false;
                        cx.notify();
                    });
                    cx.stop_propagation();
                })
                .w(rems(36.))
                .max_w_full()
                .max_h_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_4()
                .p_6()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .shadow_lg()
                .child(chrome::section_title("Keyboard shortcuts", cx))
                .child(
                    Input::new(&search.input)
                        .id("cheat-search")
                        .prefix(gpui_kit::component::Icon::new(IconName::Search)),
                )
                .children(groups)
                .children(empty),
        )
        .into_any_element()
}
