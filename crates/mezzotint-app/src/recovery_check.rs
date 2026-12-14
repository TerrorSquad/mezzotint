//! Try the recovery key (M46 decision 9): a week after Encrypt or Rotate (or once, for a library encrypted before
//! M46) Galleries asks whether the recovery key is really saved, and the dialog checks a typed recovery key or
//! passphrase against this library. The check reads `key-check` and `passphrase.json` only and changes nothing about
//! the library; `prefs.json` keeps only when to ask again (`security.recoveryCheck`). The typed text lives in a
//! `Zeroizing` buffer for the one try, off the UI thread (a passphrase runs Argon2), and the field is made anew after
//! every try. Never under the cover or locked: both close the dialog.

use crate::app::MezzotintApp;
use crate::chrome::{self, meta};
use crate::prefs::RecoveryCheck;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, WeakEntity, Window, div, rems,
};
use mezzotint_core::key::Key;
use mezzotint_core::passphrase;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// A finished Encrypt or Rotate asks a week later: long enough that the copy saved that day is the one tried.
pub const AFTER_CONVERSION_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// **Dismiss** asks again in 30 days.
pub const AFTER_DISMISS_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// The banner for a library with a passphrase.
pub const BANNER: &str = "Make sure your recovery key is saved: it's the only way in if you forget the passphrase.";
/// The banner for a library opened by its recovery key alone (no passphrase to forget).
pub const BANNER_NO_PASSPHRASE: &str = "Make sure your recovery key is saved: it's the only way back in.";
pub const TRY_LABEL: &str = "Try the recovery key…";
pub const TITLE: &str = "Try the recovery key";
pub const PLACEHOLDER: &str = "Recovery key or passphrase";
pub const HELP: &str = "Nothing changes either way.";
pub const RIGHT_KEY: &str = "That's the right recovery key.";
pub const RIGHT_PASSPHRASE: &str = "That's the right passphrase.";
pub const WRONG: &str = "That doesn't open this library. Find your saved copy, or save it again from Show the \
                         recovery key… in Settings › Security.";

/// Whether Galleries asks now: only an encrypted library, never once a try passed, and with no record (a library
/// encrypted before M46) or once its time has come.
#[must_use]
pub fn due(check: Option<&RecoveryCheck>, encrypted: bool, now_ms: u64) -> bool {
    if !encrypted {
        return false;
    }
    match check {
        None => true,
        Some(c) => c.done_ms.is_none() && c.due_ms.is_none_or(|d| d <= now_ms),
    }
}

/// After a finished Encrypt or Rotate: asked again in a week, whatever passed before (the key is a new one).
#[must_use]
pub fn after_conversion(now_ms: u64) -> RecoveryCheck {
    RecoveryCheck {
        due_ms: Some(now_ms.saturating_add(AFTER_CONVERSION_MS)),
        done_ms: None,
    }
}

/// **Dismiss**: asked again in 30 days.
#[must_use]
pub fn dismissed(check: Option<RecoveryCheck>, now_ms: u64) -> RecoveryCheck {
    RecoveryCheck {
        due_ms: Some(now_ms.saturating_add(AFTER_DISMISS_MS)),
        done_ms: check.and_then(|c| c.done_ms),
    }
}

/// A try that passed: the banner goes for good (until the next Encrypt or Rotate).
#[must_use]
pub fn passed(check: Option<RecoveryCheck>, now_ms: u64) -> RecoveryCheck {
    RecoveryCheck {
        due_ms: check.and_then(|c| c.due_ms),
        done_ms: Some(now_ms),
    }
}

/// What a try found. Says nothing more about a wrong one (a key of the wrong shape, a passphrase that doesn't unwrap,
/// a library with no passphrase): one answer for all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tried {
    Key,
    Passphrase,
    Wrong,
}

impl Tried {
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Tried::Key => RIGHT_KEY,
            Tried::Passphrase => RIGHT_PASSPHRASE,
            Tried::Wrong => WRONG,
        }
    }
}

/// The typed text tried against the library at `data_dir`: as a recovery key (it opens `key-check`), else as its
/// passphrase (Argon2: run it off the UI thread). Reads only; the text goes when this returns.
#[must_use]
#[allow(clippy::needless_pass_by_value)] // owned on purpose: the typed text is zeroized as this returns
pub fn try_text(data_dir: &Path, text: Zeroizing<String>) -> Tried {
    if let Ok(key) = Key::parse(&text)
        && passphrase::opens(data_dir, Some(&key))
    {
        return Tried::Key;
    }
    if passphrase::unlock(data_dir, &text).is_ok() {
        Tried::Passphrase
    } else {
        Tried::Wrong
    }
}

pub enum RecoveryEvent {
    /// **Close**, Esc or a click outside.
    Close,
    /// A try passed: the app notes it in `prefs.json`.
    Passed,
}

/// The dialog: one masked field, **Try**, the result line and **Close**.
pub struct RecoveryDialog {
    data_dir: PathBuf,
    pub field: Entity<InputState>,
    field_watch: Subscription,
    pub trying: bool,
    pub tried: Option<Tried>,
    /// What had the keyboard before it opened.
    pub back: Option<FocusHandle>,
}

impl EventEmitter<RecoveryEvent> for RecoveryDialog {}

fn new_field(window: &mut Window, cx: &mut Context<RecoveryDialog>) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(PLACEHOLDER));
    let watch = cx.subscribe_in(&input, window, |d, _, e: &InputEvent, window, cx| match e {
        InputEvent::PressEnter { .. } => d.try_it(window, cx),
        InputEvent::Change => cx.notify(),
        _ => {}
    });
    (input, watch)
}

impl RecoveryDialog {
    pub fn new(data_dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let back = window.focused(cx);
        let (field, field_watch) = new_field(window, cx);
        RecoveryDialog {
            data_dir,
            field,
            field_watch,
            trying: false,
            tried: None,
            back,
        }
    }

    /// **Try**, or Enter in the field: the text taken into a `Zeroizing` buffer, the field made anew (no text or undo
    /// history keeps it), then tried off the UI thread.
    pub fn try_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.trying {
            return;
        }
        let typed = Zeroizing::new(self.field.read(cx).value().to_string());
        if typed.trim().is_empty() {
            return;
        }
        let (field, watch) = new_field(window, cx);
        field.update(cx, |s, cx| s.focus(window, cx));
        self.field = field;
        self.field_watch = watch;
        self.trying = true;
        self.tried = None;
        let data = self.data_dir.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let tried = cx.background_spawn(async move { try_text(&data, typed) }).await;
            let _ = this.update(cx, |d, cx| {
                d.trying = false;
                d.tried = Some(tried);
                if tried != Tried::Wrong {
                    cx.emit(RecoveryEvent::Passed);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for RecoveryDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let typed = !self.field.read(cx).value().is_empty();
        let field = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().flex_1().child(
                    Input::new(&self.field)
                        .id("recovery-try-field")
                        .aria_label(PLACEHOLDER)
                        .mask_toggle(),
                ),
            )
            .child(
                chrome::button("recovery-try-go", crate::qa::Kind::Button)
                    .label("Try")
                    .primary()
                    .loading(self.trying)
                    .disabled(!typed)
                    .on_click(cx.listener(|d, _, window, cx| d.try_it(window, cx))),
            );
        // its id says which way it went, for the walks and a screen reader's tree alike. The words keep the text
        // colour (the status colours are under 4.5:1 for text on a light popover); the icon carries the colour
        let result = self.tried.map(|t| {
            let (id, icon, colour) = if t == Tried::Wrong {
                ("recovery-try-wrong", IconName::CircleAlert, theme.danger)
            } else {
                ("recovery-try-right", IconName::CircleCheck, theme.success)
            };
            div()
                .id(id)
                .test_support()
                .flex()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).small().text_color(colour))
                .child(t.words().test_text(t.words()))
        });
        let close = chrome::button("recovery-try-close", crate::qa::Kind::Button)
            .label("Close")
            .outline()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(RecoveryEvent::Close)));
        div()
            .id("recovery-try-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(RecoveryEvent::Close);
                }),
            )
            .bg(crate::tour_view::scrim_colour(theme.overlay))
            .flex()
            .items_center()
            .justify_center()
            .p(rems(2.))
            .child(
                div()
                    .id("recovery-try-dialog")
                    .test_support()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(|_, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            cx.emit(RecoveryEvent::Close);
                        }
                    }))
                    .w(rems(30.))
                    .max_w_full()
                    .max_h_full()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .map(|d| chrome::dialog_card(d, cx))
                    .child(chrome::section_title(TITLE))
                    .child(meta(HELP, cx))
                    .child(field)
                    .children(result)
                    .child(div().flex().justify_end().child(close)),
            )
    }
}

/// The Galleries banner while the check is due: the sentence (naming the passphrase only for a library that has one),
/// **Try the recovery key…** and **Dismiss**.
pub fn banner(passphrase: bool, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let words = if passphrase { BANNER } else { BANNER_NO_PASSPHRASE };
    let theme = cx.theme();
    div()
        .id("recovery-banner")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .bg(theme.muted)
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::from(IconName::Info).text_color(theme.muted_foreground))
        .child(div().flex_1().child(chrome::text(words)))
        .child(
            chrome::button("recovery-banner-try", crate::qa::Kind::Button)
                .label(TRY_LABEL)
                .outline()
                .small()
                .on_click(cx.listener(|app, _, window, cx| app.open_recovery_check(window, cx))),
        )
        .child(
            chrome::button("recovery-banner-dismiss", crate::qa::Kind::Button)
                .label("Dismiss")
                .ghost()
                .small()
                .on_click(cx.listener(|app, _, _, cx| app.dismiss_recovery_check(cx))),
        )
        .test_support()
        .into_any_element()
}
