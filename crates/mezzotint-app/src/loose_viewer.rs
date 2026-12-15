//! The plain viewer (M48, ADR 0042): a picture opened from the file manager ("Open with"), shown on its own over
//! whatever the window shows, always dark (the `look.rs` viewer constants). It holds no library and writes nothing
//! anywhere: no seen marks, places, thumbnails or recent libraries. It lists the picture's folder through core's
//! `loose::folder` and reads each picture through `loose::read_picture`, both off the UI thread, and holds the picture
//! on screen and one each side. The file's name and its place in the folder show in the window only, never in the
//! title or a log. **Import this folder** hands the folder to the app, which opens Import with it; nothing is copied
//! until Import is pressed there. It has no motion, so `reduce_motion()` has nothing to ease.

use crate::actions::{LooseClose, LooseFirst, LooseImport, LooseLast, LooseNext, LoosePrev, LooseZoom};
use crate::look;
use crate::viewer::{decode_full, on_dark};
use crate::zoom::{Fit, View, fitted, pan};
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Bounds, Context, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement as _, Pixels, Point, Render,
    RenderImage, Role, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task,
    TestSupportExt as _, WeakEntity, Window, canvas, div, img, px,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a picture that won't read or decode shows in its place.
pub const CANT_SHOW: &str = "This picture can't be shown.";

/// What shows in place of **Import this folder** with no open, unlocked library (or while one converts).
pub const NO_LIBRARY: &str = "Open a library to import this folder.";

/// What the plain viewer asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LooseEvent {
    /// Esc or Close: it goes, nothing written.
    Close,
    /// **Import this folder**: the folder of the picture on screen.
    Import(PathBuf),
}

/// One picture read, or found unreadable.
struct Decoded {
    path: PathBuf,
    /// `None`: it wouldn't read or decode (its place says so, and the steps still work).
    picture: Option<Arc<RenderImage>>,
}

pub struct LooseViewer {
    /// The folder's pictures, in natural order: only the opened one until the listing lands.
    files: Vec<PathBuf>,
    index: usize,
    /// The listing has landed (the count shows only then).
    listed: bool,
    /// The previous, current and next pictures, read and decoded.
    decoded: [Option<Decoded>; 3],
    /// Pictures whose decode is under way, so a frame doesn't ask twice.
    asked: Vec<PathBuf>,
    fit: Fit,
    view: View,
    /// Dragged at Actual size: the view stays where the drag left it until the next step or switch.
    panned: bool,
    /// Bumped on every open: a listing or decode for an earlier open lands nowhere.
    generation: u64,
    listing: Option<Task<()>>,
    pub focus: FocusHandle,
    /// The stage's bounds as laid out last frame.
    area: Bounds<Pixels>,
    /// A press held on the stage: where it was last.
    held: Option<Point<Pixels>>,
    /// An open, unlocked library that isn't converting: **Import this folder** shows (the app sets it every frame).
    can_import: bool,
    /// Decodes let go, dropped from the atlas on the next frame.
    evicted: Vec<Arc<RenderImage>>,
}

impl EventEmitter<LooseEvent> for LooseViewer {}

fn dims(image: &RenderImage) -> (u32, u32) {
    let s = image.size(0);
    #[allow(clippy::cast_sign_loss)] // an image's sides are never negative
    (s.width.0 as u32, s.height.0 as u32)
}

fn size_of(b: Bounds<Pixels>) -> (f32, f32) {
    (b.size.width.as_f32(), b.size.height.as_f32())
}

impl LooseViewer {
    /// Shows `path`, listing its folder off the UI thread.
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut v = LooseViewer {
            files: Vec::new(),
            index: 0,
            listed: false,
            decoded: [None, None, None],
            asked: Vec::new(),
            fit: Fit::Fit,
            view: View::default(),
            panned: false,
            generation: 0,
            listing: None,
            focus: cx.focus_handle(),
            area: Bounds::default(),
            held: None,
            can_import: false,
            evicted: Vec::new(),
        };
        v.open(path, cx);
        v
    }

    /// Shows `path` in place of what was shown: its folder listed again, the earlier pictures let go.
    pub fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.files = vec![path.clone()];
        self.index = 0;
        self.listed = false;
        self.fit = Fit::Fit;
        self.panned = false;
        self.held = None;
        self.asked.clear();
        self.reslot();
        // a listing still going for the earlier picture is dropped with its task
        self.listing = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let listed = cx
                .background_spawn(async move { mezzotint_core::loose::folder(&path) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.generation != generation {
                    return;
                }
                v.listing = None;
                v.listed = true;
                // a folder that won't list leaves the one picture to show
                if let Ok((files, at)) = listed
                    && at < files.len()
                {
                    v.files = files;
                    v.index = at;
                    v.reslot();
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The paths of the previous, current and next pictures.
    fn around(&self) -> [Option<PathBuf>; 3] {
        let at = |i: Option<usize>| i.and_then(|i| self.files.get(i)).cloned();
        [
            at(self.index.checked_sub(1)),
            at(Some(self.index)),
            at(self.index.checked_add(1)),
        ]
    }

    /// The decodes kept in the slots they belong to now; those no longer beside the current picture go.
    fn reslot(&mut self) {
        let wanted = self.around();
        let mut old: Vec<Decoded> = self.decoded.iter_mut().filter_map(Option::take).collect();
        for (slot, want) in self.decoded.iter_mut().zip(&wanted) {
            if let Some(want) = want
                && let Some(i) = old.iter().position(|d| &d.path == want)
            {
                *slot = Some(old.swap_remove(i));
            }
        }
        self.evicted.extend(old.into_iter().filter_map(|d| d.picture));
        self.asked.retain(|p| wanted.iter().flatten().any(|w| w == p));
    }

    /// Reads and decodes slot `k`'s picture off the UI thread, unless it is held or under way.
    fn want(&mut self, k: usize, cx: &mut Context<Self>) {
        let Some(path) = self.around()[k].clone() else { return };
        if self.decoded[k].is_some() || self.asked.contains(&path) {
            return;
        }
        self.asked.push(path.clone());
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let read = path.clone();
            let picture = cx
                .background_spawn(async move {
                    let bytes = mezzotint_core::loose::read_picture(&read).ok()?;
                    decode_full(bytes, &|_| {}).ok()
                })
                .await;
            // a viewer closed meanwhile is gone: the decode is dropped unpainted
            let _ = this.update(cx, |v, cx| v.landed(generation, path, picture, cx));
        })
        .detach();
    }

    /// A decode landed: placed while its picture is still beside the current one, else let go unpainted.
    fn landed(&mut self, generation: u64, path: PathBuf, picture: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if generation != self.generation {
            return;
        }
        self.asked.retain(|p| p != &path);
        let wanted = self.around();
        if let Some(k) = wanted.iter().position(|w| w.as_ref() == Some(&path))
            && self.decoded[k].is_none()
        {
            self.decoded[k] = Some(Decoded { path, picture });
            cx.notify();
        }
    }

    fn go_to(&mut self, i: usize, cx: &mut Context<Self>) {
        if i == self.index || i >= self.files.len() {
            return;
        }
        self.index = i;
        self.panned = false;
        self.held = None;
        self.reslot();
        cx.notify();
    }

    /// ←: the previous picture in the folder; nothing at the first.
    pub fn prev(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.index.checked_sub(1) {
            self.go_to(i, cx);
        }
    }

    /// →: the next picture in the folder; nothing at the last.
    pub fn next(&mut self, cx: &mut Context<Self>) {
        self.go_to(self.index + 1, cx);
    }

    pub fn first(&mut self, cx: &mut Context<Self>) {
        self.go_to(0, cx);
    }

    pub fn last(&mut self, cx: &mut Context<Self>) {
        self.go_to(self.files.len().saturating_sub(1), cx);
    }

    /// F: **Fit** or **Actual size**, the view placed afresh.
    pub fn zoom(&mut self, cx: &mut Context<Self>) {
        self.fit = if self.fit == Fit::Fit { Fit::Actual } else { Fit::Fit };
        self.panned = false;
        cx.notify();
    }

    fn close(cx: &mut Context<Self>) {
        cx.emit(LooseEvent::Close);
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        if !self.can_import {
            return;
        }
        if let Some(folder) = self.path().and_then(Path::parent) {
            cx.emit(LooseEvent::Import(folder.to_path_buf()));
        }
    }

    /// Whether **Import this folder** shows (the app's library is open, unlocked and not converting).
    pub fn set_can_import(&mut self, can: bool, cx: &mut Context<Self>) {
        if self.can_import != can {
            self.can_import = can;
            cx.notify();
        }
    }

    /// The picture on screen.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.files.get(self.index).map(PathBuf::as_path)
    }

    /// Where the picture on screen is in its folder (0-based), and how many pictures the folder has (1 until it is
    /// listed).
    #[must_use]
    pub fn place(&self) -> (usize, usize) {
        (self.index, self.files.len())
    }

    /// The folder has been listed.
    #[must_use]
    pub fn listed(&self) -> bool {
        self.listed
    }

    #[must_use]
    pub fn fit(&self) -> Fit {
        self.fit
    }

    /// The picture on screen: `Some(true)` drawn, `Some(false)` it can't be shown, `None` still reading.
    #[must_use]
    pub fn shown(&self) -> Option<bool> {
        self.decoded[1].as_ref().map(|d| d.picture.is_some())
    }

    /// How many pictures it holds decoded now (the one on screen and one each side, at most).
    #[must_use]
    pub fn held(&self) -> usize {
        self.decoded.iter().flatten().filter(|d| d.picture.is_some()).count()
    }

    /// The scale the picture on screen is drawn at, as placed last frame.
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.view.scale
    }

    /// Every image it holds, for the app to drop from the atlas as it lets the viewer go.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        let mut out = std::mem::take(&mut self.evicted);
        out.extend(
            self.decoded
                .iter_mut()
                .filter_map(Option::take)
                .filter_map(|d| d.picture),
        );
        out
    }

    fn drag_to(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(last) = self.held else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.held = None;
            return;
        }
        let Some(Decoded {
            picture: Some(image), ..
        }) = &self.decoded[1]
        else {
            return;
        };
        let d = e.position - last;
        self.view = pan(self.view, (d.x.as_f32(), d.y.as_f32()), dims(image), size_of(self.area));
        self.panned = true;
        self.held = Some(e.position);
        cx.notify();
    }

    fn stage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let stage = div()
            .id("loose-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(area_watch(cx.entity().downgrade()));
        match &self.decoded[1] {
            Some(Decoded {
                picture: Some(image), ..
            }) => {
                let (w, h) = dims(image);
                if !self.panned {
                    self.view = fitted(self.fit, (w, h), size_of(self.area));
                }
                let View { scale, offset } = self.view;
                #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
                let (dw, dh) = (w as f32 * scale, h as f32 * scale);
                let image = img(image.clone())
                    .absolute()
                    .left(px(offset.0))
                    .top(px(offset.1))
                    .w(px(dw))
                    .h(px(dh))
                    .object_fit(ObjectFit::Fill);
                // only Actual size has more of the picture than fits to drag into view
                stage
                    .child(image)
                    .when(self.fit == Fit::Actual, |s| {
                        s.cursor_grab()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|v, e: &MouseDownEvent, _, _| v.held = Some(e.position)),
                            )
                            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| v.drag_to(e, cx)))
                            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, _| v.held = None))
                    })
                    .into_any_element()
            }
            Some(Decoded { picture: None, .. }) => stage
                .child(
                    div()
                        .id("loose-problem")
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(look::CHROME_MUTED)
                        .child(crate::chrome::text(CANT_SHOW))
                        .test_support(),
                )
                .into_any_element(),
            None => stage.into_any_element(),
        }
    }

    fn bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let name: SharedString = self
            .path()
            .and_then(Path::file_name)
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            .into();
        let count = self
            .listed
            .then(|| SharedString::from(format!("{} of {}", self.index + 1, self.files.len())));
        let zoom = on_dark(crate::chrome::action_button("loose-zoom", "loose.zoom"), cx)
            // the icon says what a press does: to the picture's own size, or back to fitting the window
            .when(self.fit == Fit::Actual, |b| b.icon(IconName::Minimize2))
            .on_click(cx.listener(|v, _, _, cx| v.zoom(cx)));
        let import = if self.can_import {
            on_dark(
                crate::chrome::action_button("loose-import", "loose.import").label("Import this folder"),
                cx,
            )
            .on_click(cx.listener(|v, _, _, cx| v.import(cx)))
            .into_any_element()
        } else {
            div()
                .id("loose-no-library")
                .text_color(look::CHROME_MUTED)
                .child(crate::chrome::text(NO_LIBRARY))
                .test_support()
                .into_any_element()
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                on_dark(crate::chrome::action_button("loose-prev", "loose.prev"), cx)
                    .disabled(self.index == 0)
                    .on_click(cx.listener(|v, _, _, cx| v.prev(cx))),
            )
            .child(
                on_dark(crate::chrome::action_button("loose-next", "loose.next"), cx)
                    .disabled(self.index + 1 >= self.files.len())
                    .on_click(cx.listener(|v, _, _, cx| v.next(cx))),
            )
            .child(
                div()
                    .id("loose-name")
                    .min_w_0()
                    .truncate()
                    .child(crate::chrome::text(name))
                    .test_support(),
            )
            .children(count.map(|c| {
                div()
                    .id("loose-count")
                    .flex_shrink_0()
                    .text_color(look::CHROME_MUTED)
                    .role(Role::Status)
                    .aria_label(c.clone())
                    .child(crate::chrome::text(c))
                    .test_support()
            }))
            .child(div().flex_1())
            .child(zoom)
            .child(import)
            .child(
                on_dark(crate::chrome::action_button("loose-close", "loose.close"), cx)
                    .on_click(cx.listener(|_, _, _, cx| Self::close(cx))),
            )
            .into_any_element()
    }
}

/// Notes the stage's bounds as laid out; a change asks for the next frame, which places the picture (as the survey's
/// stage does: a notify while a frame is drawn asks for none of its own).
fn area_watch(view: WeakEntity<LooseViewer>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let changed = view
                .update(cx, |v, _| {
                    let changed = v.area != bounds;
                    v.area = bounds;
                    changed
                })
                .unwrap_or(false);
            if changed {
                let view = view.clone();
                window.on_next_frame(move |_, cx: &mut App| {
                    let _ = view.update(cx, |_, cx| cx.notify());
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

impl Render for LooseViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in self.evicted.drain(..) {
            // the atlas only forgets the image; there is nothing to recover from
            let _ = window.drop_image(image);
        }
        // the picture on screen first; once it is there, one each side
        self.want(1, cx);
        if self.decoded[1].is_some() {
            self.want(0, cx);
            self.want(2, cx);
        }
        let bar = self.bar(cx);
        let stage = self.stage(cx);
        div()
            .id("loose-viewer")
            .key_context(crate::actions::LOOSE)
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .bg(look::STAGE)
            .text_color(look::CHROME_FG)
            .on_action(cx.listener(|v, _: &LoosePrev, _, cx| v.prev(cx)))
            .on_action(cx.listener(|v, _: &LooseNext, _, cx| v.next(cx)))
            .on_action(cx.listener(|v, _: &LooseFirst, _, cx| v.first(cx)))
            .on_action(cx.listener(|v, _: &LooseLast, _, cx| v.last(cx)))
            .on_action(cx.listener(|v, _: &LooseZoom, _, cx| v.zoom(cx)))
            .on_action(cx.listener(|_, _: &LooseClose, _, cx| Self::close(cx)))
            .when(self.can_import, |d| {
                d.on_action(cx.listener(|v, _: &LooseImport, _, cx| v.import(cx)))
            })
            .child(bar)
            .child(stage)
            .test_support()
    }
}
