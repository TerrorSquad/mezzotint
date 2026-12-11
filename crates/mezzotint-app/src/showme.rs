//! Show me: the named controls a tour's step (or Settings' search, a banner's Review) can point at, and the ring
//! drawn over one. GPUI has no DOM to query, so
//! screens name their controls as they draw (`anchor`), the root forgets every name at the start of a frame, and the
//! ring, drawn last, reads this frame's bounds. Anchors go on controls only, never on grid tiles.

use crate::app::Screen;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, BorderStyle, Bounds, DispatchPhase, Element, ElementId, Global, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, MouseDownEvent, Pixels, ScrollHandle, Styled as _, Window, canvas,
    point, px, quad, transparent_black,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The screens Show me (a tour's step, Settings' search, a banner's Review) can go to; each maps to an `app::Screen`
/// reachable with `go`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Galleries,
    Starred,
    Downloads,
    Sites,
    Settings,
    Trash,
    History,
    Log,
    Duplicates,
    Rules,
    /// The Plugins screen (only in a build with the plugin host).
    #[cfg(feature = "plugins")]
    Plugins,
    /// A gallery's screen: the one on screen, else the first listed (`MezzotintApp::go` reads the empty name so).
    Gallery,
}

impl Place {
    #[must_use]
    pub fn screen(self) -> Screen {
        match self {
            Place::Galleries => Screen::Galleries,
            Place::Starred => Screen::Starred,
            Place::Downloads => Screen::Downloads,
            Place::Sites => Screen::Sites,
            Place::Settings => Screen::Settings,
            Place::Trash => Screen::Trash,
            Place::History => Screen::History,
            Place::Log => Screen::Log,
            Place::Duplicates => Screen::Duplicates,
            Place::Rules => Screen::Rules,
            #[cfg(feature = "plugins")]
            Place::Plugins => Screen::Plugins,
            Place::Gallery => Screen::Gallery(String::new()),
        }
    }
}

/// How long the ring stays, on the executor's clock; any click or key takes it away sooner.
pub const RING_FOR: Duration = Duration::from_secs(3);
/// Said instead of a ring when the control isn't drawn.
pub const NOT_ON_SCREEN: &str = "That control isn't on screen right now.";
/// The ring sits this far outside the control.
const GAP: Pixels = px(4.);

/// Where a named control was drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// Its whole box, wherever it is (a scrolled list's row can be below the window).
    pub bounds: Bounds<Pixels>,
    /// The part of it inside the window and every clip around it; empty when none shows.
    pub visible: Bounds<Pixels>,
}

/// This frame's named controls, and the ring painted over one. Emptied by the root at the start of each frame,
/// filled while the screens prepaint, read by the ring as it paints.
#[derive(Default)]
pub struct Anchors {
    pub placed: HashMap<&'static str, Placed>,
    /// Where the ring was painted this frame: tests read it, and the root's `key_seen` (a key takes a ring away only
    /// once it is on screen).
    pub ring: Option<Bounds<Pixels>>,
}

impl Global for Anchors {}

/// The control Show me is pointing at, until `until`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ring {
    pub id: &'static str,
    pub until: Instant,
    /// The ring has already scrolled its list once: a target still not showing after that isn't there.
    pub scrolled: bool,
}

/// Forgets last frame's names: called by the root first thing in each render, so nothing is ever ringed at bounds
/// from an earlier frame (or from under the cover).
pub fn clear(cx: &mut App) {
    cx.set_global(Anchors::default());
}

/// `child`, named `id` for Show me. A transparent element: the child's own layout, so nothing moves.
pub fn anchor(id: &'static str, child: impl IntoElement) -> impl IntoElement {
    Anchor {
        id,
        child: child.into_any_element(),
    }
}

struct Anchor {
    id: &'static str,
    child: AnyElement,
}

impl Element for Anchor {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        crate::qa::note_at(&ElementId::from(self.id), crate::qa::Kind::Anchor, bounds);
        let visible = bounds.intersect(&window.content_mask().bounds);
        cx.default_global::<Anchors>()
            .placed
            .insert(self.id, Placed { bounds, visible });
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// What the ring does this frame with what the screens drew.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seen {
    /// Ring these bounds.
    Ring(Bounds<Pixels>),
    /// Move the list to this offset and look again next frame.
    Scroll(Pixels),
    /// The control isn't drawn: say so, no ring.
    Missing,
}

/// The ring's decision, pure: `list` is the scrolled list the control may sit in (its viewport, its offset and how
/// far it can go), and only a ring that hasn't scrolled yet scrolls.
#[must_use]
pub fn seen(placed: Option<Placed>, list: Option<(Bounds<Pixels>, Pixels, Pixels)>, scrolled: bool) -> Seen {
    let Some(p) = placed else { return Seen::Missing };
    let whole = p.visible.size == p.bounds.size;
    if let (false, false, Some((view, offset, max))) = (whole, scrolled, list) {
        // just enough to bring it in, with the ring's room around it
        let below = p.bounds.bottom() + GAP * 2. - view.bottom();
        let above = view.top() - (p.bounds.top() - GAP * 2.);
        let to = if below > px(0.) {
            offset - below
        } else if above > px(0.) {
            offset + above
        } else {
            offset
        };
        return Seen::Scroll(to.clamp(-max, px(0.)));
    }
    if p.visible.size.width <= px(0.) || p.visible.size.height <= px(0.) {
        return Seen::Missing;
    }
    Seen::Ring(p.bounds.dilate(GAP))
}

/// The ring over `ring`'s control, drawn after the body. `scroll` is the screen's scrolled list (Settings, Downloads), brought
/// round to a control below the fold; `done` hears `Missing` (the notice) and any click (the ring goes).
pub fn ring<F: Fn(Seen, &mut Window, &mut App) + Clone + 'static>(
    ring: Option<Ring>,
    scroll: Option<ScrollHandle>,
    done: F,
    cx: &App,
) -> impl IntoElement + use<F> {
    let (color, radius) = (cx.theme().ring, cx.theme().radius);
    canvas(
        |_, _, _| {},
        move |_, (), window, cx| {
            let Some(ring) = ring else { return };
            let placed = cx.default_global::<Anchors>().placed.get(ring.id).copied();
            let list = scroll.as_ref().map(|s| (s.bounds(), s.offset().y, s.max_offset().y));
            let seen = seen(placed, list, ring.scrolled);
            match seen {
                Seen::Ring(bounds) => {
                    window.paint_quad(quad(
                        bounds,
                        radius + GAP,
                        transparent_black(),
                        px(2.),
                        color,
                        BorderStyle::Solid,
                    ));
                    cx.default_global::<Anchors>().ring = Some(bounds);
                    let done = done.clone();
                    window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            done(seen, window, cx);
                        }
                    });
                }
                Seen::Scroll(y) => {
                    if let Some(s) = &scroll {
                        s.set_offset(point(s.offset().x, y));
                    }
                    let done = done.clone();
                    // after this frame: the app notes it scrolled and draws again
                    window.defer(cx, move |window, cx| done(seen, window, cx));
                }
                Seen::Missing => {
                    let done = done.clone();
                    window.defer(cx, move |window, cx| done(seen, window, cx));
                }
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::{GAP, Placed, Seen, seen};
    use gpui_kit::{Bounds, point, px, size};

    fn b(y: f32, h: f32) -> Bounds<gpui_kit::Pixels> {
        Bounds::new(point(px(10.), px(y)), size(px(100.), px(h)))
    }

    #[test]
    fn seen_rings_scrolls_or_misses() {
        let view = b(0., 400.);
        let shown = Placed {
            bounds: b(100., 40.),
            visible: b(100., 40.),
        };
        assert_eq!(seen(Some(shown), None, false), Seen::Ring(b(100., 40.).dilate(GAP)));
        assert_eq!(seen(None, Some((view, px(0.), px(500.))), false), Seen::Missing);
        // below the fold: scrolled just far enough, within what the list allows
        let below = Placed {
            bounds: b(500., 40.),
            visible: Bounds::default(),
        };
        assert_eq!(
            seen(Some(below), Some((view, px(0.), px(500.))), false),
            Seen::Scroll(px(-148.))
        );
        assert_eq!(
            seen(Some(below), Some((view, px(0.), px(50.))), false),
            Seen::Scroll(px(-50.))
        );
        // above it: back up
        let above = Placed {
            bounds: b(-100., 40.),
            visible: Bounds::default(),
        };
        assert_eq!(
            seen(Some(above), Some((view, px(-300.), px(500.))), false),
            Seen::Scroll(px(-192.))
        );
        // scrolled once already, or nothing to scroll: not shown is missing
        assert_eq!(seen(Some(below), Some((view, px(0.), px(500.))), true), Seen::Missing);
        assert_eq!(seen(Some(below), None, false), Seen::Missing);
        // half showing with nowhere to scroll: ringed where it is
        let half = Placed {
            bounds: b(380., 40.),
            visible: b(380., 20.),
        };
        assert_eq!(seen(Some(half), None, false), Seen::Ring(b(380., 40.).dilate(GAP)));
    }
}
