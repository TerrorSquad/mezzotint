//! The compare view over a Duplicates pair (ADR 0024 decision 5): both pictures at full size, side by side or one
//! over the other (a split line you drag, or a fade), zoomed and panned in step. Always dark, like the viewer. It is
//! a view only: the one writes are the pair's own Keep and Not the same. Its two decodes are held in a `Budget` and
//! let go on Back, a lock, the cover and leaving the screen. It has no clock: nothing eases, the split follows the
//! pointer, Space flips at once.

use crate::actions::{Blink, CompareBack, CompareFade, CompareMode, CompareSplit, FadeLess, FadeMore};
use crate::compare::{CompareState, Mode, Overlay, Rect, drag, fade_step, pane_rect, size_note, split_at, zoom_about};
use crate::duplicates_screen::DuplicatesView;
use crate::look;
use crate::preload::{Budget, MAX_PIXELS};
use crate::viewer::{decode_full, on_dark};
use crate::zoom::{WHEEL_LINE, wheel_factor};
use gpui_kit::component::Selectable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Bounds, Context, Div, Entity, InteractiveElement as _, IntoElement,
    KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement as _, Pixels, Point, RenderImage,
    ScrollEvent, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription,
    TestSupportExt as _, WeakEntity, Window, canvas, div, img, px, rems,
};
use mezzotint_core::library::OpenLibrary;
use std::sync::Arc;

/// Half the split handle's width: a press this near the line drags it rather than the pictures.
const GRAB: f32 = 12.0;

/// The compare view's state while it's open.
pub struct Compare {
    pub state: CompareState,
    /// The pair it shows, by index in the screen's list.
    pub pair: usize,
    /// The two full-size decodes (0 left, 1 right).
    decoded: Budget<usize, Arc<RenderImage>>,
    /// Each pane's bounds as laid out (Overlay uses the first).
    pub panes: [Bounds<Pixels>; 2],
    /// A press held: where it was last, and whether it holds the split line.
    held: Option<(Point<Pixels>, bool)>,
    fade: Entity<SliderState>,
    _fade_watch: Subscription,
    /// Why a side didn't open.
    problem: Option<String>,
}

impl Compare {
    /// How many full-size pictures it holds now.
    #[must_use]
    pub fn decoded(&self) -> usize {
        self.decoded.len()
    }
}

fn wh(image: &RenderImage) -> (f32, f32) {
    let s = image.size(0);
    #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
    (s.width.0 as f32, s.height.0 as f32)
}

fn size_of(b: Bounds<Pixels>) -> (f32, f32) {
    (b.size.width.as_f32(), b.size.height.as_f32())
}

/// Notes pane `at`'s bounds as laid out, for the zoom maths; a change draws again with the new size. The size is
/// learned while a frame is drawn, when a notify asks for no frame of its own: the next frame is asked for, or with
/// both decodes in before the first frame a real window drew nothing until the pointer moved (review 2026-12-02).
fn pane_watch(view: WeakEntity<DuplicatesView>, at: usize) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let changed = view
                .update(cx, |v, _| match &mut v.compare {
                    Some(c) if c.panes[at] != bounds => {
                        c.panes[at] = bounds;
                        true
                    }
                    _ => false,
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

/// A picture placed at `r` in its pane.
fn placed(image: Arc<RenderImage>, r: Rect) -> AnyElement {
    img(image)
        .absolute()
        .left(px(r.0))
        .top(px(r.1))
        .w(px(r.2))
        .h(px(r.3))
        .object_fit(ObjectFit::Fill)
        .into_any_element()
}

impl DuplicatesView {
    /// Compare (C): the pair on show at full size, both decoded off the UI thread.
    pub fn open_compare(&mut self, cx: &mut Context<Self>) {
        if !self.can_decide() || self.compare.is_some() {
            return;
        }
        let Some((i, _, _)) = self.current() else { return };
        let fade = cx.new(|_| SliderState::new().max(100.).step(1.).default_value(50.));
        let fade_watch = cx.subscribe(&fade, |v, _, event: &SliderEvent, cx| {
            let (SliderEvent::Change(s) | SliderEvent::Release(s)) = event;
            if let Some(c) = &mut v.compare {
                c.state.fade = (s.start() / 100.0).clamp(0.0, 1.0);
                cx.notify();
            }
        });
        self.compare = Some(Compare {
            state: CompareState::default(),
            pair: i,
            decoded: Budget::new(2, MAX_PIXELS),
            panes: [Bounds::default(); 2],
            held: None,
            fade,
            _fade_watch: fade_watch,
            problem: None,
        });
        self.compare_generation += 1;
        let generation = self.compare_generation;
        let p = &self.pairs[i];
        for (at, (g, f)) in [(0, p.a.clone()), (1, p.b.clone())] {
            self.decode_side(at, g, f, generation, cx);
        }
        cx.notify();
    }

    fn decode_side(&self, at: usize, gallery: String, file: String, generation: u64, cx: &mut Context<Self>) {
        let lib: Arc<OpenLibrary> = self.lib.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let hide = |img: &mut image::RgbaImage| _ = crate::face_blur::apply(&lib, &gallery, &file, img);
                    decode_full(lib.picture_bytes(&gallery, &file)?, &hide)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let live = v.compare_generation == generation;
                match (got, v.compare.as_mut().filter(|_| live)) {
                    (Ok(image), Some(c)) => {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let pixels = {
                            let (w, h) = wh(&image);
                            (w * h) as u64
                        };
                        let gone = c.decoded.insert(at, image, pixels, &[0, 1]);
                        v.evicted.extend(gone);
                    }
                    (Ok(image), None) => v.evicted.push(image),
                    (Err(e), Some(c)) => c.problem = Some(crate::screens::problem_text(&e)),
                    (Err(_), None) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Back (Esc): the pair list at the same pair; the two decodes go.
    pub fn close_compare(&mut self) {
        if let Some(mut c) = self.compare.take() {
            self.evicted.extend(c.decoded.drain());
            self.compare_generation += 1;
        }
    }

    /// The compare view's state, while it's open.
    #[must_use]
    pub fn compare(&self) -> Option<&Compare> {
        self.compare.as_ref()
    }

    /// What pane `at` draws for side `side`: its full picture, or the blur while thumbnail blur hides it.
    fn compare_image(&self, side: usize, hover: usize) -> Option<Arc<RenderImage>> {
        if self.reveal.shows(hover) {
            self.compare.as_ref()?.decoded.get(&side).cloned()
        } else {
            self.sides.as_ref()?[side].blurred.clone()
        }
    }

    /// Side `side`'s shape: the decode's, else the listed size, else the blur's.
    fn compare_dims(&self, side: usize) -> Option<(f32, f32)> {
        if let Some(image) = self.compare.as_ref().and_then(|c| c.decoded.get(&side)) {
            return Some(wh(image));
        }
        let s = &self.sides.as_ref()?[side];
        #[allow(clippy::cast_precision_loss)]
        s.pixels
            .map(|(w, h)| (w as f32, h as f32))
            .or_else(|| s.blurred.as_deref().map(wh))
    }

    /// Changes the compare view's state, while it's open.
    pub fn with_compare(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut CompareState)) {
        if let Some(c) = &mut self.compare {
            f(&mut c.state);
            cx.notify();
        }
    }

    /// `[` / `]`: the fade by a tenth, the slider following.
    fn step_fade(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = &mut self.compare else { return };
        if c.state.mode != Mode::Overlay || c.state.overlay != Overlay::Fade {
            return;
        }
        c.state.fade = fade_step(c.state.fade, up);
        let value = c.state.fade * 100.0;
        c.fade.update(cx, |s, cx| s.set_value(value, window, cx));
        cx.notify();
    }

    /// The wheel over pane `at`: both pictures zoom in step about the pointer.
    fn compare_scroll(&mut self, at: usize, e: &ScrollEvent, cx: &mut Context<Self>) {
        let y = e.delta.pixel_delta(px(WHEEL_LINE)).y.as_f32();
        let Some(dims) = self.compare_dims(at) else { return };
        let Some(c) = &mut self.compare else { return };
        if y == 0.0 {
            return;
        }
        let pane = c.panes[at];
        let cursor = e.position - pane.origin;
        c.state.view = zoom_about(
            c.state.view,
            wheel_factor(y),
            (cursor.x.as_f32(), cursor.y.as_f32()),
            dims,
            size_of(pane),
        );
        cx.notify();
    }

    fn compare_press(&mut self, at: usize, e: &MouseDownEvent) {
        let dims = self.compare_dims(0);
        let Some(c) = &mut self.compare else { return };
        let pane = c.panes[at];
        let on_line = c.state.mode == Mode::Overlay
            && c.state.overlay == Overlay::Split
            && dims.is_some_and(|d| {
                let r = pane_rect(c.state.view, d, size_of(pane));
                let line = pane.origin.x.as_f32() + r.0 + r.2 * c.state.split;
                (e.position.x.as_f32() - line).abs() <= GRAB
            });
        c.held = Some((e.position, on_line));
    }

    fn compare_move(&mut self, at: usize, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let dims = self.compare_dims(at);
        let Some(c) = &mut self.compare else { return };
        let Some((last, line)) = c.held else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            c.held = None;
            return;
        }
        let Some(dims) = dims else { return };
        let pane = c.panes[at];
        if line {
            let r = pane_rect(c.state.view, dims, size_of(pane));
            c.state.split = split_at(e.position.x.as_f32() - pane.origin.x.as_f32(), (r.0, r.2));
        } else {
            let d = e.position - last;
            c.state.view = drag(c.state.view, (d.x.as_f32(), d.y.as_f32()), dims, size_of(pane));
        }
        c.held = Some((e.position, line));
        cx.notify();
    }

    /// One pane of the stage: side by side it shows `at`'s picture; in Overlay (pane 0) both.
    #[allow(clippy::too_many_lines)] // one stage, read top to bottom
    fn compare_pane(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = &self.compare else {
            return div().into_any_element();
        };
        let s = c.state;
        let pane = size_of(c.panes[at]);
        let ready = pane.0 > 0.0 && pane.1 > 0.0;
        let id: SharedString = format!("compare-pane-{at}").into();
        let mut stage = div()
            .id(id)
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(look::STAGE)
            .child(pane_watch(cx.entity().downgrade(), at));
        match s.mode {
            Mode::SideBySide => {
                if let (true, Some(image), Some(d)) = (ready, self.compare_image(at, at), self.compare_dims(at)) {
                    stage = stage.child(placed(image, pane_rect(s.view, d, pane)));
                }
            }
            Mode::Overlay => {
                // the right picture lies over the left at the left's drawn size, whatever their resolutions
                if let (true, Some(d)) = (ready, self.compare_dims(0)) {
                    let r = pane_rect(s.view, d, pane);
                    if let Some(left) = self.compare_image(0, 0) {
                        stage = stage.child(placed(left, r));
                    }
                    let right = self.compare_image(1, 0);
                    match s.overlay {
                        Overlay::Fade => {
                            if let Some(right) = right {
                                stage = stage.child(div().size_full().opacity(s.fade_shown()).child(placed(right, r)));
                            }
                        }
                        Overlay::Split => {
                            let x = (r.0 + r.2 * s.split_shown()).clamp(0.0, pane.0);
                            if let Some(right) = right {
                                stage = stage.child(
                                    div()
                                        .absolute()
                                        .left(px(x))
                                        .top_0()
                                        .w(px(pane.0 - x))
                                        .h(px(pane.1))
                                        .overflow_hidden()
                                        .child(placed(right, (r.0 - x, r.1, r.2, r.3))),
                                );
                            }
                            if !s.blink {
                                stage = stage.child(
                                    div()
                                        .id("compare-split-line")
                                        .absolute()
                                        .left(px(x - 1.0))
                                        .top_0()
                                        .w(px(2.0))
                                        .h(px(pane.1))
                                        .bg(look::SPLIT_LINE)
                                        .child(
                                            div()
                                                .absolute()
                                                .left(px(1.0 - GRAB))
                                                .top(px(pane.1 / 2.0 - GRAB))
                                                .size(px(2.0 * GRAB))
                                                .rounded_full()
                                                .border_2()
                                                .border_color(look::SPLIT_LINE)
                                                .bg(look::STAGE),
                                        )
                                        .test_support(),
                                );
                            }
                        }
                    }
                }
            }
        }
        stage
            .cursor_grab()
            .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                if v.reveal.hover(at, *over) {
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |v, e: &ScrollEvent, _, cx| v.compare_scroll(at, e, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, _| v.compare_press(at, e)),
            )
            .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| v.compare_move(at, e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| {
                    if let Some(c) = &mut v.compare {
                        c.held = None;
                    }
                }),
            )
            .test_support()
            .into_any_element()
    }

    /// The compare view's keys, on the screen's own element (which has the keyboard) while it's open.
    pub(crate) fn compare_keys(&self, d: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        if self.compare.is_none() {
            return d;
        }
        d.on_action(cx.listener(|v, _: &CompareBack, _, cx| {
            v.close_compare();
            cx.notify();
        }))
        .on_action(cx.listener(|v, _: &CompareMode, _, cx| v.with_compare(cx, CompareState::toggle_mode)))
        .on_action(cx.listener(|v, _: &CompareSplit, _, cx| v.with_compare(cx, |s| s.set_overlay(Overlay::Split))))
        .on_action(cx.listener(|v, _: &CompareFade, _, cx| v.with_compare(cx, |s| s.set_overlay(Overlay::Fade))))
        .on_action(cx.listener(|v, _: &FadeLess, window, cx| v.step_fade(false, window, cx)))
        .on_action(cx.listener(|v, _: &FadeMore, window, cx| v.step_fade(true, window, cx)))
        .on_action(cx.listener(|v, _: &Blink, _, cx| v.with_compare(cx, |s| s.hold(true))))
        .on_key_up(cx.listener(|v, e: &KeyUpEvent, _, cx| {
            if e.keystroke.key == "space" {
                v.with_compare(cx, |s| s.hold(false));
            }
        }))
    }

    /// The compare view in place of the pair: its bar and the stage (the pair's choices stay on the toolbar).
    #[allow(clippy::too_many_lines)] // the bar and the stage, read top to bottom
    pub(crate) fn compare_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = &self.compare else {
            return div().into_any_element();
        };
        let s = c.state;
        let tab = |id: &'static str, label: &'static str, on: bool, cx: &mut Context<Self>| {
            let def = crate::actions::find(match id {
                "compare-split" => "compare.split",
                "compare-fade" => "compare.fade",
                _ => "compare.mode",
            });
            on_dark(Button::new(id).label(label).selected(on), cx)
                .when_some(def, |b, d| b.tooltip_with_action(d.label, &*(d.make)(), d.context))
        };
        let overlay = s.mode == Mode::Overlay;
        let note = self
            .compare_dims(0)
            .zip(self.compare_dims(1))
            .and_then(|(l, r)| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let px = |d: (f32, f32)| (d.0 as u32, d.1 as u32);
                // the listed sizes when known: a decode is shrunk to the largest texture
                let sides = self.sides.as_ref();
                let left = sides.and_then(|s| s[0].pixels).unwrap_or(px(l));
                let right = sides.and_then(|s| s[1].pixels).unwrap_or(px(r));
                size_note(left, right)
            })
            .filter(|_| overlay);
        let back_def = crate::actions::find("compare.back");
        let bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                on_dark(Button::new("compare-back").label("Back"), cx)
                    .when_some(back_def, |b, d| b.tooltip_with_action(d.label, &*(d.make)(), d.context))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.close_compare();
                        cx.notify();
                    })),
            )
            .child(
                tab("compare-side-by-side", "Side by side", !overlay, cx).on_click(cx.listener(|v, _, _, cx| {
                    v.with_compare(cx, |s| {
                        if s.mode == Mode::Overlay {
                            s.toggle_mode();
                        }
                    });
                })),
            )
            .child(
                tab("compare-overlay", "Overlay", overlay, cx).on_click(cx.listener(|v, _, _, cx| {
                    v.with_compare(cx, |s| {
                        if s.mode == Mode::SideBySide {
                            s.toggle_mode();
                        }
                    });
                })),
            )
            .when(overlay, |d| {
                d.child(div().w(px(1.0)).h(rems(1.25)).bg(look::CHROME_MUTED))
                    .child(
                        tab("compare-split", "Split", s.overlay == Overlay::Split, cx)
                            .on_click(cx.listener(|v, _, _, cx| v.with_compare(cx, |s| s.set_overlay(Overlay::Split)))),
                    )
                    .child(
                        tab("compare-fade", "Fade", s.overlay == Overlay::Fade, cx)
                            .on_click(cx.listener(|v, _, _, cx| v.with_compare(cx, |s| s.set_overlay(Overlay::Fade)))),
                    )
            })
            .when(overlay && s.overlay == Overlay::Fade, |d| {
                d.child(
                    div()
                        .id("compare-fade-amount")
                        .w(rems(9.))
                        .child(Slider::new(&c.fade).accessibility_label("Fade"))
                        .test_support(),
                )
                .child(
                    div()
                        .text_color(look::CHROME_MUTED)
                        .child(crate::chrome::text(format!("{:.0} %", s.fade * 100.0))),
                )
            })
            .children(note.map(|n| div().text_color(look::CHROME_MUTED).child(crate::chrome::text(n))))
            .children(c.problem.as_ref().map(|p| {
                div()
                    .text_color(look::CHROME_MUTED)
                    .child(crate::chrome::text(format!("A picture didn't open: {p}")))
            }));
        let stage = div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(self.compare_pane(0, cx))
            .when(!overlay, |d| d.child(self.compare_pane(1, cx)));
        div()
            .id("compare")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_3()
            .bg(look::STAGE)
            .text_color(look::CHROME_FG)
            .child(bar)
            .child(stage)
            .test_support()
            .into_any_element()
    }
}
