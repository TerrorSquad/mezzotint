//! The Duplicates screen: Find duplicates runs the duplicate finder off the UI thread (stoppable), then lists the
//! near-copy pairs in a strip on the left and shows the chosen one large, side by side (the bigger on the left), to
//! keep the better copy. Keep left / right ask the app for an `Edit::SetAside` of the other (so it undoes and waits in
//! the Trash); Keep both and Not the same settle the pair in `not-same.json`, so no later Find lists it. **Keep all
//! the bigger ones…** sets aside the smaller of every pair in the library at least so alike (listed or not, counted
//! off the UI thread), as one edit. A pair decided keeps
//! its row with a ✓ and what was decided, and the choice moves on to the next undecided pair. The list lives in
//! memory only, for as long as the library is open.

use crate::chrome;
use crate::privacy::{Reveal, pointer_watch};
use crate::schedule::near_to_far;
use crate::thumbs::{Thumbs, Tile};
use crate::undo::{EditRequest, EditRequestAs};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, ElementId, Entity, EventEmitter, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render, RenderImage, Role, ScrollStrategy,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, TestSupportExt as _,
    UniformListScrollHandle, WeakEntity, Window, div, img, rems, uniform_list,
};
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::edits::Edit;
use mezzotint_core::gallery::size_label;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::duplicates::{PAIRS_KEPT, Pair, Picture};
use mezzotint_core::thumbs::Size;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// The settled list, with nothing settled.
pub const NONE_SETTLED: &str = "No pairs settled yet.";
pub const NONE_FOUND: &str = "No near copies found.";

/// The strip's width: two small thumbnails and the row's words. Narrow enough that the toast (bottom centre of the
/// column, about 21 rem at its usual length) clears it at 1024 px.
const STRIP_WIDTH: f32 = 14.;
/// A strip thumbnail's side.
const STRIP_THUMB: f32 = 2.75;
/// The strip's thumbnails kept decoded (and their placeholders): a strip shows a few dozen at most.
const STRIP_CAP: (usize, usize) = (120, 2000);
/// Room kept free under the pair for the toast (1.5 rem above the column's bottom, about 2.5 rem tall), so it never
/// sits over a picture's details.
const TOAST_ROOM: f32 = 4.5;

/// How a pair was settled for good: remembered in `not-same.json`, never listed by a later Find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settle {
    NotSame,
    KeptBoth,
}

impl Settle {
    /// What the toast says.
    #[must_use]
    pub fn toast(self) -> &'static str {
        match self {
            Settle::NotSame => "Marked as not the same",
            Settle::KeptBoth => "Kept both",
        }
    }
}

/// A pair settled: the toast says so, and its Undo clears the mark.
pub struct PairSettled(pub Settle, pub Picture, pub Picture);

/// **Undo this choice** on the pair shown: the app clears its mark, as the toast's Undo does.
pub struct ChoiceUndone(pub Settle, pub Picture, pub Picture);

/// **Keep all the bigger ones…** asked for: the app shows its dialog.
pub struct AskKeepBigger;

/// Keep all the bigger ones…' count landed: the app draws its dialog again.
pub struct BiggerCounted;

/// The likeness levels of the finder's scale (64 bits, at most `NEAR_BITS` apart), highest first.
pub const ALIKE_LEVELS: [u32; 7] = [100, 98, 96, 95, 93, 92, 90];

/// Keep all the bigger ones…' likeness until the owner picks another.
pub const KEEP_BIGGER_AT: u32 = 95;

/// A problem to say in the toast (plain words, never a picture's name).
pub struct DuplicatesProblem(pub String);

/// Where the finder is.
pub enum Finding {
    NotYet,
    Running(Stop),
    Done,
}

/// What was decided for a pair: its row keeps it, with a ✓.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    KeptLeft,
    KeptRight,
    /// Both pictures set aside (one from here, the other from elsewhere or another pair).
    BothAside,
    KeptBoth,
    NotSame,
}

impl Decision {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Decision::KeptLeft => "Kept left",
            Decision::KeptRight => "Kept right",
            Decision::BothAside => "Both set aside",
            Decision::KeptBoth => "Kept both",
            Decision::NotSame => "Not the same",
        }
    }
}

/// One side of the pair on show: its picture (a saved or made thumbnail) and what the screen says of it.
#[derive(Default)]
pub(crate) struct Side {
    image: Option<Arc<RenderImage>>,
    /// The picture at 20 px, drawn instead while thumbnail blur hides it.
    pub(crate) blurred: Option<Arc<RenderImage>>,
    title: String,
    pub(crate) pixels: Option<(u32, u32)>,
    bytes: u64,
    /// The picture's own tags, rating (0: none) and star, as a Keep carries them over.
    tags: Vec<String>,
    rating: u8,
    starred: bool,
    /// The tags, rating and star were read cleanly: else they are unknown, and nothing is carried or compared.
    marks_read: bool,
    /// What this side has over the other (`better`), worked out once both sides are read.
    chips: Vec<&'static str>,
}

impl Side {
    fn images(self) -> impl Iterator<Item = Arc<RenderImage>> {
        self.image.into_iter().chain(self.blurred)
    }

    fn facts(&self) -> Facts {
        Facts {
            pixels: self.pixels,
            bytes: self.bytes,
            tags: self.tags.clone(),
            rating: self.rating,
            starred: self.starred,
            read: self.marks_read,
        }
    }
}

/// What a side's picture is and holds: what `better` compares and `carry` brings over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub pixels: Option<(u32, u32)>,
    pub bytes: u64,
    pub tags: Vec<String>,
    pub rating: u8,
    pub starred: bool,
    /// The tags, rating and star were read cleanly. A side whose marks failed to read has no chips and carries
    /// nothing either way: empty tags read in error would replace the kept picture's real ones.
    pub read: bool,
}

/// What each side has over the other, in words for its chips: "Bigger" (more pixels, else more bytes: the finder's
/// own rule), "More tags", "Rated higher", "Starred" (only when the other isn't).
#[must_use]
pub fn better(f: &[Facts; 2]) -> [Vec<&'static str>; 2] {
    if !f[0].read || !f[1].read {
        return [Vec::new(), Vec::new()];
    }
    let size = |x: &Facts| (x.pixels.map_or(0, |(w, h)| u64::from(w) * u64::from(h)), x.bytes);
    let big = mezzotint_core::looks::duplicates::bigger(size(&f[0]), size(&f[1]));
    [0, 1].map(|at| {
        let (me, other) = (&f[at], &f[1 - at]);
        let mut words = Vec::new();
        if big == Some(at) {
            words.push("Bigger");
        }
        if me.tags.len() > other.tags.len() {
            words.push("More tags");
        }
        if me.rating > other.rating {
            words.push("Rated higher");
        }
        if me.starred && !other.starred {
            words.push("Starred");
        }
        words
    })
}

/// What keeping `kept` (its (gallery, file) and facts) brings over from `other`, which goes to the Trash: its tags
/// (the union, only when it adds one), its rating (only when higher, and only between two files: ratings are by file
/// name, ADR 0017) and its star (only when the kept one has none). The edits, and the words of what came over
/// ("tags", "rating", "star"); none when the kept one has it all.
#[must_use]
pub fn carry(kept: (&(String, String), &Facts), other: (&(String, String), &Facts)) -> (Vec<Edit>, Vec<&'static str>) {
    let ((g, f), k) = kept;
    let ((_, of), o) = other;
    let (mut edits, mut words) = (Vec::new(), Vec::new());
    if !k.read || !o.read {
        return (edits, words);
    }
    if o.tags.iter().any(|t| !k.tags.contains(t)) {
        let mut tags = k.tags.clone();
        tags.extend(o.tags.iter().filter(|t| !k.tags.contains(t)).cloned());
        edits.push(Edit::PictureTags(vec![(g.clone(), f.clone(), tags)]));
        words.push("tags");
    }
    if o.rating > k.rating && of != f {
        edits.push(Edit::Ratings(vec![(
            mezzotint_core::labels::Rated::Picture(f.clone()),
            o.rating,
        )]));
        words.push("rating");
    }
    if o.starred && !k.starred {
        edits.push(Edit::Stars(vec![(g.clone(), f.clone(), true)]));
        words.push("star");
    }
    (edits, words)
}

/// `edit` (a leaf) changes the tags, rating or star of `a` or `b`. Ratings are by file name.
fn marks_touch(edit: &Edit, a: &Picture, b: &Picture) -> bool {
    let is = |g: &String, f: &String| (&a.0, &a.1) == (g, f) || (&b.0, &b.1) == (g, f);
    match edit {
        Edit::PictureTags(v) => v.iter().any(|(g, f, _)| is(g, f)),
        Edit::Stars(v) => v.iter().any(|(g, f, _)| is(g, f)),
        Edit::Ratings(v) => v
            .iter()
            .any(|(r, _)| matches!(r, mezzotint_core::labels::Rated::Picture(f) if *f == a.1 || *f == b.1)),
        _ => false,
    }
}

/// A keep that carried marks, as its toast and undo entry say it: "Kept the left picture with the right one's tags
/// and star". Read as "Couldn't keep the left picture …" by `undo::as_failed`.
#[must_use]
pub fn keep_label(keep: usize, words: &[&str]) -> String {
    let (kept, other) = if keep == 0 {
        ("left", "right")
    } else {
        ("right", "left")
    };
    let what = match words {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    format!("Kept the {kept} picture with the {other} one's {what}")
}

/// "JPEG" from "a1b2c3d4e5f6.jpg".
fn kind(file: &str) -> String {
    match file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
        Some(e) if e == "jpg" => "JPEG".into(),
        Some(e) if e == "jxl" => "JPEG XL".into(),
        Some(e) => e.to_ascii_uppercase(),
        None => String::new(),
    }
}

/// How alike a pair is in percent, from its dHash distance (64 bits).
#[must_use]
pub fn alike_pct(p: &Pair) -> u32 {
    mezzotint_core::looks::duplicates::alike_pct(p.distance)
}

/// How alike a pair is: "Same file" for one file in two galleries.
#[must_use]
pub fn alike(p: &Pair) -> String {
    if p.identical {
        "Same file".into()
    } else {
        format!("{} % alike", alike_pct(p))
    }
}

/// The undecided pair after `from` (wrapping round to the top), never `skip`; `open` says which are undecided.
#[must_use]
pub fn next_open(len: usize, from: usize, skip: usize, open: impl Fn(usize) -> bool) -> Option<usize> {
    (from + 1..len)
        .chain(0..=from.min(len.saturating_sub(1)))
        .find(|&i| i != skip && open(i))
}

pub struct DuplicatesView {
    pub(crate) lib: Arc<OpenLibrary>,
    pub focus: FocusHandle,
    /// The strip's own focus: a single Tab stop, ↑ ↓ move within it.
    pub strip_focus: FocusHandle,
    strip_scroll: UniformListScrollHandle,
    /// The strip's thumbnails: the thumbnail cache, never a decode of a picture.
    pub strip: Entity<Thumbs>,
    pub finding: Finding,
    pub pairs: Vec<Pair>,
    /// More pairs were found than `PAIRS_KEPT`: the screen says the closest are shown.
    pub more: bool,
    /// `pairs` are the ones settled before (**Show pairs settled before**), not near copies found.
    pub settled_list: bool,
    /// The pair on show, by index in `pairs`; None once every pair is decided (until one is picked again).
    selected: Option<usize>,
    /// Pairs moved past with Keep both, and pairs marked not the same, by index in `pairs`.
    kept_both: HashSet<usize>,
    not_same: HashSet<usize>,
    /// Pictures set aside from here or elsewhere: their pairs read as kept (and undecided again on undo).
    gone: HashSet<Picture>,
    /// The pair `sides` were read for, and the two sides once read.
    shown: Option<usize>,
    pub(crate) sides: Option<[Side; 2]>,
    /// An edit may have changed what `sides` say of the pair on show (its tags, rating or star): they are read again,
    /// and a Keep waits for that, so it never carries from what was.
    stale: bool,
    /// The read `sides` came from (`side_generation` when they are the newest): a Keep waits while a newer read runs.
    sides_read: u64,
    /// Let go from `sides` (and the compare view), dropped from the atlas by the app on the next frame.
    pub(crate) evicted: Vec<Arc<RenderImage>>,
    /// The compare view over the pair on show, while it's open.
    pub compare: Option<crate::compare_view::Compare>,
    /// Bumped by each compare opened, so a decode for one closed meanwhile is let go.
    pub(crate) compare_generation: u64,
    problem: Option<String>,
    /// Bumped by each Find (and Stop), so an older finder's answer is dropped.
    find_generation: u64,
    /// Bumped by each pair read, so an older read is dropped. Its own counter: a read never voids a find.
    side_generation: u64,
    /// The picture a Keep asked to set aside, until that edit has finished: the choices wait meanwhile, so Keep left
    /// then Keep right can't set both aside.
    pending: Option<Picture>,
    /// Keep all the bigger ones…' batch for a likeness level, once counted over the whole library.
    bigger: Option<(u32, Vec<Picture>)>,
    /// The count running now, stopped when a newer one starts.
    counting: Option<Stop>,
    /// Bumped by each count, so an older level's answer never lands.
    count_generation: u64,
    /// Thumbnail blur, as the grids have it.
    pub reveal: Reveal,
    _activation: Subscription,
}

impl EventEmitter<EditRequest> for DuplicatesView {}
impl EventEmitter<EditRequestAs> for DuplicatesView {}
impl EventEmitter<PairSettled> for DuplicatesView {}
impl EventEmitter<AskKeepBigger> for DuplicatesView {}
impl EventEmitter<ChoiceUndone> for DuplicatesView {}
impl EventEmitter<BiggerCounted> for DuplicatesView {}
impl EventEmitter<DuplicatesProblem> for DuplicatesView {}
impl EventEmitter<crate::pictures::GoToGallery> for DuplicatesView {}

impl Drop for DuplicatesView {
    fn drop(&mut self) {
        // a lock or close lets the library go: the finder stops between rows and drops its handle
        if let Finding::Running(stop) = &self.finding {
            stop.stop(StopWhy::Stop);
        }
        self.stop_counting();
    }
}

impl DuplicatesView {
    pub fn new(lib: Arc<OpenLibrary>, blur: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        DuplicatesView {
            strip: cx.new(|cx| Thumbs::with_caps(lib.clone(), STRIP_CAP.0, STRIP_CAP.1).knobs(cx)),
            lib,
            focus: cx.focus_handle(),
            strip_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            strip_scroll: UniformListScrollHandle::new(),
            finding: Finding::NotYet,
            pairs: Vec::new(),
            more: false,
            settled_list: false,
            selected: None,
            kept_both: HashSet::new(),
            not_same: HashSet::new(),
            gone: HashSet::new(),
            shown: None,
            sides: None,
            stale: false,
            sides_read: 0,
            evicted: Vec::new(),
            compare: None,
            compare_generation: 0,
            problem: None,
            find_generation: 0,
            side_generation: 0,
            pending: None,
            bigger: None,
            counting: None,
            count_generation: 0,
            reveal: Reveal::new(blur, window.is_window_active()),
            _activation: cx.observe_window_activation(window, |v, window, cx| {
                v.reveal.set_active(window.is_window_active());
                cx.notify();
            }),
        }
    }

    /// A Keep's edit is still running: the choices wait.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    /// What was decided for pair `i`, if anything: a picture set aside reads first (it's what the library holds).
    #[must_use]
    pub fn decision(&self, i: usize) -> Option<Decision> {
        let p = self.pairs.get(i)?;
        match (self.gone.contains(&p.a), self.gone.contains(&p.b)) {
            (false, true) => Some(Decision::KeptLeft),
            (true, false) => Some(Decision::KeptRight),
            (true, true) => Some(Decision::BothAside),
            _ if self.not_same.contains(&i) => Some(Decision::NotSame),
            _ if self.kept_both.contains(&i) => Some(Decision::KeptBoth),
            _ => None,
        }
    }

    /// Pair `i` is undecided, counting the picture a Keep is setting aside now as gone already.
    fn open(&self, i: usize) -> bool {
        self.decision(i).is_none()
            && self
                .pending
                .as_ref()
                .is_none_or(|p| *p != self.pairs[i].a && *p != self.pairs[i].b)
    }

    /// The pair on show and its place in the list ("Pair 3 of 41"), once the finder has run.
    #[must_use]
    pub fn current(&self) -> Option<(usize, usize, usize)> {
        let i = self.selected.filter(|&i| i < self.pairs.len())?;
        Some((i, i + 1, self.pairs.len()))
    }

    /// The pair on show.
    #[must_use]
    pub fn pair(&self) -> Option<&Pair> {
        self.current().map(|(i, _, _)| &self.pairs[i])
    }

    /// Where the toolbar says you are: "Pair 3 of 2,000"; nothing once every pair is decided.
    #[must_use]
    pub fn where_text(&self) -> Option<String> {
        self.current().map(|(_, at, of)| {
            format!(
                "Pair {} of {}",
                crate::looks_view::thousands(at),
                crate::looks_view::thousands(of)
            )
        })
    }

    /// Pairs not decided yet.
    #[must_use]
    pub fn undecided(&self) -> usize {
        (0..self.pairs.len()).filter(|&i| self.decision(i).is_none()).count()
    }

    /// Keep left or right, Keep both, Not the same and Compare act now: a pair on show and its sides read (what a
    /// Keep carries over), neither of its pictures set aside, no Keep waiting on its edit.
    #[must_use]
    pub fn can_decide(&self) -> bool {
        !self.waiting()
            && !matches!(self.finding, Finding::Running(_))
            && self.current().is_some_and(|(i, _, _)| {
                let p = &self.pairs[i];
                self.shown == Some(i)
                    && self.sides.is_some()
                    && !self.stale
                    && self.sides_read == self.side_generation
                    && !self.gone.contains(&p.a)
                    && !self.gone.contains(&p.b)
            })
    }

    /// Shows pair `i` and scrolls the strip to it.
    pub fn select(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.pairs.len() {
            self.selected = Some(i);
            self.strip_scroll.scroll_to_item(i, ScrollStrategy::Center);
            cx.notify();
        }
    }

    /// ↑ (`down` false) or ↓: the pair above or below; with none on show, the last or the first. No wrap.
    pub fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let last = self.pairs.len().checked_sub(1);
        let to = match (self.current(), down) {
            (Some((i, _, _)), true) => last.map(|l| (i + 1).min(l)),
            (Some((i, _, _)), false) => Some(i.saturating_sub(1)),
            (None, true) => last.map(|_| 0),
            (None, false) => last,
        };
        if let Some(to) = to {
            self.select(to, cx);
        }
    }

    /// After a decision on pair `i`: on to the next undecided one, or none once every pair is decided.
    fn advance(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(j) = next_open(self.pairs.len(), i, i, |j| self.open(j)) {
            self.select(j, cx);
        } else {
            self.selected = None;
            cx.notify();
        }
    }

    /// Runs the finder off the UI thread; a run already going is stopped first.
    pub fn find(&mut self, cx: &mut Context<Self>) {
        self.run(false, cx);
    }

    /// **Show pairs settled before**: those marked not the same or kept both, whenever that was, with their marks.
    pub fn find_settled(&mut self, cx: &mut Context<Self>) {
        self.run(true, cx);
    }

    /// The mark **Undo this choice** takes off the pair shown.
    #[must_use]
    pub fn choice_to_undo(&self) -> Option<Settle> {
        if self.waiting() || matches!(self.finding, Finding::Running(_)) {
            return None;
        }
        match self.decision(self.current()?.0)? {
            Decision::NotSame => Some(Settle::NotSame),
            Decision::KeptBoth => Some(Settle::KeptBoth),
            _ => None,
        }
    }

    pub fn undo_choice(&mut self, cx: &mut Context<Self>) {
        if let (Some(kind), Some(p)) = (self.choice_to_undo(), self.pair()) {
            cx.emit(ChoiceUndone(kind, p.a.clone(), p.b.clone()));
        }
    }

    fn run(&mut self, settled: bool, cx: &mut Context<Self>) {
        self.stop();
        let stop = Stop::new();
        self.finding = Finding::Running(stop.clone());
        self.problem = None;
        self.find_generation += 1;
        let generation = self.find_generation;
        let lib = self.lib.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    if settled {
                        return lib.settled_pairs(PAIRS_KEPT, &stop);
                    }
                    let found = lib.duplicate_pairs_capped(PAIRS_KEPT, &stop)?;
                    // a pair found is undecided: the mark is read only for the settled list
                    Ok(found.map(|(pairs, more)| (pairs.into_iter().map(|p| (p, false)).collect(), more)))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.find_generation != generation {
                    return;
                }
                v.finding = Finding::Done;
                match got {
                    Ok(Some((pairs, more))) => {
                        v.settled_list = settled;
                        v.more = more;
                        v.kept_both.clear();
                        v.not_same.clear();
                        if settled {
                            for (i, (_, kept)) in pairs.iter().enumerate() {
                                v.marks(if *kept { Settle::KeptBoth } else { Settle::NotSame })
                                    .insert(i);
                            }
                        }
                        v.pairs = pairs.into_iter().map(|(p, _)| p).collect();
                        v.gone.clear();
                        v.shown = None;
                        v.selected = None;
                        if !v.pairs.is_empty() {
                            v.select(0, cx);
                        }
                    }
                    // stopped: what was listed before stays
                    Ok(None) => {
                        if v.pairs.is_empty() {
                            v.finding = Finding::NotYet;
                        }
                    }
                    Err(e) => v.problem = Some(crate::screens::problem_text(&e)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Stop, while the finder runs.
    pub fn stop(&mut self) {
        if let Finding::Running(stop) = &self.finding {
            stop.stop(StopWhy::Stop);
            self.find_generation += 1;
            self.finding = if self.pairs.is_empty() {
                Finding::NotYet
            } else {
                Finding::Done
            };
        }
    }

    /// The side's gallery, with its picture in view (the side's title is the button).
    pub fn go_gallery(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.pair() {
            let picture = if at == 0 { p.a.clone() } else { p.b.clone() };
            cx.emit(crate::pictures::GoToGallery(picture));
        }
    }

    /// Keep left (`keep` 0) or right (1): the other is set aside through the app's edit path. What the other has
    /// that the kept one lacks (`carry`: tags, a higher rating, a star) comes over in the same edit, one undo step.
    pub fn keep(&mut self, keep: usize, cx: &mut Context<Self>) {
        if keep > 1 || !self.can_decide() {
            return;
        }
        let (Some((i, _, _)), Some(sides)) = (self.current(), &self.sides) else {
            return;
        };
        let p = &self.pairs[i];
        let pictures = [&p.a, &p.b];
        let facts = [sides[0].facts(), sides[1].facts()];
        let gone = 1 - keep;
        let other = pictures[gone].clone();
        let (mut edits, words) = carry((pictures[keep], &facts[keep]), (pictures[gone], &facts[gone]));
        self.pending = Some(other.clone());
        if edits.is_empty() {
            cx.emit(EditRequest(Edit::SetAside(vec![other])));
        } else {
            // the marks first, the set-aside last: a failing mark stops the batch before the other picture goes
            edits.push(Edit::SetAside(vec![other]));
            cx.emit(EditRequestAs(keep_label(keep, &words), Edit::Batch(edits)));
        }
        self.advance(i, cx);
    }

    /// An edit finished (or was refused): a Keep waiting on it lets the choices go again. One that may have changed
    /// a picture's tags, rating or star has the pair on show read again.
    pub fn settled(&mut self, edit: &Edit, cx: &mut Context<Self>) {
        let leaves = crate::undo::leaves(edit);
        if let Some(p) = &self.pending
            && leaves
                .iter()
                .any(|e| matches!(e, Edit::SetAside(items) if items.contains(p)))
        {
            self.pending = None;
            cx.notify();
        }
        let shown = self.shown.and_then(|i| self.pairs.get(i));
        if shown.is_some_and(|p| leaves.iter().any(|e| marks_touch(e, &p.a, &p.b))) {
            self.stale = true;
            cx.notify();
        }
    }

    /// Keep both: remembered (`not-same.json`), so no later Find lists the pair.
    pub fn keep_both(&mut self, cx: &mut Context<Self>) {
        self.settle(Settle::KeptBoth, cx);
    }

    /// Not the same: remembered, so no later Find lists the pair.
    pub fn not_same(&mut self, cx: &mut Context<Self>) {
        self.settle(Settle::NotSame, cx);
    }

    /// Settles the pair on show: recorded off the UI thread, then its row says so; the choice moves on at once.
    fn settle(&mut self, kind: Settle, cx: &mut Context<Self>) {
        if !self.can_decide() {
            return;
        }
        let Some((i, _, _)) = self.current() else { return };
        let (a, b) = (self.pairs[i].a.clone(), self.pairs[i].b.clone());
        let (lib, generation) = (self.lib.clone(), self.find_generation);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let pair = [(a.clone(), b.clone())];
            let got = cx
                .background_spawn(async move {
                    match kind {
                        Settle::NotSame => lib.set_not_same(&pair, true),
                        Settle::KeptBoth => lib.set_kept_both(&pair, true),
                    }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(()) => {
                        // a Find meanwhile made a new list: `i` is another pair there (the mark on disk leaves this
                        // one out of it already)
                        if v.find_generation == generation {
                            v.marks(kind).insert(i);
                        }
                        cx.emit(PairSettled(kind, a, b));
                    }
                    Err(e) => cx.emit(DuplicatesProblem(format!(
                        "Couldn't mark them: {}",
                        crate::screens::problem_text(&e)
                    ))),
                }
                cx.notify();
            });
        })
        .detach();
        self.advance(i, cx);
    }

    fn marks(&mut self, kind: Settle) -> &mut HashSet<usize> {
        match kind {
            Settle::NotSame => &mut self.not_same,
            Settle::KeptBoth => &mut self.kept_both,
        }
    }

    /// The mark was cleared (the toast's Undo): the pair is undecided again, and shown.
    pub fn settled_cleared(&mut self, kind: Settle, a: &Picture, b: &Picture, cx: &mut Context<Self>) {
        let pairs = &self.pairs;
        let marks = match kind {
            Settle::NotSame => &self.not_same,
            Settle::KeptBoth => &self.kept_both,
        };
        let cleared = marks.iter().copied().find(|&i| pairs[i].a == *a && pairs[i].b == *b);
        if let Some(i) = cleared {
            self.marks(kind).remove(&i);
            self.select(i, cx);
        }
        cx.notify();
    }

    /// Keep all the bigger ones can act: the finder has listed pairs, and no Keep is waiting.
    #[must_use]
    pub fn can_keep_bigger(&self) -> bool {
        !self.waiting() && matches!(self.finding, Finding::Done) && !self.pairs.is_empty()
    }

    /// Counts what Keep all the bigger ones sets aside at `at_least` % alike, over every pair in the library, off
    /// the UI thread. A count already running is stopped, and only the newest lands.
    pub fn count_bigger(&mut self, at_least: u32, cx: &mut Context<Self>) {
        self.stop_counting();
        let stop = Stop::new();
        self.counting = Some(stop.clone());
        self.count_generation += 1;
        let (generation, lib) = (self.count_generation, self.lib.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move { lib.bigger_batch_all(at_least, &stop) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.count_generation != generation {
                    return;
                }
                v.counting = None;
                match got {
                    Ok(Some(batch)) => v.bigger = Some((at_least, batch)),
                    Ok(None) => {}
                    Err(e) => cx.emit(DuplicatesProblem(format!(
                        "Couldn't count them: {}",
                        crate::screens::problem_text(&e)
                    ))),
                }
                cx.emit(BiggerCounted);
                cx.notify();
            });
        })
        .detach();
    }

    /// Stops a count still running, and forgets the last one: the next dialog counts again.
    pub fn stop_counting(&mut self) {
        if let Some(stop) = self.counting.take() {
            stop.stop(StopWhy::Stop);
        }
        self.count_generation += 1;
        self.bigger = None;
    }

    /// How many smaller pictures Keep all the bigger ones sets aside at `at_least` % alike; None until counted.
    #[must_use]
    pub fn bigger_count(&self, at_least: u32) -> Option<usize> {
        self.bigger
            .as_ref()
            .filter(|(at, _)| *at == at_least)
            .map(|(_, batch)| batch.len())
    }

    /// Keep all the bigger ones at `at_least` % alike: the counted batch, one set-aside through the app's edit path
    /// (one undo step). Nothing until that level is counted.
    pub fn keep_bigger(&mut self, at_least: u32, cx: &mut Context<Self>) {
        if !self.can_keep_bigger() || self.bigger_count(at_least).is_none() {
            return;
        }
        let Some((_, batch)) = self.bigger.take() else { return };
        let Some(first) = batch.first().cloned() else { return };
        // the choices wait until it has run, as after a Keep
        self.pending = Some(first);
        cx.emit(EditRequest(Edit::SetAside(batch)));
        let at = self.current().map_or(0, |(i, _, _)| i);
        if !self.open(at) {
            self.advance(at, cx);
        }
        cx.notify();
    }

    /// Pictures set aside (`gone`) or put back: their pairs read as kept, or undecided again. Put back (an undo), the
    /// first pair it reopens is shown.
    pub fn set_gone(&mut self, items: &[Picture], gone: bool, cx: &mut Context<Self>) {
        let before: Vec<bool> = (0..self.pairs.len()).map(|i| self.decision(i).is_some()).collect();
        for item in items {
            if gone {
                self.gone.insert(item.clone());
            } else {
                self.gone.remove(item);
            }
        }
        if !gone && let Some(i) = (0..self.pairs.len()).find(|&i| before[i] && self.decision(i).is_none()) {
            self.select(i, cx);
        }
        cx.notify();
    }

    /// Images to drop from the atlas: those let go, and (off the screen) the pair's own and the strip's, read again
    /// on return.
    pub fn take_images(&mut self, all: bool, cx: &mut Context<Self>) -> Vec<Arc<RenderImage>> {
        let mut out = std::mem::take(&mut self.evicted);
        if all {
            self.close_compare();
            out.append(&mut self.evicted);
            self.shown = None;
            out.extend(self.sides.take().into_iter().flatten().flat_map(Side::images));
            out.extend(self.strip.update(cx, |t, _| t.take_images()));
        }
        out
    }

    /// Reads the pair on show (thumbnails, gallery titles, sizes) off the UI thread when it changed.
    fn read_sides(&mut self, cx: &mut Context<Self>) {
        let Some((i, _, _)) = self.current() else { return };
        if self.shown == Some(i) && !self.stale {
            return;
        }
        if self.shown != Some(i) {
            self.evicted
                .extend(self.sides.take().into_iter().flatten().flat_map(Side::images));
        }
        // read again for the same pair (`stale`): what shows stays until the new read lands
        self.shown = Some(i);
        self.stale = false;
        self.side_generation += 1;
        let generation = self.side_generation;
        let (lib, pair) = (self.lib.clone(), self.pairs[i].clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let sides = cx
                .background_spawn(async move {
                    let titles: HashMap<String, String> = lib
                        .galleries()
                        .map_or_default(|l| l.into_iter().map(|g| (g.name, g.title)).collect());
                    // an error reading marks is never taken for no marks: the side says it wasn't read
                    let ratings = lib.picture_ratings().ok();
                    let mut sides = [&pair.a, &pair.b].map(|(g, f)| {
                        let tags = lib
                            .tagged_pictures(Some(g))
                            .ok()
                            .map(|mut t| t.remove(&(g.clone(), f.clone())).unwrap_or_default());
                        let decoded = lib
                            .thumbnail(g, f, Size::Double)
                            .ok()
                            .and_then(|b| image::load_from_memory_with_format(&b, image::ImageFormat::WebP).ok())
                            .map(|i| {
                                let mut i = i.into_rgba8();
                                crate::face_blur::apply(&lib, g, f, &mut i);
                                image::DynamicImage::ImageRgba8(i)
                            });
                        // 20 px across, as the grids' placeholders: drawn big, it shows only a blur of colours
                        let blurred = decoded
                            .as_ref()
                            .map(|i| crate::thumbs::render_image(i.thumbnail(20, 20).into_rgba8()));
                        let image = decoded.map(|i| crate::thumbs::render_image(i.into_rgba8()));
                        let picture = lib
                            .pictures(g)
                            .ok()
                            .and_then(|ps| ps.into_iter().find(|p| p.file == *f));
                        let marks_read = tags.is_some() && ratings.is_some() && picture.is_some();
                        Side {
                            image,
                            blurred,
                            title: titles.get(g).cloned().unwrap_or_else(|| g.clone()),
                            pixels: picture.as_ref().and_then(|p| p.width.zip(p.height)),
                            bytes: picture.as_ref().map_or(0, |p| p.bytes),
                            starred: picture.is_some_and(|p| p.starred),
                            rating: ratings.as_ref().and_then(|r| r.get(f).copied()).unwrap_or(0),
                            tags: tags.unwrap_or_default(),
                            marks_read,
                            chips: Vec::new(),
                        }
                    });
                    let [l, r] = better(&[sides[0].facts(), sides[1].facts()]);
                    sides[0].chips = l;
                    sides[1].chips = r;
                    sides
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.side_generation == generation && v.shown == Some(i) {
                    v.sides_read = generation;
                    if let Some(old) = v.sides.replace(sides) {
                        v.evicted.extend(old.into_iter().flat_map(Side::images));
                    }
                } else {
                    v.evicted.extend(sides.into_iter().flat_map(Side::images));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What side `at` draws now: its picture, or its blur while thumbnail blur hides it.
    #[must_use]
    pub fn shown_image(&self, at: usize) -> Option<Arc<RenderImage>> {
        let side = &self.sides.as_ref()?[at];
        if self.reveal.shows(at) {
            side.image.clone()
        } else {
            side.blurred.clone()
        }
    }

    /// Thumbnail loads the strip has started (a test hook: the strip reads thumbnails only).
    #[must_use]
    pub fn strip_loads(&self, cx: &gpui_kit::App) -> usize {
        self.strip.read(cx).loads.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn side(&self, at: usize, file: &str, cx: &mut Context<Self>) -> AnyElement {
        let id: SharedString = if at == 0 { "duplicate-left" } else { "duplicate-right" }.into();
        let side = self.sides.as_ref().map(|s| &s[at]);
        // what this side has over the other, once both are read
        let chips = side.map_or(&[][..], |s| s.chips.as_slice());
        let media = match self.shown_image(at) {
            Some(image) => img(image).size_full().object_fit(ObjectFit::Contain).into_any_element(),
            None => div().into_any_element(),
        };
        let mut meta = Vec::new();
        if let Some(s) = side {
            if let Some((w, h)) = s.pixels {
                meta.push(format!("{w} \u{d7} {h}"));
            }
            meta.push(size_label(s.bytes));
        }
        meta.push(kind(file));
        // the picture's own shape (the thumbnail's, else the listed size), so its box hugs it and the details sit
        // right under it: a box filling the height left them far below a wide picture (review 2026-12-10)
        #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
        let ratio = self
            .shown_image(at)
            .map(|i| {
                let s = i.size(0);
                (s.width.0 as f32, s.height.0 as f32)
            })
            .or_else(|| side.and_then(|s| s.pixels).map(|(w, h)| (w as f32, h as f32)))
            .filter(|(w, h)| *w > 0. && *h > 0.)
            .map_or(4. / 3., |(w, h)| w / h);
        let details = if at == 0 {
            "duplicate-left-details"
        } else {
            "duplicate-right-details"
        };
        let title = Self::title_row(at, chips, side, cx);
        let meta = chrome::meta(meta.join(" \u{b7} "), cx);
        let theme = cx.theme();
        div()
            .id(id)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            // picture and details as one block, in the middle of the height
            .justify_center()
            .gap_2()
            .child(
                div()
                    .id(if at == 0 {
                        "duplicate-left-picture"
                    } else {
                        "duplicate-right-picture"
                    })
                    .w_full()
                    .aspect_ratio(ratio)
                    .flex_shrink(1.)
                    .min_h_0()
                    .rounded(theme.radius_lg)
                    .bg(theme.secondary)
                    .overflow_hidden()
                    .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                        if v.reveal.hover(at, *over) {
                            cx.notify();
                        }
                    }))
                    .child(media)
                    .test_support(),
            )
            .child(
                div()
                    .id(details)
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap_2()
                    .child(title)
                    .child(meta)
                    .test_support(),
            )
            .test_support()
            .into_any_element()
    }

    /// A side's gallery title, a link-styled button to that gallery (Go to gallery), then what it has over the other
    /// (`better`): green chips with words, never colour alone, and nothing to click.
    fn title_row(at: usize, chips: &[&'static str], side: Option<&Side>, cx: &mut Context<Self>) -> AnyElement {
        let id = if at == 0 {
            "duplicate-left-gallery"
        } else {
            "duplicate-right-gallery"
        };
        let title = side.map_or_default(|s| s.title.clone());
        // the title as a child, not the button's label: painted text the cover's tests can read
        let gallery = chrome::button(id, crate::qa::Kind::Navigates)
            .child(div().min_w_0().truncate().child(chrome::text(title.clone())))
            .accessibility_label(title)
            .link()
            .tooltip("Go to gallery")
            .on_click(cx.listener(move |v, _, _, cx| v.go_gallery(at, cx)));
        let side_id = if at == 0 {
            "duplicate-left-better"
        } else {
            "duplicate-right-better"
        };
        let chips = chips.iter().enumerate().map(|(n, word)| {
            div()
                .id(ElementId::NamedInteger(side_id.into(), n as u64))
                .flex_shrink_0()
                .child(Tag::success().small().child(chrome::text(*word)))
                .test_support()
        });
        // the chips wrap under the title rather than push past the side at Larger text
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(div().min_w_0().overflow_hidden().child(gallery))
            .children(chips)
            .into_any_element()
    }

    /// The pair's four choices, on the toolbar (Compare is in More, beside them). They act on the pair on show while it is undecided (or kept both, or not the same).
    fn choices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let live = self.can_decide();
        // each key is in its button's tooltip (the registry's, with the key bound now) and in Help: beside the name
        // too, the bar no longer fit 1024 px at Larger text with the count
        let choice = |id: &'static str, label: &'static str, action: &'static str| {
            // outlined: the pair's choices are the screen's task, so they carry the weight and Find again goes quiet
            // beside them (review 2026-12-17 #12)
            chrome::action_button(id, action)
                .label(label)
                .with_variant(gpui_kit::component::button::ButtonVariant::Default)
                .outline()
                .disabled(!live)
        };
        vec![
            crate::showme::anchor(
                "duplicate-keep-left",
                choice("duplicate-keep-left", "Keep left", "duplicates.keep_left")
                    .on_click(cx.listener(|v, _, _, cx| v.keep(0, cx))),
            )
            .into_any_element(),
            crate::showme::anchor(
                "duplicate-keep-right",
                choice("duplicate-keep-right", "Keep right", "duplicates.keep_right")
                    .on_click(cx.listener(|v, _, _, cx| v.keep(1, cx))),
            )
            .into_any_element(),
            crate::showme::anchor(
                "duplicate-keep-both",
                choice("duplicate-keep-both", "Keep both", "duplicates.keep_both")
                    .on_click(cx.listener(|v, _, _, cx| v.keep_both(cx))),
            )
            .into_any_element(),
            crate::showme::anchor(
                "duplicate-not-same",
                choice("duplicate-not-same", "Not the same", "duplicates.not_same")
                    .on_click(cx.listener(|v, _, _, cx| v.not_same(cx))),
            )
            .into_any_element(),
        ]
    }

    /// The strip's rows in `range`: two small thumbnails from the thumbnail cache, how alike, and what was decided.
    fn strip_rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let wanted = near_to_far(range.clone(), self.pairs.len(), 4)
            .into_iter()
            .flat_map(|i| [self.pairs[i].a.clone(), self.pairs[i].b.clone()])
            .collect();
        let side = rems(STRIP_THUMB).to_pixels(window.rem_size()).as_f32();
        self.strip.update(cx, |t, cx| t.want(wanted, side, window, cx));
        let theme = cx.theme();
        // the current row in the accent, as a picked card's ring: a tinted fill and a whole border (the neutral
        // `list_active` alone was lost among the thumbnails, review 2026-12-10), the border full strength while the
        // strip has the keyboard
        let (active, edge, hover, ring, muted) = (
            theme.primary.opacity(0.14),
            theme.primary.opacity(0.5),
            theme.sidebar_accent,
            theme.ring,
            theme.secondary,
        );
        let (muted_fg, radius) = (theme.muted_foreground, theme.radius);
        let focused = self.strip_focus.is_focused(window);
        let selected = self.current().map(|(i, _, _)| i);
        range
            .map(|i| {
                let p = &self.pairs[i];
                let thumb = |(g, f): &Picture, cx: &mut Context<Self>| {
                    // never revealed by hover: under blur a row shows only the placeholders
                    let tile = self.strip.update(cx, |t, _| self.reveal.painted(usize::MAX, t, g, f));
                    let picture = match tile {
                        Tile::Ready(image) | Tile::Placeholder(image) => {
                            img(image).size_full().object_fit(ObjectFit::Cover).into_any_element()
                        }
                        Tile::Pending | Tile::NoPreview => div().into_any_element(),
                    };
                    div()
                        .size(rems(STRIP_THUMB))
                        .flex_shrink_0()
                        .rounded(radius)
                        .overflow_hidden()
                        .bg(muted)
                        .child(picture)
                };
                let decision = self.decision(i);
                let current = selected == Some(i);
                let label = format!(
                    "Pair {}, {}{}",
                    i + 1,
                    alike(p),
                    decision.map_or_default(|d| format!(", {}", d.label().to_lowercase()))
                );
                let id = ElementId::from(("duplicate-row", i));
                crate::qa::note(&id, crate::qa::Kind::Row, None);
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(label)
                    .aria_selected(current)
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_1()
                    .rounded(radius)
                    .border_2()
                    .border_color(gpui_kit::transparent_black())
                    .when(current, |d| {
                        d.bg(active)
                            .border_color(if focused { ring } else { edge })
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!current, |d| d.hover(move |s| s.bg(hover)))
                    .child(thumb(&p.a, cx))
                    .child(thumb(&p.b, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .text_size(rems(0.875))
                            .child(div().truncate().child(chrome::text(alike(p))))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .min_w_0()
                                    .text_color(muted_fg)
                                    .text_size(rems(0.75))
                                    .when_some(decision, |d, decision| {
                                        d.child(Icon::from(IconName::Check).size(rems(0.75)))
                                            .child(div().truncate().child(chrome::text(decision.label())))
                                    }),
                            ),
                    )
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.select(i, cx);
                        v.strip_focus.focus(window, cx);
                    }))
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    /// The strip of pairs on the left: one Tab stop, ↑ ↓ within it, virtualised.
    fn strip_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = uniform_list(
            "duplicates-strip-list",
            self.pairs.len(),
            cx.processor(|this, range: Range<usize>, window, cx| this.strip_rows(range, window, cx)),
        )
        .track_scroll(&self.strip_scroll)
        .flex_1();
        let theme = cx.theme();
        crate::showme::anchor(
            "duplicates-strip",
            div()
                .id("duplicates-strip")
                .track_focus(&self.strip_focus)
                .role(Role::List)
                .aria_label("Pairs")
                .w(rems(STRIP_WIDTH))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .min_h_0()
                .p_1()
                .border_r_1()
                .border_color(theme.border)
                .child(list)
                .test_support(),
        )
        .into_any_element()
    }

    /// The toolbar: the title, which pair of how many, the pair's choices once listed, then Find duplicates (Stop
    /// while it runs).
    fn toolbar(&self, listed: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let running = matches!(self.finding, Finding::Running(_));
        let action = if running {
            Button::new("duplicates-stop")
                .label("Stop")
                .outline()
                .on_click(cx.listener(|v, _, _, cx| {
                    v.stop();
                    cx.notify();
                }))
        } else if listed {
            Button::new("duplicates-find")
                .icon(IconName::Search)
                .label("Find again")
                .ghost()
                .on_click(cx.listener(|v, _, _, cx| v.find(cx)))
        } else {
            Button::new("duplicates-find")
                .icon(IconName::Search)
                .label("Find duplicates")
                .outline()
                .on_click(cx.listener(|v, _, _, cx| v.find(cx)))
        };
        let meta = self.where_text().filter(|_| listed).map(SharedString::from);
        let mut actions = if listed { self.choices(cx) } else { Vec::new() };
        // with nothing listed too: the pairs settled before are in it
        if !running {
            actions.push(self.more_button(cx));
        }
        actions.push(crate::showme::anchor("duplicates-find", action).into_any_element());
        chrome::toolbar("Duplicates", meta, actions, cx)
    }

    /// More (the … button): Compare, and what acts on the whole list, less often than the pair's choices.
    fn more_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let (view, focus) = (cx.entity().downgrade(), self.focus.clone());
        let more = chrome::button("duplicates-more", crate::qa::Kind::Menu)
            .icon(IconName::Ellipsis)
            .accessibility_label("More")
            .tooltip("More")
            .ghost()
            .compact()
            .flex_shrink_0()
            .dropdown_menu(move |menu, _, cx| {
                let Some(view) = view.upgrade() else { return menu };
                crate::actions::menu(
                    menu,
                    crate::actions::DUPLICATES_MORE,
                    &focus,
                    |id| {
                        let v = view.read(cx);
                        match id {
                            "duplicates.compare" => v.can_decide() && v.compare.is_none(),
                            "duplicates.keep_bigger" => v.can_keep_bigger(),
                            "duplicates.show_settled" => true,
                            "duplicates.undo_choice" => v.choice_to_undo().is_some(),
                            _ => false,
                        }
                    },
                    cx,
                )
            });
        crate::showme::anchor("duplicates-more", more).into_any_element()
    }

    /// The pair on show, side by side, with what was decided over it and its details under each picture; room kept
    /// at the bottom for the toast.
    fn pair_body(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.pairs[i];
        let decision = self.decision(i);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_3()
            .p_3()
            .pb(rems(TOAST_ROOM))
            .when(self.more, |d| {
                d.child(chrome::meta(
                    format!(
                        "Showing the closest {} pairs{}",
                        crate::looks_view::thousands(PAIRS_KEPT),
                        if self.settled_list {
                            " you settled."
                        } else {
                            "; choose, then Find again for more."
                        }
                    ),
                    cx,
                ))
            })
            .when_some(decision, |d, decision| {
                d.child(
                    div()
                        .id("duplicate-decision")
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::from(IconName::Check).size(rems(0.875)))
                        .child(chrome::text(decision.label()))
                        .when(self.choice_to_undo().is_some(), |d| {
                            d.child(
                                chrome::action_button("duplicate-undo-choice", "duplicates.undo_choice")
                                    .label("Undo this choice")
                                    .link()
                                    .on_click(cx.listener(|v, _, _, cx| v.undo_choice(cx))),
                            )
                        })
                        .test_support(),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(self.side(0, &p.a.1, cx))
                    .child(self.side(1, &p.b.1, cx)),
            )
            .into_any_element()
    }
}

impl Render for DuplicatesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.read_sides(cx);
        // a Keep, Not the same, a move or a find changed the pair: the compare view was of the pair before
        if let Some(c) = &self.compare
            && self.current().map(|(i, _, _)| i) != Some(c.pair)
        {
            self.close_compare();
        }
        let running = matches!(self.finding, Finding::Running(_));
        let current = self.current();
        let listed = !running && !self.pairs.is_empty() && matches!(self.finding, Finding::Done);
        let toolbar = self.toolbar(listed, cx);
        let centred = |el: AnyElement| {
            div()
                .id("duplicates-state")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(el)
                .into_any_element()
        };
        let body = match (&self.finding, listed) {
            (Finding::Running(_), _) => centred(chrome::meta("Finding near copies\u{2026}", cx)),
            (Finding::NotYet, _) => centred(chrome::empty_state(
                IconName::Copy,
                "Near copies, side by side",
                "Find duplicates compares every picture in the library and lists the near copies (the same picture \
                 resized or saved again) side by side, to keep the better one.",
                // Find duplicates is on the toolbar above: the next step here is reading how it works
                [chrome::learn_more("duplicates")],
            )),
            (Finding::Done, false) => centred(chrome::empty_state(
                IconName::Copy,
                if self.settled_list { NONE_SETTLED } else { NONE_FOUND },
                self.problem
                    .as_deref()
                    .unwrap_or("New downloads can bring near copies: find duplicates again after them."),
                [chrome::learn_more("duplicates")],
            )),
            (Finding::Done, true) => {
                let main = match current {
                    Some(_) if self.compare.is_some() => self.compare_body(cx),
                    Some((i, _, _)) => self.pair_body(i, cx),
                    None => centred(chrome::empty_state(
                        IconName::Check,
                        "All pairs looked at.",
                        "Each pair keeps its row with what you chose; pick one to see it again. New downloads can \
                         bring near copies: find duplicates again after them.",
                        [chrome::learn_more("duplicates")],
                    )),
                };
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.strip_list(cx))
                    .child(main)
                    .into_any_element()
            }
        };
        div()
            .id("duplicates")
            .track_focus(&self.focus)
            .key_context(if self.compare.is_some() {
                // the compare view's keys over the screen's own
                "Duplicates Compare"
            } else {
                crate::actions::DUPLICATES
            })
            .map(|d| self.compare_keys(d, cx))
            .when(self.can_keep_bigger(), |d| {
                d.on_action(cx.listener(|_, _: &crate::actions::KeepBigger, _, cx| cx.emit(AskKeepBigger)))
            })
            .when(!running, |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::ShowSettled, _, cx| v.find_settled(cx)))
            })
            .when(self.choice_to_undo().is_some(), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::UndoChoice, _, cx| v.undo_choice(cx)))
            })
            .when(listed, |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::PrevPair, _, cx| v.step(false, cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::NextPair, _, cx| v.step(true, cx)))
            })
            .when(self.can_decide(), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::KeepLeft, _, cx| v.keep(0, cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::KeepRight, _, cx| v.keep(1, cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::KeepBoth, _, cx| v.keep_both(cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::NotSame, _, cx| v.not_same(cx)))
                    .when(self.compare.is_none(), |d| {
                        d.on_action(cx.listener(|v, _: &crate::actions::Compare, _, cx| v.open_compare(cx)))
                    })
            })
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(body)
            .child(pointer_watch(cx.entity().downgrade(), |v: &mut DuplicatesView| {
                &mut v.reveal
            }))
            .test_support()
    }
}

/// Keep all the bigger ones…' likeness levels, the one in force picked.
fn alike_levels<V: 'static>(
    at: u32,
    choose: impl Fn(&mut V, u32, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    use gpui_kit::component::Selectable as _;
    let levels = ALIKE_LEVELS.iter().map(|&level| {
        let choose = choose.clone();
        chrome::button(
            ElementId::from(("keep-bigger-at", level as usize)),
            crate::qa::Kind::Toggle,
        )
        .label(format!("{level} %"))
        .small()
        .outline()
        .selected(level == at)
        .on_click(cx.listener(move |v, _, _, cx| choose(v, level, cx)))
    });
    div()
        .id("keep-bigger-levels")
        .role(Role::Group)
        .aria_label("How alike")
        .flex()
        .flex_wrap()
        .gap_1()
        .children(levels)
        .test_support()
        .into_any_element()
}

/// **Keep all the bigger ones…** asking first: how alike a pair must be (the finder's own scale, `ALIKE_LEVELS`), how
/// many smaller pictures that sets aside over the whole library (`count`, None while it is counted), then Move to
/// Trash or Cancel (Esc, a click outside).
pub fn keep_bigger_dialog<V: 'static>(
    focus: &FocusHandle,
    at: u32,
    count: Option<usize>,
    choose: impl Fn(&mut V, u32, &mut Context<V>) + Clone + 'static,
    answer: impl Fn(&mut V, bool, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    use gpui_kit::{KeyDownEvent, MouseButton};
    let theme = cx.theme().clone();
    let (out, key, no, yes) = (answer.clone(), answer.clone(), answer.clone(), answer);
    let says = match count {
        None => "Counting…".to_string(),
        Some(0) => "No pair that alike has a bigger picture.".to_string(),
        Some(1) => "Moves 1 smaller picture to the Trash.".to_string(),
        Some(n) => format!(
            "Moves {} smaller pictures to the Trash.",
            crate::looks_view::thousands(n)
        ),
    };
    div()
        .id("keep-bigger-backdrop")
        .absolute()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                out(v, false, cx);
            }),
        )
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .child(
            div()
                .id("keep-bigger-dialog")
                .track_focus(focus)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        key(v, false, cx);
                    }
                }))
                .w(rems(30.))
                .max_w_full()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .border_1()
                .border_color(theme.border)
                .map(|d| crate::chrome::dialog_card(d, cx))
                .child(chrome::section_title("Keep the bigger picture of each pair?"))
                .child(chrome::text(
                    "Choose how alike a pair must be: every pair that alike in the library counts. The smaller picture of each goes to the Trash, where it \
                     waits 30 days; pairs the same size are left for you to choose.",
                ))
                .child(alike_levels(at, choose, cx))
                .child(chrome::text(says))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            chrome::button("keep-bigger-cancel", crate::qa::Kind::Button)
                                .label("Cancel")
                                .outline()
                                .on_click(cx.listener(move |v, _, _, cx| no(v, false, cx))),
                        )
                        .child(
                            chrome::button("keep-bigger-confirm", crate::qa::Kind::Button)
                                .label("Move to Trash")
                                .primary()
                                .disabled(count.unwrap_or(0) == 0)
                                .on_click(cx.listener(move |v, _, _, cx| yes(v, true, cx))),
                        ),
                )
                .test_support(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{ALIKE_LEVELS, Facts, alike, better, carry, keep_label, kind, marks_touch, next_open};
    use mezzotint_core::edits::Edit;
    use mezzotint_core::labels::Rated;
    use mezzotint_core::looks::duplicates::{NEAR_BITS, Pair};

    fn facts(pixels: (u32, u32), bytes: u64, tags: &[&str], rating: u8, starred: bool) -> Facts {
        Facts {
            pixels: Some(pixels),
            bytes,
            tags: tags.iter().map(|t| (*t).to_string()).collect(),
            rating,
            starred,
            read: true,
        }
    }

    #[test]
    fn better_table() {
        let none: Vec<&str> = Vec::new();
        // (left, right, left's chips, right's chips)
        let rows = [
            (
                facts((96, 72), 10, &[], 0, false),
                facts((80, 60), 20, &[], 0, false),
                vec!["Bigger"],
                none.clone(),
            ),
            // the same pixels: more bytes is bigger
            (
                facts((80, 60), 10, &[], 0, false),
                facts((80, 60), 20, &[], 0, false),
                none.clone(),
                vec!["Bigger"],
            ),
            // the same size: neither
            (
                facts((80, 60), 10, &["a"], 3, true),
                facts((80, 60), 10, &["b"], 3, true),
                none.clone(),
                none.clone(),
            ),
            (
                facts((96, 72), 10, &["a"], 2, false),
                facts((80, 60), 10, &["a", "b"], 4, true),
                vec!["Bigger"],
                vec!["More tags", "Rated higher", "Starred"],
            ),
            (
                facts((96, 72), 10, &["a", "b"], 5, true),
                facts((80, 60), 10, &[], 0, false),
                vec!["Bigger", "More tags", "Rated higher", "Starred"],
                none.clone(),
            ),
        ];
        for (l, r, wl, wr) in rows {
            assert_eq!(better(&[l.clone(), r.clone()]), [wl, wr], "{l:?} {r:?}");
        }
        // unknown pixels count as none
        let unknown = Facts {
            pixels: None,
            bytes: 99,
            read: true,
            ..Facts::default()
        };
        assert_eq!(
            better(&[unknown, facts((1, 1), 1, &[], 0, false)]),
            [none.clone(), vec!["Bigger"]]
        );
        // a side whose marks failed to read: no chips on either side
        let unread = Facts {
            read: false,
            ..facts((80, 60), 10, &[], 0, false)
        };
        assert_eq!(
            better(&[facts((96, 72), 10, &["a"], 5, true), unread.clone()]),
            [none.clone(), none.clone()]
        );
        assert_eq!(
            better(&[unread, facts((96, 72), 10, &["a"], 5, true)]),
            [none.clone(), none]
        );
    }

    #[test]
    fn carry_table() {
        let (k, o) = (
            ("g".to_string(), "k.png".to_string()),
            ("h".to_string(), "o.png".to_string()),
        );
        // nothing to bring: the kept one has it all
        let (edits, words) = carry(
            (&k, &facts((2, 2), 1, &["a", "b"], 4, true)),
            (&o, &facts((1, 1), 1, &["b"], 3, true)),
        );
        assert_eq!((edits, words), (Vec::new(), Vec::<&str>::new()));
        // everything: the union of tags (the kept one's first), the higher rating, the star
        let (edits, words) = carry(
            (&k, &facts((2, 2), 1, &["a"], 2, false)),
            (&o, &facts((1, 1), 1, &["b", "a"], 5, true)),
        );
        assert_eq!(words, ["tags", "rating", "star"]);
        assert_eq!(
            edits,
            vec![
                Edit::PictureTags(vec![("g".into(), "k.png".into(), vec!["a".into(), "b".into()])]),
                Edit::Ratings(vec![(Rated::Picture("k.png".into()), 5)]),
                Edit::Stars(vec![("g".into(), "k.png".into(), true)]),
            ]
        );
        // a lower rating, no star, no new tag: nothing
        let (edits, _) = carry(
            (&k, &facts((2, 2), 1, &["a"], 4, false)),
            (&o, &facts((1, 1), 1, &[], 2, false)),
        );
        assert_eq!(edits, Vec::new());
        // one file in two galleries: its rating is one already (by file name), never carried
        let same = ("h".to_string(), "k.png".to_string());
        let (edits, words) = carry(
            (&k, &facts((2, 2), 1, &[], 1, false)),
            (&same, &facts((2, 2), 1, &[], 5, true)),
        );
        assert_eq!(words, ["star"]);
        assert_eq!(edits, vec![Edit::Stars(vec![("g".into(), "k.png".into(), true)])]);
        // either side's marks unread: nothing carried (empty tags read in error must never replace the kept ones)
        let failed = Facts {
            read: false,
            ..facts((2, 2), 1, &[], 0, false)
        };
        let full = facts((1, 1), 1, &["b"], 5, true);
        assert_eq!(carry((&k, &failed), (&o, &full)), (Vec::new(), Vec::new()));
        assert_eq!(carry((&k, &full), (&o, &failed)), (Vec::new(), Vec::new()));
    }

    #[test]
    fn marks_touch_only_the_pair() {
        let (a, b) = (
            ("g".to_string(), "a.png".to_string()),
            ("h".to_string(), "b.png".to_string()),
        );
        let tags = |g: &str, f: &str| Edit::PictureTags(vec![(g.into(), f.into(), vec![])]);
        assert!(marks_touch(&tags("g", "a.png"), &a, &b));
        assert!(!marks_touch(&tags("h", "a.png"), &a, &b), "another gallery's file");
        assert!(marks_touch(
            &Edit::Stars(vec![("h".into(), "b.png".into(), true)]),
            &a,
            &b
        ));
        assert!(!marks_touch(
            &Edit::Stars(vec![("g".into(), "c.png".into(), true)]),
            &a,
            &b
        ));
        assert!(marks_touch(
            &Edit::Ratings(vec![(Rated::Picture("b.png".into()), 3)]),
            &a,
            &b
        ));
        assert!(!marks_touch(
            &Edit::Ratings(vec![(Rated::Gallery("g".into()), 3)]),
            &a,
            &b
        ));
        assert!(!marks_touch(&Edit::SetAside(vec![a.clone()]), &a, &b));
    }

    #[test]
    fn keep_labels() {
        assert_eq!(
            keep_label(0, &["tags"]),
            "Kept the left picture with the right one's tags"
        );
        assert_eq!(
            keep_label(1, &["tags", "star"]),
            "Kept the right picture with the left one's tags and star"
        );
        assert_eq!(
            keep_label(0, &["tags", "rating", "star"]),
            "Kept the left picture with the right one's tags, rating and star"
        );
    }

    #[test]
    fn kinds() {
        assert_eq!(kind("a1b2c3d4e5f6.jpg"), "JPEG");
        assert_eq!(kind("a1b2c3d4e5f6.jxl"), "JPEG XL");
        assert_eq!(kind("a1b2c3d4e5f6.webp"), "WEBP");
    }

    #[test]
    fn next_open_wraps_and_skips() {
        let open = |set: &'static [usize]| move |i: usize| set.contains(&i);
        assert_eq!(next_open(5, 1, 1, open(&[0, 1, 3])), Some(3), "the next one below");
        assert_eq!(next_open(5, 3, 3, open(&[0, 3])), Some(0), "round to the top");
        assert_eq!(next_open(5, 2, 2, open(&[2])), None, "never the one just decided");
        assert_eq!(next_open(0, 0, 0, open(&[])), None);
    }

    #[test]
    fn alike_reads_the_distance() {
        let pair = |distance, identical| Pair {
            a: ("g".into(), "a.png".into()),
            b: ("g".into(), "b.png".into()),
            distance,
            identical,
            a_bigger: false,
        };
        assert_eq!(alike(&pair(0, true)), "Same file");
        assert_eq!(alike(&pair(0, false)), "100 % alike");
        assert_eq!(alike(&pair(6, false)), "90 % alike");
    }

    fn pair(a: &str, b: &str, distance: u32, a_bigger: bool) -> Pair {
        Pair {
            a: ("g".into(), a.into()),
            b: ("g".into(), b.into()),
            distance,
            identical: false,
            a_bigger,
        }
    }

    #[test]
    fn levels_are_the_finders_scale() {
        let got: Vec<u32> = (0..=NEAR_BITS)
            .map(|d| super::alike_pct(&pair("a", "b", d, false)))
            .collect();
        assert_eq!(got, ALIKE_LEVELS);
    }
}
