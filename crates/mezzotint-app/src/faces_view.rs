//! Blur faces while browsing (ADR 0038), the window's side: **Blur faces in this gallery** and **Stop blurring
//! faces**, the viewer's **Add a blur** and **Remove this blur**, the pass that looks through a blurred gallery, the
//! banner that counts it, and Settings' Blur faces section (the models' download and the style). The drawing itself
//! is `face_blur.rs`; what is stored, `mezzotint_core::looks::face_blur`.

use crate::app::{MezzotintApp, Screen};
use crate::chrome::{boxed_list, list_row, meta, section_title_help};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::progress::Progress;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Task, TestSupportExt as _, WeakEntity, div, rems,
};
use mezzotint_core::download::queue::ModelFetch;
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::face_blur::PassProgress;
use mezzotint_core::looks::faces::{self, FaceBox, Finder, Outliner, Style};
use mezzotint_core::looks::model::ModelState;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A gallery's face blur asked for (`gallery.blur_faces`, `gallery.unblur_faces`), from a gallery or Galleries.
#[derive(Clone, Debug)]
pub struct FaceBlurAsk {
    pub gallery: String,
    pub on: bool,
}

pub const NO_MODEL: &str = "Blur faces needs the face models: download them in Settings › Privacy";
const POLL: Duration = Duration::from_secs(1);
/// How often a blurred gallery is checked for pictures that arrived (a download, an import) while nothing runs.
const RECHECK: Duration = Duration::from_secs(60);

/// The pass running now, or waiting to check again: one at a time, dropped under the cover, at a lock and a close.
pub struct FacePass {
    /// The gallery being looked through (None: none needs it now, a check waits).
    pub gallery: Option<String>,
    /// None needs it now and the check waits: a gallery turned on meanwhile starts a pass at once.
    waiting: bool,
    pub progress: Arc<PassProgress>,
    stop: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for FacePass {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// "Looking for faces… 120 of 800".
#[must_use]
pub fn looking(done: usize, total: usize) -> String {
    format!("Looking for faces… {done} of {total}")
}

/// The threads a pass looks with: half the computer's, 1 to 4.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4))
}

/// The first blurred gallery with pictures not looked at yet.
fn next_gallery(lib: &OpenLibrary) -> Option<String> {
    lib.face_blurred()
        .into_iter()
        .find(|g| lib.face_todo(g).is_ok_and(|t| !t.is_empty()))
}

/// A hand area: the outline found inside `rect` (fractions of the upright picture), else the box's oval.
#[allow(clippy::many_single_char_names)] // a box's x, y, w, h
fn hand_mask(lib: &OpenLibrary, gallery: &str, file: &str, rect: [f32; 4]) -> faces::Mask {
    let [x, y, w, h] = rect;
    let found = || -> Option<faces::Mask> {
        let outliner = Outliner::load(&lib.paths().own_dir).ok()?;
        let bytes = lib.picture_bytes(gallery, file).ok()?;
        let img = mezzotint_core::thumbs::decode_oriented(bytes).ok()?.into_rgba8();
        #[allow(clippy::cast_precision_loss)]
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        let b = FaceBox {
            x: x * iw,
            y: y * ih,
            w: w * iw,
            h: h * ih,
            score: 1.0,
        };
        outliner.outline(&img, &b).ok()
    };
    found().unwrap_or_else(|| faces::oval_mask(x, y, w, h))
}

impl MezzotintApp {
    /// The face models are in place.
    #[must_use]
    pub fn face_model_ready(&self) -> bool {
        self.library
            .as_ref()
            .is_some_and(|l| faces::model_state(&l.paths().own_dir) == ModelState::Ready)
    }

    /// A refusal where the person is: the toast (over the viewer too). Under the cover nothing shows.
    fn face_refused(&mut self, text: &str, cx: &mut Context<Self>) {
        self.show_toast(text.into(), false, cx);
    }

    /// **Blur faces in this gallery** (`on`) or **Stop blurring faces**: written off the UI thread, then what is on
    /// screen drawn again and the pass started. Turning on needs the models (it says where to get them and changes
    /// nothing); off forgets every face of the gallery. Refused under the cover and with no library open.
    pub fn set_face_blur(&mut self, ask: FaceBlurAsk, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone().filter(|_| !self.hidden) else {
            return;
        };
        if ask.on && !self.face_model_ready() {
            return self.face_refused(NO_MODEL, cx);
        }
        if !ask.on
            && self
                .face_pass
                .as_ref()
                .is_some_and(|p| p.gallery.as_ref() == Some(&ask.gallery))
        {
            self.stop_face_pass();
        }
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let FaceBlurAsk { gallery, on } = ask;
            let done = cx
                .background_spawn(async move { lib.set_face_blur(&gallery, on) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    app.show_toast(e.to_string(), false, cx);
                }
                app.faces_changed(cx);
                app.run_face_pass(cx);
            });
        })
        .detach();
    }

    /// **Add a blur**: `rect` (fractions of the upright picture) hidden by the outline found inside it, else its
    /// oval. A gallery not blurred yet is turned on with it (which needs the models to look at the rest).
    pub fn add_face_blur(&mut self, gallery: String, file: String, rect: [f32; 4], cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone().filter(|_| !self.hidden) else {
            return;
        };
        if !lib.face_blur_on(&gallery) && !self.face_model_ready() {
            return self.face_refused(NO_MODEL, cx);
        }
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx
                .background_spawn(async move {
                    if !lib.face_blur_on(&gallery) {
                        lib.set_face_blur(&gallery, true)?;
                    }
                    let mask = hand_mask(&lib, &gallery, &file, rect);
                    lib.add_face_area(&gallery, &file, &mask)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    app.show_toast(e.to_string(), false, cx);
                }
                app.faces_changed(cx);
                app.run_face_pass(cx);
            });
        })
        .detach();
    }

    /// **Remove this blur**: area `index` of the picture goes; a found one stays away when the gallery is looked
    /// through again.
    pub fn remove_face_blur(&mut self, gallery: String, file: String, index: usize, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone().filter(|_| !self.hidden) else {
            return;
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx
                .background_spawn(async move { lib.remove_face_area(&gallery, &file, index) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    app.show_toast(e.to_string(), false, cx);
                }
                app.faces_changed(cx);
            });
        })
        .detach();
    }

    /// What is on screen is drawn again under the faces as they are now (the grids reload what went stale).
    pub fn faces_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = &self.viewer {
            v.update(cx, crate::viewer::Viewer::faces_changed);
        }
        cx.refresh_windows();
    }

    /// Looks through the next blurred gallery with pictures not looked at, off the UI thread, then the next; with
    /// none, checks again in a minute (for pictures a download or an import brings). Nothing under the cover, with
    /// no library (locked, converting, closed) or without the models; one at a time.
    pub fn run_face_pass(&mut self, cx: &mut Context<Self>) {
        if self.face_pass.as_ref().is_some_and(|p| !p.waiting) || self.hidden || !self.face_model_ready() {
            return;
        }
        let Some(lib) = self.library.clone() else { return };
        let (stop, progress) = (Arc::new(AtomicBool::new(false)), Arc::new(PassProgress::default()));
        let (s, p) = (stop.clone(), progress.clone());
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let pick = lib.clone();
            let Some(gallery) = cx.background_spawn(async move { next_gallery(&pick) }).await else {
                // none needs it now: check again later, unless dropped (or started again) meanwhile
                let _ = this.update(cx, |app, _| {
                    if let Some(pass) = &mut app.face_pass {
                        pass.waiting = true;
                    }
                });
                cx.background_executor().timer(RECHECK).await;
                let _ = this.update(cx, |app, cx| {
                    app.face_pass = None;
                    app.run_face_pass(cx);
                });
                return;
            };
            let _ = this.update(cx, |app, cx| {
                if let Some(pass) = &mut app.face_pass {
                    pass.gallery = Some(gallery.clone());
                }
                cx.notify();
            });
            let run = cx.background_spawn(async move {
                let own = lib.paths().own_dir.clone();
                let models = (Finder::load(&own), Outliner::load(&own));
                let (Ok(f), Ok(o)) = models else { return false };
                lib.face_pass(&gallery, (&f, &o), threads(), &s, &p).is_ok() && !s.load(Ordering::SeqCst)
            });
            // the pictures looked at are drawn again as their answers land
            let poll = this.clone();
            let ticking = cx.spawn(async move |cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(POLL).await;
                    if poll.update(cx, MezzotintApp::faces_changed).is_err() {
                        return;
                    }
                }
            });
            let finished = run.await;
            drop(ticking);
            let _ = this.update(cx, |app, cx| {
                app.face_pass = None;
                app.faces_changed(cx);
                // a pass that failed (the models wouldn't load) waits for the next change, not a loop
                if finished {
                    app.run_face_pass(cx);
                }
            });
        });
        self.face_pass = Some(FacePass {
            gallery: None,
            waiting: false,
            progress,
            stop,
            _task: task,
        });
    }

    /// The pass stops between pictures (what it found so far is saved) and its check waits no more.
    pub fn stop_face_pass(&mut self) {
        self.face_pass = None;
    }

    /// Settings' Style: how faces are hidden, for the whole library, drawn again at once.
    pub fn set_face_style(&mut self, style: Style, cx: &mut Context<Self>) {
        if self.prefs.face_blur.style() != style {
            self.prefs.face_blur = crate::prefs::FaceBlurPrefs::of(style);
            crate::face_blur::set_style(style);
            self.save_prefs(cx);
            self.faces_changed(cx);
        }
    }

    /// Settings' Download button: the pinned files, through the engine.
    pub fn download_face_model(&mut self, cx: &mut Context<Self>) {
        let (Some(lib), Some(dl)) = (self.library.as_ref(), self.downloads.clone()) else {
            return;
        };
        if self.face_fetch.is_some() {
            return;
        }
        let (fetch, stop) = (Arc::new(ModelFetch::default()), Stop::new());
        dl.fetch_model(
            lib.paths().own_dir.join(faces::DIR),
            faces::FILES,
            fetch.clone(),
            stop.clone(),
        );
        self.face_problem = None;
        self.face_fetch = Some((fetch.clone(), stop));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(POLL).await;
                let more = this.update(cx, |app, cx| {
                    let Some((f, _)) = &app.face_fetch else { return false };
                    if !Arc::ptr_eq(f, &fetch) {
                        return false;
                    }
                    let result = fetch.result.lock().ok().and_then(|r| r.clone());
                    if let Some(r) = &result {
                        app.face_fetch = None;
                        app.face_problem = r.clone().err();
                        // a gallery turned on before is looked through now
                        app.run_face_pass(cx);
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

    /// Stop, while it downloads: its `.part` goes.
    pub fn stop_face_model(&mut self, cx: &mut Context<Self>) {
        if let Some((_, stop)) = self.face_fetch.take() {
            stop.stop(StopWhy::Stop);
        }
        cx.notify();
    }
}

/// "Download the face models (123 MB)", from the pinned sizes.
#[must_use]
pub fn download_label() -> String {
    format!(
        "Download the face models ({} MB)",
        faces::download_bytes().div_ceil(1_000_000)
    )
}

/// Over the gallery being looked through: how far the pass is. Counts only.
pub fn banner(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let pass = app.face_pass.as_ref()?;
    let gallery = pass.gallery.as_ref()?;
    if app.screen != Screen::Gallery(gallery.clone()) || app.viewer_shown() {
        return None;
    }
    let (done, total) = (
        pass.progress.done.load(Ordering::SeqCst),
        pass.progress.total.load(Ordering::SeqCst).max(1),
    );
    #[allow(clippy::cast_precision_loss)] // a percentage
    let pct = done.min(total) as f32 * 100. / total as f32;
    let theme = cx.theme().clone();
    let text = looking(done.min(total), total);
    Some(
        div()
            .id("faces-looking")
            .test_support()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .bg(theme.muted)
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_1().child(crate::chrome::text(text)))
            .child(
                div().w(rems(8.)).child(
                    Progress::new("faces-looking-progress")
                        .value(pct)
                        .accessibility_label("Looking for faces"),
                ),
            )
            .into_any_element(),
    )
}

/// Settings' Blur faces section, under Search by look: the models and the style.
pub fn section(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let control = if let Some((fetch, _)) = &app.face_fetch {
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
                    Progress::new("faces-download-progress")
                        .value(pct)
                        .accessibility_label("Downloading the face models"),
                ),
            )
            .child(
                Button::new("faces-download-stop")
                    .label("Stop")
                    .outline()
                    .on_click(cx.listener(|app, _, _, cx| app.stop_face_model(cx))),
            )
            .into_any_element()
    } else if app.face_model_ready() {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().id("faces-ready").test_support().child("Ready".test_text("Ready")))
            .child(
                crate::chrome::button("faces-remove-models", crate::qa::Kind::Button)
                    .label("Remove the models")
                    .outline()
                    .on_click(cx.listener(|app, _, _, cx| app.remove_face_models(cx))),
            )
            .into_any_element()
    } else {
        Button::new("faces-download")
            .label(download_label())
            .outline()
            .disabled(app.downloads.is_none())
            .on_click(cx.listener(|app, _, _, cx| app.download_face_model(cx)))
            .into_any_element()
    };
    let models = list_row(SharedString::from("row-Face models"), cx)
        .child("Face models".test_text("Face models"))
        .child(control)
        .into_any_element();
    let style = crate::settings::face_style_row(app, cx);
    crate::showme::anchor(
        "blur-faces",
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_title_help("Blur faces", "search-by-look"))
            .child(boxed_list(None, vec![models, style], cx))
            .when_some(app.face_problem.clone(), |d, p| {
                d.child(
                    div()
                        .id("faces-problem")
                        .test_support()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(p.clone().test_text(p)),
                )
            })
            .child(meta(
                "Finds faces on this computer and hides them while you browse, in each gallery you choose Blur faces \
                 in this gallery for. The pictures never change. The models and their licences are listed in About.",
                cx,
            )),
    )
    .into_any_element()
}
