//! Compare what you picked (M47 C3): the survey over 2 to 6 picked pictures, drawn over the main area like the
//! viewer and always dark (the `look.rs` viewer constants). The wheel zooms and a drag pans every tile together; keys
//! 1 to 6 or a tile's Remove take a picture out of the comparison, never out of the library. It writes nothing but
//! **Move the others to the Trash** (one `Edit::SetAside`, applied by the app with its undo). Its full-size decodes
//! (through `viewer::decode_full`, faces hidden as the compare view hides them) are held in a `Budget`; one the
//! budget refuses leaves its tile on the double-size thumbnail. They go on every close. It has no clock.

use crate::actions::{SurveyDone, SurveyRemove, SurveyTrashOthers};
use crate::compare::{Rect, drag, pane_rect, zoom_about};
use crate::look;
use crate::preload::{Budget, MAX_PIXELS};
use crate::survey::{MAX, Survey, tiles};
use crate::thumbs::{Thumbs, Tile};
use crate::viewer::{decode_full, on_dark};
use crate::zoom::{WHEEL_LINE, wheel_factor};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Bounds, Context, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement as _, Pixels, Point, Render,
    RenderImage, ScrollEvent, SharedString, Styled as _, StyledImage as _, Subscription, TestSupportExt as _,
    WeakEntity, Window, canvas, div, img, point, px, rems,
};
use mezzotint_core::library::OpenLibrary;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Each tile's Remove, by the picture's place: the registry ids (keys 1 to 6).
const REMOVE: [&str; MAX] = [
    "survey.remove_1",
    "survey.remove_2",
    "survey.remove_3",
    "survey.remove_4",
    "survey.remove_5",
    "survey.remove_6",
];

/// Wide enough that the thumbnails asked for are always the double size, whatever the screen.
const DOUBLE_WIDE: f32 = 10_000.0;

/// The gap between tiles, in pixels.
const GAP: f32 = 8.0;

/// The survey closed: the pictures still in it (the grid's picks become these), and the one write it may ask for.
pub struct SurveyClosed {
    pub keep: Vec<(String, String)>,
    /// **Move the others to the Trash**'s pictures: the app sets aside those still in the library, as one edit.
    pub trash: Option<Vec<(String, String)>>,
}

pub struct SurveyView {
    lib: Arc<OpenLibrary>,
    pub survey: Survey,
    /// Full-size decodes by the picture's place in `survey.items`.
    decoded: Budget<usize, Arc<RenderImage>>,
    thumbs: gpui_kit::Entity<Thumbs>,
    /// Each tile's bounds as last drawn, by the picture's place (`None` once removed): for the zoom maths.
    pub tiles: Vec<Option<Bounds<Pixels>>>,
    /// The stage's bounds as laid out last frame.
    area: Bounds<Pixels>,
    pub focus: FocusHandle,
    /// A press held on a tile: where it was last.
    held: Option<(usize, Point<Pixels>)>,
    /// Decodes let go, dropped from the atlas on the next frame.
    evicted: Vec<Arc<RenderImage>>,
    /// Full-size decodes kept, and handed to be dropped from the atlas: test hooks, as the viewer's.
    pub kept: Arc<AtomicUsize>,
    pub dropped: Arc<AtomicUsize>,
    /// Why a picture didn't open.
    problem: Option<String>,
    /// The face blur key each held decode was drawn under (`face_blur::apply`'s answer): one made unhidden is never
    /// drawn for a picture now hidden, and one made under another key decodes again.
    made: HashMap<usize, u64>,
    /// Decodes started again for a changed key, not landed yet.
    again: HashSet<usize>,
    _thumbs_watch: Subscription,
}

impl EventEmitter<SurveyClosed> for SurveyView {}

fn wh(image: &RenderImage) -> (f32, f32) {
    let s = image.size(0);
    #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
    (s.width.0 as f32, s.height.0 as f32)
}

fn size_of(b: Bounds<Pixels>) -> (f32, f32) {
    (b.size.width.as_f32(), b.size.height.as_f32())
}

impl SurveyView {
    /// Opens on `items` (from a shown grid's picks, in its order), decoding each off the UI thread.
    pub fn new(lib: Arc<OpenLibrary>, items: Vec<(String, String)>, cx: &mut Context<Self>) -> Self {
        let thumbs = cx.new(|cx| Thumbs::with_caps(lib.clone(), MAX, MAX).knobs(cx));
        let watch = cx.observe(&thumbs, |_, _, cx| cx.notify());
        let n = items.len();
        let view = SurveyView {
            lib,
            survey: Survey::new(items),
            decoded: Budget::new(MAX, MAX_PIXELS),
            thumbs,
            tiles: vec![None; n],
            area: Bounds::default(),
            focus: cx.focus_handle(),
            held: None,
            evicted: Vec::new(),
            kept: Arc::new(AtomicUsize::new(0)),
            dropped: Arc::new(AtomicUsize::new(0)),
            problem: None,
            made: HashMap::new(),
            again: HashSet::new(),
            _thumbs_watch: watch,
        };
        for at in 0..n {
            view.decode(at, cx);
        }
        view
    }

    fn decode(&self, at: usize, cx: &mut Context<Self>) {
        let lib = self.lib.clone();
        let (gallery, file) = self.survey.items[at].clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let made = Cell::new(0);
                    let hide =
                        |img: &mut image::RgbaImage| made.set(crate::face_blur::apply(&lib, &gallery, &file, img));
                    decode_full(lib.picture_bytes(&gallery, &file)?, &hide).map(|i| (i, made.get()))
                })
                .await;
            // a survey closed meanwhile is gone: the decode is dropped unpainted
            let _ = this.update(cx, |v, cx| {
                v.again.remove(&at);
                match got {
                    Ok((image, made)) => v.keep(at, image, made),
                    Err(e) => v.problem = Some(crate::screens::problem_text(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A decode landed: kept while its picture is still in and the budget takes it, else let go unpainted (its tile
    /// stays on the thumbnail).
    fn keep(&mut self, at: usize, image: Arc<RenderImage>, made: u64) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pixels = {
            let (w, h) = wh(&image);
            (w * h) as u64
        };
        // a decode made again replaces the one held, so the budget counts it once
        let held = self.decoded.get(&at).map_or(0, |i| {
            let (w, h) = wh(i);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let px = (w * h) as u64;
            px
        });
        if !self.survey.left[at] || self.decoded.pixels() - held + pixels > self.decoded.limits().1 {
            return;
        }
        self.made.insert(at, made);
        let pinned: Vec<usize> = self.survey.shown();
        let gone = self.decoded.insert(at, image, pixels, &pinned);
        self.kept.fetch_add(1, Ordering::SeqCst);
        self.evicted.extend(gone);
    }

    /// Decodes again each shown picture whose face blur changed since its decode (once until it lands).
    fn decode_stale(&mut self, shown: &[usize], cx: &mut Context<Self>) {
        // a picture whose face blur changed since its decode is decoded again (the held one shows meanwhile only
        // while `drawable` allows it)
        for &i in shown {
            let (g, f) = &self.survey.items[i];
            let stale =
                self.decoded.contains(&i) && self.made.get(&i).copied() != Some(crate::face_blur::key(&self.lib, g, f));
            if stale && self.again.insert(i) {
                self.decode(i, cx);
            }
        }
    }

    /// How many full-size pictures it holds now.
    #[must_use]
    pub fn decoded(&self) -> usize {
        self.decoded.len()
    }

    /// Picture `at`'s full-size decode, while held and drawable under its face blur now.
    #[must_use]
    pub fn full(&self, at: usize) -> Option<Arc<RenderImage>> {
        let (g, f) = &self.survey.items[at];
        let now = crate::face_blur::key(&self.lib, g, f);
        self.decoded
            .get(&at)
            .filter(|_| crate::face_blur::drawable(self.made.get(&at).copied().unwrap_or(0), now))
            .cloned()
    }

    /// Takes picture `at` out (keys 1 to 6, its Remove): its decode goes. The last one stays.
    pub fn remove(&mut self, at: usize, cx: &mut Context<Self>) {
        if self.survey.remove(at) {
            self.evicted.extend(self.decoded.retain(|k| *k != at));
            if let Some(t) = self.tiles.get_mut(at) {
                *t = None;
            }
            cx.notify();
        }
    }

    /// Done (Esc, Enter): closes, the pictures still in it staying picked; nothing is written.
    pub fn done(&mut self, cx: &mut Context<Self>) {
        cx.emit(SurveyClosed {
            keep: self.survey.remaining(),
            trash: None,
        });
    }

    /// **Move the others to the Trash**: one set-aside of the pictures taken out, then it closes.
    pub fn trash_others(&mut self, cx: &mut Context<Self>) {
        let removed = self.survey.removed();
        if removed.is_empty() {
            return;
        }
        cx.emit(SurveyClosed {
            keep: self.survey.remaining(),
            trash: Some(removed),
        });
    }

    /// Every image it holds, for the app to drop from the atlas as it lets the survey go.
    pub fn take_images(&mut self, cx: &mut App) -> Vec<Arc<RenderImage>> {
        let mut out = std::mem::take(&mut self.evicted);
        out.extend(self.decoded.drain());
        self.dropped.fetch_add(out.len(), Ordering::SeqCst);
        out.extend(self.thumbs.update(cx, |t, _| t.take_images()));
        out
    }

    /// Picture `at`'s shape: the decode's, else its thumbnail's.
    fn dims(&self, at: usize, cx: &mut App) -> Option<(f32, f32)> {
        if let Some(image) = self.decoded.get(&at) {
            return Some(wh(image));
        }
        self.thumb(at, cx).map(|i| wh(&i))
    }

    fn thumb(&self, at: usize, cx: &mut App) -> Option<Arc<RenderImage>> {
        let (g, f) = &self.survey.items[at];
        match self.thumbs.update(cx, |t, _| t.get(g, f)) {
            Tile::Ready(i) | Tile::Placeholder(i) => Some(i),
            Tile::Pending | Tile::NoPreview => None,
        }
    }

    /// The wheel over tile `at`: every picture zooms in step about the pointer.
    fn scroll(&mut self, at: usize, e: &ScrollEvent, cx: &mut Context<Self>) {
        let y = e.delta.pixel_delta(px(WHEEL_LINE)).y.as_f32();
        let (Some(dims), Some(Some(tile))) = (self.dims(at, cx), self.tiles.get(at).copied()) else {
            return;
        };
        if y == 0.0 {
            return;
        }
        let cursor = e.position - tile.origin;
        self.survey.view = zoom_about(
            self.survey.view,
            wheel_factor(y),
            (cursor.x.as_f32(), cursor.y.as_f32()),
            dims,
            size_of(tile),
        );
        cx.notify();
    }

    fn drag_to(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((from, last)) = self.held else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.held = None;
            return;
        }
        let (Some(dims), Some(Some(tile))) = (self.dims(from, cx), self.tiles.get(from).copied()) else {
            return;
        };
        let d = e.position - last;
        self.survey.view = drag(self.survey.view, (d.x.as_f32(), d.y.as_f32()), dims, size_of(tile));
        self.held = Some((from, e.position));
        cx.notify();
    }

    /// One tile: its picture placed by the shared zoom, its number in the corner and its Remove.
    fn tile(&self, at: usize, r: Rect, cx: &mut Context<Self>) -> AnyElement {
        // a decode made unhidden is never drawn for a picture now hidden: the thumbnail (hidden) stands in
        let image = self.full(at).or_else(|| self.thumb(at, cx));
        let pane = (r.2, r.3);
        let mut tile = div()
            .id(("survey-tile", at))
            .debug_selector(move || format!("survey-tile-{at}"))
            .absolute()
            .left(px(r.0))
            .top(px(r.1))
            .w(px(r.2))
            .h(px(r.3))
            .overflow_hidden()
            .bg(look::PANEL)
            .cursor_grab();
        if let Some(image) = image {
            let p = pane_rect(self.survey.view, wh(&image), pane);
            tile = tile.child(
                img(image)
                    .absolute()
                    .left(px(p.0))
                    .top(px(p.1))
                    .w(px(p.2))
                    .h(px(p.3))
                    .object_fit(ObjectFit::Fill),
            );
        }
        // the id apart: the registry's id is a const of the table's, by place
        let remove_id = gpui_kit::ElementId::from(("survey-remove", at));
        let remove = on_dark(crate::chrome::action_button(remove_id, REMOVE[at]), cx)
            .on_click(cx.listener(move |v, _, _, cx| v.remove(at, cx)));
        tile.child(
            div()
                .absolute()
                .top_2()
                .left_2()
                .px_2()
                .rounded_md()
                .bg(look::SCRIM_BAR)
                .text_color(look::CHROME_FG)
                .child(crate::chrome::text((at + 1).to_string())),
        )
        .child(
            div()
                .absolute()
                .top_1()
                .right_1()
                .rounded_md()
                .bg(look::SCRIM_BAR)
                .child(remove),
        )
        .on_scroll(cx.listener(move |v, e: &ScrollEvent, _, cx| v.scroll(at, e, cx)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, e: &MouseDownEvent, _, _| v.held = Some((at, e.position))),
        )
        .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| v.drag_to(e, cx)))
        .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, _| v.held = None))
        .test_support()
        .into_any_element()
    }
}

/// Notes the stage's bounds as laid out; a change asks for the next frame, which tiles it (as the compare view's
/// panes do: a notify while a frame is drawn asks for none of its own).
fn area_watch(view: WeakEntity<SurveyView>) -> impl IntoElement {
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
                window.on_next_frame(move |_, cx| {
                    let _ = view.update(cx, |_, cx| cx.notify());
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

impl Render for SurveyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in self.evicted.drain(..) {
            // the atlas only forgets the image; there is nothing to recover from
            let _ = window.drop_image(image);
            self.dropped.fetch_add(1, Ordering::SeqCst);
        }
        let shown = self.survey.shown();
        self.decode_stale(&shown, cx);
        // the double-size thumbnails of what isn't decoded at full size: what a tile shows meanwhile, or for good
        let wanted: Vec<(String, String)> = shown
            .iter()
            .filter(|&&i| self.full(i).is_none())
            .map(|&i| self.survey.items[i].clone())
            .collect();
        self.thumbs.update(cx, |t, cx| t.want(wanted, DOUBLE_WIDE, window, cx));
        let aspects: Vec<f32> = shown
            .iter()
            .map(|&i| self.dims(i, cx).map_or(1.0, |(w, h)| if h > 0.0 { w / h } else { 1.0 }))
            .collect();
        let rects = tiles(shown.len(), size_of(self.area), &aspects, GAP);
        let origin = self.area.origin;
        for (k, &i) in shown.iter().enumerate() {
            self.tiles[i] = rects.get(k).map(|r| Bounds {
                origin: origin + point(px(r.0), px(r.1)),
                size: gpui_kit::size(px(r.2), px(r.3)),
            });
        }
        let stage = div()
            .id("survey-stage")
            .debug_selector(|| "survey-stage".to_string())
            .relative()
            .flex_1()
            .min_h_0()
            .child(area_watch(cx.entity().downgrade()))
            .children(
                shown
                    .iter()
                    .zip(&rects)
                    .map(|(&i, r)| self.tile(i, *r, cx))
                    .collect::<Vec<_>>(),
            );
        let others = self.survey.removed().len();
        let trash_label: SharedString = if others == 1 {
            "Move the 1 other to the Trash".into()
        } else {
            format!("Move the {others} others to the Trash").into()
        };
        let bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("survey-status")
                    .child(crate::chrome::text(self.survey.status()))
                    .test_support(),
            )
            .child(div().flex_1())
            .when(others >= 1, |d| {
                d.child(
                    on_dark(
                        crate::chrome::action_button("survey-trash-others", "survey.trash_others").label(trash_label),
                        cx,
                    )
                    .on_click(cx.listener(|v, _, _, cx| v.trash_others(cx))),
                )
            })
            .child(
                on_dark(
                    crate::chrome::action_button("survey-done", "survey.done").label("Done"),
                    cx,
                )
                .on_click(cx.listener(|v, _, _, cx| v.done(cx))),
            );
        div()
            .id("survey")
            .key_context(crate::actions::SURVEY)
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap_3()
            .p_3()
            .bg(look::STAGE)
            .text_color(look::CHROME_FG)
            .on_action(cx.listener(|v, a: &SurveyRemove, _, cx| v.remove(a.at, cx)))
            .on_action(cx.listener(|v, _: &SurveyDone, _, cx| v.done(cx)))
            .when(others >= 1, |d| {
                d.on_action(cx.listener(|v, _: &SurveyTrashOthers, _, cx| v.trash_others(cx)))
            })
            .child(bar)
            .children(self.problem.as_ref().map(|p| {
                div()
                    .text_color(look::CHROME_MUTED)
                    .h(rems(1.5))
                    .child(crate::chrome::text(format!("A picture didn't open: {p}")))
            }))
            .child(stage)
            .test_support()
    }
}
