//! The keyboard cheat-sheet (`app.keys`): a card over the screen with its search, this screen's keys first, from the
//! registry and the keys bound now. Nothing of the library shows here, so it works before a library opens too.

use crate::actions::{BEFORE_UNLOCK, CHEAT_SHEET, Group, cheat_rows, find};
use crate::app::MezzotintApp;
use crate::chrome;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    WeakEntity, Window, div, rems,
};

/// A search field whose every change redraws the app (the cheat-sheet's).
pub struct Search {
    pub input: Entity<InputState>,
    _watch: Subscription,
}

impl Search {
    pub fn new(placeholder: &'static str, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Self {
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
    pub app: WeakEntity<MezzotintApp>,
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
                .child(chrome::section_title("Keyboard shortcuts"))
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
