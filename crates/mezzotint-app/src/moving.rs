//! Moving grids (design 2026-12-11): animated pictures playing in the grids, and gallery covers taking turns. The
//! rules are here, pure where they can be; `Thumbs` holds a grid's players, the Galleries grid its covers' turns.
//! Both run on the executor's clock, never `Instant::now`, and both stand still in a test build unless a test asks
//! (`QaKnobs::moving`), so a screenshot never depends on time.

use crate::privacy::Reveal;
use crate::thumbs::{Item, Thumbs};
use gpui_kit::{App, Entity, IntoElement, ParentElement, Styled, Window, div, rems};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The most tiles playing at once in one grid.
pub const GRID_ANIMATIONS: usize = 12;
/// Frames a playing tile holds (`animation::ring_len`'s floor is 2): the ring stays small.
pub const GRID_RING: usize = 4;
/// A playing tile's frames are no bigger than its 480 px thumbnail.
pub const GRID_SIDE: u32 = 480;
/// How often a grid's players look for their next frame.
pub const TICK: Duration = Duration::from_millis(20);
/// A frame asked for and not drawn for this many ticks: the grid isn't on screen, so its players let go.
pub const UNDRAWN_TICKS: u32 = 25;
/// One gallery's cover moves to its next picture this often, each on screen in turn.
pub const ROTATE_EVERY: Duration = Duration::from_secs(8);
/// The crossfade from one cover to the next.
pub const FADE: Duration = Duration::from_millis(400);
/// A crossfade's frames.
pub const FADE_STEP: Duration = Duration::from_millis(16);

/// Settings › Browsing's **Play animations in grids** (`prefs.json` `appearance.gridAnimations`).
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GridPlay {
    /// The tile under the pointer plays.
    #[default]
    Hover,
    /// Every animated tile on screen plays, `GRID_ANIMATIONS` at most.
    Always,
}

impl GridPlay {
    pub const ALL: [GridPlay; 2] = [GridPlay::Hover, GridPlay::Always];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            GridPlay::Hover => "On hover",
            GridPlay::Always => "Always",
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            GridPlay::Hover => "hover",
            GridPlay::Always => "always",
        }
    }
}

/// The root's word, set each frame it draws: true under the cover, while locked, with the viewer (or a slideshow)
/// up and off the grids. Nothing moves then.
#[derive(Clone, Copy, Default)]
pub struct Still(pub bool);

impl gpui_kit::Global for Still {}

/// A test build stands still unless a test asks for motion (`QaKnobs::moving`); a shipped build never does.
#[must_use]
#[cfg_attr(not(feature = "test-support"), allow(unused_variables))]
pub fn frozen(cx: &App) -> bool {
    #[cfg(feature = "test-support")]
    return !cx.try_global::<crate::thumbs::QaKnobs>().is_some_and(|k| k.moving);
    #[cfg(not(feature = "test-support"))]
    false
}

/// Whether a grid stands still now: frozen, the window not in front, or the root says so (`Still`).
#[must_use]
pub fn paused(cx: &App, window_active: bool) -> bool {
    paused_when(frozen(cx), window_active, cx.try_global::<Still>().is_some_and(|s| s.0))
}

/// `paused`'s rule, pure.
#[must_use]
pub fn paused_when(frozen: bool, window_active: bool, still: bool) -> bool {
    frozen || !window_active || still
}

/// The tiles that play: none while paused or under Reduce motion; On hover, the tile under the pointer when it
/// animates; Always, the first `GRID_ANIMATIONS` animated tiles on screen (`animated`, nearest the top first).
#[must_use]
pub fn playing<T: Clone + PartialEq>(
    mode: GridPlay,
    paused: bool,
    reduce_motion: bool,
    hovered: Option<&T>,
    animated: &[T],
) -> Vec<T> {
    if paused || reduce_motion {
        return Vec::new();
    }
    match mode {
        GridPlay::Hover => hovered.filter(|h| animated.contains(h)).cloned().into_iter().collect(),
        GridPlay::Always => animated.iter().take(GRID_ANIMATIONS).cloned().collect(),
    }
}

/// Which of the `n` galleries on screen moves its cover at turn `step`: each in turn, top to bottom and round again,
/// one every `ROTATE_EVERY`, so no two covers move together.
#[must_use]
pub fn turn(step: u64, n: usize) -> Option<usize> {
    let n64 = u64::try_from(n).ok().filter(|&n| n > 0)?;
    usize::try_from(step % n64).ok()
}

/// The picture after `now` in gallery order (round to the first again) whose thumbnails are made (`ready`); none
/// when no other picture has them.
#[must_use]
pub fn next_cover<'a>(files: &'a [String], now: &str, ready: impl Fn(&str) -> bool) -> Option<&'a str> {
    let at = files.iter().position(|f| f == now).map_or(0, |i| i + 1);
    (0..files.len())
        .map(|k| files[(at + k) % files.len()].as_str())
        .find(|f| *f != now && ready(f))
}

/// The old cover's opacity `elapsed` into a crossfade, 1 to 0 over `FADE`; none once it is over, and none at all
/// under Reduce motion (a cut).
#[must_use]
pub fn fade_left(elapsed: Duration, reduce_motion: bool) -> Option<f32> {
    (!reduce_motion && elapsed < FADE).then(|| 1. - elapsed.as_secs_f32() / FADE.as_secs_f32())
}

/// A grid's tiles on screen, top first as (position, picture), to its players: what `playing` says plays, the rest
/// let go. Hover keeps its one per-tile state (`Reveal::track`) only while it can start a tile.
pub fn play_grid(
    thumbs: &Entity<Thumbs>,
    reveal: &mut Reveal,
    on_screen: &[(usize, Item)],
    window: &Window,
    cx: &mut App,
) {
    if !thumbs.read(cx).any_animated() {
        reveal.track = false;
        return;
    }
    // under thumbnail blur only the revealed tile may show itself, so only it plays
    let mode = if reveal.blur {
        GridPlay::Hover
    } else {
        crate::look::current(cx).grid_animations
    };
    let (paused, reduce) = (paused(cx, window.is_window_active()), cx.reduce_motion());
    reveal.track = mode == GridPlay::Hover && !paused && !reduce;
    let hovered = reveal
        .hovered()
        .and_then(|h| on_screen.iter().find(|(at, _)| *at == h))
        .map(|(_, i)| i.clone());
    thumbs.update(cx, |t, cx| {
        let animated: Vec<Item> = on_screen
            .iter()
            .filter(|(_, i)| t.animated(&i.0, &i.1))
            .map(|(_, i)| i.clone())
            .collect();
        let play = playing(mode, paused, reduce, hovered.as_ref(), &animated);
        t.play(&play, cx);
    });
}

/// The galleries whose covers moved, in memory only: nothing here is ever saved.
#[derive(Default)]
pub struct Covers {
    /// By gallery: (the listed cover it stands in for, the picture shown). A listed cover that changed (the owner
    /// chose one, the first picture went) ends the stand-in.
    pub shown: HashMap<String, (String, String)>,
    /// The turns taken.
    pub step: u64,
    /// The next cover, shown once its thumbnail has loaded: (gallery, picture).
    pub next: Option<(String, String)>,
    /// The crossfade: (gallery, the cover it leaves, when it began).
    pub fade: Option<(String, String, Instant)>,
}

impl Covers {
    /// The cover gallery `gallery` shows now, `listed` being the one the library lists.
    #[must_use]
    pub fn cover<'a>(&'a self, gallery: &str, listed: &'a str) -> &'a str {
        match self.shown.get(gallery) {
            Some((base, file)) if base == listed => file,
            _ => listed,
        }
    }
}

/// The ▶ on an animated tile, in its top corner, on the star's dark chip (readable on any picture).
#[must_use]
pub fn badge() -> impl IntoElement {
    div()
        .absolute()
        .top_1p5()
        .left_1p5()
        .size(rems(1.25))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(crate::look::STAR_CHIP)
        .text_color(crate::look::STAR_ON_CHIP)
        .child(gpui_kit::component::Icon::new(gpui_kit::assets::IconName::Play).size(rems(0.75)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_plays_at_most_twelve_nearest_the_top() {
        let on_screen: Vec<u32> = (0..30).collect();
        let p = playing(GridPlay::Always, false, false, None, &on_screen);
        assert_eq!(p, (0..12).collect::<Vec<_>>());
        assert_eq!(GRID_ANIMATIONS, 12);
    }

    #[test]
    fn on_hover_plays_only_the_hovered_animated_tile() {
        let animated = [3, 5];
        assert_eq!(playing(GridPlay::Hover, false, false, Some(&5), &animated), [5]);
        assert_eq!(
            playing(GridPlay::Hover, false, false, Some(&4), &animated),
            [] as [i32; 0],
            "a still"
        );
        assert_eq!(playing(GridPlay::Hover, false, false, None, &animated), [] as [i32; 0]);
    }

    #[test]
    fn reduce_motion_and_pauses_play_nothing() {
        let animated = [1, 2];
        for (paused, reduce) in [(true, false), (false, true), (true, true)] {
            assert_eq!(
                playing(GridPlay::Always, paused, reduce, Some(&1), &animated),
                [] as [i32; 0]
            );
            assert_eq!(
                playing(GridPlay::Hover, paused, reduce, Some(&1), &animated),
                [] as [i32; 0]
            );
        }
    }

    #[test]
    fn pauses_when_frozen_away_or_still() {
        assert!(!paused_when(false, true, false));
        assert!(paused_when(true, true, false), "a test build");
        assert!(paused_when(false, false, false), "the window not in front");
        assert!(
            paused_when(false, true, true),
            "covered, locked, a slideshow, off the grids"
        );
    }

    #[test]
    fn turns_are_staggered_one_at_a_time() {
        assert_eq!(turn(0, 0), None);
        let turns: Vec<_> = (0..7).map(|s| turn(s, 3).unwrap()).collect();
        assert_eq!(turns, [0, 1, 2, 0, 1, 2, 0], "each in turn, never two at once");
    }

    #[test]
    fn next_cover_skips_pictures_without_thumbnails_and_wraps() {
        let files: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(next_cover(&files, "a", |_| true), Some("b"));
        assert_eq!(next_cover(&files, "b", |f| f != "c"), Some("d"));
        assert_eq!(next_cover(&files, "d", |_| true), Some("a"), "round again");
        assert_eq!(next_cover(&files, "a", |f| f == "a"), None, "no other has a thumbnail");
        assert_eq!(next_cover(&files, "gone", |_| true), Some("a"));
    }

    #[test]
    fn crossfade_runs_its_course_or_cuts() {
        assert_eq!(fade_left(Duration::ZERO, false), Some(1.));
        assert!(fade_left(FADE / 2, false).is_some_and(|o| (o - 0.5).abs() < 0.01));
        assert_eq!(fade_left(FADE, false), None);
        assert_eq!(fade_left(Duration::ZERO, true), None, "Reduce motion cuts");
    }

    #[test]
    fn a_stand_in_ends_when_the_listed_cover_changes() {
        let mut c = Covers::default();
        c.shown.insert("g".into(), ("a".into(), "b".into()));
        assert_eq!(c.cover("g", "a"), "b");
        assert_eq!(c.cover("g", "pinned"), "pinned", "the owner chose a cover");
        assert_eq!(c.cover("other", "x"), "x");
    }

    #[test]
    fn grid_frames_are_bounded() {
        // every playing tile's ring at its largest: about 44 MiB a grid
        let bytes = GRID_ANIMATIONS as u64 * GRID_RING as u64 * u64::from(GRID_SIDE).pow(2) * 4;
        assert!(bytes <= 48 << 20, "{bytes}");
    }
}
