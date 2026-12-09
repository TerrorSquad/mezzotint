//! What the mouse wheel, double-click and a trackpad's swipe do in the viewer: the settings and the pure maths
//! that turn raw scroll deltas into "previous" or "next". Pinch needs no maths here (it is `zoom::zoom_at`).

use gpui_kit::{ScrollDelta, TouchPhase};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Px of horizontal travel in one gesture that turns the page.
pub const SWIPE_AT: f32 = 80.0;
/// Px of precise wheel travel per picture with the Turn wheel.
pub const WHEEL_TURN: f32 = 120.0;

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Wheel {
    /// The wheel zooms (Ctrl+wheel too).
    #[default]
    Zoom,
    /// The wheel moves to the next and previous picture; Ctrl+wheel zooms.
    Turn,
}

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DoubleClick {
    #[default]
    ActualSize,
    FullScreen,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct GesturePrefs {
    pub wheel: Wheel,
    pub double_click: DoubleClick,
    pub swipe: bool,
}

impl Default for GesturePrefs {
    fn default() -> Self {
        GesturePrefs {
            wheel: Wheel::default(),
            double_click: DoubleClick::default(),
            swipe: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Prev,
    Next,
}

/// A pause this long between scroll events ends a gesture: Wayland sends every trackpad event as `Moved`, with no
/// start or end, and macOS keeps sending momentum as `Moved` after the fingers lift.
pub const GESTURE_GAP: Duration = Duration::from_millis(200);

/// Feeds one gesture's precise scroll deltas; answers once per gesture, at most.
#[derive(Debug, Default)]
pub struct Swipe {
    travel: (f32, f32),
    /// This gesture has answered, or ended: nothing more until the next one starts.
    done: bool,
    /// When the last event came, on the executor's clock.
    last: Option<Instant>,
}

impl Swipe {
    /// A swipe left (fingers moving left, the page turning forward) is `Next`. A gesture is horizontal when its
    /// travel across is more than twice its travel along. A gesture starts on `Started` or after `GESTURE_GAP`
    /// without events; once it answered or ended, what follows it without a gap (momentum) answers nothing.
    pub fn feed(&mut self, delta: (f32, f32), phase: TouchPhase, now: Instant) -> Option<Dir> {
        let gap = self
            .last
            .is_none_or(|t| now.saturating_duration_since(t) >= GESTURE_GAP);
        if phase == TouchPhase::Started || gap {
            *self = Swipe::default();
        }
        self.last = Some(now);
        let mut out = None;
        if !self.done {
            self.travel.0 += delta.0;
            self.travel.1 += delta.1;
            let (x, y) = self.travel;
            if x.abs() >= SWIPE_AT && x.abs() > 2.0 * y.abs() {
                self.done = true;
                out = Some(if x < 0.0 { Dir::Next } else { Dir::Prev });
            }
        }
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.done = true;
        }
        out
    }
}

/// The Turn wheel: one picture per notch (`ScrollDelta::Lines`), one per `WHEEL_TURN` px of precise travel.
/// Scrolling up goes back, as it does in a list.
pub fn wheel_turn(acc: &mut f32, delta: ScrollDelta) -> Option<Dir> {
    let toward = |up: f32| match up {
        d if d > 0.0 => Some(Dir::Prev),
        d if d < 0.0 => Some(Dir::Next),
        _ => None,
    };
    match delta {
        ScrollDelta::Lines(p) => toward(if p.y == 0.0 { p.x } else { p.y }),
        ScrollDelta::Pixels(p) => {
            *acc += p.y.as_f32();
            if acc.abs() < WHEEL_TURN {
                return None;
            }
            let dir = toward(*acc);
            *acc = 0.0;
            dir
        }
    }
}
