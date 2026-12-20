//! Settings' Search by look section: the switch, the model download for plain-words search, and the indexer's
//! progress with Pause. Nothing here runs by itself: the indexer only while the switch is on, the download only on
//! its button.

use crate::app::MezzotintApp;
use crate::chrome::{boxed_list, list_row, meta, section_title_help};
use crate::looks_view::thousands;
use crate::showme::anchor;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    TestSupportExt as _, div, rems,
};
use mezzotint_core::looks::model::download_bytes;
use std::sync::atomic::Ordering;

/// "Download the model (305 MB)", from the pinned sizes.
#[must_use]
pub fn download_label() -> String {
    format!("Download the model ({} MB)", download_bytes().div_ceil(1_000_000))
}

fn row(label: &'static str, control: impl IntoElement, cx: &Context<MezzotintApp>) -> AnyElement {
    list_row(SharedString::from(format!("row-{label}")), cx)
        .child(label.test_text(label))
        .child(control)
        .into_any_element()
}

fn words_row(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let Some(h) = &app.looks else {
        return div().into_any_element();
    };
    let said = |id: &'static str, text: &'static str| div().id(id).test_support().child(text.test_text(text));
    let control = if let Some((fetch, _)) = &h.fetch {
        let (done, total) = (
            fetch.done.load(Ordering::SeqCst),
            fetch.total.load(Ordering::SeqCst).max(1),
        );
        #[allow(clippy::cast_precision_loss)] // a percentage
        let pct = done as f32 * 100. / total as f32;
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().w(rems(8.)).child(
                    Progress::new("looks-download-progress")
                        .value(pct)
                        .accessibility_label("Downloading the model"),
                ),
            )
            .child(
                Button::new("looks-download-stop")
                    .label("Stop")
                    .outline()
                    .on_click(cx.listener(|app, _, _, cx| app.stop_model_download(cx))),
            )
            .into_any_element()
    } else if h.ready && h.shared.model_problem.lock().is_ok_and(|p| p.is_none()) {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(said("looks-ready", "Ready"))
            .child(
                crate::chrome::button("looks-remove-model", crate::qa::Kind::Button)
                    .label("Remove the model")
                    .outline()
                    .on_click(cx.listener(|app, _, _, cx| app.remove_look_model(cx))),
            )
            .into_any_element()
    } else {
        Button::new("looks-download")
            .label(download_label())
            .outline()
            .disabled(app.downloads.is_none())
            .on_click(cx.listener(|app, _, _, cx| app.download_model(cx)))
            .into_any_element()
    };
    let problem = h
        .problem
        .clone()
        .or_else(|| h.shared.model_problem.lock().ok().and_then(|p| p.clone()));
    div()
        .flex()
        .flex_col()
        .child(row("Plain-words search", control, cx))
        .when_some(problem, |d, p| {
            d.child(
                div().id("looks-problem").px_4().pb_2().test_support().child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(p.clone().test_text(p)),
                ),
            )
        })
        .into_any_element()
}

fn progress_row(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let Some(h) = &app.looks else {
        return div().into_any_element();
    };
    let s = &h.shared;
    let (done, all) = (s.done(), s.all.load(Ordering::SeqCst));
    let problem = s.problem.lock().ok().and_then(|p| p.clone());
    let text = match &problem {
        Some(p) => p.clone(),
        None if s.left() == 0 => "Every picture looked at".into(),
        None => format!("{} of {}", thousands(done), thousands(all)),
    };
    let running = problem.is_none() && s.left() > 0;
    let control = div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().id("looks-count").test_support().child(meta(text, cx)))
        .when(running, |d| {
            d.child(
                Button::new("looks-pause")
                    .label(if h.user_paused { "Resume" } else { "Pause" })
                    .outline()
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_looks_pause(cx))),
            )
        });
    row("Looking at pictures", control, cx)
}

/// The section, last on the screen.
pub fn section(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let on = app.prefs.looks;
    let switch = anchor(
        "looks-on",
        Switch::new("looks-on-toggle")
            .checked(on)
            .accessibility_label("Search by look")
            .on_click(cx.listener(|app, on: &bool, _, cx| app.set_looks(*on, cx))),
    );
    let mut rows = vec![row("Search by look", switch, cx)];
    if on {
        rows.push(words_row(app, cx));
        rows.push(progress_row(app, cx));
    }
    anchor(
        "search-by-look",
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_title_help("Search by look", "search-by-look"))
            .child(boxed_list(None, rows, cx))
            .child(meta(
                "Finds pictures by their colours and by pictures like them, on this computer only. Plain-words \
                 search needs a model, downloaded once when you ask.",
                cx,
            )),
    )
    .into_any_element()
}
