//! Blur faces (ADR 0032): the viewer's and the picture grid's **Blur faces**, which adds a copy of a picture with
//! every face blurred (one `Edit::AddPictures`, undone like any), and Settings' face model row. The model is fetched
//! only on that row's button; the faces found live only for the call.

use crate::app::MezzotintApp;
use crate::chrome::{boxed_list, list_row, meta, section_title_help};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::progress::Progress;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderImage, SharedString, Styled as _, TestSupportExt as _, WeakEntity, div, rems,
};
use mezzotint_core::download::queue::ModelFetch;
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::edits::{Edit, PictureBytes};
use mezzotint_core::looks::faces::{self, Finder, Outliner};
use mezzotint_core::looks::model::ModelState;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Blur faces asked for (`viewer.blur_faces`, `pictures.blur_faces`). The viewer hands over its full-size decode when
/// it holds one upright and whole, so the picture isn't decoded twice.
#[derive(Clone)]
pub struct BlurAsk {
    pub gallery: String,
    pub file: String,
    pub image: Option<Arc<RenderImage>>,
}

pub const NO_MODEL: &str = "Blur faces needs the face model: download it in Settings › Search by look";
pub const NO_FACES: &str = "No faces found";
const POLL: Duration = Duration::from_secs(1);

/// What a blur came to, off the UI thread.
enum Blurred {
    Copy(Vec<u8>),
    NoFaces,
    Failed(String),
}

/// The picture's pixels: the viewer's BGRA frame read across, else the file decoded upright.
pub(crate) fn pixels(ask: &BlurAsk, lib: &mezzotint_core::library::OpenLibrary) -> Result<image::RgbaImage, String> {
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

fn blur(ask: &BlurAsk, lib: &mezzotint_core::library::OpenLibrary) -> Blurred {
    let run = || -> Result<Blurred, String> {
        let own = &lib.paths().own_dir;
        let (finder, outliner) = (
            Finder::load(own).map_err(|e| e.to_string())?,
            Outliner::load(own).map_err(|e| e.to_string())?,
        );
        let mut img = pixels(ask, lib)?;
        let found = finder.find(&img).map_err(|e| e.to_string())?;
        if found.is_empty() {
            return Ok(Blurred::NoFaces);
        }
        let masks = found
            .iter()
            .map(|b| outliner.outline(&img, b))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        faces::hide(&mut img, &masks, faces::Style::Blur);
        mezzotint_core::looks::upscale::encode_like(&ask.file, &img)
            .map(Blurred::Copy)
            .map_err(|_| "The blurred copy couldn't be saved".into())
    };
    run().unwrap_or_else(Blurred::Failed)
}

impl MezzotintApp {
    /// The face model is in place.
    #[must_use]
    pub fn face_model_ready(&self) -> bool {
        self.library
            .as_ref()
            .is_some_and(|l| faces::model_state(&l.paths().own_dir) == ModelState::Ready)
    }

    /// Blur faces: the faces found and blurred off the UI thread, then the copy added beside the original as one
    /// edit. Refused under the cover, while locked or converting (no library), and without the model; a lock, close
    /// or the cover drops one on its way.
    pub fn blur_faces(&mut self, ask: BlurAsk, cx: &mut Context<Self>) {
        if self.hidden {
            return;
        }
        let Some(lib) = self.library.clone() else { return };
        if !self.face_model_ready() {
            return self.show_toast(NO_MODEL.into(), false, cx);
        }
        self.blurring = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (gallery, file) = (ask.gallery.clone(), ask.file.clone());
            let done = cx.background_spawn(async move { blur(&ask, &lib) }).await;
            let _ = this.update(cx, |app, cx| {
                app.blurring = None;
                if app.hidden || app.library.is_none() {
                    return;
                }
                match done {
                    Blurred::Copy(bytes) => app.apply_edit(
                        Edit::AddPictures {
                            gallery,
                            pictures: vec![PictureBytes::new(bytes)],
                            after: Some(file),
                        },
                        cx,
                    ),
                    Blurred::NoFaces => app.show_toast(NO_FACES.into(), false, cx),
                    Blurred::Failed(e) => app.show_toast(e, false, cx),
                }
            });
        }));
    }

    /// Settings' Download button: the one pinned file, through the engine.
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

/// "Download the face model (1 MB)", from the pinned size.
#[must_use]
pub fn download_label() -> String {
    let bytes: u64 = faces::FILES.iter().map(|f| f.bytes).sum();
    format!("Download the face model ({} MB)", bytes.div_ceil(1_000_000))
}

/// Settings' Blur faces section, under Search by look.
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
                        .accessibility_label("Downloading the face model"),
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
            .id("faces-ready")
            .test_support()
            .child("Ready".test_text("Ready"))
            .into_any_element()
    } else {
        Button::new("faces-download")
            .label(download_label())
            .outline()
            .disabled(app.downloads.is_none())
            .on_click(cx.listener(|app, _, _, cx| app.download_face_model(cx)))
            .into_any_element()
    };
    let row = list_row(SharedString::from("row-Face model"), cx)
        .child("Face model".test_text("Face model"))
        .child(control)
        .into_any_element();
    crate::showme::anchor(
        "blur-faces",
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_title_help("Blur faces", "search-by-look"))
            .child(boxed_list(None, vec![row], cx))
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
                "Finds faces on this computer only, for Blur faces in a picture's menu. The model is YuNet from \
                 OpenCV, under the MIT licence.",
                cx,
            )),
    )
    .into_any_element()
}
