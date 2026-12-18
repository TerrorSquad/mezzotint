//! The full-size viewer: one picture at a time with zoom, pan, a filmstrip, a details panel and the viewer keys.

use crate::actions::{AcceptSuggestion, DismissSuggestion};
use crate::actions::{
    AddBlur, AnimNext, AnimPrev, AnimToggle, CopyShown, CycleFit, Details, Escape, Faster, First, FlipView, Fullscreen,
    Group, HideControls, KeepShown, Last, LikeThisShown, Next, NextGallery, NextMode, NextTransition, OpenMenu,
    OpenSourceShown, PlayPause, Prev, PrevGallery, RateShown, RotateCcw, RotateCw, SetAsideShown, SetCoverShown,
    ShowKeys, ShowLocation, Slower, Star, StripDown, StripUp, TagShown, ToggleLoop, ToggleShuffle, ToggleSidebar,
    VIEWER, VIEWER_MENU, VIEWER_STRIP, cheat_rows,
};
use crate::animation::{Format, Frames, animated};
use crate::chrome;
use crate::clipboard::CopyAsk;
use crate::customise;
use crate::gestures::{Dir, DoubleClick, GesturePrefs, Swipe, Wheel, wheel_turn};
use crate::going_through::{Id, Pass};
use crate::listing::{date_label, web_page};
use crate::look::{self, Accent};
use crate::picture_facts::{self, Facts};
use crate::pictures::Item;
use crate::preload::{Budget, Kind, MAX_DECODED, MAX_PIXELS};
use crate::privacy::{Reveal, pointer_watch};
use crate::reading::{Mode, SpreadPrefs, spread_of, spread_pages};
use crate::schedule::near_to_far;
use crate::settings::{Labels, ORDERS, TRANSITIONS, speed_step, step_interval};
use crate::showme;
use crate::slideshow::{
    Bars, Clock, OpensAt, Order, Sequence, SlidePrefs, Tick, Transition, fade_alpha, fade_ms, ken_burns, look_ahead,
    speed_label,
};
use crate::strip_view::{PAGE, Strip};
use crate::suggest_view::Offers;
use crate::tag_editor::{TagAsk, TagTarget, chip};
use crate::thumbs::{Thumbs, Tile, render_image};
use crate::undo::EditRequest;
use crate::zoom::{Fit, Orient, View, WHEEL_LINE, carried, fitted, oriented, pan, wheel_factor, zoom_at};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IndexPath, Sizable as _, ThemeMode};
use gpui_kit::component::{VirtualListScrollHandle, h_virtual_list};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, AppContext as _, AsyncApp, Bounds, Context, Entity, EventEmitter,
    FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, NavigationDirection, ObjectFit, ParentElement as _, PinchEvent, Pixels, Point,
    Render, RenderImage, Role, ScrollEvent, ScrollStrategy, SharedString, Size, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Subscription, Task, TestSupportExt as _, WeakEntity, Window, anchored, canvas,
    deferred, div, img, linear_color_stop, linear_gradient, px, relative, rems, size,
};
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use mezzotint_core::edits::Edit;
use mezzotint_core::gallery::{is_video, size_label};
use mezzotint_core::key::KeyState;
use mezzotint_core::labels::Rated;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::meta_read::PictureMeta;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::places::{Place, PlaceWriter};
use mezzotint_core::seen::SeenWriter;
use mezzotint_core::thumbs::{Size as ThumbSize, decode_oriented};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The largest side a GPU texture takes everywhere; bigger pictures are shown downscaled to it.
pub const MAX_TEXTURE: u32 = 8192;
/// A filmstrip tile's side, and the strip's height around it.
const STRIP_TILE: f32 = 64.0;
const STRIP_GAP: f32 = 4.0;
/// Filmstrip thumbnails kept decoded (and their placeholders): a strip shows a few dozen at most.
const STRIP_CAP: (usize, usize) = (120, 2000);
/// Ken Burns' scale over fit and offset (fractions of the fitted picture).
pub type KenBurns = (f32, (f32, f32));
/// The picture as it sits at fit: no Ken Burns.
const NO_KEN_BURNS: KenBurns = (1.0, (0.0, 0.0));
pub const ENCRYPTED_VIDEO: &str = "This video is encrypted and can't be played here yet";
/// How long "Order: …" stays in the top bar after an order change.
pub const NOTE_FOR: Duration = Duration::from_secs(2);
/// How often the slideshow clock looks at the time (about a frame).
pub const TICK: Duration = Duration::from_millis(16);
/// How long the pointer rests before the bars fade, while a show plays or in full screen.
pub const IDLE_AFTER: Duration = Duration::from_millis(2500);
/// The bars' fade in and out; the fade out ends at `IDLE_AFTER`.
pub const BARS_FADE: Duration = Duration::from_millis(150);
/// How long a click on the picture waits before it shows or hides the bars: past a double-click's interval (400 ms on
/// Linux, the system's on macOS, 500 ms by default there), so a double-click never toggles them on its way.
pub const CLICK_WAIT: Duration = Duration::from_millis(500);
/// How far the pointer may move between press and release for it to be a click, not a pan (GPUI's own double-click
/// distance).
const CLICK_SLOP: Pixels = px(5.0);
/// The overlay bars' scrims fade to clear over this height (the top bar's controls sit in its first half).
const SCRIM: f32 = 96.0;
const BAR: f32 = 48.0;

/// The slideshow chip's popover: the controls that keep their own state, made when it opens (as Settings makes its
/// own), so a closed popover costs nothing.
struct SlideMenu {
    speed: Entity<SliderState>,
    order: Entity<Labels>,
    transition: Entity<Labels>,
    /// A key changed the prefs while it's open: its controls catch up on the next frame. Never set by its own
    /// controls, which already show the change (and whose events may land after that frame).
    stale: bool,
    _watch: Vec<Subscription>,
}

/// What a viewer opens on.
pub struct Opening {
    /// The grid's shown order.
    pub items: Arc<Vec<Item>>,
    pub index: usize,
    /// The galleries grid's shown folder names, when opened from a gallery (for Shift+← →).
    pub gallery_names: Option<Arc<Vec<String>>>,
    pub blur: bool,
    pub prefs: SlidePrefs,
    /// Opens playing (a Slideshow button), not on a tile click.
    pub play: bool,
    /// The grid's title (the gallery's, "Starred", the Play label): shown in the top bar, never in the window title.
    pub title: String,
    /// Each gallery's first source address, for a picture with no page of its own.
    pub sources: Arc<HashMap<String, String>>,
}

pub enum ViewerEvent {
    /// Closed on this item (an index into `items`): the grid scrolls to it.
    Close(usize),
    /// P: this picture's star should now be `on`; the grid saves it, as its own star does.
    Star { gallery: String, file: String, on: bool },
    /// Shift+← →: open this gallery's viewer at its first picture.
    Gallery(String),
    /// A slideshow setting changed: the app saves it.
    Prefs(SlidePrefs),
    /// Shift+F: the app toggles full screen, so it knows the person took it over.
    Fullscreen,
    /// More like this picture: the app closes the viewer and shows the look search's hits.
    LikeThis { gallery: String, file: String },
    /// A tag in the details was clicked: the viewer closes and the grid searches `tag:<tag>`.
    SearchTag(String),
    /// **Go to gallery**: the app closes the viewer and opens this picture's gallery with it in view.
    GoGallery { gallery: String, file: String },
    /// The View menu's spread switches changed: the app saves them.
    Spread(SpreadPrefs),
    /// B: the sidebar, folded away while the viewer shows, comes back (or goes again).
    Sidebar,
    /// **Add a blur**'s box, in fractions of the upright picture: the app hides it.
    AddBlur {
        gallery: String,
        file: String,
        rect: [f32; 4],
    },
    /// **Remove a blur**'s click landed on area `index`: the app takes it away.
    RemoveBlur {
        gallery: String,
        file: String,
        index: usize,
    },
    /// Something asked for can't happen now: the app says why in its toast.
    Refused(&'static str),
    /// A pass ended (**Apply**, **Forget the changes**, or **Apply** reading Close): the app lets the viewer go, then
    /// applies the pass's marks as one batch when there are any (a picture gone meanwhile left out).
    PassDone(Option<Pass>),
}

/// **Add a blur** or **Remove a blur** waiting for the pointer: Add's box from where the press began to where the
/// pointer is (in the window), once pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlurEdit {
    Add(Option<(Point<Pixels>, Point<Pixels>)>),
    Remove,
}

/// `p` moved inside `b`: a box dragged past the stage's edge stops at it.
fn clamp_to(b: Bounds<Pixels>, p: Point<Pixels>) -> Point<Pixels> {
    let max = b.origin + gpui_kit::point(b.size.width, b.size.height);
    gpui_kit::point(
        p.x.clamp(b.origin.x, max.x - px(1.)),
        p.y.clamp(b.origin.y, max.y - px(1.)),
    )
}

/// A point in fractions of the picture as drawn, turned back to the upright picture's (mirrored first, then turned
/// clockwise is how `o` draws it).
#[must_use]
pub fn unturned(o: Orient, (mut u, mut v): (f32, f32)) -> (f32, f32) {
    for _ in 0..o.quarter_turns % 4 {
        (u, v) = (v, 1.0 - u);
    }
    if o.mirrored { (1.0 - u, v) } else { (u, v) }
}

/// The other way: a point of the upright picture where `o` draws it.
#[must_use]
pub fn turned_point(o: Orient, (mut x, y): (f32, f32)) -> (f32, f32) {
    if o.mirrored {
        x = 1.0 - x;
    }
    let (mut x, mut y) = (x, y);
    for _ in 0..o.quarter_turns % 4 {
        (x, y) = (1.0 - y, x);
    }
    (x, y)
}

#[allow(clippy::struct_excessive_bools)] // independent switches, not states of one thing
pub struct Viewer {
    /// The grid's shown order when it opened.
    pub items: Arc<Vec<Item>>,
    pub index: usize,
    pub fit: Fit,
    pub view: View,
    pub details: bool,
    /// `H`'s pin: false keeps the bars hidden whatever the pointer does.
    pub controls: bool,
    /// The pointer has rested while the bars auto-hide (playing, or full screen): they're hidden until it moves.
    pub idle: bool,
    /// Sets `idle` once the pointer has rested `IDLE_AFTER`; dropped (so stopped) when it moves or rests on a bar.
    idle_timer: Option<Task<()>>,
    /// The bars are fading out, in the last `BARS_FADE` before `idle`.
    bars_fading: bool,
    /// Counts each fade in or out, keying the fade's animation so each one starts afresh.
    bars_generation: usize,
    /// The pointer is over a bar: they stay while it is.
    over_bar: bool,
    /// The window was in full screen at the last frame.
    fullscreen: bool,
    slide_menu: Option<SlideMenu>,
    title: SharedString,
    pub key_list: bool,
    /// Zoomed or dragged by hand: the view stays where it was put instead of following `fit`.
    pub zoomed: bool,
    /// Zoom when you move on: Keep. The size of the picture the hand zoom was made on, until the next picture's size
    /// is known and the view is carried over to it (`zoom::carried`).
    carry_from: Option<(u32, u32)>,
    pub focus: FocusHandle,
    pub strip: Entity<Thumbs>,
    /// Blur for the filmstrip's thumbnails, as for the grids.
    pub reveal: Reveal,
    pub prefs: SlidePrefs,
    pub playing: bool,
    /// Seeds the shuffle; tests set it before pressing S or O.
    pub seed: u64,
    /// The order ← →, Home End, the filmstrip and the slideshow follow.
    sequence: Sequence,
    /// "Order: …" after an order change, and the timer that takes it away.
    note: Option<(String, Task<()>)>,
    _activation: Subscription,
    /// The galleries grid's shown folder names, when opened from a gallery (for Shift+← →).
    gallery_names: Option<Arc<Vec<String>>>,
    lib: Arc<OpenLibrary>,
    /// Decoded pictures by index and kind, bounded by count and pixels. Paused it holds the current picture and its
    /// neighbours (and the current 960 px thumbnail until the full size comes); playing, the pictures coming up.
    cache: Budget<(usize, Kind), Arc<RenderImage>>,
    /// Decodes running. Dropping one cancels it: moving on never leaves stale work queued.
    loads: HashMap<(usize, Kind), Task<()>>,
    /// The pixels each decode actually came back with: the estimates use them over the listed sizes, so one that
    /// came back too big for the budget isn't asked for again while it still doesn't fit.
    sizes: HashMap<(usize, Kind), u64>,
    /// Decodes that failed: never asked for again, never ready.
    failed: HashMap<(usize, Kind), String>,
    max_in_flight: usize,
    /// Decodes (full size and thumbnails) that actually ran, a test hook: cancelled ones never count.
    pub decodes: Arc<AtomicUsize>,
    /// Images put into the cache, and images handed to `drop_image`: test hooks for "everything let go is dropped".
    pub kept: Arc<AtomicUsize>,
    pub dropped: Arc<AtomicUsize>,
    clock: Clock,
    /// Drives the clock and the fade while either runs; dropped (so stopped) otherwise.
    ticker: Option<Task<()>>,
    /// The executor's time at the last tick: what the fade is drawn at.
    now: Instant,
    /// The picture fading out under the new one: its index, image, start, length in ms and Ken Burns' place (it
    /// fades out where it was, not at fit).
    leaving: Option<(usize, Arc<RenderImage>, Instant, u32, KenBurns)>,
    /// Ken Burns' place as last drawn, with the picture's index: what the leaving picture keeps.
    kb_drawn: Option<(usize, KenBurns)>,
    /// Where a pause stopped Ken Burns (the picture's index and its progress): held while paused, carried on from
    /// when the show plays again.
    kb_from: Option<(usize, f32)>,
    /// Where Ken Burns aims in each picture (`focus::focus`), by content id and the turn it was worked out under:
    /// memory only, the oldest let go past `FOCUS_KEPT`, gone with the viewer.
    aims: HashMap<(String, Orient), (f32, f32)>,
    focus_order: VecDeque<(String, Orient)>,
    /// Focus points being worked out, off the UI thread; dropping one cancels it.
    focusing: HashMap<(String, Orient), Task<()>>,
    /// Images let go, dropped from the GPU atlas on the next frame (one may still be painted in this one).
    evicted: Vec<Arc<RenderImage>>,
    /// Pictures moved off but still decoded: they leave the GPU atlas next frame, so it holds what's on screen rather
    /// than the whole cache, and go back in if shown again.
    unshown: Vec<Arc<RenderImage>>,
    /// The edged copies of small pictures drawn (`Edged`).
    edged: RefCell<Edged>,
    /// The current picture has been drawn. The show moves on only then, so the clock follows
    /// the frames: an unmapped or minimised window draws nothing, so nothing advances and nothing piles up undropped.
    drawn: bool,
    filmstrip_scroll: VirtualListScrollHandle,
    strip_sizes: Rc<Vec<Size<Pixels>>>,
    /// The picture area, as laid out last frame.
    pub area: Bounds<Pixels>,
    /// Where the pointer was at the last drag step.
    drag: Option<Point<Pixels>>,
    /// **Add a blur** or **Remove a blur** waiting for the pointer (Esc ends it; moving on to another picture too).
    pub blur_edit: Option<BlurEdit>,
    /// Where a left press on the stage began: a release near it is a click, which shows or hides the bars.
    press: Option<Point<Pixels>>,
    /// A click's bar toggle, waiting out `CLICK_WAIT` so the second click of a double-click can cancel it.
    click_toggle: Option<Task<()>>,
    sources: Arc<HashMap<String, String>>,
    /// The right-click menu, open at this point in the window.
    pub menu: Option<Point<Pixels>>,
    /// The menu's highlighted row (arrow keys and Enter), an index into `VIEWER_MENU`.
    pub menu_row: usize,
    /// The rows the open menu lists: `VIEWER_MENU`, or the More button's.
    menu_list: Vec<&'static str>,
    /// The menu has the keyboard while open; the viewer has it again when it closes.
    menu_focus: FocusHandle,
    /// Each tagged picture's tags by (gallery, file), for the details: read when it opens and after each edit.
    pub tags: Arc<HashMap<(String, String), Vec<String>>>,
    /// Each rated picture's rating by file name: read when it opens and after each edit.
    pub ratings: Arc<HashMap<String, u8>>,
    /// Where each picture shown is marked seen (the app's writer); none in a viewer built bare.
    pub seen: Option<Arc<SeenWriter>>,
    /// Where a gallery's own viewer records its place (the picture shown and the mode); none for a mix, Starred, a
    /// search or a look's results.
    pub places: Option<Arc<PlaceWriter>>,
    /// Opened over a gallery's own grid: Go to gallery isn't offered, it would go nowhere.
    pub in_gallery: bool,
    /// The picture on screen's animation, playing or paused.
    anim: Option<Anim>,
    /// Pictures whose bytes are an animation, by index: their full-size decode looks, off the UI thread.
    animated: HashMap<usize, Format>,
    /// Starting the animation of this picture (its bytes read again, the decoder thread started); dropping it cancels.
    anim_start: Option<(usize, Task<()>)>,
    /// The animation's one timer: the frame's delay, or a `TICK` while a frame is awaited.
    anim_timer: Option<Task<()>>,
    /// The window is the active one: an inactive window's animation waits.
    active: bool,
    /// What the wheel, a double-click and a swipe do (Settings' Viewer section); the app keeps it current.
    pub gestures: GesturePrefs,
    /// How each picture is turned by hand (by index), until the viewer closes. Memory only.
    orients: HashMap<usize, Orient>,
    /// The orientation each decoded picture in the cache was made with: one that isn't the picture's now is decoded
    /// again, and shows meanwhile.
    /// How each held picture was made: its turn, and for the strip the width it was decoded for.
    made: HashMap<(usize, Kind), (Orient, u32, u64)>,
    /// Quick-hide's cover paused the viewer: an animation that starts now starts paused, until the person acts.
    hold_anim: bool,
    /// Pictures whose animation failed: they stay stills, never read and tried again.
    anim_failed: std::collections::HashSet<usize>,
    /// The scroll gesture under way, for the swipe.
    swipe: Swipe,
    /// Precise wheel travel not yet worth a picture (the Turn wheel).
    wheel_acc: f32,
    /// One picture, a two-page spread or the vertical strip: memory only, Single each time the viewer opens.
    mode: Mode,
    /// How a spread pairs and reads (the View menu's switches); the app keeps it current.
    pub spread: SpreadPrefs,
    /// The spread page the pointer is over (an item index): the picture actions act on it.
    hover_side: Option<bool>,
    /// The vertical strip's layout and scroll.
    reading: Strip,
    /// The View menu is open.
    view_menu: bool,
    /// The window's scale factor at the last frame: the strip decodes at its width in device pixels.
    scale: f32,
    /// What the details panel shows about the picture it is open on: read only while it is open, dropped on the
    /// next picture, the panel's close and the cover. Memory only.
    facts: Option<Facts>,
    /// Counts the details panel's metadata reads, a test hook.
    pub meta_reads: Arc<AtomicUsize>,
    /// **Go through one by one**: what was decided for each picture, in memory until **Apply**.
    pub pass: Option<Pass>,
    /// The pass's summary card is up (its last picture, **Done**, or Esc with a mark).
    pub pass_card: bool,
    /// The card's **Apply** button, which has the keyboard while the card is up (Enter applies).
    pub apply_focus: FocusHandle,
    /// The card's **Keep going** and **Forget the changes**, for Tab and Enter.
    card_focus: [FocusHandle; 2],
    /// The card came up from elsewhere (**Done**, or a move the pass held): Apply takes the keyboard from wherever it
    /// was on the next frame.
    card_wants_focus: bool,
}

/// The picture on screen's animation.
struct Anim {
    index: usize,
    frames: Frames,
    paused: bool,
    /// The frame's time ran out before the next one was decoded (or drawn): the timer looks again each `TICK`.
    late: bool,
    /// The frame shown has been drawn. It moves on only then, as the slideshow does: a window that draws nothing
    /// lets nothing pile up for the atlas.
    drawn: bool,
}

impl EventEmitter<ViewerEvent> for Viewer {}
impl EventEmitter<EditRequest> for Viewer {}
impl EventEmitter<TagAsk> for Viewer {}
impl EventEmitter<CopyAsk> for Viewer {}
impl EventEmitter<crate::upscale_view::UpscaleAsk> for Viewer {}

impl Offers for Viewer {
    /// One `PictureTags` edit at once, through the app's `apply_edit` (it undoes, with a toast). During a pass the
    /// word joins the picture's mark instead, written only by **Apply** (a write now would be overwritten by it).
    fn accept(&mut self, word: &str, _: &mut Window, cx: &mut Context<Self>) {
        let Some((g, f, tags)) = self.facts_picture() else {
            return;
        };
        let new = mezzotint_core::organise::clean_tags(tags.iter().map(String::as_str).chain([word]));
        if new != tags {
            if let Some(pass) = &mut self.pass {
                pass.set_tags(&(g, f), new);
            } else {
                cx.emit(EditRequest(Edit::PictureTags(vec![(g, f, new)])));
            }
        }
        self.unoffer(word, cx);
    }

    /// Hidden for this picture until the session ends.
    fn dismiss(&mut self, word: &str, cx: &mut Context<Self>) {
        let Some((g, f, _)) = self.facts_picture() else { return };
        if let Some(s) = crate::suggest_view::current(cx).and_then(|s| s.upgrade()) {
            s.dismiss(&[(g, f)], word);
        }
        self.unoffer(word, cx);
    }
}

/// The toast for a change a pass can't hold as a mark (a cover, an upscale): it would be written at once.
pub const PASS_REFUSES: &str = "Finish going through first.";

/// What hides a decode's faces before it is drawn (`face_blur::apply` for its picture), upright and shrunk.
pub type Hide<'a> = &'a dyn Fn(&mut RgbaImage);

/// Decodes a full-size picture upright, shrunk to fit `MAX_TEXTURE` when bigger, its faces hidden by `hide`. Runs on
/// a background thread.
pub fn decode_full(bytes: Vec<u8>, hide: Hide<'_>) -> Result<Arc<RenderImage>, LibraryError> {
    decode_turned(bytes, Orient::default(), hide)
}

/// `decode_full`, then turned and mirrored by hand as `o` says (after the shrink, so there is less to turn).
pub fn decode_turned(bytes: Vec<u8>, o: Orient, hide: Hide<'_>) -> Result<Arc<RenderImage>, LibraryError> {
    Ok(turned(fit_texture(decode_oriented(bytes)?), o, hide))
}

/// An upright picture hidden by `hide`, then turned as `o` says, ready to draw.
fn turned(img: DynamicImage, o: Orient, hide: Hide<'_>) -> Arc<RenderImage> {
    let mut img = img.into_rgba8();
    hide(&mut img);
    render_image(oriented(img, o))
}

pub(crate) fn fit_texture(img: DynamicImage) -> DynamicImage {
    if img.width() > MAX_TEXTURE || img.height() > MAX_TEXTURE {
        // `resize` keeps the aspect ratio and fits inside the box
        img.resize(MAX_TEXTURE, MAX_TEXTURE, FilterType::Triangle)
    } else {
        img
    }
}

/// The size the view lays out: the decoded picture's; else the listed size, turned to the preview's orientation
/// (the listed size is the file's before its EXIF rotation, the preview is drawn after it) and kept for its full
/// pixels so 1:1 doesn't jump when the full size arrives; else the preview's; else the listed one.
#[must_use]
pub fn layout_dims(
    full: Option<(u32, u32)>,
    preview: Option<(u32, u32)>,
    listed: Option<(u32, u32)>,
) -> Option<(u32, u32)> {
    match (full, preview, listed) {
        (Some(f), _, _) => Some(f),
        (None, Some((pw, ph)), Some((w, h))) if (pw > ph) != (w > h) && pw != ph && w != h => Some((h, w)),
        (None, Some(_), Some(l)) => Some(l),
        (None, p, l) => p.or(l),
    }
}

/// The pixels a decode of a picture listed `w × h` will hold: the full size fitted inside `MAX_TEXTURE` (as
/// `decode_full`), or the thumbnail at 960 px wide, never enlarged, height rounded (as the thumbnails are made).
/// Unknown sizes count as the largest the kind can be, so they never squeeze past the budget.
#[must_use]
pub fn decoded_pixels(listed: Option<(u32, u32)>, kind: Kind) -> u64 {
    let Some((w, h)) = listed.map(|(w, h)| (u64::from(w.max(1)), u64::from(h.max(1)))) else {
        let cap = u64::from(if kind == Kind::Thumb { 960 } else { MAX_TEXTURE });
        return cap * cap;
    };
    let rounded = |a: u64, num: u64, den: u64| ((a * num * 2 + den) / (den * 2)).max(1);
    match kind {
        Kind::Thumb if w > 960 => 960 * rounded(h, 960, w),
        Kind::Thumb => w * h,
        // `strip_pixels` knows the strip's width; at most the full size
        Kind::Full | Kind::Strip => {
            let (side, cap) = (w.max(h), u64::from(MAX_TEXTURE));
            if side > cap {
                rounded(w, cap, side) * rounded(h, cap, side)
            } else {
                w * h
            }
        }
    }
}

/// The pixels a strip decode of a picture listed `w × h` holds: at most `width` wide and `MAX_TEXTURE` tall,
/// never enlarged (as `decode_strip`); an unknown size counts as square at the strip's width.
#[must_use]
pub fn strip_pixels(listed: Option<(u32, u32)>, width: u32) -> u64 {
    let Some((w, h)) = listed.filter(|&(w, h)| w > 0 && h > 0) else {
        return u64::from(width) * u64::from(width);
    };
    let s = (f64::from(width) / f64::from(w))
        .min(f64::from(MAX_TEXTURE) / f64::from(h))
        .min(1.0);
    // sides far below u64's range
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let px = (f64::from(w) * s).round() as u64 * (f64::from(h) * s).round() as u64;
    px
}

/// A strip picture: the full size shrunk to at most `width` wide (and `MAX_TEXTURE` tall) as the strip draws it,
/// then turned as `o` says. Runs on a background thread.
pub fn decode_strip(bytes: Vec<u8>, o: Orient, width: u32, hide: Hide<'_>) -> Result<Arc<RenderImage>, LibraryError> {
    Ok(strip_of(decode_oriented(bytes)?, o, width, hide))
}

/// A picture only a decoder plugin reads (ADR 0025): through the library's decoders at most `max_side` on a side
/// (the plugin may ignore it), held to the caps. `None` when Mezzotint reads it itself or no on decoder claims it.
/// A refusal (covered, locked) is an error like any other: the viewer asks again when the cover comes down.
#[must_use]
pub fn plugin_decoded(
    lib: &OpenLibrary,
    file: &str,
    bytes: &[u8],
    max_side: Option<u32>,
) -> Option<Result<DynamicImage, LibraryError>> {
    let decoders = lib.decoders()?;
    let route = decoders.route(file, mezzotint_core::decoders::head(bytes))?;
    Some(
        decoders
            .decode(&route, bytes, max_side)
            .map(DynamicImage::ImageRgba8)
            .map_err(|e| LibraryError::NoPreview(e.to_string())),
    )
}

/// The plugin that reads a picture named `file`, by its name: the details panel's "Read by plugin <name>".
#[must_use]
pub fn read_by_plugin(lib: &OpenLibrary, file: &str) -> Option<String> {
    lib.decoders()?.route(file, &[]).map(|r| r.plugin_name)
}

fn strip_of(img: DynamicImage, o: Orient, width: u32, hide: Hide<'_>) -> Arc<RenderImage> {
    // the box before the turn, so the turned picture is at most `width` wide
    let (bw, bh) = o.dims((width.max(1), MAX_TEXTURE));
    let img = if img.width() > bw || img.height() > bh {
        img.resize(bw, bh, FilterType::Triangle)
    } else {
        img
    };
    turned(img, o, hide)
}

/// A decode: the picture, its animation format when it is one, and how it was made (its turn, the strip width, the
/// face blur key it was drawn under).
type Made = (Arc<RenderImage>, Option<Format>, (Orient, u32, u64));

/// A decoded image's size in pixels.
#[must_use]
pub fn image_size(image: &RenderImage) -> (u32, u32) {
    let s = image.size(0);
    (
        u32::try_from(s.width.0).unwrap_or(0),
        u32::try_from(s.height.0).unwrap_or(0),
    )
}

/// Small pictures' copies with their edge pixels repeated once round them. GPUI packs images up to 512 px a side
/// into shared textures, edge to edge with no gap, and samples them linearly: a picture drawn larger than its pixels
/// blends half a texel of whatever lies beside it in the atlas into its outer edge, a soft fringe that changes with
/// what else was loaded before (another picture, or nothing). The copy drawn one texel larger and clipped back
/// samples only its own pixels. A larger image gets a texture of its own, clamped at its edges, and is drawn as it
/// is. Each frame keeps the copies it drew; the rest leave the atlas.
#[derive(Default)]
struct Edged {
    drawn: HashMap<usize, Arc<RenderImage>>,
    before: HashMap<usize, Arc<RenderImage>>,
}

impl Edged {
    /// GPUI's largest side packed into a shared texture.
    const PACKED_SIDE: u32 = 512;

    fn begin(&mut self) {
        self.before = std::mem::take(&mut self.drawn);
    }

    /// The copies drawn last frame and not this one.
    fn end(&mut self) -> Vec<Arc<RenderImage>> {
        self.before.drain().map(|(_, copy)| copy).collect()
    }

    fn take(&mut self) -> Vec<Arc<RenderImage>> {
        self.begin();
        self.end()
    }

    fn copy(&mut self, image: &RenderImage) -> Arc<RenderImage> {
        let id = image.id.0;
        let copy = self.before.remove(&id).or_else(|| self.drawn.get(&id).cloned());
        let copy = copy.unwrap_or_else(|| edged(image));
        self.drawn.insert(id, copy.clone());
        copy
    }
}

/// Focus points the viewer keeps: a few hundred pairs of floats, far more than one show looks ahead.
const FOCUS_KEPT: usize = 512;

/// Where the eye goes in a picture the viewer already decoded (GPUI's BGRA frame), read in place: no second decode,
/// no copy. The whole picture, at its own size: a smaller stand-in moves the point.
fn focus_of(image: &RenderImage) -> Option<(f32, f32)> {
    let (w, h) = image_size(image);
    let bytes = image.as_bytes(0)?;
    mezzotint_core::focus::focus_with(w, h, |x, y| {
        let at = 4 * (y * w + x) as usize;
        bytes.get(at..at + 3).map_or([0; 3], |p| [p[2], p[1], p[0]])
    })
}

/// `image` with its edge pixels repeated once round it (still BGRA, as GPUI holds it).
fn edged(image: &RenderImage) -> Arc<RenderImage> {
    let (width, height) = image_size(image);
    let bytes = image.as_bytes(0).unwrap_or_default();
    let out = image::RgbaImage::from_fn(width + 2, height + 2, |col, row| {
        let col = col.saturating_sub(1).min(width - 1);
        let row = row.saturating_sub(1).min(height - 1);
        let at = 4 * (row * width + col) as usize;
        image::Rgba(bytes.get(at..at + 4).and_then(|p| p.try_into().ok()).unwrap_or([0; 4]))
    });
    Arc::new(RenderImage::new([image::Frame::new(out)]))
}

impl Viewer {
    #[allow(clippy::too_many_lines)] // every field set in one place
    pub fn new(open: Opening, lib: Arc<OpenLibrary>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Opening {
            items,
            index,
            gallery_names,
            blur,
            prefs,
            play,
            title,
            sources,
        } = open;
        // ponytail: an unseeded shuffle, so a seeded QA walk that plays a shuffled show may not replay the same order;
        // pass the app's `chance` in `Opening` when one does
        let seed = rand::random();
        // the executor's count: the machine's in the app, a fixed one in tests
        let cores = cx.background_executor().num_cpus();
        let index = index.min(items.len().saturating_sub(1));
        let sequence = Sequence::new(&items, prefs.order, index, seed);
        let strip_sizes = Rc::new(vec![size(px(STRIP_TILE + STRIP_GAP), px(STRIP_TILE)); items.len()]);
        let mut viewer = Viewer {
            items,
            index: 0,
            // a show starts at fit whatever Opens at says: Ken Burns and the fade work on the whole picture
            fit: if prefs.opens_at == OpensAt::Actual && !play {
                Fit::Actual
            } else {
                Fit::Fit
            },
            view: View::default(),
            details: false,
            controls: true,
            idle: false,
            idle_timer: None,
            bars_fading: false,
            bars_generation: 0,
            over_bar: false,
            fullscreen: window.is_fullscreen(),
            slide_menu: None,
            title: title.into(),
            key_list: false,
            zoomed: false,
            carry_from: None,
            focus: cx.focus_handle(),
            strip: cx.new(|cx| Thumbs::with_caps(lib.clone(), STRIP_CAP.0, STRIP_CAP.1).knobs(cx)),
            reveal: Reveal::new(blur, window.is_window_active()),
            prefs,
            playing: false,
            seed,
            sequence,
            note: None,
            _activation: cx.observe_window_activation(window, |v, window, cx| {
                v.reveal.set_active(window.is_window_active());
                v.active = window.is_window_active();
                v.arm_anim(cx);
                cx.notify();
            }),
            gallery_names,
            lib,
            cache: Budget::new(MAX_DECODED, MAX_PIXELS),
            loads: HashMap::new(),
            failed: HashMap::new(),
            sizes: HashMap::new(),
            // as `Thumbs`: decoding is CPU work on our own threads
            max_in_flight: cores.saturating_sub(1).max(2),
            decodes: Arc::new(AtomicUsize::new(0)),
            facts: None,
            meta_reads: Arc::new(AtomicUsize::new(0)),
            kept: Arc::new(AtomicUsize::new(0)),
            dropped: Arc::new(AtomicUsize::new(0)),
            clock: Clock::default(),
            ticker: None,
            now: cx.background_executor().now(),
            leaving: None,
            kb_drawn: None,
            kb_from: None,
            aims: HashMap::new(),
            focus_order: VecDeque::new(),
            focusing: HashMap::new(),
            evicted: Vec::new(),
            unshown: Vec::new(),
            edged: RefCell::default(),
            drawn: false,
            filmstrip_scroll: VirtualListScrollHandle::new(),
            strip_sizes,
            area: Bounds::default(),
            drag: None,
            blur_edit: None,
            press: None,
            click_toggle: None,
            sources,
            menu: None,
            menu_row: 0,
            menu_list: VIEWER_MENU.to_vec(),
            menu_focus: cx.focus_handle(),
            tags: Arc::default(),
            ratings: Arc::default(),
            seen: None,
            places: None,
            in_gallery: false,
            anim: None,
            animated: HashMap::new(),
            anim_start: None,
            anim_timer: None,
            active: window.is_window_active(),
            gestures: GesturePrefs::default(),
            orients: HashMap::new(),
            made: HashMap::new(),
            swipe: Swipe::default(),
            wheel_acc: 0.0,
            hold_anim: false,
            anim_failed: std::collections::HashSet::new(),
            mode: Mode::Single,
            spread: SpreadPrefs::default(),
            hover_side: None,
            reading: Strip::default(),
            view_menu: false,
            scale: window.scale_factor(),
            pass: None,
            pass_card: false,
            apply_focus: cx.focus_handle(),
            card_focus: [cx.focus_handle(), cx.focus_handle()],
            card_wants_focus: false,
        };
        viewer.reload_tags(cx);
        viewer.go_to(index, cx);
        if play {
            viewer.set_playing(true, cx);
        }
        viewer
    }

    /// The indexes whose full-size pictures are decoded now, in order.
    #[must_use]
    pub fn cached(&self) -> Vec<usize> {
        let mut out: Vec<usize> = (0..self.items.len())
            .filter(|&i| self.cache.contains(&(i, Kind::Full)))
            .collect();
        out.sort_unstable();
        out
    }

    /// The indexes whose pictures of `kind` are decoded now, in order.
    #[must_use]
    pub fn cached_of(&self, kind: Kind) -> Vec<usize> {
        (0..self.items.len())
            .filter(|&i| self.cache.contains(&(i, kind)))
            .collect()
    }

    /// Decoded pictures held, of any kind.
    #[must_use]
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    #[must_use]
    pub fn held_pixels(&self) -> u64 {
        self.cache.pixels()
    }

    /// A test hook for smaller bounds: what's held is let go, the next change decodes again.
    pub fn set_budget(&mut self, count: usize, pixels: u64) {
        let gone = self.cache.drain();
        self.let_go(gone);
        self.cache = Budget::new(count, pixels);
    }

    #[must_use]
    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight
    }

    /// What's painted for the current picture: its full size, else its thumbnail.
    #[must_use]
    pub fn shown_kind(&self) -> Option<Kind> {
        [Kind::Full, Kind::Thumb]
            .into_iter()
            .find(|&k| self.cache.contains(&(self.index, k)))
    }

    /// The fading-out picture's opacity, while there is one.
    #[must_use]
    pub fn leaving_alpha(&self) -> Option<f32> {
        self.leaving
            .as_ref()
            .map(|(_, _, start, ms, _)| fade_alpha(self.now.saturating_duration_since(*start), *ms))
    }

    /// The clock (or a fade) is running.
    #[must_use]
    pub fn ticking(&self) -> bool {
        self.ticker.is_some()
    }

    /// Every image the viewer holds (decoded, fading, filmstrip), handed over for the owner to drop from the atlas
    /// when the viewer goes away.
    pub fn take_images(&mut self, cx: &mut App) -> Vec<Arc<RenderImage>> {
        self.end_fade();
        self.stop_anim();
        let mut all = std::mem::take(&mut self.evicted);
        // also in the cache, drained next
        self.unshown.clear();
        all.extend(self.cache.drain());
        all.extend(self.edged.get_mut().take());
        all.extend(self.strip.update(cx, |t, _| t.take_images()));
        all
    }

    /// The current item. Only called with items: an empty viewer renders a message and starts nothing.
    fn item(&self) -> &Item {
        &self.items[self.index]
    }

    /// What the GPU atlas holds for a decoded picture while it is drawn: its edged copy when it has one (`Edged`), a
    /// test hook.
    #[must_use]
    pub fn drawn_image(&self, image: &Arc<RenderImage>) -> Arc<RenderImage> {
        let edged = self.edged.borrow();
        edged.drawn.get(&image.id.0).cloned().unwrap_or_else(|| image.clone())
    }

    /// A decoded picture, a test hook for what the GPU atlas holds.
    #[must_use]
    pub fn cached_image(&self, i: usize, kind: Kind) -> Option<Arc<RenderImage>> {
        self.cache.get(&(i, kind)).cloned()
    }

    /// Decodes running now (full size and thumbnails).
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.loads.len()
    }

    /// Images let go from the cache leave the atlas next frame, except the fading one: it's still painted, and the
    /// fade's end lets it go.
    fn let_go(&mut self, gone: Vec<Arc<RenderImage>>) {
        for img in gone {
            if !self.leaving.as_ref().is_some_and(|l| Arc::ptr_eq(&l.1, &img)) {
                self.evicted.push(img);
            }
        }
    }

    /// Never evicted: what's on screen now and what's fading out.
    fn pinned(&self) -> Vec<(usize, Kind)> {
        match self.mode {
            Mode::Single => {}
            // the strip's current picture only: what's on screen beside it fits the budget or waits
            Mode::Strip => return vec![(self.index, Kind::Strip)],
            Mode::Spread => {
                return self
                    .spread_here()
                    .into_iter()
                    .flat_map(|j| [(j, Kind::Full), (j, Kind::Thumb)])
                    .collect();
            }
        }
        let mut out = vec![(self.index, Kind::Full), (self.index, Kind::Thumb)];
        if let Some((j, ..)) = self.leaving {
            out.extend([(j, Kind::Full), (j, Kind::Thumb)]);
        }
        out
    }

    /// The slideshow may move to `i`: a video (never decoded), or held at full size.
    fn ready(&self, i: usize) -> bool {
        is_video(&self.items[i].1.file) || self.cache.contains(&(i, Kind::Full))
    }

    /// What should be decoded, nearest first. Paused: the current picture and its neighbours. Playing: the current
    /// one and those coming up. The current one's thumbnail stands in until its full size comes.
    fn wanted(&self) -> Vec<(usize, Kind)> {
        if self.items.is_empty() {
            return Vec::new();
        }
        let i = self.index;
        let mut out = Vec::new();
        match self.mode {
            Mode::Single => out = self.wanted_single(),
            Mode::Spread => {
                // this spread (thumbnails standing in), then the next and the one before
                let s = self.spread_index(i);
                for t in [Some(s), s.checked_add(1), s.checked_sub(1)].into_iter().flatten() {
                    for j in self.spread_items(t) {
                        if is_video(&self.items[j].1.file) {
                            continue;
                        }
                        if t == s && !self.cache.contains(&(j, Kind::Full)) {
                            out.push((j, Kind::Thumb));
                        }
                        out.push((j, Kind::Full));
                    }
                }
            }
            Mode::Strip => {
                // nothing before the strip is laid out: its width is what the pictures decode at
                if !self.reading.laid_out() {
                    return Vec::new();
                }
                // on screen and two either side, nearest the current picture first
                let r = self.reading.visible();
                let cur = self.reading.current();
                let mut near: Vec<usize> = (r.start.saturating_sub(2)..(r.end + 2).min(self.sequence.len())).collect();
                near.sort_by_key(|p| p.abs_diff(cur));
                out.extend(
                    near.into_iter()
                        .map(|p| self.sequence.at(p))
                        .filter(|&j| !is_video(&self.items[j].1.file))
                        .map(|j| (j, Kind::Strip)),
                );
            }
        }
        self.within_budget(out)
    }

    /// `wanted` for one picture: the current one and its neighbours, or what's coming up in a show.
    fn wanted_single(&self) -> Vec<(usize, Kind)> {
        let i = self.index;
        let mut picks = vec![i];
        if self.playing {
            let ahead = look_ahead(self.prefs.interval, true);
            picks.extend(self.sequence.walk(i, 1, ahead, self.prefs.loop_on));
        } else {
            picks.extend(self.sequence.walk(i, 1, 1, false));
            picks.extend(self.sequence.walk(i, -1, 1, false));
        }
        let mut out = Vec::new();
        for j in picks {
            if is_video(&self.items[j].1.file) {
                continue;
            }
            if j == i && !self.cache.contains(&(i, Kind::Full)) {
                out.push((i, Kind::Thumb));
            }
            out.push((j, Kind::Full));
        }
        out
    }

    /// The first of `out` that the budget holds, nearest first.
    fn within_budget(&self, out: Vec<(usize, Kind)>) -> Vec<(usize, Kind)> {
        let i = self.index;
        // only as many as the budget holds beside the pinned fading picture, so it never evicts what it just decoded
        // and asks for it again forever
        let (max_count, max_pixels) = self.cache.limits();
        let reserved: Vec<(usize, Kind)> = self
            .leaving
            .iter()
            .filter(|l| l.0 != i)
            .flat_map(|l| [(l.0, Kind::Full), (l.0, Kind::Thumb)])
            .filter(|k| self.cache.contains(k))
            .collect();
        let mut px: u64 = reserved.iter().map(|&(j, kind)| self.estimate(j, kind)).sum();
        out.into_iter()
            .enumerate()
            .take_while(|&(n, (j, kind))| {
                px += self.estimate(j, kind);
                n == 0 || (n + reserved.len() < max_count && px <= max_pixels)
            })
            .map(|(_, key)| key)
            .collect()
    }

    /// The pixels a decode will hold, from the listed size (0 when unknown).
    fn estimate(&self, i: usize, kind: Kind) -> u64 {
        let p = &self.items[i].1;
        let listed = p.width.zip(p.height);
        self.sizes.get(&(i, kind)).copied().unwrap_or_else(|| match kind {
            Kind::Strip => strip_pixels(listed.map(|d| self.orient(i).dims(d)), self.strip_px()),
            _ => decoded_pixels(listed, kind),
        }) + self.anim_pixels((i, kind))
    }

    /// The strip's width in device pixels: what its pictures decode at, at most.
    #[must_use]
    pub fn strip_px(&self) -> u32 {
        // a stage is far below u32's range
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let w = (self.reading.width() * f64::from(self.scale)).round() as u32;
        w.max(1)
    }

    /// How the picture at `i` is turned by hand (upright unless the user turned it this session).
    fn orient(&self, i: usize) -> Orient {
        self.orients.get(&i).copied().unwrap_or_default()
    }

    /// The face blur key picture `i` draws under now (`face_blur::key`; 0 when it isn't hidden).
    fn face_key(&self, i: usize) -> u64 {
        self.items
            .get(i)
            .map_or(0, |(g, p)| crate::face_blur::key(&self.lib, g, &p.file))
    }

    /// A decode that may be drawn now: never one made unhidden for a picture now hidden (ADR 0038).
    fn drawable(&self, key: &(usize, Kind)) -> Option<&Arc<RenderImage>> {
        let made = self.made.get(key).map_or(0, |m| m.2);
        self.cache
            .get(key)
            .filter(|_| crate::face_blur::drawable(made, self.face_key(key.0)))
    }

    /// The picture at `key` is decoded and made the way it is turned now; in the strip, for about its width now (a
    /// strip that grew wider, full screen, decodes again rather than show its pictures upscaled).
    fn fresh(&self, key: &(usize, Kind)) -> bool {
        let Some(&(turn, width, face)) = self.made.get(key) else {
            return false;
        };
        self.cache.contains(key)
            && turn == self.orient(key.0)
            && face == self.face_key(key.0)
            && (key.1 != Kind::Strip || u64::from(width) * 10 >= u64::from(self.strip_px()) * 9)
    }

    /// The picture on screen's turn, a test hook.
    #[must_use]
    pub fn turned(&self) -> Orient {
        self.orient(self.index)
    }

    /// `R`, Shift+`R`, `X`: turns or mirrors the picture on screen, as the view only. The turned copy is decoded off
    /// the UI thread and replaces the upright one when it arrives (the upright one shows meanwhile); an animation
    /// starts again turned.
    fn turn(&mut self, how: fn(Orient) -> Orient, cx: &mut Context<Self>) {
        if self.items.is_empty() || is_video(&self.item().1.file) {
            return;
        }
        let o = how(self.orient(self.index));
        if o == Orient::default() {
            self.orients.remove(&self.index);
        } else {
            self.orients.insert(self.index, o);
        }
        self.zoomed = false;
        // a paused animation starts again paused, turned
        if self.anim_here().is_some_and(|a| a.paused) {
            self.hold_anim = true;
        }
        self.stop_anim();
        self.sync_anim(cx);
        self.load(cx);
        cx.notify();
    }

    /// Single, Spread or Strip.
    #[must_use]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// `V` and the View menu. Spread and Strip draw at fit only and show stills; switching stops a show (playing
    /// is one picture at a time) and lets go of what the new mode doesn't want.
    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.view_menu = false;
        if self.pass.is_some() && mode != Mode::Single {
            return;
        }
        if mode == self.mode || self.items.is_empty() {
            cx.notify();
            return;
        }
        if mode != Mode::Single && self.playing {
            self.set_playing(false, cx);
        }
        self.end_fade();
        self.mode = mode;
        self.fit = Fit::Fit;
        self.zoomed = false;
        self.hover_side = None;
        self.reading = Strip::at(self.sequence.pos(self.index));
        self.show(self.index, cx);
        // decoded again on the way back: a spread or strip shows stills
        self.sync_anim(cx);
        cx.notify();
    }

    /// The View menu's spread switches: kept, the spread on screen paired again, and saved by the app.
    pub fn set_spread(&mut self, spread: SpreadPrefs, cx: &mut Context<Self>) {
        self.spread = spread;
        cx.emit(ViewerEvent::Spread(spread));
        self.show(self.index, cx);
    }

    /// Which spread item `i` is on.
    fn spread_index(&self, i: usize) -> usize {
        spread_of(self.sequence.pos(i), self.sequence.len(), self.spread.cover_alone)
    }

    /// Spread `s`'s pictures (item indices) in reading order; none past the end.
    fn spread_items(&self, s: usize) -> Vec<usize> {
        let n = self.sequence.len();
        let (a, b) = spread_pages(s, n, self.spread.cover_alone);
        if a >= n {
            return Vec::new();
        }
        std::iter::once(a).chain(b).map(|p| self.sequence.at(p)).collect()
    }

    /// The spread on screen, in reading order.
    fn spread_here(&self) -> Vec<usize> {
        self.spread_items(self.spread_index(self.index))
    }

    /// The spread's pages as drawn, left to right (right to left reads the first on the right).
    #[must_use]
    pub fn pages(&self) -> Vec<usize> {
        let mut pages = self.spread_here();
        if self.spread.right_to_left {
            pages.reverse();
        }
        pages
    }

    /// The picture the picture actions act on: in a spread the page under the pointer, else the first page in
    /// reading order; otherwise the one shown (in the strip, the current one).
    #[must_use]
    pub fn target(&self) -> usize {
        let pages = self.pages();
        self.hover_side
            .filter(|_| self.mode == Mode::Spread)
            .and_then(|right| pages.get(usize::from(right && pages.len() > 1)).copied())
            .unwrap_or(self.index)
    }

    /// The top bar's "3 / 10"; a spread's "3–4 / 10".
    #[must_use]
    pub fn counter(&self) -> String {
        let n = self.items.len();
        match self.spread_here().as_slice() {
            [a, b] if self.mode == Mode::Spread => format!("{}–{} / {n}", a + 1, b + 1),
            _ => format!("{} / {n}", self.index + 1),
        }
    }

    /// Which way → reads: on, except in a right-to-left spread, where ← reads on (the arrows point where the
    /// next page lies).
    fn arrow(&self) -> isize {
        if self.mode == Mode::Spread && self.spread.right_to_left {
            -1
        } else {
            1
        }
    }

    /// Item `i` as the mode shows it: in a spread, its spread's first page.
    fn snap(&self, i: usize) -> usize {
        if self.mode == Mode::Spread {
            self.spread_here_of(i)
        } else {
            i
        }
    }

    fn spread_here_of(&self, i: usize) -> usize {
        self.spread_items(self.spread_index(i)).first().copied().unwrap_or(i)
    }

    /// The pointer over a spread: the page under it.
    fn point_page(&mut self, at: Point<Pixels>) {
        if self.mode != Mode::Spread {
            return;
        }
        // the side, not the page: after an arrow key the page under the pointer is the new spread's on that side
        self.hover_side = Some(at.x >= self.area.center().x);
    }

    /// The strip's scroll, a test hook.
    #[must_use]
    pub fn strip_scroll(&self) -> f64 {
        self.reading.scroll()
    }

    /// The strip's layout (each picture's top, then its end), a test hook.
    #[must_use]
    pub fn strip_offsets(&self) -> &[f64] {
        self.reading.offsets()
    }

    /// The strip positions on screen, a test hook.
    #[must_use]
    pub fn strip_visible(&self) -> Range<usize> {
        self.reading.visible()
    }

    /// Lays the strip out for the stage when it's new or the stage's width changed: from the listed sizes only.
    fn lay_out_strip(&mut self, cx: &mut Context<Self>) {
        let (w, h) = self.area_size();
        let (items, seq, orients) = (&self.items, &self.sequence, &self.orients);
        let sizes = || {
            (0..seq.len())
                .map(|p| {
                    let i = seq.at(p);
                    let o = orients.get(&i).copied().unwrap_or_default();
                    items[i].1.width.zip(items[i].1.height).map(|d| o.dims(d))
                })
                .collect()
        };
        if self.reading.layout(w, h, sizes) {
            // after this frame: following loads and notifies, which a render shouldn't
            let me = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = me.update(cx, Self::follow_strip);
            });
        }
    }

    /// The strip moved: the current picture follows it (counted, marked seen) and what's near is decoded.
    fn follow_strip(&mut self, cx: &mut Context<Self>) {
        if !self.reading.laid_out() {
            return;
        }
        let i = self.sequence.at(self.reading.current());
        if i != self.index {
            self.index = i;
            self.mark_seen();
            self.filmstrip_scroll
                .scroll_to_item(self.reading.current(), ScrollStrategy::Center);
        }
        self.load(cx);
        self.sync_facts(cx);
        cx.notify();
    }

    /// Scrolls the strip so `top` is at the screen's top (clamped): the bench's hook.
    pub fn strip_scroll_to(&mut self, top: f64, cx: &mut Context<Self>) {
        self.reading.scroll_to(top);
        self.follow_strip(cx);
    }

    fn strip_scroll_by(&mut self, d: f64, cx: &mut Context<Self>) {
        self.reading.scroll_by(d);
        self.follow_strip(cx);
    }

    /// Previous or next picture in the sequence, for the swipe, the wheel and the mouse's side buttons.
    fn go(&mut self, d: Dir, cx: &mut Context<Self>) {
        self.step(if d == Dir::Next { 1 } else { -1 }, cx);
    }

    /// Shows item `i` (clamped) as the arrows do: back to the fit mode's view, or with Zoom when you move on: Keep, a
    /// hand zoom carried over (Single mode, not while playing).
    pub fn go_to(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.prefs.keep_zoom && self.zoomed && self.mode == Mode::Single && !self.playing {
            // a carry still waiting (stepped again before the next picture's size was known) keeps its size: the
            // view is still placed on that picture
            self.carry_from = self.carry_from.or(self.dims());
        } else {
            self.zoomed = false;
            self.carry_from = None;
        }
        self.show(i, cx);
    }

    /// Shows item `i` (clamped): the old picture fades out, what comes next is decoded, the filmstrip follows.
    fn show(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        let i = self.snap(i.min(self.items.len() - 1));
        if self.mode == Mode::Strip {
            // to the picture's top; the current picture then follows the strip
            self.index = i;
            self.reading.reveal(self.sequence.pos(i));
            self.mark_seen();
            self.follow_strip(cx);
            self.load(cx);
            cx.notify();
            return;
        }
        if i != self.index {
            self.end_fade();
            // spreads turn without a fade
            let ms = fade_ms(self.fading_with(), self.playing, self.prefs.interval, self.fit)
                * u32::from(self.mode == Mode::Single);
            if ms > 0
                && let Some(img) = self.shown_image()
            {
                self.now = cx.background_executor().now();
                let kb = self
                    .kb_drawn
                    .filter(|d| d.0 == self.index)
                    .map_or(NO_KEN_BURNS, |d| d.1);
                self.leaving = Some((self.index, img, self.now, ms, kb));
                self.start_ticker(cx);
            }
            let j = self.index;
            for k in [Kind::Full, Kind::Thumb] {
                if let Some(img) = self.cache.get(&(j, k))
                    && !self.leaving.as_ref().is_some_and(|l| Arc::ptr_eq(&l.1, img))
                {
                    self.unshown.push(img.clone());
                }
            }
            self.drawn = false;
        }
        if i != self.index {
            self.hold_anim = false;
            // a held Ken Burns belongs to the picture it was on
            self.kb_from = None;
            // the Turn wheel's leftover travel belongs to the picture it was on
            self.wheel_acc = 0.0;
        }
        self.index = i;
        if let Some(pass) = &mut self.pass {
            pass.saw(i);
        }
        self.sync_anim(cx);
        self.mark_seen();
        // a blur edit was for the picture before
        self.blur_edit = None;
        // back to a picture moved off a moment ago: it's about to be painted, so it stays in the atlas
        let showing: Vec<_> = [Kind::Full, Kind::Thumb]
            .iter()
            .filter_map(|&k| self.cache.get(&(i, k)).cloned())
            .collect();
        self.unshown.retain(|img| !showing.iter().any(|s| Arc::ptr_eq(s, img)));
        self.load(cx);
        self.sync_facts(cx);
        self.sync_focus(i, cx);
        self.filmstrip_scroll
            .scroll_to_item(self.sequence.pos(self.index), ScrollStrategy::Center);
        cx.notify();
    }

    /// The fade is over: the leaving picture goes, and leaves the atlas unless the cache still holds it.
    fn end_fade(&mut self) {
        let Some((j, img, ..)) = self.leaving.take() else {
            return;
        };
        let held = [Kind::Full, Kind::Thumb]
            .iter()
            .any(|&k| self.cache.get(&(j, k)).is_some_and(|c| Arc::ptr_eq(c, &img)));
        if !held {
            self.evicted.push(img);
        } else if j != self.index {
            // still decoded for a return, but no longer painted
            self.unshown.push(img);
        }
    }

    /// Lets go of decodes nobody wants (paused, of held pictures too) and starts the wanted ones, nearest first, at
    /// most `max_in_flight` at a time; the rest start as these end.
    /// A gallery's face blur changed (turned on or off, a look landed, an area added or removed): what is on show
    /// decodes again under its new hiding.
    pub fn faces_changed(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let want = self.wanted();
        self.loads.retain(|k, _| want.contains(k));
        if !self.playing {
            // a paused viewer stays small: M2's window (a fading picture holds its own image until the fade ends)
            let gone = self.cache.retain(|k| want.contains(k));
            self.let_go(gone);
        }
        for key in want {
            if self.loads.len() >= self.max_in_flight {
                break;
            }
            if self.fresh(&key) || self.loads.contains_key(&key) || self.failed.contains_key(&key) {
                continue;
            }
            let task = self.decode(key, cx);
            self.loads.insert(key, task);
        }
    }

    fn decode(&self, key: (usize, Kind), cx: &mut Context<Self>) -> Task<()> {
        let (gallery, p) = &self.items[key.0];
        let (lib, gallery, file) = (self.lib.clone(), gallery.clone(), p.file.clone());
        let decodes = self.decodes.clone();
        let turn = self.orient(key.0);
        let width = self.strip_px();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    decodes.fetch_add(1, Ordering::SeqCst);
                    // the faces of a blurred gallery hidden before the frame is uploaded (ADR 0038)
                    let face = std::sync::atomic::AtomicU64::new(0);
                    let hide = |img: &mut RgbaImage| {
                        face.store(crate::face_blur::apply(&lib, &gallery, &file, img), Ordering::SeqCst);
                    };
                    let made = match key.1 {
                        Kind::Full => {
                            let bytes = lib.picture_bytes(&gallery, &file)?;
                            // at the texture's fit: the viewer never draws more than that
                            if let Some(img) = plugin_decoded(&lib, &file, &bytes, Some(MAX_TEXTURE)) {
                                (turned(fit_texture(img?), turn, &hide), None)
                            } else {
                                // a blurred gallery's animation stays a still: its frames would be drawn unhidden
                                let format = (crate::face_blur::key(&lib, &gallery, &file) == 0)
                                    .then(|| animated(&bytes))
                                    .flatten();
                                (decode_turned(bytes, turn, &hide)?, format)
                            }
                        }
                        Kind::Thumb => {
                            let bytes = lib.thumbnail(&gallery, &file, ThumbSize::Double)?;
                            (turned(decode_oriented(bytes)?, turn, &hide), None)
                        }
                        Kind::Strip => {
                            let bytes = lib.picture_bytes(&gallery, &file)?;
                            if let Some(img) = plugin_decoded(&lib, &file, &bytes, Some(MAX_TEXTURE)) {
                                (strip_of(img?, turn, width, &hide), None)
                            } else {
                                (decode_strip(bytes, turn, width, &hide)?, None)
                            }
                        }
                    };
                    Ok::<_, LibraryError>((made.0, made.1, face.load(Ordering::SeqCst)))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.loaded(key, got.map(|(img, f, face)| (img, f, (turn, width, face))), cx);
            });
        })
    }

    /// A decode's result: kept if it's still wanted, else let go unpainted. Then the next decodes start, and the
    /// picture on screen animates if its bytes are an animation.
    fn loaded(&mut self, key: (usize, Kind), got: Result<Made, LibraryError>, cx: &mut Context<Self>) {
        self.loads.remove(&key);
        if let Ok((_, Some(format), _)) = &got {
            self.animated.insert(key.0, *format);
        }
        match got.map(|(img, _, turn)| (img, turn)) {
            Ok((img, turn)) if self.wanted().contains(&key) => {
                self.made.insert(key, turn);
                let (w, h) = image_size(&img);
                let px = u64::from(w) * u64::from(h);
                self.sizes.insert(key, px);
                self.kept.fetch_add(1, Ordering::SeqCst);
                // what's still wanted is kept over older pictures moved past: evicting the oldest alone could let go
                // of one coming up (decoded before a picture now behind), which is then decoded again
                let mut keep = self.pinned();
                keep.extend(self.wanted());
                let gone = self.cache.insert(key, img, px, &keep);
                self.let_go(gone);
                if key == (self.index, Kind::Full) {
                    // the full size is here: its stand-in goes
                    let gone = self.cache.retain(|k| *k != (key.0, Kind::Thumb));
                    self.let_go(gone);
                    // decoded again under an animation: its frames count with it
                    self.recount(key);
                }
            }
            Ok(_) => {}
            Err(e) => {
                self.failed.insert(key, e.to_string());
            }
        }
        self.sync_anim(cx);
        self.load(cx);
        self.sync_facts(cx);
        self.sync_focus(key.0, cx);
        cx.notify();
    }

    /// Pictures a decoder plugin reads are asked for again: their decodes failed while the plugins were refused
    /// (quick-hide's cover) or before a decoder was on. Called when the cover comes down and when the decoders change.
    pub fn retry_plugin_formats(&mut self, cx: &mut Context<Self>) {
        let Some(decoders) = self.lib.decoders() else { return };
        let before = self.failed.len();
        let items = self.items.clone();
        self.failed.retain(|(i, _), _| {
            items
                .get(*i)
                .is_none_or(|(_, p)| decoders.route(&p.file, &[]).is_none())
        });
        if self.failed.len() != before {
            self.load(cx);
            cx.notify();
        }
    }

    /// What's painted for the current picture: its animation's frame, else its full size, else its thumbnail.
    fn shown_image(&self) -> Option<Arc<RenderImage>> {
        self.anim_here()
            .and_then(|a| a.frames.shown())
            .map(|(image, _)| image)
            .or_else(|| self.full())
            .or_else(|| self.drawable(&(self.index, Kind::Thumb)).cloned())
    }

    /// What's painted for the current picture now, a test hook.
    #[must_use]
    pub fn shown(&self) -> Option<Arc<RenderImage>> {
        self.shown_image()
    }

    fn full(&self) -> Option<Arc<RenderImage>> {
        self.drawable(&(self.index, Kind::Full)).cloned()
    }

    fn dims(&self) -> Option<(u32, u32)> {
        self.dims_of(self.index)
    }

    /// The size picture `i` lays out at (`layout_dims`).
    fn dims_of(&self, i: usize) -> Option<(u32, u32)> {
        let p = &self.items.get(i)?.1;
        let decoded = |k| self.cache.get(&(i, k)).map(|img| image_size(img.as_ref()));
        layout_dims(
            decoded(Kind::Full),
            decoded(Kind::Thumb),
            p.width.zip(p.height).map(|d| self.orient(i).dims(d)),
        )
    }

    fn area_size(&self) -> (f32, f32) {
        (self.area.size.width.as_f32(), self.area.size.height.as_f32())
    }

    /// Whether `step(d)` would move: the arrows are drawn only then (an arrow that does nothing is a dead control).
    /// The strip scrolls up and down instead, so it has none.
    fn can_step(&self, d: isize) -> bool {
        if self.items.is_empty() {
            return false;
        }
        match self.mode {
            Mode::Single => !self.sequence.walk(self.index, d, 1, self.prefs.wrap).is_empty(),
            Mode::Spread => {
                let here = self.spread_index(self.index);
                here.checked_add_signed(d)
                    .is_some_and(|s| !self.spread_items(s).is_empty())
                    || self.prefs.wrap
                        && self.spread_index(self.sequence.at(if d > 0 { 0 } else { self.sequence.len() - 1 })) != here
            }
            Mode::Strip => false,
        }
    }

    /// The side arrows: one per direction `step` could go, shown by the stage's hover (style only), the button the
    /// only hit area. Each dispatches `Prev` / `Next`, so a right-to-left spread flips them like the keys.
    fn side_arrows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.bars_shown() || self.playing || self.pass_card {
            return Vec::new();
        }
        let arrow = |left: bool, cx: &mut Context<Self>| {
            // the left arrow is the key ←, whatever the spread reads
            let (id, action, icon) = if left {
                ("viewer-prev", "viewer.prev", IconName::ChevronLeft)
            } else {
                ("viewer-next", "viewer.next", IconName::ChevronRight)
            };
            self.can_step(if left { -self.arrow() } else { self.arrow() }).then(|| {
                let side = div().absolute().top_0().bottom_0();
                (if left { side.left_2() } else { side.right_2() })
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id(SharedString::from(format!("{id}-hit")))
                            .debug_selector(move || id.into())
                            .occlude()
                            .size_10()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(look::STAGE.opacity(0.6))
                            .opacity(0.)
                            .group_hover("viewer-stage", |s| s.opacity(1.))
                            // `occlude` takes the stage's group hover away while the pointer is on the button
                            .hover(|s| s.opacity(1.))
                            .child(
                                on_dark(crate::chrome::action_button(id, action).icon(icon), cx).on_click(cx.listener(
                                    move |_, _, window, cx| {
                                        window.dispatch_action(if left { Box::new(Prev) } else { Box::new(Next) }, cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element()
            })
        };
        [arrow(true, cx), arrow(false, cx)].into_iter().flatten().collect()
    }

    /// ← →: the next or previous picture in the sequence, stopping at the ends unless `wrap` is on (then a note says
    /// so). Home, End and the strip never wrap.
    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        match self.mode {
            Mode::Single => {
                let wrapped = self.sequence.walk(self.index, d, 1, false).is_empty();
                if let Some(&i) = self.sequence.walk(self.index, d, 1, self.prefs.wrap).first() {
                    self.go_to(i, cx);
                    if wrapped {
                        self.said_wrap(d, cx);
                    }
                }
            }
            Mode::Spread => {
                let here = self.spread_index(self.index);
                let next = here
                    .checked_add_signed(d)
                    .and_then(|s| self.spread_items(s).first().copied());
                if let Some(i) = next {
                    self.go_to(i, cx);
                } else if self.prefs.wrap {
                    // the first spread begins at the first page, the last is the one holding the last page
                    let pos = if d > 0 { 0 } else { self.sequence.len() - 1 };
                    let to = self.sequence.at(pos);
                    if self.spread_index(to) != here {
                        self.go_to(to, cx);
                        self.said_wrap(d, cx);
                    }
                }
            }
            Mode::Strip => {
                self.reading.step(d > 0);
                self.follow_strip(cx);
            }
        }
    }

    fn said_wrap(&mut self, d: isize, cx: &mut Context<Self>) {
        let which = if d > 0 { "first" } else { "last" };
        self.say(format!("Back to the {which} picture"), cx);
    }

    /// Home End: the sequence's first or last picture.
    fn end(&mut self, last: bool, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        if self.mode == Mode::Strip {
            self.reading.end(last);
            return self.follow_strip(cx);
        }
        let pos = if last { self.sequence.len() - 1 } else { 0 };
        self.go_to(self.sequence.at(pos), cx);
    }

    /// Play or pause. The pause starts afresh either way; Ken Burns stays where it
    /// is (held while paused) and carries on from there.
    pub fn set_playing(&mut self, on: bool, cx: &mut Context<Self>) {
        // a pass is one picture at a time, decided by hand
        if on && self.pass.is_some() {
            return;
        }
        if self.ken_burns(cx).is_some() {
            self.kb_from = Some((self.index, self.kb_progress()));
        }
        if on {
            self.hold_anim = false;
            // a show is one picture at a time
            self.set_mode(Mode::Single, cx);
            // and at fit, whatever Opens at or F said, so Ken Burns and the fade have the whole picture; a hand zoom
            // on the picture shown stays until the show moves on
            self.fit = Fit::Fit;
        }
        self.playing = on && !self.items.is_empty();
        self.sync_focus(self.index, cx);
        self.clock.start(cx.background_executor().now());
        if self.playing {
            self.start_ticker(cx);
        }
        self.arm_idle(cx);
        self.sync_anim(cx);
        self.load(cx);
        cx.notify();
    }

    fn anim_here(&self) -> Option<&Anim> {
        // a hidden picture's frames are never drawn: its still, hidden, shows instead
        self.anim
            .as_ref()
            .filter(|a| a.index == self.index && self.face_key(a.index) == 0)
    }

    /// The animation's frame on screen (from 0), when the picture on screen animates.
    #[must_use]
    pub fn frame(&self) -> Option<usize> {
        self.anim_here().and_then(|a| a.frames.index())
    }

    /// Whether the picture on screen's animation is paused (None when it doesn't animate).
    #[must_use]
    pub fn anim_paused(&self) -> Option<bool> {
        self.anim_here().map(|a| a.paused)
    }

    #[must_use]
    pub fn frames(&self) -> Option<&Frames> {
        self.anim_here().map(|a| &a.frames)
    }

    /// "12 / 40" in the top bar while the animation is paused.
    #[must_use]
    pub fn frame_counter(&self) -> Option<String> {
        let a = self.anim_here().filter(|a| a.paused)?;
        Some(format!("{} / {}", a.frames.index()? + 1, a.frames.total()))
    }

    /// Animates the picture on screen when its bytes are an animation; any other animation stops. Starting reads the bytes again and starts the decoder thread, off
    /// the UI thread.
    fn sync_anim(&mut self, cx: &mut Context<Self>) {
        let index = self.index;
        let want = self.animated.get(&index).copied().filter(|_| {
            // spreads and the strip show stills
            self.mode == Mode::Single && !self.anim_failed.contains(&index)
        });
        let here = self.anim.as_ref().is_some_and(|a| a.index == index)
            || self.anim_start.as_ref().is_some_and(|s| s.0 == index);
        if want.is_some() && here {
            return;
        }
        self.stop_anim();
        let Some(format) = want else { return };
        let (gallery, p) = &self.items[index];
        let (lib, gallery, file) = (self.lib.clone(), gallery.clone(), p.file.clone());
        // the system asks for less motion: every animation starts paused
        let paused = cx.reduce_motion() || self.hold_anim;
        let turn = self.orient(index);
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let frames = cx
                .background_spawn(async move {
                    lib.picture_bytes(&gallery, &file)
                        .map(|bytes| Frames::start(bytes.into(), format, turn))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.anim_start = None;
                if let Ok(frames) = frames
                    && v.index == index
                {
                    v.anim = Some(Anim {
                        index,
                        frames,
                        paused,
                        late: false,
                        drawn: false,
                    });
                    v.arm_anim(cx);
                }
            });
        });
        self.anim_start = Some((index, task));
    }

    /// Stops the animation (its timer, its start, its thread); its frames leave the atlas.
    fn stop_anim(&mut self) {
        self.anim_timer = None;
        self.anim_start = None;
        if let Some(mut a) = self.anim.take() {
            let gone = a.frames.take_all();
            self.let_go(gone);
            self.recount((a.index, Kind::Full));
        }
    }

    /// The pixels an animation's frames hold, counted under its picture's full-size key.
    fn anim_pixels(&self, key: (usize, Kind)) -> u64 {
        self.anim
            .as_ref()
            .filter(|a| (a.index, Kind::Full) == key)
            .map_or(0, |a| a.frames.held_pixels())
    }

    /// The budget counts `key` as its decode and any animation's frames, letting older pictures go to make room.
    fn recount(&mut self, key: (usize, Kind)) {
        let Some(&base) = self.sizes.get(&key) else { return };
        let mut keep = self.pinned();
        keep.extend(self.wanted());
        let gone = self.cache.recount(&key, base + self.anim_pixels(key), &keep);
        self.let_go(gone);
    }

    /// After the frames moved: the ones let go leave the atlas and the budget counts the rest; an animation none of
    /// whose frames decodes stops, and the still stays.
    fn frames_moved(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.anim.as_mut() else { return };
        if a.frames.failed() {
            self.anim_failed.insert(a.index);
            self.stop_anim();
        } else {
            let gone = a.frames.take_gone();
            let key = (a.index, Kind::Full);
            self.let_go(gone);
            self.recount(key);
        }
        cx.notify();
    }

    /// Takes the frames the decoder has ready; when the frame awaited came, its own delay starts. Each timer runs
    /// it; public so a test can wait on the decoder thread's real time.
    pub fn pull_frames(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.anim.as_mut() else { return };
        let was = a.frames.waiting();
        a.frames.poll();
        let came = was && !a.frames.waiting();
        self.frames_moved(cx);
        if came {
            self.arm_anim(cx);
        }
    }

    /// The animation's one timer, on the executor's clock: the frame's own delay, or a `TICK` while a frame is
    /// awaited. None while paused (unless a step's frame is awaited) or while the window is inactive.
    fn arm_anim(&mut self, cx: &mut Context<Self>) {
        self.anim_timer = None;
        let Some(a) = &self.anim else { return };
        if !self.active {
            return;
        }
        let wait = if a.frames.waiting() || (a.late && !a.paused) {
            TICK
        } else if a.paused {
            return;
        } else if let Some((_, d)) = a.frames.shown() {
            d
        } else {
            return;
        };
        self.anim_timer = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, Self::anim_tick);
        }));
    }

    /// The frame's time is up, or a frame was awaited: the next frame shows once it's decoded.
    fn anim_tick(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.anim.as_mut() else { return };
        if a.frames.waiting() || a.paused {
            a.frames.poll();
            a.late = false;
        } else if !a.drawn {
            a.late = true;
        } else if a.frames.next() {
            a.late = false;
            a.drawn = false;
        } else {
            a.late = true;
        }
        self.frames_moved(cx);
        self.arm_anim(cx);
    }

    /// `R`, Shift+`R` and `X`.
    fn turn_keys<E: InteractiveElement>(el: E, cx: &mut Context<Self>) -> E {
        el.on_action(cx.listener(|v, _: &RotateCw, _, cx| v.turn(Orient::cw, cx)))
            .on_action(cx.listener(|v, _: &RotateCcw, _, cx| v.turn(Orient::ccw, cx)))
            .on_action(cx.listener(|v, _: &FlipView, _, cx| v.turn(Orient::flip, cx)))
    }

    /// Open the source page and Go to gallery, offered only where they lead somewhere.
    fn elsewhere_keys<E: InteractiveElement + FluentBuilder>(&self, el: E, cx: &mut Context<Self>) -> E {
        el.when(self.source_page().is_some(), |d| {
            d.on_action(cx.listener(|v, _: &OpenSourceShown, _, cx| v.open_source(cx)))
        })
        .when(!self.in_gallery, |d| {
            d.on_action(cx.listener(|v, _: &crate::actions::GoGalleryShown, _, cx| v.go_gallery(cx)))
        })
    }

    /// The actions on the picture shown (in a spread, the page under the pointer).
    fn picture_keys<E: InteractiveElement>(el: E, cx: &mut Context<Self>) -> E {
        el.on_action(cx.listener(|v, _: &SetAsideShown, _, cx| v.set_aside(cx)))
            .on_action(cx.listener(|v, _: &LikeThisShown, _, cx| v.like_this(cx)))
            .on_action(cx.listener(|v, _: &TagShown, _, cx| v.tag(cx)))
            .on_action(cx.listener(|v, _: &SetCoverShown, _, cx| v.set_cover(cx)))
            .on_action(cx.listener(|v, _: &CopyShown, _, cx| v.copy(cx)))
            .on_action(cx.listener(|v, _: &AddBlur, _, cx| v.start_blur_edit(BlurEdit::Add(None), cx)))
            .on_action(cx.listener(|v, _: &crate::actions::RemoveBlur, _, cx| {
                v.start_blur_edit(BlurEdit::Remove, cx);
            }))
            .on_action(cx.listener(|v, _: &crate::actions::UpscaleShown, _, cx| v.upscale(cx)))
            .on_action(cx.listener(|v, a: &RateShown, _, cx| v.rate(a.stars, cx)))
    }

    /// `F`, `V`, the strip's scrolling keys (in a strip only), and the turning keys (in one picture only: spreads
    /// and the strip draw at fit, upright as turned).
    fn reading_keys<E: InteractiveElement + FluentBuilder>(&self, el: E, cx: &mut Context<Self>) -> E {
        let el = el.on_action(cx.listener(|v, _: &NextMode, _, cx| v.set_mode(v.mode.next(), cx)));
        match self.mode {
            Mode::Single => Self::turn_keys(el, cx).on_action(cx.listener(|v, _: &CycleFit, _, cx| {
                v.fit = v.fit.next();
                v.zoomed = false;
                cx.notify();
            })),
            Mode::Spread => el,
            Mode::Strip => el
                .on_action(cx.listener(|v, _: &StripDown, _, cx| {
                    v.strip_scroll_by(f64::from(v.area_size().1) * PAGE, cx);
                }))
                .on_action(cx.listener(|v, _: &StripUp, _, cx| {
                    v.strip_scroll_by(-f64::from(v.area_size().1) * PAGE, cx);
                })),
        }
    }

    /// `K`, `,` and `.`, handled only while the picture on screen animates (so offered only then).
    fn anim_keys<E: InteractiveElement>(&self, el: E, cx: &mut Context<Self>) -> E {
        if self.anim_here().is_none() {
            return el;
        }
        el.on_action(cx.listener(|v, _: &AnimToggle, _, cx| v.anim_toggle(cx)))
            .on_action(cx.listener(|v, _: &AnimPrev, _, cx| v.anim_step(false, cx)))
            .on_action(cx.listener(|v, _: &AnimNext, _, cx| v.anim_step(true, cx)))
    }

    /// `K`: pauses the animation or plays it again.
    fn anim_toggle(&mut self, cx: &mut Context<Self>) {
        self.hold_anim = false;
        let Some(a) = self.anim.as_mut() else { return };
        a.paused = !a.paused;
        a.late = false;
        self.arm_anim(cx);
        cx.notify();
    }

    /// `,` `.`: a frame back or on, pausing first; past either end it wraps.
    fn anim_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(a) = self.anim.as_mut() else { return };
        a.paused = true;
        a.late = false;
        if forward {
            a.frames.next();
        } else {
            a.frames.prev();
        }
        self.frames_moved(cx);
        self.arm_anim(cx);
    }

    /// The overlay bars are drawn: not pinned hidden by `H`, and the pointer hasn't rested while they auto-hide.
    #[must_use]
    pub fn bars_shown(&self) -> bool {
        self.controls && !self.idle
    }

    /// The bars fade out while a show plays or in full screen; in a window only when asked (`Bars::Fade`): paused
    /// there, the person is browsing.
    fn auto_hides(&self) -> bool {
        self.playing || self.fullscreen || self.prefs.bars == Bars::Fade
    }

    /// (Re)starts the rest timer, or stops it while the bars must stay (not auto-hiding, over a bar, the slideshow
    /// popover open). Already idle stays idle: only the pointer brings the bars back, never a key (`pointer_moved`).
    fn arm_idle(&mut self, cx: &mut Context<Self>) {
        self.idle_timer = None;
        if self.bars_fading {
            self.bars_fading = false;
            self.bars_generation += 1;
        }
        if !self.auto_hides() {
            if self.idle {
                self.idle = false;
                self.bars_generation += 1;
            }
            return;
        }
        if self.idle || self.over_bar || self.slide_menu.is_some() || self.view_menu {
            return;
        }
        self.idle_timer = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor()
                .timer(IDLE_AFTER.saturating_sub(BARS_FADE))
                .await;
            let faded = this.update(cx, |v, cx| {
                v.bars_fading = true;
                v.bars_generation += 1;
                cx.notify();
            });
            if faded.is_err() {
                return;
            }
            cx.background_executor().timer(BARS_FADE).await;
            let _ = this.update(cx, |v, cx| {
                v.bars_fading = false;
                v.idle = true;
                cx.notify();
            });
        }));
    }

    /// The pointer moved over the stage: the bars come back and the rest timer starts again.
    fn pointer_moved(&mut self, cx: &mut Context<Self>) {
        let showed = self.idle || self.bars_fading;
        if self.idle {
            self.idle = false;
            self.bars_generation += 1;
        }
        self.arm_idle(cx);
        if showed {
            cx.notify();
        }
    }

    /// A left release on the stage: when it ends a press that barely moved (not a pan) and not on a bar, the bars go
    /// or come back after `CLICK_WAIT`, unless a double-click's second press cancels it first. Like `H`, a click that
    /// hides them pins them hidden: the pointer moving doesn't bring them back, another click (or `H`) does.
    fn clicked(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(from) = self.press.take() else { return };
        let moved = (at.x - from.x).abs().max((at.y - from.y).abs());
        if moved > CLICK_SLOP || self.over_bar {
            return;
        }
        self.click_toggle = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(CLICK_WAIT).await;
            let _ = this.update(cx, |v, cx| {
                v.click_toggle = None;
                // the popover is closed by the press itself, so there's no focus to hand back here
                v.controls = !v.controls;
                if !v.controls {
                    v.over_bar = false;
                    v.view_menu = false;
                }
                v.arm_idle(cx);
                cx.notify();
            });
        }));
    }

    /// `H`: pins the bars hidden or lets them back. Hiding unmounts the bars, so the pointer's "left the bar" never
    /// arrives and the popover would hang on unseen: both are cleared here, and the rest timer starts again.
    fn toggle_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.controls = !self.controls;
        if !self.controls {
            self.over_bar = false;
            self.view_menu = false;
            if self.slide_menu.take().is_some() {
                window.focus(&self.focus, cx);
            }
        }
        self.arm_idle(cx);
        cx.notify();
    }

    /// The pointer came onto a bar (it holds them) or left it (the rest timer starts). Public so a test can be the
    /// pointer whose "left" never comes.
    pub fn hover_bar(&mut self, over: bool, cx: &mut Context<Self>) {
        self.over_bar = over;
        if over {
            // on a bar, off the pages: the actions go back to the first page
            self.hover_side = None;
        }
        let fading = self.bars_fading;
        self.arm_idle(cx);
        if fading {
            cx.notify();
        }
    }

    /// The slideshow chip's popover, opened with its controls set from the prefs, or closed (the keyboard goes back
    /// to the viewer, since what had it inside the popover is gone).
    fn toggle_slide_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide_menu.take().is_some() {
            window.focus(&self.focus, cx);
        } else {
            self.slide_menu = Some(self.slide_menu_state(window, cx));
        }
        self.arm_idle(cx);
        cx.notify();
    }

    fn slide_menu_state(&self, window: &mut Window, cx: &mut Context<Self>) -> SlideMenu {
        let p = self.prefs;
        let last = f32::from(u8::try_from(crate::slideshow::SPEEDS.len() - 1).unwrap_or(0));
        let speed = cx.new(|_| {
            SliderState::new()
                .max(last)
                .step(1.)
                .default_value(speed_step(p.interval))
        });
        let at = |i: Option<usize>| i.map(IndexPath::new);
        let order_at = at(ORDERS.iter().position(|&o| o == p.order));
        let order = cx.new(|cx| SelectState::new(ORDERS.map(Order::label).to_vec(), order_at, window, cx));
        let transition_at = at(TRANSITIONS.iter().position(|&t| t == p.transition));
        let transition = cx.new(|cx| {
            SelectState::new(
                TRANSITIONS.map(crate::slideshow::Transition::label).to_vec(),
                transition_at,
                window,
                cx,
            )
        });
        let watch = vec![
            cx.subscribe(&speed, |v, _, event: &SliderEvent, cx| {
                let (SliderEvent::Change(s) | SliderEvent::Release(s)) = event;
                let interval = step_interval(s.start());
                if interval != v.prefs.interval {
                    v.set_prefs(SlidePrefs { interval, ..v.prefs }, cx);
                    v.menu_settled();
                }
            }),
            cx.subscribe(&order, |v, _, event: &SelectEvent<Vec<&'static str>>, cx| {
                if let SelectEvent::Confirm(Some(label)) = event
                    && let Some(&order) = ORDERS.iter().find(|o| o.label() == *label)
                    && order != v.prefs.order
                {
                    v.set_order(order, cx);
                    v.menu_settled();
                }
            }),
            cx.subscribe(&transition, |v, _, event: &SelectEvent<Vec<&'static str>>, cx| {
                if let SelectEvent::Confirm(Some(label)) = event
                    && let Some(&transition) = TRANSITIONS.iter().find(|t| t.label() == *label)
                {
                    v.set_prefs(SlidePrefs { transition, ..v.prefs }, cx);
                    v.menu_settled();
                }
            }),
        ];
        SlideMenu {
            speed,
            order,
            transition,
            stale: false,
            _watch: watch,
        }
    }

    /// The popover's own control made the change: nothing to catch up.
    fn menu_settled(&mut self) {
        if let Some(menu) = &mut self.slide_menu {
            menu.stale = false;
        }
    }

    /// The popover's controls follow the keys pressed while it's open (`[ ]`, `O`, `S`, `T`).
    fn sync_slide_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.slide_menu.as_mut().filter(|m| m.stale) else {
            return;
        };
        menu.stale = false;
        let p = self.prefs;
        let step = speed_step(p.interval);
        if (menu.speed.read(cx).value().start() - step).abs() > f32::EPSILON {
            menu.speed.update(cx, |s, cx| s.set_value(step, window, cx));
        }
        let order_at = ORDERS.iter().position(|&o| o == p.order).map(IndexPath::new);
        if menu.order.read(cx).selected_index(cx) != order_at
            && let Some(at) = order_at
        {
            menu.order
                .update(cx, |s, cx| s.set_selected_index(Some(at), window, cx));
        }
        let transition_at = TRANSITIONS.iter().position(|&t| t == p.transition).map(IndexPath::new);
        if menu.transition.read(cx).selected_index(cx) != transition_at
            && let Some(at) = transition_at
        {
            menu.transition
                .update(cx, |s, cx| s.set_selected_index(Some(at), window, cx));
        }
    }

    /// Opens or closes the details panel. Open, it reads what the picture shown carries; shut, that goes.
    pub fn set_details(&mut self, on: bool, cx: &mut Context<Self>) {
        self.details = on;
        self.sync_facts(cx);
        cx.notify();
    }

    /// The details panel's facts follow the picture shown: none while the panel is shut, read afresh for each new
    /// picture (nothing kept across pictures, so a shown location hides again), the histogram counted from the
    /// full-size decode the viewer already holds.
    fn sync_facts(&mut self, cx: &mut Context<Self>) {
        if !self.details || self.items.is_empty() {
            self.facts = None;
            return;
        }
        let i = self.target();
        if self.facts.as_ref().is_none_or(|f| f.index != i) {
            let mut facts = Facts::new(i);
            let (gallery, p) = &self.items[i];
            let (lib, gallery, file) = (self.lib.clone(), gallery.clone(), p.file.clone());
            let reads = self.meta_reads.clone();
            facts.read = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let meta = cx
                    .background_spawn(async move {
                        reads.fetch_add(1, Ordering::SeqCst);
                        // the plain bytes, in memory only; a picture that won't read says nothing
                        lib.picture_bytes(&gallery, &file).map_or_else(
                            |_| PictureMeta::default(),
                            |bytes| mezzotint_core::meta_read::read(&bytes),
                        )
                    })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    if let Some(f) = v.facts.as_mut().filter(|f| f.index == i) {
                        f.meta = Some(meta);
                        f.read = None;
                        cx.notify();
                    }
                });
            }));
            facts.offering = self.start_offer(i, cx);
            self.facts = Some(facts);
        }
        let image = self.cache.get(&(i, Kind::Full)).cloned();
        if let (Some(f), Some(image)) = (self.facts.as_mut(), image)
            && f.bins.is_none()
            && f.count.is_none()
        {
            f.count = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let bins = cx.background_spawn(async move { picture_facts::bins_of(&image) }).await;
                let _ = this.update(cx, |v, cx| {
                    if let Some(f) = v.facts.as_mut().filter(|f| f.index == i) {
                        f.bins = bins;
                        cx.notify();
                    }
                });
            }));
        }
    }

    /// Suggested tags for item `i`, worked out off the UI thread, while Search by look is on (none otherwise).
    fn start_offer(&self, i: usize, cx: &mut Context<Self>) -> Option<Task<()>> {
        let s = crate::suggest_view::current(cx)?;
        let (g, p) = &self.items[i];
        let picture = (g.clone(), p.file.clone());
        let have = self.tags_shown(&picture).cloned().unwrap_or_default();
        let (lib, exec) = (self.lib.clone(), cx.background_executor().clone());
        Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let offer = cx
                .background_spawn(crate::suggest_view::offer(s, lib, vec![picture], have, exec))
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(f) = v.facts.as_mut().filter(|f| f.index == i) {
                    f.offer = offer;
                    f.offering = None;
                    cx.notify();
                }
            });
        }))
    }

    /// The picture the details panel is about, with its tags now (a pass's pending ones first).
    fn facts_picture(&self) -> Option<(String, String, Vec<String>)> {
        let f = self.facts.as_ref()?;
        let (g, p) = self.items.get(f.index)?;
        let key = (g.clone(), p.file.clone());
        let tags = self.tags_shown(&key).cloned().unwrap_or_default();
        Some((key.0, key.1, tags))
    }

    /// A picture's tags as the viewer shows them: during a pass, the tags its mark would write, else the library's.
    pub(crate) fn tags_shown(&self, key: &Id) -> Option<&Vec<String>> {
        self.pass
            .as_ref()
            .and_then(|p| p.mark(key))
            .and_then(|m| m.tags.as_ref())
            .or_else(|| self.tags.get(key))
    }

    /// Takes `word` out of the offered row (accepted or dismissed).
    fn unoffer(&mut self, word: &str, cx: &mut Context<Self>) {
        if let Some(crate::suggest_view::Offer::Ready(words)) = self.facts.as_mut().and_then(|f| f.offer.as_mut()) {
            words.retain(|s| s.word != word);
        }
        cx.notify();
    }

    /// Show location: the place the picture's own data names, as text, until the next picture.
    pub fn show_location(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = self.facts.as_mut()
            && f.meta.as_ref().is_some_and(|m| m.location.is_some())
        {
            f.location_shown = true;
            cx.notify();
        }
    }

    /// What the details panel knows of the picture shown, a test hook.
    #[must_use]
    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()
    }

    /// Quick-hide's pause: everything stops at once, the fade and the animation too; showing the window again
    /// doesn't resume. An animation still starting doesn't start.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        // decodes still landing under the cover must not start an animation that plays when it lifts
        self.hold_anim = true;
        // what the picture carries goes under the cover: the panel closes and its facts with it
        self.set_details(false, cx);
        self.set_playing(false, cx);
        self.end_fade();
        self.ticker = None;
        self.anim_start = None;
        if let Some(a) = &mut self.anim {
            a.paused = true;
        }
        self.anim_timer = None;
    }

    /// The transition's crossfade: Ken Burns keeps the crossfade between slides.
    fn fading_with(&self) -> Transition {
        match self.prefs.transition {
            Transition::KenBurns => Transition::Fade,
            t => t,
        }
    }

    /// Ken Burns' scale over fit and offset (fractions of the picture) now, while it applies: playing (or paused
    /// in a show, held where it was) in a single view at fit, not zoomed by hand, and the system
    /// not asking for less motion. The picture's own index is the seed, so each picture moves its own way and the
    /// same way each time.
    #[must_use]
    pub fn ken_burns(&self, cx: &App) -> Option<KenBurns> {
        (self.prefs.transition == Transition::KenBurns
            && (self.playing || self.kb_from.is_some_and(|(i, _)| i == self.index))
            && self.mode == Mode::Single
            && self.fit == Fit::Fit
            && !self.zoomed
            && !cx.reduce_motion())
        .then(|| ken_burns(self.kb_progress(), self.index as u64, self.focus_at(self.index)))
    }

    /// Where Ken Burns aims in picture `i` as it's turned now, once worked out, a test hook.
    #[must_use]
    pub fn focus_at(&self, i: usize) -> Option<(f32, f32)> {
        let file = &self.items.get(i)?.1.file;
        self.aims.get(&(file.clone(), self.orient(i))).copied()
    }

    /// Works out where Ken Burns aims in picture `i`, off the UI thread, from its full-size decode (a thumbnail
    /// would move the point: the show waits for the full size anyway), once per picture and turn. Only while Ken
    /// Burns is the transition.
    fn sync_focus(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.prefs.transition != Transition::KenBurns {
            return;
        }
        let key = (i, Kind::Full);
        let Some(image) = self.cache.get(&key).cloned() else {
            return;
        };
        let Some((_, p)) = self.items.get(i) else { return };
        // the image is made turned: its focus belongs to that turn
        let turn = self.made.get(&key).map_or_else(Orient::default, |m| m.0);
        let id = (p.file.clone(), turn);
        if self.aims.contains_key(&id) || self.focusing.contains_key(&id) {
            return;
        }
        let task = cx.spawn({
            let id = id.clone();
            async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let found = cx.background_spawn(async move { focus_of(&image) }).await;
                let _ = this.update(cx, |v, cx| {
                    v.focusing.remove(&id);
                    let Some(point) = found else { return };
                    if v.focus_order.len() >= FOCUS_KEPT
                        && let Some(old) = v.focus_order.pop_front()
                    {
                        v.aims.remove(&old);
                    }
                    v.focus_order.push_back(id.clone());
                    v.aims.insert(id, point);
                    cx.notify();
                });
            }
        });
        self.focusing.insert(id, task);
    }

    /// Ken Burns' progress through the picture's time: the clock's, or after a pause the held point, carried on to
    /// the end over the fresh interval once playing again (so the picture neither snaps nor overruns).
    fn kb_progress(&self) -> f32 {
        let f = self.progress();
        match self.kb_from {
            Some((i, h)) if i == self.index => {
                if self.playing {
                    h + (1.0 - h) * f
                } else {
                    h
                }
            }
            _ => f,
        }
    }

    /// Runs `tick` every `TICK` on the executor's timer (fake in tests) until neither the show nor a fade runs.
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(TICK).await;
                if !matches!(this.update(cx, Self::tick), Ok(true)) {
                    return;
                }
            }
        }));
    }

    /// One clock step: the fade's end, and the clock's tick. False (and the ticker let go) once idle.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        self.now = now;
        let fading = self.leaving.is_some();
        if self
            .leaving
            .as_ref()
            .is_some_and(|l| now.saturating_duration_since(l.2) >= Duration::from_millis(l.3.into()))
        {
            self.end_fade();
        }
        if self.playing && self.drawn {
            let (seq, cur, loop_on) = (&self.sequence, self.index, self.prefs.loop_on);
            let mut clock = std::mem::take(&mut self.clock);
            let step = clock.tick(
                now,
                self.prefs.interval,
                cur,
                &|n| seq.walk(cur, 1, n, loop_on),
                loop_on,
                &|i| self.ready(i),
            );
            self.clock = clock;
            match step {
                Tick::Go(i) => self.show(i, cx),
                Tick::Stop => self.set_playing(false, cx),
                Tick::Stay => {}
            }
        }
        // the progress hairline moves with the clock while it's on screen
        if fading || (self.playing && self.bars_shown()) || self.ken_burns(cx).is_some() {
            cx.notify();
        }
        let go_on = self.playing || self.leaving.is_some();
        if !go_on {
            // dropped from inside its own run: it stops once this step returns
            self.ticker = None;
        }
        go_on
    }

    fn set_prefs(&mut self, prefs: SlidePrefs, cx: &mut Context<Self>) {
        self.prefs = prefs;
        if let Some(menu) = &mut self.slide_menu {
            menu.stale = true;
        }
        cx.emit(ViewerEvent::Prefs(prefs));
        cx.notify();
    }

    /// -1 faster, +1 slower, on the speed steps.
    pub fn change_speed(&mut self, d: i32, cx: &mut Context<Self>) {
        let interval = crate::slideshow::change_speed(self.prefs.interval, d);
        self.set_prefs(SlidePrefs { interval, ..self.prefs }, cx);
    }

    pub fn toggle_loop(&mut self, cx: &mut Context<Self>) {
        self.set_prefs(
            SlidePrefs {
                loop_on: !self.prefs.loop_on,
                ..self.prefs
            },
            cx,
        );
    }

    pub fn next_transition(&mut self, cx: &mut Context<Self>) {
        self.set_prefs(
            SlidePrefs {
                transition: self.prefs.transition.next(),
                ..self.prefs
            },
            cx,
        );
    }

    pub fn toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        self.set_order(self.prefs.order.toggle_shuffle(), cx);
    }

    /// A note in the top bar for `NOTE_FOR`, in place of any earlier one.
    fn say(&mut self, text: String, cx: &mut Context<Self>) {
        let clear = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(NOTE_FOR).await;
            let _ = this.update(cx, |v, cx| {
                v.note = None;
                cx.notify();
            });
        });
        self.note = Some((text, clear));
    }

    /// A new order around the current picture, said in the top bar for `NOTE_FOR`.
    fn set_order(&mut self, order: Order, cx: &mut Context<Self>) {
        // a pass goes through in the grid's order
        if self.pass.is_some() {
            return;
        }
        self.sequence = Sequence::new(&self.items, order, self.index, self.seed);
        self.reading.reset(self.sequence.pos(self.index));
        self.filmstrip_scroll
            .scroll_to_item(self.sequence.pos(self.index), ScrollStrategy::Center);
        self.say(format!("Order: {}", order.label()), cx);
        // neighbours in the new order get loaded; the picture stays as zoomed as it was
        let zoomed = self.zoomed;
        self.go_to(self.index, cx);
        self.zoomed = zoomed;
        self.set_prefs(SlidePrefs { order, ..self.prefs }, cx);
    }

    /// The order change note on screen, if any.
    #[must_use]
    pub fn note(&self) -> Option<&str> {
        self.note.as_ref().map(|(text, _)| text.as_str())
    }

    /// The item indices in the sequence's order (what → walks and the filmstrip shows).
    #[must_use]
    pub fn sequence(&self) -> Vec<usize> {
        (0..self.sequence.len()).map(|p| self.sequence.at(p)).collect()
    }

    /// The top bar's slideshow status.
    #[must_use]
    pub fn status(&self) -> String {
        let p = self.prefs;
        format!(
            "{} · {} · Loop {} · {}",
            speed_label(p.interval),
            p.order.label(),
            if p.loop_on { "on" } else { "off" },
            p.transition.label()
        )
    }

    /// The grid's word on a star (its write failed and it put the star back): the viewer shows the same.
    pub fn set_star(&mut self, gallery: &str, file: &str, on: bool, cx: &mut Context<Self>) {
        if let Some((_, p)) = Arc::make_mut(&mut self.items)
            .iter_mut()
            .find(|(g, p)| g == gallery && p.file == file)
        {
            p.starred = on;
            cx.notify();
        }
    }

    fn star(&mut self, cx: &mut Context<Self>) {
        let index = self.target();
        if let Some(pass) = &mut self.pass {
            let Some((gallery, p)) = Arc::make_mut(&mut self.items).get_mut(index) else {
                return;
            };
            let id = (gallery.clone(), p.file.clone());
            // a mark is there only while it differs from the picture's own star
            let was = pass.mark(&id).and_then(|m| m.star).map_or(p.starred, |s| !s);
            p.starred = !p.starred;
            pass.set_star(&id, p.starred, was);
            return self.pass_advance(cx);
        }
        let Some((gallery, p)) = Arc::make_mut(&mut self.items).get_mut(index) else {
            return;
        };
        p.starred = !p.starred;
        let event = ViewerEvent::Star {
            gallery: gallery.clone(),
            file: p.file.clone(),
            on: p.starred,
        };
        cx.emit(event);
        cx.notify();
        self.move_on(cx);
    }

    /// After a star or rating: Show the next picture (`viewer.moveOn`), in Single mode, not while playing; `step`
    /// follows At the last picture.
    fn move_on(&mut self, cx: &mut Context<Self>) {
        if self.prefs.move_on && self.mode == Mode::Single && !self.playing {
            self.step(1, cx);
        }
    }

    /// The current picture's web page: its own page, else its gallery's first source; http(s) only.
    #[must_use]
    pub fn source_page(&self) -> Option<String> {
        let (g, p) = self.items.get(self.target())?;
        p.page
            .as_deref()
            .and_then(web_page)
            .or_else(|| self.sources.get(g).and_then(|s| web_page(s)))
    }

    fn open_source(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.source_page() {
            cx.open_url(&url);
        }
    }

    /// **Go to gallery** with the picture shown (`viewer.go_gallery`).
    pub fn go_gallery(&mut self, cx: &mut Context<Self>) {
        if let Some((g, p)) = self.items.get(self.target()).filter(|_| !self.in_gallery) {
            cx.emit(ViewerEvent::GoGallery {
                gallery: g.clone(),
                file: p.file.clone(),
            });
        }
    }

    /// More like the picture shown (`viewer.like_this`).
    pub fn like_this(&mut self, cx: &mut Context<Self>) {
        if let Some((g, p)) = self.items.get(self.target()) {
            cx.emit(ViewerEvent::LikeThis {
                gallery: g.clone(),
                file: p.file.clone(),
            });
        }
    }

    /// Reads the pictures' tags and ratings again, off the UI thread (after an edit).
    pub fn reload_tags(&mut self, cx: &mut Context<Self>) {
        let lib = self.lib.clone();
        // pictures of one gallery: only its tags are read
        let first = self.items.first().map(|(g, _)| g.clone());
        let one = first.filter(|g| self.items.iter().all(|(ig, _)| ig == g));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (tags, ratings) = cx
                .background_spawn(async move { (lib.tagged_pictures(one.as_deref()), lib.picture_ratings()) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Ok(tags) = tags {
                    v.tags = Arc::new(tags);
                }
                if let Ok(ratings) = ratings {
                    v.ratings = Arc::new(ratings);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Marks the picture shown seen, and a gallery's place there (written with the app's next flush).
    pub fn mark_seen(&self) {
        if let (Some(seen), Some((_, p))) = (&self.seen, self.items.get(self.index)) {
            seen.picture(&p.file);
        }
        // the last one shown, in the mode shown, is where the gallery was left (written with the next flush)
        if let (Some(places), Some((gallery, p))) = (&self.places, self.items.get(self.index)) {
            places.set(
                gallery,
                &Place {
                    file: p.file.clone(),
                    mode: self.mode,
                },
            );
        }
    }

    /// The picture shown's rating.
    #[must_use]
    pub fn rating(&self) -> u8 {
        let Some((g, p)) = self.items.get(self.target()) else {
            return 0;
        };
        // a pass's rating, not applied yet, over the picture's own
        let marked = self
            .pass
            .as_ref()
            .and_then(|pass| pass.mark(&(g.clone(), p.file.clone())))
            .and_then(|m| m.rating);
        marked.or_else(|| self.ratings.get(&p.file).copied()).unwrap_or(0)
    }

    /// Rates the picture shown (`viewer.rate_<n>`; 0 clears).
    pub fn rate(&mut self, stars: u8, cx: &mut Context<Self>) {
        let at = self.target();
        if let (Some(pass), Some((g, p))) = (&mut self.pass, self.items.get(at)) {
            let was = self.ratings.get(&p.file).copied().unwrap_or(0);
            pass.set_rating(&(g.clone(), p.file.clone()), stars, was);
            return self.pass_advance(cx);
        }
        if let Some((_, p)) = self.items.get(self.target()) {
            cx.emit(EditRequest(Edit::Ratings(vec![(
                Rated::Picture(p.file.clone()),
                stars,
            )])));
            self.move_on(cx);
        }
    }

    /// Opens the tag editor over the picture shown (`viewer.tag`).
    pub fn tag(&mut self, cx: &mut Context<Self>) {
        if let Some((g, p)) = self.items.get(self.target()) {
            cx.emit(TagAsk(TagTarget::Pictures(vec![(g.clone(), p.file.clone())])));
        }
    }

    /// The picture shown becomes its gallery's cover (`viewer.set_cover`). Not during a pass, which writes nothing
    /// until **Apply**.
    pub fn set_cover(&mut self, cx: &mut Context<Self>) {
        if self.pass.is_some() {
            cx.emit(ViewerEvent::Refused(PASS_REFUSES));
            return;
        }
        if let Some((g, p)) = self.items.get(self.target()) {
            cx.emit(EditRequest(Edit::Cover(g.clone(), Some(p.file.clone()))));
        }
    }

    /// Asks the app to put the picture shown on the clipboard (`viewer.copy`; in a spread, the page under the pointer).
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some((g, p)) = self.items.get(self.target()) {
            cx.emit(CopyAsk {
                gallery: g.clone(),
                file: p.file.clone(),
            });
        }
    }

    /// The picture shown (in a spread, the page under the pointer), with the viewer's full-size decode when held
    /// upright, whole (one shrunk to `MAX_TEXTURE` isn't) and unhidden: what Upscale works on.
    fn picture_ask(&self) -> Option<crate::upscale_view::PictureAsk> {
        let at = self.target();
        let (gallery, picture) = self.items.get(at)?;
        let key = (at, Kind::Full);
        let image = self
            .cache
            .get(&key)
            .filter(|img| {
                let (width, height) = image_size(img);
                width.max(height) < MAX_TEXTURE && self.made.get(&key).is_none_or(|m| m.0 == Orient::default())
            })
            .cloned();
        // a blurred gallery's frame is drawn hidden: the file is read whole instead
        let image = image.filter(|_| self.face_key(at) == 0);
        Some(crate::upscale_view::PictureAsk {
            gallery: gallery.clone(),
            file: picture.file.clone(),
            image,
        })
    }

    /// One still picture on show, at rest: what Add a blur and Remove a blur draw over.
    fn can_edit_blur(&self) -> bool {
        self.mode == Mode::Single && !self.playing && !is_video(&self.item().1.file) && self.shown_image().is_some()
    }

    /// The picture's hidden areas now (none while it isn't looked at yet).
    fn blur_areas(&self) -> Arc<[mezzotint_core::looks::face_blur::Area]> {
        let (g, p) = self.item();
        match self.lib.face_shield(g, &p.file).0 {
            mezzotint_core::looks::face_blur::Shield::Areas(a) => a,
            _ => Arc::from(Vec::new()),
        }
    }

    /// **Add a blur** or **Remove a blur**: waits for the pointer on the picture. Adding in a gallery not blurred
    /// yet needs the face models (the rest of it is looked through); without them the app says where to get them.
    pub fn start_blur_edit(&mut self, edit: BlurEdit, cx: &mut Context<Self>) {
        if !self.can_edit_blur() || (edit == BlurEdit::Remove && self.blur_areas().is_empty()) {
            return;
        }
        let gallery = &self.item().0;
        let ready = mezzotint_core::looks::faces::model_state(&self.lib.paths().own_dir)
            == mezzotint_core::looks::model::ModelState::Ready;
        if edit != BlurEdit::Remove && !self.lib.face_blur_on(gallery) && !ready {
            cx.emit(ViewerEvent::Refused(crate::faces_view::NO_MODEL));
            return;
        }
        self.blur_edit = Some(edit);
        self.drag = None;
        self.press = None;
        cx.notify();
    }

    /// A point in the window as a point of the upright picture (fractions), when it is on the picture.
    fn picture_point(&self, at: Point<Pixels>) -> Option<(f32, f32)> {
        let (w, h) = self.dims()?;
        let View { scale, offset } = self.view;
        let local = at - self.area.origin;
        #[allow(clippy::cast_precision_loss)]
        let (u, v) = (
            (local.x.as_f32() - offset.0) / (w as f32 * scale),
            (local.y.as_f32() - offset.1) / (h as f32 * scale),
        );
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then(|| unturned(self.orient(self.index), (u, v)))
    }

    /// The pointer came up with a blur edit waiting: Add's box, or Remove's click. True when it took the release.
    fn end_blur_edit(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.blur_edit else { return false };
        let (gallery, file) = (self.item().0.clone(), self.item().1.file.clone());
        match edit {
            // not pressed yet: a release alone does nothing
            BlurEdit::Add(None) => return true,
            BlurEdit::Add(Some((from, _))) => {
                let corners = (
                    self.picture_point(clamp_to(self.area, from)),
                    self.picture_point(clamp_to(self.area, at)),
                );
                if let (Some(a), Some(b)) = corners {
                    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
                    let (w, h) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
                    // a click, or a sliver: nothing to hide
                    if w > 0.01 && h > 0.01 {
                        cx.emit(ViewerEvent::AddBlur {
                            gallery,
                            file,
                            rect: [x, y, w, h],
                        });
                    }
                }
            }
            BlurEdit::Remove => {
                let Some((px, py)) = self.picture_point(at) else {
                    return true;
                };
                // the last one drawn is on top
                if let Some(index) = self.blur_areas().iter().rposition(|a| a.contains(px, py)) {
                    cx.emit(ViewerEvent::RemoveBlur { gallery, file, index });
                } else {
                    return true;
                }
            }
        }
        self.blur_edit = None;
        cx.notify();
        true
    }

    /// Over the picture while a blur edit waits: Add's box as it is dragged, or every area Remove can take, and a
    /// line saying what to do. Drawn in the viewer's own dark chrome.
    #[allow(clippy::many_single_char_names)] // corners and sides
    fn blur_edit_layer(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let edit = self.blur_edit?;
        let ring = look::stage_accent(cx).0;
        let o = self.orient(self.index);
        let (w, h) = self.dims()?;
        let View { scale, offset } = self.view;
        #[allow(clippy::cast_precision_loss)]
        let (dw, dh) = (w as f32 * scale, h as f32 * scale);
        let frame = |l: f32, t: f32, fw: f32, fh: f32| {
            div()
                .absolute()
                .left(px(l))
                .top(px(t))
                .w(px(fw))
                .h(px(fh))
                .border_2()
                .border_color(ring)
                .rounded_sm()
        };
        let mut boxes: Vec<AnyElement> = Vec::new();
        let hint = match edit {
            BlurEdit::Add(drag) => {
                if let Some((a, b)) = drag {
                    let (a, b) = (
                        clamp_to(self.area, a) - self.area.origin,
                        clamp_to(self.area, b) - self.area.origin,
                    );
                    let (l, t) = (a.x.as_f32().min(b.x.as_f32()), a.y.as_f32().min(b.y.as_f32()));
                    let (r, bt) = (a.x.as_f32().max(b.x.as_f32()), a.y.as_f32().max(b.y.as_f32()));
                    boxes.push(frame(l, t, r - l, bt - t).into_any_element());
                }
                "Drag a box round the face. Esc cancels."
            }
            BlurEdit::Remove => {
                for area in self.blur_areas().iter() {
                    let m = area.mask();
                    let (a, b) = (turned_point(o, (m.x, m.y)), turned_point(o, (m.x + m.w, m.y + m.h)));
                    let (l, t) = (a.0.min(b.0) * dw + offset.0, a.1.min(b.1) * dh + offset.1);
                    let (fw, fh) = ((a.0 - b.0).abs() * dw, (a.1 - b.1).abs() * dh);
                    boxes.push(frame(l, t, fw, fh).into_any_element());
                }
                "Click a blur to show that face again. Esc cancels."
            }
        };
        Some(
            div()
                .id("viewer-blur-edit")
                .debug_selector(|| "viewer-blur-edit".into())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(boxes)
                .child(
                    // under the top bar: the filmstrip covers the stage's foot
                    div()
                        .absolute()
                        .top(px(64.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(look::PANEL)
                                .text_color(look::CHROME_FG)
                                .text_sm()
                                .child(hint),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Asks the app for Upscale's dialog over the picture shown (`viewer.upscale`). Not during a pass, which writes
    /// nothing until **Apply**.
    pub fn upscale(&mut self, cx: &mut Context<Self>) {
        if self.pass.is_some() {
            cx.emit(ViewerEvent::Refused(PASS_REFUSES));
            return;
        }
        if let Some(ask) = self.picture_ask() {
            cx.emit(crate::upscale_view::UpscaleAsk(ask));
        }
    }

    /// Asks the app to set the current picture aside; it leaves the viewer once that worked (`drop_item`).
    pub fn set_aside(&mut self, cx: &mut Context<Self>) {
        // in a pass a mark, on or off again: nothing goes until Apply
        let at = self.target();
        if let (Some(pass), Some((g, p))) = (&mut self.pass, self.items.get(at)) {
            pass.toggle_trash(&(g.clone(), p.file.clone()));
            return self.pass_advance(cx);
        }
        if let Some((g, p)) = self.items.get(self.target()) {
            cx.emit(EditRequest(Edit::SetAside(vec![(g.clone(), p.file.clone())])));
        }
    }

    /// A picture was set aside: it leaves the viewer, which shows the next one (or the one before when it was the
    /// last), and closes when none is left.
    pub fn drop_item(&mut self, gallery: &str, file: &str, cx: &mut Context<Self>) {
        let Some(gone) = self.items.iter().position(|(g, p)| g == gallery && p.file == file) else {
            return;
        };
        let shown = self.index;
        let next = if gone == shown {
            self.sequence
                .walk(gone, 1, 1, false)
                .into_iter()
                .chain(self.sequence.walk(gone, -1, 1, false))
                .next()
        } else {
            Some(shown)
        };
        // everything kept by index shifts down by one: start the decodes again rather than renumber them
        self.end_fade();
        self.stop_anim();
        self.animated.clear();
        self.anim_failed.clear();
        self.loads.clear();
        self.sizes.clear();
        self.made.clear();
        // turned pictures keep their turn, renumbered
        self.orients = std::mem::take(&mut self.orients)
            .into_iter()
            .filter(|(i, _)| *i != gone)
            .map(|(i, o)| (if i > gone { i - 1 } else { i }, o))
            .collect();
        self.failed.clear();
        let all = self.cache.drain();
        self.let_go(all);
        Arc::make_mut(&mut self.items).remove(gone);
        let Some(next) = next else {
            cx.emit(ViewerEvent::Close(0));
            return;
        };
        let index = if next > gone { next - 1 } else { next };
        self.sequence = Sequence::new(&self.items, self.prefs.order, index, self.seed);
        self.strip_sizes = Rc::new(vec![size(px(STRIP_TILE + STRIP_GAP), px(STRIP_TILE)); self.items.len()]);
        self.index = self.snap(index);
        self.hover_side = None;
        self.reading.reset(self.sequence.pos(self.index));
        self.zoomed = false;
        self.drawn = false;
        self.load(cx);
        self.filmstrip_scroll
            .scroll_to_item(self.sequence.pos(self.index), ScrollStrategy::Center);
        cx.notify();
    }

    /// The right-click menu closes (a choice, a click elsewhere, Esc, the cover going up).
    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Opens the menu at `at` with the keyboard on its first row.
    fn open_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let in_gallery = self.in_gallery;
        self.menu_list = VIEWER_MENU
            .iter()
            .copied()
            .filter(|id| *id != "viewer.go_gallery" || !in_gallery)
            .collect();
        self.open_list(at, window, cx);
    }

    /// The More button's menu: what the owner's bar leaves out.
    fn open_more(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let bar = customise::current(cx).bar(customise::Place::Viewer);
        self.menu_list = customise::more(customise::Place::Viewer, &bar);
        self.open_list(at, window, cx);
    }

    fn open_list(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = Some(at);
        self.menu_row = 0;
        self.menu_focus.focus(window, cx);
        cx.notify();
    }

    /// Whether the menu's row for `id` can act now.
    #[must_use]
    pub fn menu_enabled(&self, id: &str) -> bool {
        match id {
            // a separator is never a row to land on, nor the plugins' slot (its rows are clicked, ADR 0023)
            "-" | "plugins.actions" => false,
            "viewer.open_source" => self.source_page().is_some(),
            "viewer.go_gallery" => !self.in_gallery,
            "viewer.anim_toggle" | "viewer.anim_prev" | "viewer.anim_next" => self.anim_here().is_some(),
            // a video isn't turned, and spreads and the strip show pictures as they are turned in one picture
            "viewer.add_blur" => self.can_edit_blur(),
            "viewer.remove_blur" => self.can_edit_blur() && !self.blur_areas().is_empty(),
            // heavy work waits for a show to stop (the look indexer's rule)
            "viewer.upscale" => !is_video(&self.item().1.file) && !self.playing,
            "viewer.rotate_cw" | "viewer.rotate_ccw" | "viewer.flip" => {
                self.mode == Mode::Single && !is_video(&self.item().1.file)
            }
            _ => true,
        }
    }

    /// Runs the menu's row `i`: the menu closes, the viewer has the keyboard again, and the row's action runs there.
    fn menu_choose(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(def) = self.menu_list.get(i).and_then(|id| crate::actions::find(id)) else {
            return;
        };
        if !self.menu_enabled(def.id) {
            return;
        }
        self.close_menu(cx);
        self.focus.focus(window, cx);
        window.dispatch_action((def.make)(), cx);
    }

    /// The menu's keys: Up and Down move between the rows it can run, Enter (or Space) runs one.
    fn menu_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.menu_list.len();
        if n == 0 {
            return;
        }
        let step = |from: usize, d: usize| (1..=n).map(move |k| (from + k * d) % n);
        let next = match e.keystroke.key.as_str() {
            "down" => step(self.menu_row, 1).find(|&i| self.menu_enabled(self.menu_list[i])),
            "up" => step(self.menu_row, n - 1).find(|&i| self.menu_enabled(self.menu_list[i])),
            "enter" | "space" => {
                cx.stop_propagation();
                return self.menu_choose(self.menu_row, window, cx);
            }
            _ => return,
        };
        cx.stop_propagation();
        if let Some(i) = next {
            self.menu_row = i;
            cx.notify();
        }
    }

    /// The right-click menu on the viewer's dark palette: `VIEWER_MENU`'s rows, each running its action here.
    fn menu_panel(&self, at: Point<Pixels>, cx: &mut Context<Self>) -> AnyElement {
        let plugin_rows = plugin_rows(cx);
        let slot_empty = plugin_rows.is_empty();
        let mut plugin_rows = Some(plugin_rows);
        // the rows are drawn here, not by a menu component: the control registry hears of them by label
        crate::qa::note_menu(
            &self
                .menu_list
                .iter()
                .filter_map(|id| crate::actions::find(id))
                .map(|d| (d.label, Some(d.id)))
                .collect::<Vec<_>>(),
        );
        let rows = self.menu_list.iter().enumerate().filter_map(|(i, id)| {
            if *id == "plugins.actions" {
                return plugin_rows.take().filter(|r| !r.is_empty()).map(|r| {
                    div()
                        .flex()
                        .flex_col()
                        .children(r.into_iter().enumerate().map(|(k, (label, action))| {
                            div()
                                .id(("viewer-menu-plugin", k))
                                .role(Role::MenuItem)
                                .aria_label(SharedString::from(label.clone()))
                                .w_full()
                                .px_3()
                                .py_1()
                                .rounded(px(6.))
                                .hover(|s| s.bg(look::CHROME_HOVER))
                                .on_click(cx.listener(move |v, _, window, cx| {
                                    v.close_menu(cx);
                                    v.focus.focus(window, cx);
                                    window.dispatch_action(action.boxed_clone(), cx);
                                }))
                                .child(chrome::text(label))
                        }))
                        .into_any_element()
                });
            }
            // the rule after an empty plugins' slot would sit beside the one before it
            if *id == "-" && slot_empty && i > 0 && self.menu_list[i - 1] == "plugins.actions" {
                return None;
            }
            if *id == "-" {
                // a thin rule between the menu's groups, in the dark palette's muted colour
                return Some(
                    div()
                        .my_1()
                        .mx_2()
                        .h(px(1.))
                        .bg(look::CHROME_MUTED.opacity(0.4))
                        .into_any_element(),
                );
            }
            let def = crate::actions::find(id)?;
            let enabled = self.menu_enabled(def.id);
            // a menu's rows read from the left, unlike a button's centred label
            Some(
                div()
                    .id(SharedString::from(format!("viewer-menu-{}", def.id)))
                    .role(Role::MenuItem)
                    .aria_label(def.label)
                    .w_full()
                    .px_3()
                    .py_1()
                    .rounded(px(6.))
                    .when(!enabled, |d| d.text_color(look::CHROME_MUTED))
                    .when(enabled, |d| {
                        d.hover(|s| s.bg(look::CHROME_HOVER))
                            .on_click(cx.listener(move |v, _, window, cx| v.menu_choose(i, window, cx)))
                    })
                    .when(i == self.menu_row, |d| d.bg(look::CHROME_HOVER))
                    .child(chrome::text(def.label))
                    .into_any_element(),
            )
        });
        deferred(
            anchored().position(at).snap_to_window_with_margin(px(8.)).child(
                div()
                    .id("viewer-menu")
                    .test_support()
                    .track_focus(&self.menu_focus)
                    .role(Role::Menu)
                    .aria_label("Picture menu")
                    .on_key_down(cx.listener(Self::menu_key))
                    .occlude()
                    .min_w(rems(12.))
                    .p_1()
                    .flex()
                    .flex_col()
                    .rounded(px(8.))
                    .bg(look::PANEL)
                    .text_color(look::CHROME_FG)
                    .children(rows)
                    .on_mouse_down_out(cx.listener(|v, _, _, cx| v.close_menu(cx))),
            ),
        )
        .into_any_element()
    }

    /// The gallery `d` steps from the current one in the galleries grid's order; nothing past either end, or when
    /// the viewer wasn't opened from a gallery.
    fn gallery(&mut self, d: isize, cx: &mut Context<Self>) {
        if self.pass.is_some() {
            return;
        }
        let (Some(names), Some((current, _))) = (&self.gallery_names, self.items.get(self.index)) else {
            return;
        };
        let next = names
            .iter()
            .position(|n| n == current)
            .and_then(|i| i.checked_add_signed(d))
            .and_then(|i| names.get(i));
        if let Some(name) = next {
            cx.emit(ViewerEvent::Gallery(name.clone()));
        }
    }

    /// Esc: the slideshow popover, the key list or details close first, then a zoomed picture goes back to fit, then
    /// the viewer closes.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pass_card {
            // the card's way back is Keep going's
            self.pass_keep_going(cx);
        } else if self.blur_edit.is_some() {
            self.blur_edit = None;
        } else if self.menu.is_some() {
            self.menu = None;
            self.focus.focus(window, cx);
        } else if self.slide_menu.is_some() {
            self.toggle_slide_menu(window, cx);
        } else if self.view_menu {
            self.view_menu = false;
        } else if self.key_list {
            self.key_list = false;
        } else if self.details {
            self.details = false;
            self.facts = None;
        } else if self.zoomed || self.fit != Fit::Fit {
            self.fit = Fit::Fit;
            self.zoomed = false;
        } else {
            self.leave(cx);
        }
        cx.notify();
    }

    /// Back or Esc: closes, or in a pass with something decided, shows its card first.
    fn leave(&mut self, cx: &mut Context<Self>) {
        if self.pass.as_ref().is_some_and(Pass::any) {
            self.pass_card = true;
            cx.notify();
        } else {
            cx.emit(ViewerEvent::Close(self.index));
        }
    }

    /// The pass's picture shown.
    fn pass_id(&self) -> Option<Id> {
        self.pass.as_ref()?;
        self.items.get(self.target()).map(|(g, p)| (g.clone(), p.file.clone()))
    }

    /// After a decision: the next picture, or at the last one the card.
    fn pass_advance(&mut self, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        if self.sequence.pos(self.index) + 1 >= self.sequence.len() {
            self.pass_card = true;
        } else {
            self.step(1, cx);
        }
        cx.notify();
    }

    /// **Keep** (`viewer.keep`, Enter): no longer for the Trash, and on to the next.
    pub fn keep_shown(&mut self, cx: &mut Context<Self>) {
        if self.pass_card {
            return;
        }
        let Some(id) = self.pass_id() else { return };
        if let Some(pass) = &mut self.pass {
            pass.keep(&id);
        }
        self.pass_advance(cx);
    }

    /// **Done**: the card, whatever was decided.
    pub fn pass_done(&mut self, cx: &mut Context<Self>) {
        if self.pass.is_some() {
            self.pass_card = true;
            self.card_wants_focus = true;
            cx.notify();
        }
    }

    /// **Keep going**: back to the first picture not shown yet, else the last.
    pub fn pass_keep_going(&mut self, cx: &mut Context<Self>) {
        let Some(at) = self.pass.as_ref().map(Pass::resume_at) else {
            return;
        };
        self.pass_card = false;
        self.go_to(at, cx);
        cx.notify();
    }

    /// **Apply** (reading **Close** when nothing changes): the app lets the viewer go and makes the changes as one.
    pub fn pass_apply(&mut self, cx: &mut Context<Self>) {
        let Some(pass) = &self.pass else { return };
        let done = pass.any().then(|| pass.clone());
        cx.emit(ViewerEvent::PassDone(done));
    }

    /// Enter or Space on the card: the viewer's own keys (Keep, Play) would take them before the button does, so the
    /// card presses the button that has the keyboard.
    fn press_card_button(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.apply_focus.is_focused(window) {
            self.pass_apply(cx);
        } else if self.card_focus[0].is_focused(window) {
            self.pass_keep_going(cx);
        } else if self.card_focus[1].is_focused(window) {
            self.pass_forget(cx);
        }
    }

    /// **Forget the changes**: the viewer goes with nothing written.
    pub fn pass_forget(&mut self, cx: &mut Context<Self>) {
        if self.pass.is_some() {
            cx.emit(ViewerEvent::PassDone(None));
        }
    }

    /// The tag editor's Done during a pass: its tags folded into the marks, not applied. The pass stays on the
    /// picture.
    pub fn pass_tags(&mut self, list: Vec<(String, String, Vec<String>)>, cx: &mut Context<Self>) {
        let Some(pass) = &mut self.pass else { return };
        for (g, f, tags) in list {
            pass.set_tags(&(g, f), tags);
        }
        cx.notify();
    }

    /// Double-click: 1:1 from the fitted view, else back to fit.
    fn toggle_actual(&mut self) {
        if self.mode != Mode::Single {
            return;
        }
        self.fit = if self.fit == Fit::Fit && !self.zoomed {
            Fit::Actual
        } else {
            Fit::Fit
        };
        self.zoomed = false;
    }

    fn on_scroll(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(WHEEL_LINE));
        let (x, y) = (d.x.as_f32(), d.y.as_f32());
        match self.mode {
            Mode::Single => {}
            // a spread draws at fit: the wheel does nothing there
            Mode::Spread => return,
            Mode::Strip => return self.strip_scroll_by(-f64::from(y), cx),
        }
        // a trackpad's sideways swipe turns the page (a picture zoomed in is left alone, and so is a pointer wheel)
        // a swipe turns the page unless the picture was zoomed or dragged by hand (in Fill or 1:1 too)
        if e.delta.precise() && self.gestures.swipe && !self.zoomed {
            let now = cx.background_executor().now();
            if let Some(dir) = self.swipe.feed((x, y), e.touch_phase, now) {
                self.go(dir, cx);
            }
            if x.abs() > 2.0 * y.abs() {
                return;
            }
        }
        // the Turn wheel; Ctrl+wheel zooms either way
        if self.gestures.wheel == Wheel::Turn && !e.modifiers.control {
            if let Some(dir) = wheel_turn(&mut self.wheel_acc, e.delta) {
                self.go(dir, cx);
            }
            return;
        }
        // nothing on screen (a video, still loading) or nothing scrolled (a gesture's end): nothing to zoom
        if self.shown_image().is_none() || y == 0.0 {
            return;
        }
        let cursor = e.position - self.area.origin;
        self.view = zoom_at(self.view, wheel_factor(y), (cursor.x.as_f32(), cursor.y.as_f32()));
        self.zoomed = true;
        cx.notify();
    }

    /// A trackpad pinch zooms about its centre.
    fn on_pinch(&mut self, e: &PinchEvent, cx: &mut Context<Self>) {
        // a pinch's start and end carry no change: they zoom nothing
        if self.mode != Mode::Single || self.shown_image().is_none() || e.delta == 0.0 {
            return;
        }
        let cursor = e.position - self.area.origin;
        self.view = zoom_at(self.view, 1.0 + e.delta, (cursor.x.as_f32(), cursor.y.as_f32()));
        self.zoomed = true;
        cx.notify();
    }

    fn on_drag(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(last) = self.drag.filter(|_| self.mode == Mode::Single) else {
            return;
        };
        if e.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        if let Some(dims) = self.dims() {
            let d = e.position - last;
            self.view = pan(self.view, (d.x.as_f32(), d.y.as_f32()), dims, self.area_size());
            self.zoomed = true;
            cx.notify();
        }
        self.drag = Some(e.position);
    }

    /// The picture, placed by the view; a video's stand-in; or why it didn't open.
    #[allow(clippy::too_many_lines)] // one stage, read top to bottom
    fn stage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (gallery, p) = self.item().clone();
        let content = if self.mode == Mode::Strip {
            let seq = &self.sequence;
            self.reading
                .element(
                    |pos| self.drawable(&(seq.at(pos), Kind::Strip)).cloned(),
                    |image| self.picture(image),
                )
                .into_any_element()
        } else if self.mode == Mode::Spread {
            self.spread_stage()
        } else if is_video(&p.file) {
            self.video(&gallery, &p.file, cx)
        } else if let Some(problem) = self.problem() {
            div()
                .debug_selector(|| "viewer-problem".into())
                .size_full()
                .child(centred(format!("This picture didn't open: {problem}")))
                .into_any_element()
        } else {
            match (self.shown_image(), self.dims()) {
                (Some(image), Some((w, h))) => {
                    if !self.zoomed {
                        self.carry_from = None;
                        self.view = fitted(self.fit, (w, h), self.area_size());
                    } else if let Some(from) = self.carry_from.take() {
                        self.view = carried(self.view, from, (w, h), self.area_size());
                    }
                    let View { scale, offset } = self.view;
                    #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
                    let (w, h) = (w as f32 * scale, h as f32 * scale);
                    // Ken Burns: grown about the middle, then moved toward a corner (fractions of the fit size)
                    let kb = self.ken_burns(cx).unwrap_or(NO_KEN_BURNS);
                    self.kb_drawn = Some((self.index, kb));
                    let (z, (dx, dy)) = kb;
                    let (left, top) = (
                        offset.0 + w * (dx - (z - 1.0) / 2.0),
                        offset.1 + h * (dy - (z - 1.0) / 2.0),
                    );
                    self.picture(&image)
                        .debug_selector(|| "viewer-picture".into())
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(w * z))
                        .h(px(h * z))
                        .into_any_element()
                }
                _ => div().into_any_element(),
            }
        };
        div()
            .id("viewer-stage")
            .debug_selector(|| "viewer-stage".into())
            // findable by UI tests (a no-op in the app's own build)
            .test_support()
            .size_full()
            .relative()
            .overflow_hidden()
            .child(area_watch(cx.entity().downgrade()))
            .children(self.leaving_layer())
            // the new picture fades in over the leaving one
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .opacity(1.0 - self.leaving_alpha().unwrap_or(0.0))
                    .child(content),
            )
            .children(self.blur_edit_layer(cx))
            .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| v.on_scroll(e, cx)))
            .on_pinch(cx.listener(|v, e: &PinchEvent, _, cx| v.on_pinch(e, cx)))
            // the mouse's side buttons: back is the previous picture, forward the next
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|v, _: &MouseDownEvent, _, cx| {
                    // the root's Go back would close the viewer
                    cx.stop_propagation();
                    v.go(Dir::Prev, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|v, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    v.go(Dir::Next, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &MouseDownEvent, window, cx| {
                    if v.slide_menu.is_some() {
                        // a click off the popover closes it, and does nothing else
                        v.toggle_slide_menu(window, cx);
                    } else if let Some(BlurEdit::Add(_)) = v.blur_edit {
                        // Add a blur's box starts here, in place of a pan
                        v.blur_edit = Some(BlurEdit::Add(Some((e.position, e.position))));
                        cx.notify();
                    } else if v.blur_edit.is_some() {
                    } else if e.click_count == 2 {
                        // a double-click, not two clicks: the first one's bar toggle never happens
                        v.click_toggle = None;
                        v.press = None;
                        match v.gestures.double_click {
                            DoubleClick::ActualSize => v.toggle_actual(),
                            DoubleClick::FullScreen => cx.emit(ViewerEvent::Fullscreen),
                        }
                        cx.notify();
                    } else {
                        v.drag = Some(e.position);
                        v.press = Some(e.position);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                v.pointer_moved(cx);
                v.point_page(e.position);
                if let Some(BlurEdit::Add(Some((from, _)))) = v.blur_edit {
                    v.blur_edit = Some(BlurEdit::Add(Some((from, e.position))));
                    cx.notify();
                    return;
                }
                v.on_drag(e, cx);
            }))
            // off the stage (out of the window): the actions go back to the first page, unless the menu took it. GPUI
            // also says "not over" on a redraw with the pointer still, so only a pointer really outside counts; a bar
            // over the stage clears it in `hover_bar`
            .on_hover(cx.listener(|v, over: &bool, window, _| {
                if !*over && v.menu.is_none() && !v.area.contains(&window.mouse_position()) {
                    v.hover_side = None;
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, e: &MouseUpEvent, _, cx| {
                    v.drag = None;
                    if !v.end_blur_edit(e.position, cx) {
                        v.clicked(e.position, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, e: &MouseDownEvent, window, cx| {
                    v.point_page(e.position);
                    v.open_menu(e.position, window, cx);
                }),
            )
            .into_any_element()
    }

    /// The stage, then the edged copies of small pictures it no longer drew leave the atlas next frame.
    fn edged_stage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.edged.get_mut().begin();
        let stage = self.stage(cx);
        self.unshown.extend(self.edged.get_mut().end());
        stage
    }

    /// A decoded picture filling the box its caller places: a small one through its edged copy (`Edged`).
    fn picture(&self, image: &Arc<RenderImage>) -> gpui_kit::Div {
        let (w, h) = image_size(image);
        let frame = div().overflow_hidden();
        if w.max(h) > Edged::PACKED_SIDE || w == 0 || h == 0 {
            return frame.child(img(image.clone()).size_full().object_fit(ObjectFit::Fill));
        }
        // one more texel on every side than the box, clipped back to it
        #[allow(clippy::cast_precision_loss)] // at most 512
        let (w, h) = (w as f32, h as f32);
        frame.child(
            img(self.edged.borrow_mut().copy(image))
                .absolute()
                .left(relative(-1.0 / w))
                .top(relative(-1.0 / h))
                .w(relative((w + 2.0) / w))
                .h(relative((h + 2.0) / h))
                .object_fit(ObjectFit::Fill),
        )
    }

    /// A spread: its pages fitted each into half the stage, meeting in the middle (a page alone sits in the middle).
    fn spread_stage(&self) -> AnyElement {
        let (aw, ah) = self.area_size();
        let pages = self.pages();
        let lone = pages.len() == 1;
        let drawn = pages.iter().enumerate().map(|(k, &j)| {
            let left_of = |w: f32| {
                if lone {
                    (aw - w) / 2.0
                } else if k == 0 {
                    aw / 2.0 - w
                } else {
                    aw / 2.0
                }
            };
            let image = self
                .drawable(&(j, Kind::Full))
                .or_else(|| self.drawable(&(j, Kind::Thumb)))
                .cloned();
            let Some((image, (w, h))) = image.zip(self.dims_of(j)) else {
                // a video, a page that didn't open or is still decoding: a panel in its half, as the strip has
                return div()
                    .debug_selector(|| "viewer-spread-blank".into())
                    .absolute()
                    .left(px(left_of(aw / 2.0)))
                    .top_0()
                    .w(px(aw / 2.0))
                    .h(px(ah))
                    .bg(look::PANEL)
                    .into_any_element();
            };
            let View { scale, offset } = fitted(Fit::Fit, (w, h), (aw / 2.0, ah));
            #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
            let (w, h) = (w as f32 * scale, h as f32 * scale);
            self.picture(&image)
                .absolute()
                .left(px(left_of(w)))
                .top(px(offset.1))
                .w(px(w))
                .h(px(h))
                .into_any_element()
        });
        div()
            .debug_selector(|| "viewer-spread".into())
            .size_full()
            .children(drawn)
            .into_any_element()
    }

    /// Why the current picture isn't shown: its full size failed, or nothing is shown and its thumbnail failed.
    #[must_use]
    pub fn problem(&self) -> Option<&String> {
        let i = self.index;
        if self.full().is_some() {
            return None;
        }
        self.failed.get(&(i, Kind::Full)).or_else(|| {
            self.shown_image()
                .is_none()
                .then(|| self.failed.get(&(i, Kind::Thumb)))
                .flatten()
        })
    }

    /// The leaving picture, fitted and moved as it was on its last frame, under the new one.
    fn leaving_layer(&self) -> Option<AnyElement> {
        let (_, image, _, _, (z, (dx, dy))) = self.leaving.as_ref()?;
        let dims = image_size(image);
        let View { scale, offset } = fitted(self.fit, dims, self.area_size());
        #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
        let (w, h) = (dims.0 as f32 * scale, dims.1 as f32 * scale);
        // as `stage` places it
        let (left, top) = (
            offset.0 + w * (dx - (z - 1.0) / 2.0),
            offset.1 + h * (dy - (z - 1.0) / 2.0),
        );
        Some(
            self.picture(image)
                .debug_selector(|| "viewer-leaving".into())
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(w * z))
                .h(px(h * z))
                .into_any_element(),
        )
    }

    /// Videos don't play here: the default player opens the file, which only a plain library has as a playable file.
    fn video(&self, gallery: &str, file: &str, cx: &mut Context<Self>) -> AnyElement {
        let placeholder = if self.lib.key_state() == KeyState::Ok {
            div()
                .debug_selector(|| "video-encrypted".into())
                .child(chrome::stage_empty(
                    IconName::ImageOff,
                    "A video",
                    ENCRYPTED_VIDEO,
                    None,
                ))
        } else {
            let path = self.lib.picture_path(gallery, file);
            let open = Button::new("open-video")
                .label("Open in default player")
                // outline: nothing here is a default commit (review 2026-12-11, K7)
                .outline()
                .on_click(cx.listener(move |_, _, _, cx| {
                    if let Ok(path) = &path {
                        cx.open_with_system(path);
                    }
                }));
            div().debug_selector(|| "video-open".into()).child(chrome::stage_empty(
                IconName::ImageOff,
                "A video",
                "Videos play in your default player.",
                Some(open),
            ))
        };
        div()
            .id("video-placeholder")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(placeholder)
            .into_any_element()
    }

    /// Whether a bar's coming and going is animated: not for the first showing, and never under reduce motion
    /// (then it is a cut).
    #[must_use]
    pub fn bars_animate(&self, cx: &App) -> bool {
        self.bars_generation != 0 && !cx.reduce_motion()
    }

    /// Fades a bar in, or out over the last `BARS_FADE` before idle.
    fn faded(&self, bar: gpui_kit::Div, id: &'static str, cx: &App) -> AnyElement {
        // the bar's id either way, so its controls keep their place; observed (tests) only while it fades
        let bar = bar.id(id);
        if !self.bars_animate(cx) {
            return bar.into_any_element();
        }
        let out = self.bars_fading;
        bar.test_support()
            .with_animation((id, self.bars_generation), Animation::new(BARS_FADE), move |bar, d| {
                bar.opacity(if out { 1.0 - d } else { d })
            })
            .into_any_element()
    }

    /// The top bar, or with the bars hidden (H, Fade, full screen, a show) its note on the stage, so it is still seen.
    fn top_or_note(&self, bars: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if bars {
            Some(self.top_bar(cx))
        } else {
            self.note().map(stage_note)
        }
    }

    /// The top overlay on its scrim: Back, where we are, then star, play, the slideshow chip, details and full
    /// screen; the progress hairline runs across its top edge while a show plays.
    fn top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let row = if self.pass.is_some() {
            self.pass_row(cx)
        } else {
            self.plain_row(cx)
        };
        let progress = self.playing.then(|| {
            div()
                .id("viewer-progress")
                .test_support()
                .absolute()
                .top_0()
                .left_0()
                .h(px(2.))
                .w(relative(self.progress()))
                .bg(look::stage_accent(cx).0.opacity(0.7))
        });
        let bar = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(SCRIM))
            // a stronger, even scrim under the bar's own 48 px, so its text reads over a bright picture, then the fade
            .bg(linear_gradient(
                180.,
                linear_color_stop(look::SCRIM_BAR, BAR / SCRIM),
                linear_color_stop(look::SCRIM_BOTTOM, 1.),
            ))
            .text_color(look::CHROME_FG)
            .child(row)
            .children(progress);
        self.faded(bar, "viewer-top-fade", cx)
    }

    /// The top bar's row out of a pass: Back, where we are, the title, the rating and the owner's buttons.
    fn plain_row(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("viewer-top")
            .test_support()
            // the stage underneath doesn't zoom, drag or take clicks through a bar
            .occlude()
            .on_hover(cx.listener(|v, over: &bool, _, cx| v.hover_bar(*over, cx)))
            .flex()
            .items_center()
            .gap_1()
            .h(px(BAR))
            .px_2()
            // the traffic lights, when no sidebar is beside the viewer (`chrome::UNIFIED`)
            .when_some(crate::chrome::lights_room(cx), gpui_kit::Styled::pl)
            .child(Self::back_button(cx))
            .child(div().flex_shrink_0().ml_2().child(self.counter()))
            // a paused animation's frame
            .children(self.frame_counter().map(|c| {
                div()
                    .debug_selector(|| "viewer-frame".into())
                    .flex_shrink_0()
                    .ml_2()
                    .text_color(look::CHROME_MUTED)
                    .child(c)
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .ml_2()
                    // muted, but not so grey that it sinks into a bright picture under the scrim
                    .text_color(look::CHROME_FG.opacity(0.8))
                    .child(self.title.clone()),
            )
            .children(self.note().map(|n| {
                div()
                    .debug_selector(|| "viewer-note".into())
                    .flex_shrink_0()
                    .ml_3()
                    .child(n.to_string())
            }))
            .child(div().flex_1())
            // kept apart from the Star button, which is a different thing
            .children(
                crate::rating::stars(
                    "viewer-top-rating",
                    self.rating(),
                    look::mark(look::STAR_RATED, true),
                    14.,
                )
                .map(|s| div().mr_3().child(s)),
            )
            // named for Show me (the viewer's first-time hint); a row of its own, spaced as the bar spaces them
            .child(crate::showme::anchor(
                "viewer-actions",
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .children(self.top_actions(cx)),
            ))
            .into_any_element()
    }

    /// The top bar's row in a pass: Back, "Going through · 12 of 80" and what is decided so far, the rating, then
    /// **Keep**, **Move to Trash** and **Done**.
    fn pass_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.items.len();
        let at = self.sequence.pos(self.index) + 1;
        let counts = self.pass.as_ref().map_or_default(|p| p.summary().lines().join(" · "));
        let marked = self
            .pass_id()
            .and_then(|id| self.pass.as_ref()?.mark(&id).map(|m| m.trash))
            .unwrap_or(false);
        div()
            .id("viewer-top")
            .test_support()
            .occlude()
            .on_hover(cx.listener(|v, over: &bool, _, cx| v.hover_bar(*over, cx)))
            .flex()
            .items_center()
            .gap_1()
            .h(px(BAR))
            .px_2()
            // the traffic lights, when no sidebar is beside the viewer (`chrome::UNIFIED`)
            .when_some(crate::chrome::lights_room(cx), gpui_kit::Styled::pl)
            .child(Self::back_button(cx))
            .child(
                div()
                    .debug_selector(|| "pass-meta".into())
                    .flex_shrink_0()
                    .ml_2()
                    .child(observed(&format!("Going through · {at} of {n}"))),
            )
            .child(
                div()
                    .debug_selector(|| "pass-counts".into())
                    .min_w_0()
                    .truncate()
                    .ml_3()
                    .text_color(look::CHROME_FG.opacity(0.8))
                    .child(observed(&counts)),
            )
            .child(div().flex_1())
            .children(
                crate::rating::stars(
                    "viewer-top-rating",
                    self.rating(),
                    look::mark(look::STAR_RATED, true),
                    14.,
                )
                .map(|s| div().mr_3().child(s)),
            )
            .child(
                on_dark(chrome::action_button("pass-keep", "viewer.keep"), cx)
                    .label("Keep")
                    .on_click(cx.listener(|v, _, _, cx| v.keep_shown(cx))),
            )
            .child(
                on_dark(chrome::action_button("pass-trash", "viewer.set_aside"), cx)
                    .label("Move to Trash")
                    .toggled(marked)
                    .on_click(cx.listener(|v, _, _, cx| v.set_aside(cx))),
            )
            .child(
                on_dark(chrome::button("pass-done", crate::qa::Kind::Button), cx)
                    .label("Done")
                    .on_click(cx.listener(|v, _, _, cx| v.pass_done(cx))),
            )
            .into_any_element()
    }

    /// The bar's Back: closes, or in a pass with something decided, shows its card (`leave`).
    fn back_button(cx: &mut Context<Self>) -> Button {
        chrome_button("viewer-close", cx)
            .icon(IconName::ChevronLeft)
            .label("Back")
            .tooltip_with_action("Back", &Escape, Some(VIEWER))
            .on_click(cx.listener(|v, _, _, cx| v.leave(cx)))
    }

    /// "To the Trash" over the stage while the picture shown is marked for it.
    fn pass_trash_chip(&self) -> Option<AnyElement> {
        let id = self.pass_id()?;
        let marked = self.pass.as_ref()?.mark(&id).is_some_and(|m| m.trash);
        marked.then(|| {
            div()
                .absolute()
                .top(px(BAR + 8.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("pass-trash-chip")
                        .debug_selector(|| "pass-trash-chip".into())
                        .test_support()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .bg(look::SCRIM_BAR)
                        .text_color(look::CHROME_FG)
                        .child(Icon::from(IconName::Trash).small())
                        .child(observed("To the Trash")),
                )
                .into_any_element()
        })
    }

    /// The pass's card over the stage: what was gone through and what would change, then **Forget the changes**,
    /// **Keep going** and **Apply** (**Close** when nothing would change). Dark, as the viewer is.
    fn pass_card_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pass = self.pass.as_ref().filter(|_| self.pass_card)?;
        let title = crate::going_through::card_title(pass.seen(), pass.order.len());
        let mut lines = pass.summary().lines();
        let nothing = lines.is_empty();
        if nothing {
            lines.push("Nothing to change.".into());
        }
        let apply = chrome::button("pass-apply", crate::qa::Kind::Button)
            .track_focus(&self.apply_focus)
            .label(if nothing { "Close" } else { "Apply" })
            .primary()
            .on_click(cx.listener(|v, _, _, cx| v.pass_apply(cx)));
        let keep_going = on_dark(chrome::button("pass-keep-going", crate::qa::Kind::Button), cx)
            .track_focus(&self.card_focus[0])
            .label("Keep going")
            .on_click(cx.listener(|v, _, _, cx| v.pass_keep_going(cx)));
        let forget = on_dark(chrome::button("pass-forget", crate::qa::Kind::Button), cx)
            .track_focus(&self.card_focus[1])
            .label("Forget the changes")
            .on_click(cx.listener(|v, _, _, cx| v.pass_forget(cx)));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(look::SCRIM_BAR)
                .occlude()
                .child(
                    div()
                        .id("pass-card")
                        .debug_selector(|| "pass-card".into())
                        .test_support()
                        .role(Role::Dialog)
                        .aria_label(SharedString::from(title.clone()))
                        .w(rems(28.))
                        .max_w_full()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_6()
                        .rounded(px(8.))
                        .bg(look::PANEL)
                        .text_color(look::CHROME_FG)
                        .child(
                            div()
                                .text_size(rems(1.25))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(observed(&title)),
                        )
                        .children(lines.iter().map(|l| div().child(observed(l))))
                        .child(chrome::button_row(vec![forget, keep_going, apply])),
                )
                .into_any_element(),
        )
    }

    /// The top bar's buttons on the right.
    fn top_actions(&self, cx: &mut Context<Self>) -> Vec<Button> {
        let starred = self.items[self.target()].1.starred;
        let p = self.prefs;
        let amber = look::accent(Accent::Amber, ThemeMode::Dark).0;
        let star_icon = Icon::from(if starred { IconName::StarFill } else { IconName::Star });
        let bar = customise::current(cx).bar(customise::Place::Viewer);
        // one button for the whole slideshow: playing or not, and its speed; Play, loop, order and transition are in
        // its popover
        let slideshow = chrome_button("viewer-slideshow", cx)
            .icon(if self.playing { IconName::Pause } else { IconName::Play })
            .label(speed_label(p.interval))
            .tooltip("Play")
            .accessibility_label(self.status())
            .on_click(cx.listener(|v, _, window, cx| v.toggle_slide_menu(window, cx)));
        // M21's View menu stays beside the speed button, wherever that lands: neither is the owner's to move
        let mode = chrome_button("viewer-mode", cx)
            .label(self.mode.label())
            .icon(IconName::ChevronDown)
            .tooltip("View")
            .accessibility_label(format!("View: {}", self.mode.label()))
            .on_click(cx.listener(|v, _, window, cx| v.toggle_view_menu(window, cx)));
        let mut slideshow = vec![slideshow, mode];
        let mut out: Vec<Button> = Vec::new();
        // the speed and View buttons follow Play (the owner's bar may leave Play out: then they lead)
        if !bar.contains(&"viewer.play_pause") {
            out.append(&mut slideshow);
        }
        for id in &bar {
            // icon, name and tooltip (with its key) from the action table; the state shows in the icon and as pressed
            out.push(match *id {
                "viewer.star" => on_dark(chrome::action_button("viewer-star", "viewer.star"), cx)
                    .icon(star_icon.clone().when(starred, |i| i.text_color(amber)))
                    .toggled(starred)
                    .on_click(cx.listener(|v, _, _, cx| v.star(cx))),
                "viewer.play_pause" => on_dark(chrome::action_button("viewer-play", "viewer.play_pause"), cx)
                    .icon(if self.playing { IconName::Pause } else { IconName::Play })
                    .on_click(cx.listener(|v, _, _, cx| v.set_playing(!v.playing, cx))),
                "viewer.details" => on_dark(chrome::action_button("viewer-details", "viewer.details"), cx)
                    .on_click(cx.listener(|v, _, _, cx| v.set_details(!v.details, cx))),
                "viewer.fullscreen" => on_dark(chrome::action_button("viewer-fullscreen", "viewer.fullscreen"), cx)
                    .icon(if self.fullscreen {
                        IconName::Minimize2
                    } else {
                        IconName::Maximize2
                    })
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ViewerEvent::Fullscreen))),
                id => {
                    let on = match id {
                        "viewer.toggle_loop" => Some(p.loop_on),
                        "viewer.toggle_shuffle" => Some(p.order == Order::Shuffle),
                        _ => None,
                    };
                    let id: &'static str = id;
                    let element = SharedString::from(format!("viewer-bar-{id}"));
                    let button = match on {
                        Some(on) => chrome::action_toggle(element, id, on),
                        None => chrome::action_button(element, id),
                    };
                    on_dark(button, cx)
                        .disabled(!self.menu_enabled(id))
                        .on_click(cx.listener(move |v, _, window, cx| v.run_action(id, window, cx)))
                }
            });
            if *id == "viewer.play_pause" {
                out.append(&mut slideshow);
            }
        }
        if !customise::more(customise::Place::Viewer, &bar).is_empty() {
            out.push(
                on_dark(Button::new("viewer-more"), cx)
                    .icon(IconName::Ellipsis)
                    .tooltip("More")
                    .accessibility_label("More")
                    .on_click(cx.listener(|v, _, window, cx| {
                        let at = window.mouse_position();
                        v.open_more(at, window, cx);
                    })),
            );
        }
        out
    }

    /// Runs the registry action `id` here, as its key does.
    fn run_action(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(def) = crate::actions::find(id) else { return };
        self.focus.focus(window, cx);
        window.dispatch_action((def.make)(), cx);
    }

    /// How far the show has run toward the next slide, from 0 to 1 (the hairline's width).
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.clock.fraction(self.prefs.interval)
    }

    /// The bottom overlay on its scrim: the filmstrip.
    fn bottom_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let strip = h_virtual_list(cx.entity(), "filmstrip", self.strip_sizes.clone(), Self::strip_tiles)
            .track_scroll(&self.filmstrip_scroll)
            .w_full()
            .h(px(STRIP_TILE + 2.0 * STRIP_GAP))
            .p(px(STRIP_GAP));
        let bar = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .pt(px(SCRIM - STRIP_TILE - 2.0 * STRIP_GAP))
            .bg(linear_gradient(
                0.,
                linear_color_stop(look::SCRIM_TOP, 0.),
                linear_color_stop(look::SCRIM_BOTTOM, 1.),
            ))
            .child(
                div()
                    .id("viewer-bottom")
                    .test_support()
                    .occlude()
                    .on_hover(cx.listener(|v, over: &bool, _, cx| v.hover_bar(*over, cx)))
                    .child(strip),
            );
        self.faded(bar, "viewer-bottom-fade", cx)
    }

    /// The View button: its menu opens (closing the slideshow's popover) or closes.
    fn toggle_view_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide_menu.is_some() {
            self.toggle_slide_menu(window, cx);
        }
        self.view_menu = !self.view_menu;
        self.arm_idle(cx);
        cx.notify();
    }

    /// The View menu: the three modes, then the spread's two switches.
    fn view_menu_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let row = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .test_support()
                .role(Role::MenuItemCheckBox)
                .aria_label(label)
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(look::CHROME_HOVER))
                .child(
                    div()
                        .w(rems(1.))
                        .children(on.then(|| Icon::from(IconName::Check).small())),
                )
                .child(chrome::text(label))
        };
        let modes = Mode::ALL.map(|m| {
            let id = match m {
                Mode::Single => "viewer-mode-single",
                Mode::Spread => "viewer-mode-spread",
                Mode::Strip => "viewer-mode-strip",
            };
            row(id, m.label(), self.mode == m).on_click(cx.listener(move |v, _, _, cx| v.set_mode(m, cx)))
        });
        let sp = self.spread;
        let switches = [
            row("viewer-rtl", "Right to left", sp.right_to_left).on_click(cx.listener(move |v, _, _, cx| {
                v.set_spread(
                    SpreadPrefs {
                        right_to_left: !sp.right_to_left,
                        ..sp
                    },
                    cx,
                );
            })),
            row("viewer-cover", "Cover alone", sp.cover_alone).on_click(cx.listener(move |v, _, _, cx| {
                v.set_spread(
                    SpreadPrefs {
                        cover_alone: !sp.cover_alone,
                        ..sp
                    },
                    cx,
                );
            })),
        ];
        div()
            .id("viewer-mode-menu")
            .test_support()
            .role(Role::Menu)
            .aria_label("View")
            .occlude()
            .absolute()
            .top(px(BAR))
            .right(px(8.))
            .min_w(rems(12.))
            .p_1()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .bg(look::PANEL)
            .text_color(look::CHROME_FG)
            .children(modes)
            .child(div().my_1().h(px(1.)).bg(look::CHROME_HOVER))
            .children(switches)
            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                v.view_menu = false;
                v.arm_idle(cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// The slideshow chip's popover: Play or Pause, then speed, order, transition and loop, as in Settings → Slideshow.
    fn slide_menu_panel(&self, menu: &SlideMenu, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        // the popover sits on the dark stage, so its controls take the stage's accent, not the theme's
        let (accent, on_accent) = look::stage_accent(cx);
        let p = self.prefs;
        let row = |label: &'static str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(label)
                .child(control)
        };
        let speed = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().id("viewer-speed").test_support().w(rems(9.)).child(
                    Slider::new(&menu.speed)
                        .accessibility_label("Speed")
                        .bg(accent)
                        .text_color(on_accent),
                ),
            )
            .child(div().w(rems(3.)).child(speed_label(p.interval)))
            .into_any_element();
        let looping = Switch::new("viewer-loop")
            .checked(p.loop_on)
            .color(accent)
            .accessibility_label("Loop")
            .on_click(cx.listener(|v, on: &bool, _, cx| {
                if *on != v.prefs.loop_on {
                    v.toggle_loop(cx);
                }
            }));
        div()
            .id("viewer-slideshow-menu")
            .test_support()
            .occlude()
            .absolute()
            .top(px(BAR))
            .right(px(8.))
            .w(rems(22.))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            // the stage is dark in both themes, so the popover takes the viewer's palette, not the theme's
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(look::CHROME_HOVER)
            .bg(look::PANEL)
            .text_color(look::CHROME_FG)
            .shadow_lg()
            .child(
                Button::new("viewer-slide-play")
                    .icon(if self.playing { IconName::Pause } else { IconName::Play })
                    .label(if self.playing { "Pause" } else { "Play" })
                    .bg(accent)
                    .text_color(on_accent)
                    .tooltip_with_action("Play or pause", &PlayPause, Some(VIEWER))
                    .on_click(cx.listener(|v, _, _, cx| v.set_playing(!v.playing, cx))),
            )
            .child(row("Speed", speed))
            .child(row(
                "Order",
                div()
                    .w(rems(12.))
                    .child(stage_select("slideshow-order", "Order", &menu.order))
                    .into_any_element(),
            ))
            .child(row(
                "Transition",
                div()
                    .w(rems(12.))
                    .child(stage_select("slideshow-transition", "Transition", &menu.transition))
                    .into_any_element(),
            ))
            .child(row("Loop", looping.into_any_element()))
            .into_any_element()
    }

    /// What filmstrip tile `i` paints now; under blur, the placeholder until hovered.
    pub fn strip_painted(&self, i: usize, cx: &mut App) -> Tile {
        let (gallery, p) = &self.items[i];
        self.strip
            .update(cx, |t, _| self.reveal.painted(i, t, gallery, &p.file))
    }

    fn strip_tiles(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let wanted = near_to_far(range.clone(), self.items.len(), 4)
            .into_iter()
            .map(|p| {
                let i = self.sequence.at(p);
                (self.items[i].0.clone(), self.items[i].1.file.clone())
            })
            .collect();
        self.strip.update(cx, |t, cx| t.want(wanted, STRIP_TILE, window, cx));
        let ring = look::stage_accent(cx).0;
        range
            .map(|pos| {
                let i = self.sequence.at(pos);
                let (gallery, p) = &self.items[i];
                let tile = self
                    .strip
                    .update(cx, |t, _| self.reveal.painted(i, t, gallery, &p.file));
                let picture = match tile {
                    Tile::Ready(image) | Tile::Placeholder(image) => {
                        img(image).size_full().object_fit(ObjectFit::Cover).into_any_element()
                    }
                    Tile::Pending => div().into_any_element(),
                    // a video has no still: the film glyph in the viewer's muted chrome, readable on the stage
                    Tile::NoPreview => div()
                        .id(("strip-video", pos))
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(look::PANEL)
                        .child(
                            Icon::from(IconName::Film)
                                .size(rems(1.5))
                                .text_color(look::CHROME_MUTED),
                        )
                        .test_support()
                        .into_any_element(),
                };
                let current = i == self.index;
                div()
                    .id(("strip-tile", pos))
                    .group("strip-tile")
                    .w(px(STRIP_TILE + STRIP_GAP))
                    .h(px(STRIP_TILE))
                    .pr(px(STRIP_GAP))
                    .cursor_pointer()
                    .child(
                        div()
                            .size_full()
                            .relative()
                            .overflow_hidden()
                            .rounded(px(4.))
                            // the rest dim until hovered: a style refinement, so hovering redraws nothing
                            .when(!current, |d| {
                                d.opacity(0.7).group_hover("strip-tile", |s| s.opacity(1.))
                            })
                            .child(picture)
                            // the current tile's ring lies over the picture, so every picture fills its whole tile
                            // (a border, even a clear one, left a dark band round each)
                            .when(current, |d| {
                                d.child(div().absolute().inset_0().rounded(px(4.)).border_2().border_color(ring))
                            }),
                    )
                    .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                        if v.reveal.hover(i, *over) {
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |v, _, _, cx| v.go_to(i, cx)))
                    // findable by UI tests (a no-op in the app's own build)
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    fn details_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let (g, p) = &self.items[self.target()];
        let tags = self.tags_shown(&(g.clone(), p.file.clone())).map(|tags| {
            let chips = crate::tag_groups_settings::sorted(tags, cx)
                .into_iter()
                .enumerate()
                .map(|(i, tag)| {
                    let tag = tag.clone();
                    chip(SharedString::from(format!("viewer-tag-{i}")), tag.clone(), cx)
                        .cursor_pointer()
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ViewerEvent::SearchTag(tag.clone()))))
                        .test_support()
                });
            div().flex().flex_wrap().gap_1().children(chips).into_any_element()
        });
        let listed = self.dims_of(self.target());
        let dims = listed.map_or_else(|| "unknown".into(), |(w, h)| format!("{w} × {h}"));
        let aspect = listed.map(|(w, h)| {
            let a = mezzotint_core::histogram::aspect(w, h);
            match a.shape {
                Some(shape) => format!("{}  ·  {}", a.label(), picture_facts::shape_word(shape)),
                None => a.label(),
            }
        });
        let row = |label: &'static str, value: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_size(rems(0.875))
                        .text_color(look::CHROME_MUTED)
                        .child(observed(label)),
                )
                .child(value)
        };
        let text = |s: String| div().child(observed(&s)).into_any_element();
        let source = p.src.as_ref().map_or_else(
            || text("unknown".into()),
            // a code span: selectable, and never turned into a link
            |src| {
                let text = TextView::markdown("details-src", format!("`` {src} ``")).selectable(true);
                crate::addresses::menu(div().id("details-source").child(text).test_support(), Some(src), cx)
            },
        );
        div()
            .id("viewer-details-panel")
            .w(px(280.))
            .h_full()
            // a prompt runs long: the panel scrolls
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            // the viewer's dark in both themes, and so is its panel
            .bg(look::PANEL)
            .text_color(look::CHROME_FG)
            .child(row(
                "Rating",
                crate::rating::star_row("viewer-rating", self.rating(), Self::rate, cx),
            ))
            .child(row("Name", text(p.file.clone())))
            .child(row("Size", text(size_label(p.bytes))))
            .child(row("Dimensions", text(dims)))
            .when_some(read_by_plugin(&self.lib, &p.file), |d, name| {
                d.child(row("Format", text(format!("Read by plugin {name}"))))
            })
            .when_some(aspect, |d, a| d.child(row("Aspect ratio", text(a))))
            .child(row("Saved", text(date_label(p.mtime_ms))))
            .child(row("Source", source))
            .when_some(tags, |d, tags| d.child(row("Tags", tags)))
            .children(self.facts_rows(cx))
            .into_any_element()
    }

    /// The details panel's rows from what the picture carries: Taken, Camera, Exposure, Generation, other text, the
    /// histogram and the location's button (or, once clicked, the place as plain text). Empty sections are left out.
    fn facts_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(f) = &self.facts else {
            return Vec::new();
        };
        let label = |s: &'static str| {
            div()
                .text_size(rems(0.875))
                .text_color(look::CHROME_MUTED)
                .child(observed(s))
        };
        let row = |l: &'static str, body: Vec<AnyElement>| {
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(label(l))
                .children(body)
                .into_any_element()
        };
        let mut rows = Vec::new();
        if let Some(body) = Self::suggested_row(f, cx) {
            rows.push(row("Suggested", vec![body]));
        }
        if let Some(meta) = &f.meta {
            for (n, (title, lines)) in picture_facts::sections(meta).into_iter().enumerate() {
                let body = lines
                    .into_iter()
                    .enumerate()
                    .map(|(k, l)| {
                        let value = if l.code {
                            // selectable, never a link: a code span, as the source address is
                            TextView::markdown(
                                SharedString::from(format!("details-fact-{n}-{k}")),
                                format!("`` {} ``", l.value.replace('`', "'")),
                            )
                            .selectable(true)
                            .into_any_element()
                        } else {
                            div().child(observed(&l.value)).into_any_element()
                        };
                        match l.key {
                            Some(key) => div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(rems(0.75))
                                        .text_color(look::CHROME_MUTED)
                                        .child(observed(key)),
                                )
                                .child(value)
                                .into_any_element(),
                            None => value,
                        }
                    })
                    .collect();
                rows.push(row(title, body));
            }
        }
        if let Some(b) = &f.bins {
            let mut body = vec![picture_facts::histogram(b).into_any_element()];
            if self.animated.contains_key(&f.index) {
                body.push(
                    div()
                        .text_size(rems(0.75))
                        .text_color(look::CHROME_MUTED)
                        .child(observed("First frame"))
                        .into_any_element(),
                );
            }
            body.extend(
                picture_facts::clipping(b)
                    .into_iter()
                    .map(|c| div().text_size(rems(0.75)).child(observed(&c)).into_any_element()),
            );
            rows.push(row("Histogram", body));
        }
        if let Some(place) = f.meta.as_ref().and_then(|m| m.location) {
            let body = if f.location_shown {
                TextView::markdown(
                    "details-location",
                    format!("`` {} ``", picture_facts::location_text(&place)),
                )
                .selectable(true)
                .into_any_element()
            } else {
                let def = crate::actions::find("viewer.show_location");
                showme::anchor(
                    "viewer-show-location",
                    on_dark(Button::new("viewer-show-location").label("Show location"), cx)
                        .when_some(def, |b, d| {
                            b.tooltip_with_action(d.description, &*(d.make)(), d.context)
                        })
                        .on_click(cx.listener(|v, _, _, cx| v.show_location(cx))),
                )
                .into_any_element()
            };
            rows.push(row("Location", vec![body]));
        }
        rows
    }

    /// The details panel's **Suggested** row, while Search by look is on.
    fn suggested_row(f: &Facts, cx: &mut Context<Self>) -> Option<AnyElement> {
        crate::suggest_view::current(cx)?;
        if f.offer.is_none() && f.offering.is_none() {
            return None;
        }
        Some(crate::suggest_view::row(
            "details-suggest",
            f.offer.as_ref(),
            look::CHROME_MUTED,
            cx,
        ))
    }

    /// The viewer's own `?` list, on its dark palette: the registry's Viewer rows, with the keys bound now.
    fn key_list_panel(window: &Window) -> AnyElement {
        div()
            .id("viewer-key-list")
            .test_support()
            .absolute()
            .top(px(BAR + 8.))
            .left(px(16.))
            .p_4()
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(8.))
            .bg(look::PANEL)
            .text_color(look::CHROME_FG)
            .children(
                cheat_rows(Group::Viewer, "", window)
                    .into_iter()
                    .map(|(keys, _, what)| {
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(140.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(chrome::text(keys)),
                            )
                            .child(div().text_color(look::CHROME_MUTED).child(chrome::text(what)))
                    }),
            )
            .into_any_element()
    }
}

/// A button on the dark overlay: light ink and a white wash on hover, whatever the theme.
fn chrome_button(id: impl Into<gpui_kit::ElementId>, cx: &App) -> Button {
    on_dark(Button::new(id), cx)
}

/// The viewer's light-on-dark button look, whatever the theme.
/// Plain text the tests' painted-text record can read (a no-op outside tests).
fn observed(text: &str) -> impl IntoElement + use<> {
    let text = SharedString::from(text.to_string());
    text.clone().test_text(text)
}

pub(crate) fn on_dark(button: Button, cx: &App) -> Button {
    button
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(look::CHROME_FG)
                .hover(look::CHROME_HOVER)
                .active(look::CHROME_HOVER),
        )
        .compact()
}

fn centred(text: impl Into<SharedString>) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .child(text.into())
        .into_any_element()
}

/// Notes the picture area's bounds as laid out, for the zoom maths; a change draws again with the new size. The size
/// is learned while a frame is drawn, when a notify asks for no frame of its own: the next frame is asked for, as
/// the compare view's panes do (`pane_watch`, review 2026-12-02).
fn area_watch(view: WeakEntity<Viewer>) -> impl IntoElement {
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

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in self.evicted.drain(..) {
            // the atlas only forgets the image; there is nothing to recover from
            let _ = window.drop_image(image);
            self.dropped.fetch_add(1, Ordering::SeqCst);
        }
        for image in self.unshown.drain(..) {
            let _ = window.drop_image(image);
        }
        self.drawn = true;
        // the animation's frame too
        self.anim.iter_mut().for_each(|a| a.drawn = true);
        if self.items.is_empty() {
            // nothing opens a viewer on no pictures, but it must never panic if something does
            return centred("No pictures").into_any_element();
        }
        let fullscreen = window.is_fullscreen();
        if fullscreen != self.fullscreen {
            // in or out of full screen: whether the bars auto-hide changes
            self.fullscreen = fullscreen;
            self.arm_idle(cx);
        }
        self.sync_slide_menu(window, cx);
        // the card's Apply has the keyboard while it is up; the viewer has it again once it goes
        if self.pass_card
            && !self.apply_focus.contains_focused(window, cx)
            && (std::mem::take(&mut self.card_wants_focus) || self.focus.is_focused(window))
        {
            self.apply_focus.focus(window, cx);
        } else if !self.pass_card
            && [&self.apply_focus, &self.card_focus[0], &self.card_focus[1]]
                .iter()
                .any(|f| f.is_focused(window))
        {
            self.focus.focus(window, cx);
        }
        self.scale = window.scale_factor();
        if self.mode == Mode::Strip {
            self.lay_out_strip(cx);
        }
        let stage = self.edged_stage(cx);
        // the pass's card stands in for the bars while it is up
        let bars = self.bars_shown() && !self.pass_card;
        let top = self.top_or_note(bars, cx);
        let bottom = bars.then(|| self.bottom_bar(cx));
        let menu = self
            .slide_menu
            .as_ref()
            .filter(|_| bars)
            .map(|m| self.slide_menu_panel(m, cx));
        let view_menu = (self.view_menu && bars).then(|| self.view_menu_panel(cx));
        let details = self.details.then(|| self.details_panel(cx));
        let keys = self.key_list.then(|| Self::key_list_panel(window));
        let context_menu = self.menu.map(|at| self.menu_panel(at, cx));
        let trash_chip = self.pass_trash_chip();
        let pass_card = self.pass_card_panel(cx);
        // the strip adds its own keys' context
        let context = match self.mode {
            Mode::Strip => format!("{VIEWER} {VIEWER_STRIP}"),
            _ => VIEWER.into(),
        };
        let root = div()
            .id("viewer")
            .track_focus(&self.focus)
            .key_context(context.as_str())
            .size_full()
            .relative()
            .flex()
            .bg(look::STAGE);
        // under the pass's card the picture's keys wait: Esc is Keep going's way back
        let root = if self.pass_card {
            root.on_action(cx.listener(|v, _: &Escape, window, cx| v.escape(window, cx)))
                .on_action(cx.listener(|v, _: &KeepShown, window, cx| v.press_card_button(window, cx)))
                .on_action(cx.listener(|v, _: &PlayPause, window, cx| v.press_card_button(window, cx)))
        } else {
            self.viewer_keys(root, cx)
        };
        root
            // the picture area is the whole stage; the bars lie over it
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .group("viewer-stage")
                    .child(stage)
                    .children(trash_chip)
                    .children(self.side_arrows(cx))
                    .children(top)
                    .children(bottom)
                    .children(menu)
                    .children(view_menu)
                    .children(pass_card),
            )
            .children(details)
            .children(keys)
            .children(context_menu)
            .child(pointer_watch(cx.entity().downgrade(), |v: &mut Viewer| &mut v.reveal))
            .into_any_element()
    }
}

impl Viewer {
    /// Every key the viewer handles, on its root.
    fn viewer_keys(
        &self,
        root: gpui_kit::Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let root = root
            .on_action(cx.listener(|v, _: &Prev, _, cx| v.step(-v.arrow(), cx)))
            .on_action(cx.listener(|v, _: &Next, _, cx| v.step(v.arrow(), cx)))
            .on_action(cx.listener(|v, _: &First, _, cx| v.end(false, cx)))
            .on_action(cx.listener(|v, _: &Last, _, cx| v.end(true, cx)))
            .on_action(cx.listener(|v, _: &PrevGallery, _, cx| v.gallery(-1, cx)))
            .on_action(cx.listener(|v, _: &NextGallery, _, cx| v.gallery(1, cx)))
            .on_action(cx.listener(|v, _: &Star, _, cx| v.star(cx)))
            .on_action(cx.listener(|v, _: &Details, _, cx| v.set_details(!v.details, cx)))
            .on_action(cx.listener(|v, _: &ShowLocation, _, cx| v.show_location(cx)))
            .on_action(cx.listener(|v, a: &AcceptSuggestion, w, cx| Offers::accept(v, &a.word, w, cx)))
            .on_action(cx.listener(|v, a: &DismissSuggestion, _, cx| Offers::dismiss(v, &a.word, cx)))
            .on_action(cx.listener(|_, _: &Fullscreen, _, cx| cx.emit(ViewerEvent::Fullscreen)))
            .on_action(cx.listener(|v, _: &PlayPause, _, cx| v.set_playing(!v.playing, cx)))
            .on_action(cx.listener(|v, _: &Faster, _, cx| v.change_speed(-1, cx)))
            .on_action(cx.listener(|v, _: &Slower, _, cx| v.change_speed(1, cx)))
            .on_action(cx.listener(|v, _: &NextTransition, _, cx| v.next_transition(cx)))
            .on_action(cx.listener(|v, _: &ToggleLoop, _, cx| v.toggle_loop(cx)))
            .on_action(cx.listener(|v, _: &ToggleShuffle, _, cx| v.toggle_shuffle(cx)))
            .on_action(cx.listener(|v, _: &HideControls, window, cx| v.toggle_controls(window, cx)))
            .on_action(cx.listener(|_, _: &ToggleSidebar, _, cx| cx.emit(ViewerEvent::Sidebar)))
            .on_action(cx.listener(|v, _: &ShowKeys, _, cx| {
                v.key_list = !v.key_list;
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &Escape, window, cx| v.escape(window, cx)))
            .on_action(cx.listener(|v, _: &OpenMenu, window, cx| {
                // from the keys: in the middle of the picture area
                let at = v.area.center();
                v.open_menu(at, window, cx);
            }));
        let root = self.elsewhere_keys(root, cx).when(self.pass.is_some(), |d| {
            d.on_action(cx.listener(|v, _: &KeepShown, _, cx| v.keep_shown(cx)))
        });
        // offered only while the picture on screen animates
        self.reading_keys(self.anim_keys(Self::picture_keys(root, cx), cx), cx)
    }
}

/// A note (wrap, order) over the stage's top centre while the bars are hidden (H, Fade, full screen, a show), so it is
/// still seen: the top bar's text on its scrim.
fn stage_note(text: &str) -> AnyElement {
    div()
        .absolute()
        .top_4()
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .debug_selector(|| "viewer-note".into())
                .px_3()
                .py_1()
                .rounded_full()
                .bg(look::SCRIM_BAR)
                .text_color(look::CHROME_FG)
                .child(text.to_string()),
        )
        .into_any_element()
}

/// A select on the viewer's dark popover: its box in the viewer's palette in both themes (the theme's would be a
/// light box with dark text in Light).
fn stage_select(id: &'static str, label: &'static str, state: &Entity<Labels>) -> Select<Vec<&'static str>> {
    crate::chrome::select(id, label, Select::new(state))
        .bg(look::CHROME_HOVER)
        .text_color(look::CHROME_FG)
        .border_color(look::CHROME_HOVER)
}

/// The on plugins' picture actions, as the menu's `plugins.actions` slot lists them (ADR 0023).
#[cfg(feature = "plugins")]
fn plugin_rows(cx: &gpui_kit::App) -> Vec<(String, Box<dyn gpui_kit::Action>)> {
    crate::plugin_menus::slot_rows(VIEWER_MENU, cx)
}

#[cfg(test)]
mod tests {
    use super::{Edged, Kind, decoded_pixels, edged, image_size, layout_dims};
    use crate::thumbs::render_image;

    /// The smoke shots' viewer edge flipped soft and sharp with what the atlas held beside the picture: the copy
    /// repeats each edge pixel once round it, so the GPU's linear filter reads only the picture's own colours there.
    #[test]
    fn edged_copy_repeats_the_edge() {
        let img = image::RgbaImage::from_fn(3, 2, |x, y| image::Rgba([u8::try_from(x + 10 * y).unwrap(), 0, 0, 255]));
        let copy = edged(&render_image(img));
        assert_eq!(image_size(&copy), (5, 4));
        let px = |x: usize, y: usize| copy.as_bytes(0).unwrap()[4 * (y * 5 + x) + 2];
        let rows: Vec<Vec<u8>> = (0..4).map(|y| (0..5).map(|x| px(x, y)).collect()).collect();
        assert_eq!(
            rows,
            [
                [0, 0, 1, 2, 2],
                [0, 0, 1, 2, 2],
                [10, 10, 11, 12, 12],
                [10, 10, 11, 12, 12]
            ]
        );
    }

    /// A copy is made once while its picture is drawn, and handed back for the atlas the first frame it isn't.
    #[test]
    fn edged_copies_last_while_drawn() {
        let picture = render_image(image::RgbaImage::new(4, 4));
        let mut e = Edged::default();
        e.begin();
        let first = e.copy(&picture);
        assert_eq!(e.end().len(), 0);
        e.begin();
        assert!(std::sync::Arc::ptr_eq(&first, &e.copy(&picture)), "made once");
        assert_eq!(e.end().len(), 0);
        e.begin();
        let gone = e.end();
        assert_eq!(gone.len(), 1);
        assert!(std::sync::Arc::ptr_eq(&gone[0], &first));
        assert_eq!(e.take().len(), 0);
    }

    #[test]
    fn decoded_pixels_follow_the_decoders() {
        assert_eq!(decoded_pixels(Some((100, 10)), Kind::Thumb), 1000, "never enlarged");
        assert_eq!(decoded_pixels(Some((4000, 3000)), Kind::Thumb), 960 * 720);
        assert_eq!(
            decoded_pixels(Some((50, 600)), Kind::Thumb),
            30_000,
            "tall: 960 wide caps nothing"
        );
        assert_eq!(
            decoded_pixels(Some((1921, 1001)), Kind::Thumb),
            960 * 500,
            "height rounded"
        );
        assert_eq!(decoded_pixels(Some((4000, 3000)), Kind::Full), 12_000_000);
        assert_eq!(
            decoded_pixels(Some((16384, 1000)), Kind::Full),
            8192 * 500,
            "fitted inside 8192"
        );
        assert_eq!(
            decoded_pixels(None, Kind::Full),
            8192 * 8192,
            "unknown counts as the most"
        );
        assert_eq!(decoded_pixels(None, Kind::Thumb), 960 * 960);
    }

    #[test]
    fn layout_follows_the_rotated_preview() {
        // a portrait photo stored landscape with EXIF "rotate 90": listed 4000x3000, preview drawn 360x480
        assert_eq!(
            layout_dims(None, Some((360, 480)), Some((4000, 3000))),
            Some((3000, 4000))
        );
        assert_eq!(
            layout_dims(None, Some((480, 360)), Some((4000, 3000))),
            Some((4000, 3000)),
            "same orientation keeps the listed size"
        );
        assert_eq!(
            layout_dims(Some((3000, 4000)), Some((480, 360)), Some((4000, 3000))),
            Some((3000, 4000))
        );
        assert_eq!(layout_dims(None, Some((360, 480)), None), Some((360, 480)));
        assert_eq!(layout_dims(None, None, Some((4000, 3000))), Some((4000, 3000)));
        assert_eq!(
            layout_dims(None, Some((480, 480)), Some((4000, 3000))),
            Some((4000, 3000))
        );
    }
}

#[cfg(not(feature = "plugins"))]
fn plugin_rows(_: &gpui_kit::App) -> Vec<(String, Box<dyn gpui_kit::Action>)> {
    Vec::new()
}
