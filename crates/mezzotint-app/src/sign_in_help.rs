//! **Set up sign-in…**: the card a failed download's row opens over Downloads (ADR 0040). It says in three steps how
//! to bring the browser's sign-in to Mezzotint, then offers **Import cookies.txt…**, the same picker and import as
//! Settings › Sign-ins (`sign_ins_view::pick_and_import`). It names no site (a hidden gallery's row opens it too) and
//! never shows a cookie's name or value, only the counts of what came in.

use crate::app::MezzotintApp;
use crate::chrome;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, SharedString, Styled as _, TestSupportExt as _, div, rems,
};

pub const TITLE: &str = "Use your sign-in";
/// The three steps, in order.
pub const STEPS: [&str; 3] = [
    "Sign in to the site in your browser.",
    "Export its cookies as a cookies.txt file: Firefox and Chrome both have add-ons that do it (search their \
     add-on store for “cookies.txt”).",
    "Import the file here.",
];

/// The card while it shows: the focus to give back, a read running and a refused file's plain words.
#[derive(Default)]
pub struct Card {
    pub back: Option<FocusHandle>,
    pub busy: bool,
    pub message: Option<SharedString>,
}

/// The card over the window: Esc, **Close** or a press outside closes it.
pub fn dialog(focus: &FocusHandle, card: &Card, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let theme = cx.theme().clone();
    let steps = STEPS.iter().enumerate().map(|(i, text)| {
        div()
            .flex()
            .gap_2()
            .child(div().w(rems(1.25)).flex_shrink_0().child(format!("{}.", i + 1)))
            .child(div().flex_1().min_w_0().child(chrome::text(*text)))
    });
    div()
        .id("sign-in-help-backdrop")
        .absolute()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, _, _, cx| {
                cx.stop_propagation();
                app.close_sign_in_help(cx);
            }),
        )
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .child(
            div()
                .id("sign-in-help")
                .track_focus(focus)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(|app, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        app.close_sign_in_help(cx);
                    }
                }))
                .w(rems(30.))
                .max_w_full()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .border_1()
                .border_color(theme.border)
                .map(|d| chrome::dialog_card(d, cx))
                .child(chrome::section_title(TITLE))
                .child(div().flex().flex_col().gap_2().children(steps))
                .children(card.message.clone().map(|m| chrome::meta(m, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(div().mr_auto().child(chrome::learn_more("sign-ins")))
                        .child(
                            chrome::button("sign-in-help-close", crate::qa::Kind::Button)
                                .label("Close")
                                .outline()
                                .on_click(cx.listener(|app, _, _, cx| app.close_sign_in_help(cx))),
                        )
                        .child(
                            chrome::button("sign-in-help-import", crate::qa::Kind::Button)
                                .label(crate::sign_ins_view::IMPORT)
                                .primary()
                                .disabled(card.busy)
                                .on_click(cx.listener(|app, _, _, cx| app.import_from_help(cx))),
                        ),
                )
                .test_support(),
        )
        .into_any_element()
}
