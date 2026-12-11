//! Upscale (ADR 0033): the viewer's and the picture grid's **Upscale…**, a small dialog (twice or four times as big,
//! the copy's size, about how long), then the run under a banner with **Stop**; the copy is added after the original
//! as one `Edit::AddPictures`, undone like any. Settings' upscale model row. The model is fetched only on that row's
//! button; nothing runs under the cover, while locked or converting, and a run stopped writes nothing.

use crate::app::MezzotintApp;
use crate::chrome::{boxed_list, list_row, meta, section_title_help};
use gpui_kit::RenderImage;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, SharedString, Styled as _, Task, TestSupportExt as _, WeakEntity, Window, div,
    rems,
};
use mezzotint_core::download::queue::ModelFetch;
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::edits::{Edit, PictureBytes};
use mezzotint_core::looks::model::ModelState;
use mezzotint_core::looks::upscale::{self, Upscaler};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// A picture to work on. The viewer hands over its full-size decode when it holds one upright, whole and unhidden,
/// so the picture isn't decoded twice.
#[derive(Clone)]
pub struct PictureAsk {
    pub gallery: String,
    pub file: String,
    pub image: Option<Arc<RenderImage>>,
}

/// The picture's pixels: the viewer's BGRA frame read across, else the file decoded upright.
pub(crate) fn pixels(ask: &PictureAsk, lib: &mezzotint_core::library::OpenLibrary) -> Result<image::RgbaImage, String> {
    if let Some(image) = &ask.image {
        let (w, h) = crate::viewer::image_size(image);
        let mut bytes = image.as_bytes(0).ok_or("The picture isn't loaded")?.to_vec();
        for p in bytes.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        return image::RgbaImage::from_raw(w, h, bytes).ok_or_else(|| "The picture isn't loaded".into());
    }
    let bytes = lib.picture_bytes(&ask.gallery, &ask.file).map_err(|e| e.to_string())?;
    Ok(mezzotint_core::thumbs::decode_oriented(bytes)
        .map_err(|e| e.to_string())?
        .into_rgba8())
}

/// Upscale asked for (`viewer.upscale`, `pictures.upscale`): the picture, with the viewer's decode when it has one.
#[derive(Clone)]
pub struct UpscaleAsk(pub PictureAsk);

pub const NO_MODEL: &str = "Upscale needs the upscale model: download it in Settings › Search by look";
/// Upscale and a slideshow don't run together: a show is heavy work's pause (the look indexer waits for it too).
pub const NOT_IN_SHOW: &str = "Stop the slideshow to upscale";
pub const STOPPED_FOR_SHOW: &str = "Upscale stopped for the slideshow";
/// The banner's and the download's redraws.
const POLL: Duration = Duration::from_millis(250);

/// The dialog's picture, decoded upright, and the factor picked.
pub struct Asked {
    pub gallery: String,
    pub file: String,
    pub image: Arc<image::RgbaImage>,
    pub factor: u32,
}

/// An upscale under way: the banner reads its tiles; **Stop**, the cover, a lock or a close set `stop` and drop the
/// task, so nothing is written.
pub struct Run {
    pub stop: Arc<AtomicBool>,
    pub done: Arc<AtomicUsize>,
    pub total: usize,
    _task: Task<()>,
}

/// Everything Upscale holds, in the app's one field.
#[derive(Default)]
pub struct State {
    /// The picture being decoded for the dialog.
    opening: Option<Task<()>>,
    pub asked: Option<Asked>,
    focus: Option<FocusHandle>,
    /// What had the keyboard before the dialog, which has it again after.
    back: Option<FocusHandle>,
    pub run: Option<Run>,
    /// The model's download, while it runs, and why the last one failed.
    fetch: Option<(Arc<ModelFetch>, Stop)>,
    pub problem: Option<String>,
}

impl State {
    /// The dialog and any run go, the run stopped before its next tile (the cover, a lock, a close, a narrowing).
    pub fn drop_work(&mut self) {
        if let Some(run) = self.run.take() {
            run.stop.store(true, Ordering::SeqCst);
        }
        self.opening = None;
        self.asked = None;
        self.back = None;
    }

    /// `drop_work`, and the model's download stops (a lock or a close: its `.part` goes).
    pub fn retire(&mut self) {
        self.drop_work();
        if let Some((_, stop)) = self.fetch.take() {
            stop.stop(StopWhy::Stop);
        }
    }

    /// The dialog is open.
    #[must_use]
    pub fn dialog_open(&self) -> bool {
        self.asked.is_some()
    }
}

/// "about 40 s", "about 3 min".
#[must_use]
pub fn about(secs: u64) -> String {
    if secs < 90 {
        format!("about {} s", secs.max(1))
    } else {
        format!("about {} min", secs.div_ceil(60))
    }
}

/// What the dialog says the copy will be: its size and about how long it takes; none past the caps.
#[must_use]
pub fn outcome(w: u32, h: u32, factor: u32) -> Option<String> {
    upscale::fits(w, h, factor).then(|| {
        format!(
            "The copy: {} × {} pixels, {}",
            w * factor,
            h * factor,
            about(upscale::estimate_secs(w, h))
        )
    })
}

/// The run itself, off the UI thread: the model loaded, the picture upscaled, the copy encoded as the original's
/// kind. `Ok(None)` when stopped.
fn work(
    lib: &mezzotint_core::library::OpenLibrary,
    asked: &Asked,
    stop: &AtomicBool,
    done: &AtomicUsize,
) -> Result<Option<Vec<u8>>, String> {
    let up = Upscaler::load(&lib.paths().own_dir).map_err(|e| e.to_string())?;
    let Some(out) = up
        .upscale(&asked.image, asked.factor, stop, done)
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let bytes = mezzotint_core::looks::upscale::encode_like(&asked.file, &out)
        .map_err(|_| "The upscaled copy couldn't be saved".to_string())?;
    if bytes.len() > mezzotint_core::import::MAX_PICTURE_BYTES {
        return Err("The upscaled copy is too big to keep".into());
    }
    Ok((!stop.load(Ordering::SeqCst)).then_some(bytes))
}

impl MezzotintApp {
    /// The upscale model is in place.
    #[must_use]
    pub fn upscale_model_ready(&self) -> bool {
        self.library
            .as_ref()
            .is_some_and(|l| upscale::model_state(&l.paths().own_dir) == ModelState::Ready)
    }

    /// **Upscale…**: the picture decoded off the UI thread, then the dialog. Refused under the cover, while locked or
    /// converting (no library), while one runs, and without the model.
    pub fn ask_upscale(&mut self, UpscaleAsk(ask): UpscaleAsk, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden || self.upscale.run.is_some() || self.upscale.dialog_open() {
            return;
        }
        let Some(lib) = self.library.clone() else { return };
        if !self.upscale_model_ready() {
            return self.show_toast(NO_MODEL.into(), false, cx);
        }
        if self.slideshow_playing(cx) {
            return self.show_toast(NOT_IN_SHOW.into(), false, cx);
        }
        let focus = self.upscale.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        self.upscale.back = window.focused(cx);
        let task = cx.spawn_in(window, async move |this: WeakEntity<Self>, cx| {
            let got = {
                let ask = ask.clone();
                cx.background_spawn(async move { pixels(&ask, &lib) }).await
            };
            let _ = this.update_in(cx, |app, window, cx| {
                app.upscale.opening = None;
                if app.hidden || app.library.is_none() {
                    return;
                }
                match got {
                    Ok(image) => {
                        let (w, h) = image.dimensions();
                        app.upscale.asked = Some(Asked {
                            gallery: ask.gallery,
                            file: ask.file,
                            image: Arc::new(image),
                            factor: if upscale::fits(w, h, 4) && w.max(h) <= 256 {
                                4
                            } else {
                                2
                            },
                        });
                        focus.focus(window, cx);
                    }
                    Err(e) => app.show_toast(e, false, cx),
                }
                cx.notify();
            });
        });
        self.upscale.opening = Some(task);
    }

    /// The keyboard back where it was before the dialog.
    fn upscale_refocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(back) = self.upscale.back.take() {
            back.focus(window, cx);
        }
    }

    /// The dialog's choice.
    pub fn pick_upscale(&mut self, factor: u32, cx: &mut Context<Self>) {
        if let Some(a) = &mut self.upscale.asked
            && upscale::fits(a.image.width(), a.image.height(), factor)
        {
            a.factor = factor;
            cx.notify();
        }
    }

    /// Cancel, Esc or a click outside: nothing happens.
    pub fn cancel_upscale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.upscale.asked = None;
        self.upscale_refocus(window, cx);
        cx.notify();
    }

    /// **Upscale**: the run starts under its banner; the copy lands as one edit when it ends cleanly.
    pub fn start_upscale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let Some(asked) = self.upscale.asked.take() else { return };
        self.upscale_refocus(window, cx);
        let (w, h) = asked.image.dimensions();
        if self.hidden || !upscale::fits(w, h, asked.factor) {
            return;
        }
        let (cols, rows) = upscale::tiles(w, h);
        let (stop, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
        let (stopped, counted) = (stop.clone(), done.clone());
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (gallery, file) = (asked.gallery.clone(), asked.file.clone());
            let ran = cx.background_spawn(async move { work(&lib, &asked, &stopped, &counted) });
            // the banner's count moves while the tiles run
            let poll = this.clone();
            let ticks = cx.spawn(async move |cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(POLL).await;
                    if poll.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            });
            let got = ran.await;
            drop(ticks);
            let _ = this.update(cx, |app, cx| {
                app.upscale.run = None;
                cx.notify();
                if app.hidden || app.library.is_none() {
                    return;
                }
                match got {
                    Ok(Some(bytes)) => app.apply_edit(
                        Edit::AddPictures {
                            gallery,
                            pictures: vec![PictureBytes::new(bytes)],
                            after: Some(file),
                        },
                        cx,
                    ),
                    Ok(None) => {}
                    Err(e) => app.show_toast(e, false, cx),
                }
            });
        });
        self.upscale.run = Some(Run {
            stop,
            done,
            total: (cols * rows) as usize,
            _task: task,
        });
        cx.notify();
    }

    /// A slideshow plays in the viewer.
    fn slideshow_playing(&self, cx: &gpui_kit::App) -> bool {
        self.viewer.as_ref().is_some_and(|v| v.read(cx).playing)
    }

    /// A slideshow started: a running upscale stops (nothing written) and says so; an open dialog closes.
    pub fn upscale_yields_to_show(&mut self, cx: &mut Context<Self>) {
        if !self.slideshow_playing(cx) || (self.upscale.run.is_none() && !self.upscale.dialog_open()) {
            return;
        }
        let ran = self.upscale.run.is_some();
        self.upscale.drop_work();
        if ran {
            self.show_toast(STOPPED_FOR_SHOW.into(), false, cx);
        }
        cx.notify();
    }

    /// The banner's **Stop**: the run ends before its next tile and nothing is written.
    pub fn stop_upscale(&mut self, cx: &mut Context<Self>) {
        self.upscale.drop_work();
        cx.notify();
    }

    /// Settings' Download button: the one pinned zip, through the engine.
    pub fn download_upscale_model(&mut self, cx: &mut Context<Self>) {
        let (Some(lib), Some(dl)) = (self.library.as_ref(), self.downloads.clone()) else {
            return;
        };
        if self.upscale.fetch.is_some() {
            return;
        }
        let (fetch, stop) = (Arc::new(ModelFetch::default()), Stop::new());
        dl.fetch_model(
            lib.paths().own_dir.join(upscale::DIR),
            upscale::FILES,
            fetch.clone(),
            stop.clone(),
        );
        self.upscale.problem = None;
        self.upscale.fetch = Some((fetch.clone(), stop));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(POLL).await;
                let more = this.update(cx, |app, cx| {
                    let Some((f, _)) = &app.upscale.fetch else { return false };
                    if !Arc::ptr_eq(f, &fetch) {
                        return false;
                    }
                    let result = fetch.result.lock().ok().and_then(|r| r.clone());
                    if let Some(r) = &result {
                        app.upscale.fetch = None;
                        app.upscale.problem = r.clone().err();
                    }
                    cx.notify();
                    result.is_none()
                });
                if !matches!(more, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Stop, while the model downloads: its `.part` goes.
    pub fn stop_upscale_model(&mut self, cx: &mut Context<Self>) {
        if let Some((_, stop)) = self.upscale.fetch.take() {
            stop.stop(StopWhy::Stop);
        }
        cx.notify();
    }
}

/// The dialog over the window while it is open.
pub fn dialog(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let a = app.upscale.asked.as_ref()?;
    let focus = app.upscale.focus.clone()?;
    let theme = cx.theme().clone();
    let (w, h) = a.image.dimensions();
    let said = outcome(w, h, a.factor);
    let choice = |id: &'static str, label: &'static str, factor: u32, cx: &mut Context<MezzotintApp>| {
        crate::chrome::button(id, crate::qa::Kind::Toggle)
            .label(label)
            .outline()
            .selected(a.factor == factor)
            .disabled(!upscale::fits(w, h, factor))
            .on_click(cx.listener(move |app, _, _, cx| app.pick_upscale(factor, cx)))
    };
    Some(
        div()
            .id("upscale-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| {
                    cx.stop_propagation();
                    app.cancel_upscale(window, cx);
                }),
            )
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .child(
                div()
                    .id("upscale-dialog")
                    .track_focus(&focus)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| {
                        match e.keystroke.key.as_str() {
                            "escape" => app.cancel_upscale(window, cx),
                            "enter" => app.start_upscale(window, cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .w(rems(28.))
                    .max_w_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .shadow_lg()
                    .child(crate::chrome::section_title("Upscale picture"))
                    .child(crate::chrome::text(format!("Now {w} × {h} pixels.")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(choice("upscale-x2", "Twice as big", 2, cx))
                            .child(choice("upscale-x4", "Four times as big", 4, cx)),
                    )
                    .child(div().id("upscale-outcome").test_support().child(crate::chrome::text(
                        said.clone().unwrap_or_else(|| upscale::TOO_BIG.into()),
                    )))
                    .child(meta(
                        "The copy is added after the original, which stays as it is. Its detail is the model's guess.",
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                crate::chrome::button("upscale-cancel", crate::qa::Kind::Button)
                                    .label("Cancel")
                                    .outline()
                                    .on_click(cx.listener(|app, _, window, cx| app.cancel_upscale(window, cx))),
                            )
                            .child(
                                crate::chrome::button("upscale-confirm", crate::qa::Kind::Button)
                                    .label("Upscale")
                                    .primary()
                                    .disabled(said.is_none())
                                    .on_click(cx.listener(|app, _, window, cx| app.start_upscale(window, cx))),
                            ),
                    )
                    .test_support(),
            )
            .into_any_element(),
    )
}

/// A run's progress: the words, the bar and **Stop**, in a row.
fn progress_row(run: &Run) -> gpui_kit::Stateful<gpui_kit::Div> {
    let done = run.done.load(Ordering::SeqCst).min(run.total);
    #[allow(clippy::cast_precision_loss)] // a percentage
    let pct = done as f32 * 100. / run.total.max(1) as f32;
    div()
        .id("upscale-running")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .child(div().flex_1().child(crate::chrome::text("Upscaling a picture…")))
        .child(
            div().w(rems(8.)).child(
                Progress::new("upscale-progress")
                    .value(pct)
                    .accessibility_label("Upscaling a picture"),
            ),
        )
}

fn stop_button(cx: &mut Context<MezzotintApp>) -> Button {
    crate::chrome::button("upscale-stop", crate::qa::Kind::Button)
        .label("Stop")
        .small()
        .on_click(cx.listener(|app, _, _, cx| app.stop_upscale(cx)))
}

/// The banner over a screen while an upscale runs (not over the viewer, which draws `viewer_pill`). Under the cover
/// the window draws none of it.
pub fn banner(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let run = app.upscale.run.as_ref()?;
    if app.viewer_shown() {
        return None;
    }
    let theme = cx.theme().clone();
    Some(
        progress_row(run)
            .px_3()
            .py_2()
            .bg(theme.muted)
            .border_b_1()
            .border_color(theme.border)
            .child(stop_button(cx).outline())
            .test_support()
            .into_any_element(),
    )
}

/// The same row over the viewer, in its always-dark chrome, under its top bar. It stays while the run lasts, whatever
/// the bars do (Fade hides them when idle): the run is live work with a Stop, and it doesn't move, so
/// `reduce_motion()` has nothing to hold back.
pub fn viewer_pill(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let run = app.upscale.run.as_ref()?;
    if !app.viewer_shown() {
        return None;
    }
    let row = progress_row(run)
        .occlude()
        .px_3()
        .py_1()
        .rounded(rems(0.5))
        .bg(crate::look::PANEL)
        .text_color(crate::look::CHROME_FG)
        .text_sm()
        .child(crate::viewer::on_dark(stop_button(cx), cx))
        .test_support();
    Some(
        div()
            .absolute()
            .top(rems(3.5))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(row)
            .into_any_element(),
    )
}

/// "Download the upscale model (5 MB)", from the pinned size.
#[must_use]
pub fn download_label() -> String {
    let bytes: u64 = upscale::FILES.iter().map(|f| f.bytes).sum();
    format!("Download the upscale model ({} MB)", bytes.div_ceil(1_000_000))
}

/// Settings' Upscale section, under Search by look.
pub fn section(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let control = if let Some((fetch, _)) = &app.upscale.fetch {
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
                    Progress::new("upscale-download-progress")
                        .value(pct)
                        .accessibility_label("Downloading the upscale model"),
                ),
            )
            .child(
                Button::new("upscale-download-stop")
                    .label("Stop")
                    .outline()
                    .on_click(cx.listener(|app, _, _, cx| app.stop_upscale_model(cx))),
            )
            .into_any_element()
    } else if app.upscale_model_ready() {
        div()
            .id("upscale-ready")
            .test_support()
            .child("Ready".test_text("Ready"))
            .into_any_element()
    } else {
        Button::new("upscale-download")
            .label(download_label())
            .outline()
            .disabled(app.downloads.is_none())
            .on_click(cx.listener(|app, _, _, cx| app.download_upscale_model(cx)))
            .into_any_element()
    };
    let row = list_row(SharedString::from("row-Upscale model"), cx)
        .child("Upscale model".test_text("Upscale model"))
        .child(control)
        .into_any_element();
    crate::showme::anchor(
        "upscale",
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_title_help("Upscale", "search-by-look"))
            .child(boxed_list(None, vec![row], cx))
            .when_some(app.upscale.problem.clone(), |d, p| {
                d.child(
                    div()
                        .id("upscale-problem")
                        .test_support()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(p.clone().test_text(p)),
                )
            })
            .child(meta(
                "Makes pictures bigger on this computer only, for Upscale… in a picture's menu. The model is \
                 Real-ESRGAN General x4v3 as Qualcomm AI Hub publishes it, under the BSD 3-Clause licence.",
                cx,
            )),
    )
    .into_any_element()
}
