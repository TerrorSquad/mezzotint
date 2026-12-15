//! **Report this site…** (M48, ADR 0042): the preview a failed download's row opens over Downloads. It shows exactly
//! what the new GitHub issue is filled in with (`report::Fields`): the version (`about::details`), the failure's
//! words and the download's log through `log::report`, every address and the site's name a placeholder. **Open on
//! GitHub** hands it to `report::open`; nothing is sent until the owner submits the form there. Built off the UI
//! thread; closed by Cancel, Esc, a press outside, the cover (and so the panic key), a lock and a close.

use crate::chrome;
use crate::downloads::failure_words;
use crate::report::Fields;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    Window, div, rems,
};
use mezzotint_core::download::job::Failure;
use mezzotint_core::download::log;
use mezzotint_core::packaging::Install;

pub const TITLE: &str = "Report this site";
pub const INTRO: &str = "This opens a new issue on GitHub, filled in with what's below. Nothing is sent until you \
                         submit it there, and you can change anything first. Every address and the site's name are \
                         replaced by placeholders.";
pub const HINT: &str = "If you know which gallery software the site runs, add its name: that's what gets fixed.";
pub const OPEN: &str = "Open on GitHub";
/// The cause of a failure with no words of its own (`Failure::Other`): the engine's message may carry the address.
pub const FAILED: &str = "The download failed";
/// The steps when the log won't read.
pub const NO_LOG: &str = "The log couldn't be read.";

/// The issue's fields for a download that failed for `failure`, from its log's rows (`None`: it won't read). Pure,
/// and run off the UI thread: `log::report` reads every row.
#[must_use]
pub fn fields(install: &Install, failure: Option<Failure>, rows: Option<&[log::Row]>) -> Fields {
    let cause = failure.and_then(failure_words).unwrap_or(FAILED).to_string();
    // About's first line is "Mezzotint <version>"; the field is already called Mezzotint version
    let details = crate::about::details(install);
    let version = details
        .strip_prefix("Mezzotint ")
        .unwrap_or(&details)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    Fields {
        title: format!("A site stopped working: {cause}"),
        version,
        cause,
        steps: rows.map_or_else(|| NO_LOG.to_string(), log::report),
    }
}

/// What the preview shows: every field as it will be filled in, the steps cut as the address cuts them.
#[must_use]
pub fn preview(f: &Fields) -> String {
    let f = f.fitted();
    format!(
        "Title: {}\nMezzotint version: {}\nWhat the download said: {}\n\n{}",
        f.title, f.version, f.cause, f.steps
    )
}

/// What the dialog asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportEvent {
    /// **Open on GitHub**.
    Open,
    /// Cancel, Esc or a press outside.
    Close,
}

/// The dialog: its focus, and the fields once built.
pub struct ReportSiteView {
    pub focus: FocusHandle,
    fields: Option<Fields>,
}

impl EventEmitter<ReportEvent> for ReportSiteView {}

impl ReportSiteView {
    #[must_use]
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            fields: None,
        }
    }

    /// The fields, once built.
    #[must_use]
    pub fn fields(&self) -> Option<&Fields> {
        self.fields.as_ref()
    }

    /// The built fields arrive.
    pub fn set_fields(&mut self, fields: Fields, cx: &mut Context<Self>) {
        self.fields = Some(fields);
        cx.notify();
    }
}

impl Render for ReportSiteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let shown: SharedString = self.fields.as_ref().map_or_else(|| "…".into(), |f| preview(f).into());
        div()
            .id("report-site-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(ReportEvent::Close);
                }),
            )
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .child(
                div()
                    .id("report-site")
                    .track_focus(&self.focus)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(|_, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            cx.emit(ReportEvent::Close);
                        }
                    }))
                    .w(rems(40.))
                    .max_w_full()
                    .max_h_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .border_1()
                    .border_color(theme.border)
                    .map(|d| chrome::dialog_card(d, cx))
                    .child(chrome::section_title(TITLE))
                    .child(chrome::text(INTRO))
                    .child(
                        div()
                            .id("report-preview")
                            .flex_shrink(1.)
                            .min_h(rems(6.))
                            .max_h(rems(18.))
                            .overflow_y_scroll()
                            .px_3()
                            .py_2()
                            .rounded(theme.radius)
                            .bg(theme.muted)
                            .text_size(rems(0.8125))
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.muted_foreground)
                            .child(chrome::text(shown)),
                    )
                    .child(chrome::meta(HINT, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .child(
                                chrome::button("report-cancel", crate::qa::Kind::Button)
                                    .label("Cancel")
                                    .outline()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ReportEvent::Close))),
                            )
                            .child(
                                chrome::button("report-open", crate::qa::Kind::Button)
                                    .label(OPEN)
                                    .primary()
                                    .disabled(self.fields.is_none())
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ReportEvent::Open))),
                            ),
                    )
                    .test_support(),
            )
    }
}
