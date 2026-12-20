//! A picture grid, for one gallery, every starred picture, a library-wide search or a mix to play: its search box
//! and sorts, "Starred only" (the query's `starred`), a star on each tile (shown when starred or under the pointer), thumbnail blur, and picking pictures to star, unstar, set
//! aside or open at their source.

use crate::actions::{
    self, CopySelected, EditNote, ExportGallery, GoGalleries, LeavePictureSelect, LikeThisSelected, OpenPicture,
    OpenSourceSelected, PICTURE_MENU, RateSelected, SearchPictures, SelectAllPictures, SetAsideSelected,
    SetCoverSelected, SplitPictures, StarGallery, StarSelected, TagSelected, ToggleStarSelected, UnstarGallery,
    UnstarSelected,
};
use crate::chrome;
use crate::clipboard::CopyAsk;
use crate::customise;
use crate::export_view::ExportRequest;
use crate::filter_bar::{self, FilterUi, GridKind, SaveSearch};
use crate::grid_layout::{self, Flow, Layout, Row};
use crate::listing::{SearchState, plural, run_search, web_page};
use crate::look::{self, Look, Metrics, ThumbSize};
use crate::looks_view::{LookAsk, LookControls, LookResults};
use crate::order::{PictureSort, sort_pictures};
use crate::privacy::{Reveal, pointer_watch};
use crate::regroup_dialogs::{IN_USE, Regroup, RegroupAsk};
use crate::schedule::{OVERSCAN_ROWS, near_to_far};
use crate::screens;
use crate::selection::{self, Boxing, Mods, Selection};
use crate::tag_editor::{TagAsk, TagTarget, chip, tag_query};
use crate::thumbs::{Thumbs, Tile};
use crate::undo::{self, EditRequest, Edited};
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::component::{Disableable as _, IndexPath};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, ClickEvent, Context, ElementId, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement as _,
    Pixels, Point, Render, Role, ScrollStrategy, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Subscription, UniformListScrollHandle, WeakEntity, Window, div, img, point, px, rems, uniform_list,
};
use mezzotint_core::edits::Edit;
use mezzotint_core::gallery::{GallerySummary, Picture};
use mezzotint_core::labels::Rated;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::LookSearch;
use mezzotint_core::query::{Clause, Field, Term};
use mezzotint_core::query_sql::PictureScope;
use mezzotint_core::smart::Place;
use mezzotint_core::views::GalleryView;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// A picture tile's corner radius, from the radius table.
const TILE_RADIUS: f32 = 4.;

type SortSelect = SelectState<Vec<&'static str>>;
/// gallery → file → its tags joined: the tiles' tag lines.
pub type TagLines = HashMap<String, HashMap<String, gpui_kit::SharedString>>;

/// The tiles' tag lines from (gallery, file) → tags.
#[must_use]
pub fn tag_lines<S: std::hash::BuildHasher>(tags: HashMap<(String, String), Vec<String>, S>) -> TagLines {
    let mut out = TagLines::new();
    for ((g, f), t) in tags {
        out.entry(g).or_default().insert(f, t.join(", ").into());
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A gallery's folder name.
    Gallery(String),
    Starred,
    /// A slideshow's mix: "Play all" or picked galleries.
    Play(PlaySource),
    /// Every picture in the library a search matches (**Show pictures**), from this text.
    Search(String),
    /// A look search's ranked hits, in their order.
    Looks(Arc<LookResults>),
    /// **New pictures** (M47 D2): the library's pictures `new_pictures::QUERY` matches, in library order. No search,
    /// Filter or Save: its text is fixed.
    NewPictures,
}

impl Source {
    /// Where its search looks; none for a Play mix, which has no search box, and for any other list that isn't a
    /// plain one (a ranked list must never be filtered through the index's search).
    #[must_use]
    // a new source stays out of the search until it says otherwise
    #[allow(clippy::match_wildcard_for_single_variants)]
    pub fn scope(&self) -> Option<PictureScope> {
        match self {
            Source::Gallery(name) => Some(PictureScope::Gallery(name.clone())),
            Source::Starred => Some(PictureScope::Starred),
            Source::Search(_) => Some(PictureScope::Library),
            _ => None,
        }
    }
}

/// The pictures a query matched: files by gallery, so a lookup needs no allocation.
type Matched = HashMap<String, HashSet<String>>;

/// What a Play grid lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaySource {
    /// Every gallery, newest first.
    All,
    /// These galleries' folder names, in the order picked.
    Galleries(Vec<String>),
}

/// (gallery folder, picture): one row of a picture grid.
pub type Item = (String, Picture);

/// (gallery folder, file): a picture's id, what a selection holds.
pub type PictureId = (String, String);

/// A tile was clicked (or Slideshow, playing from the first): open the viewer at this index into `shown`.
pub struct OpenViewer {
    pub index: usize,
    pub play: bool,
}

/// A star whose write failed was put back to `starred`.
pub struct StarReverted {
    pub gallery: String,
    pub file: String,
    pub starred: bool,
}

#[allow(clippy::struct_excessive_bools)] // independent switches, not states of one thing
pub struct PicturesView {
    pub source: Source,
    /// The gallery's title, "Starred" or the Play label, shown in the header only: it never reaches the window title.
    pub title: String,
    /// (gallery folder, picture), as listed.
    pub items: Vec<Item>,
    /// Indexes into `items`: the pictures on screen, in order.
    pub shown: Vec<usize>,
    pub sort: PictureSort,
    /// The search box's text and query; "Starred only" is its `starred` clause.
    pub filter: SearchState,
    /// The filter bar and Save beside the search.
    pub ui: FilterUi,
    /// What the query matched; none while it is empty (every listed picture shows).
    matched: Option<Matched>,
    pub search: Entity<InputState>,
    /// Text for the box, written at the next draw (it needs the window): "Starred only" rewrote the query.
    box_text: Option<String>,
    /// Thumbnail blur: a tile shows its placeholder until hovered.
    pub reveal: Reveal,
    pub loading: bool,
    pub problem: Option<String>,
    /// A star that didn't save, said in the header.
    pub star_problem: Option<String>,
    pub thumbs: Entity<Thumbs>,
    /// Stars being written, by (gallery, file): the state last asked for. One write per picture at a time; when it
    /// ends with another state wanted, that one is written next, so the file always ends as the tile shows.
    star_writes: HashMap<(String, String), bool>,
    sort_select: Entity<SortSelect>,
    scroll: UniformListScrollHandle,
    /// Squares per row at the list's last measured width.
    pub cols: usize,
    /// The rows as drawn (`grid_layout`): for the list, its width, the tile size and the layout in force.
    pub flow: Arc<Vec<Row>>,
    /// The rows' height: a square's side, or a justified row's.
    row_h: f32,
    /// The gap before each tile, as last drawn.
    gap: f32,
    /// What `flow` was laid out for, and a justified packing under way (off the UI thread) and what for.
    flow_key: Option<FlowKey>,
    packing: Option<FlowKey>,
    /// Bumped whenever `shown` changes, so the rows are laid out again.
    shown_gen: u64,
    /// A gallery's own view (`views.json`), its words as stored: read with the first listing, none elsewhere.
    own: GalleryView,
    own_read: bool,
    /// The sort select's row for a sort set without a window (a gallery's own, Use the defaults): set at the next draw.
    sort_row: Option<usize>,
    /// One write of `own` at a time; the latest wanted meanwhile is written when it ends.
    own_saving: bool,
    own_latest: Arc<std::sync::Mutex<Option<(String, GalleryView)>>>,
    /// Picking pictures: a tile click picks instead of opening the viewer, and the bulk bar shows.
    pub selecting: bool,
    pub selected: Selection<PictureId>,
    /// A drag box from the grid's background, while the button is down.
    boxing: Option<Boxing<PictureId>>,
    /// A tile dragged to a new place (Gallery order only), while the button is down.
    reorder: Option<Reorder>,
    /// Each gallery's first source address (by folder), for a picture with no page of its own; the app fills it.
    pub sources: Arc<HashMap<String, String>>,
    /// The download engine, when it runs: Move to new gallery waits while a download writes to this gallery.
    pub downloads: Option<Arc<mezzotint_core::download::queue::Downloads>>,
    /// The single pick's source page, kept for that pick: a render asks several times, and a search through 50k
    /// items each time would cost a frame. Cleared when the list changes.
    source_cache: std::cell::RefCell<Option<(PictureId, Option<String>)>>,
    /// Has the keyboard on this screen: the grid's keys (select all, set aside, Esc) work from here.
    pub focus: FocusHandle,
    /// The picture the keyboard is on, ringed: Enter opens it. A gallery opened at its place, or the viewer closed
    /// on it, puts it there.
    pub cursor: Option<PictureId>,
    /// The cursor's row is still to be scrolled into view, once the grid knows its columns.
    reveal_cursor: bool,
    /// By look, the colour and the drop target, on a gallery's toolbar (the app makes them).
    pub look_controls: Option<Entity<LookControls>>,
    /// Each tagged picture's tag line ("a, b") by gallery, then file, read with the list (a gallery's own only, on its
    /// grid): joined once there, looked up per tile without making a key.
    pub tags: Arc<TagLines>,
    /// Each rated picture's rating by file name, read with the list.
    pub ratings: Arc<HashMap<String, u8>>,
    /// A gallery's own row (its tags and note) for the header; none for other grids.
    pub gallery: Option<GallerySummary>,
    /// A collage gallery's recipe and where it came from (its banner); none for any other gallery.
    pub collage: Option<crate::collage_view::Made>,
    /// The gallery on screen is starred (its own star, `labels.json`): which of Star and Unstar gallery More offers.
    pub gallery_starred: bool,
    /// On Starred, the starred galleries shown now, newest first: the row of cards above the pictures.
    pub starred_galleries: Vec<GallerySummary>,
    /// Those cards' covers: their own loader, so the grid's thumbnails don't take their place in the queue.
    cover_thumbs: Entity<Thumbs>,
    /// The note being written in place, and its watch (leaving the field applies it).
    pub note_input: Option<(Entity<TextareaState>, Subscription)>,
    lib: Arc<OpenLibrary>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OpenViewer> for PicturesView {}
impl EventEmitter<GoToGallery> for PicturesView {}
impl EventEmitter<LookAsk> for PicturesView {}
impl EventEmitter<StarReverted> for PicturesView {}
impl EventEmitter<EditRequest> for PicturesView {}
impl EventEmitter<Edited> for PicturesView {}
impl EventEmitter<SaveSearch> for PicturesView {}
impl EventEmitter<crate::export_view::ExportRequest> for PicturesView {}
impl EventEmitter<TagAsk> for PicturesView {}
impl EventEmitter<RegroupAsk> for PicturesView {}
impl EventEmitter<CopyAsk> for PicturesView {}
impl EventEmitter<crate::faces_view::FaceBlurAsk> for PicturesView {}
impl EventEmitter<crate::collage_view::CollageAsk> for PicturesView {}
impl EventEmitter<crate::tidy::AutomaticAsk> for PicturesView {}
impl EventEmitter<crate::upscale_view::UpscaleAsk> for PicturesView {}
impl EventEmitter<crate::galleries::Open> for PicturesView {}

/// **Go to gallery**: the app opens this picture's gallery with the picture in view.
pub struct GoToGallery(pub PictureId);

/// **Go through one by one** (`pictures.go_through`): the app opens the viewer on the picks in shown order, else on
/// every picture shown, with a pass.
pub struct GoThrough;

impl EventEmitter<GoThrough> for PicturesView {}

/// **Compare** (`pictures.compare`): the app opens the survey over these picks, in the grid's shown order.
pub struct CompareAsk(pub Vec<(String, String)>);

impl EventEmitter<CompareAsk> for PicturesView {}

/// **Mark all as seen** on New pictures: these files are seen (not an `Edit`: seen marks are history).
pub struct MarkSeen(pub Vec<String>);

impl EventEmitter<MarkSeen> for PicturesView {}

/// Size or Layout chosen outside a gallery: the defaults (Settings › Appearance) change.
pub struct DefaultView {
    pub size: Option<ThumbSize>,
    pub layout: Option<Layout>,
}

impl EventEmitter<DefaultView> for PicturesView {}

/// What the rows were laid out for: the list (its generation), the width, the tile size and gap, the layout.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FlowKey {
    list: u64,
    width: f32,
    tile: f32,
    gap: f32,
    layout: Layout,
}

/// A finished packing lands only if it is the one asked for last and the list hasn't changed since.
#[must_use]
fn pack_accepted(packing: Option<FlowKey>, done: FlowKey, shown_gen: u64) -> bool {
    packing == Some(done) && done.list == shown_gen
}

/// The width the rows are laid out for before the list has measured itself (its first draw measures it).
const FIRST_WIDTH: f32 = 1000.;

/// A stored word as `T` (`views.json`'s words are serde's); one this version doesn't know is none.
fn word<T: serde::de::DeserializeOwned>(w: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(w.into())).ok()
}

/// `t`'s stored word.
fn word_of<T: serde::Serialize>(t: T) -> Option<String> {
    serde_json::to_value(t).ok()?.as_str().map(String::from)
}

/// A picture's width over its height, from the index; unknown is a square.
#[allow(clippy::cast_precision_loss)] // pixel counts
fn aspect(p: &Picture) -> f32 {
    match (p.width, p.height) {
        (Some(w), Some(h)) if h > 0 => w as f32 / h as f32,
        _ => 1.,
    }
}

/// The sort control's tooltip while a drag can't reorder.
pub const ARRANGE_HINT: &str = "Choose Gallery order to arrange by hand";
/// How far (px) the pointer goes before a press on a tile is a drag rather than a click.
const DRAG_START: f32 = 4.;

/// A tile pressed and dragged: the places in `shown` that move (the picks, when it was one of them), where the
/// press began and where the pointer is, in the list's coordinates.
struct Reorder {
    from: usize,
    moving: Vec<usize>,
    start: Point<f32>,
    at: Point<f32>,
    /// Past `DRAG_START`: a drag, so the release isn't a click.
    moved: bool,
}

impl PicturesView {
    /// The grid for `source`; it lists the pictures on a background thread at once.
    pub fn new(
        lib: Arc<OpenLibrary>,
        source: Source,
        title: String,
        blur: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let labels = PictureSort::ALL.map(PictureSort::label).to_vec();
        let sort_select = cx.new(|cx| SelectState::new(labels, Some(IndexPath::new(0)), window, cx));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search pictures"));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this: &mut Self, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    this.search_changed(&text, true, cx);
                }
            }),
            cx.subscribe_in(
                &sort_select,
                window,
                |this: &mut Self, _, event: &SelectEvent<Vec<&'static str>>, _, cx| {
                    if let SelectEvent::Confirm(Some(label)) = event
                        && let Some(sort) = PictureSort::from_label(label)
                    {
                        this.sort_chosen(sort, cx);
                    }
                },
            ),
            // thumbnail size and density change the tile size and gap: rows and columns follow
            cx.observe_global::<Look>(|_, cx| cx.notify()),
            cx.observe_window_activation(window, |this, window, cx| {
                this.reveal.set_active(window.is_window_active());
                if window.is_window_active() {
                    // coming back picks up what changed meanwhile; sort, filter and scroll stay
                    this.load(cx);
                }
                cx.notify();
            }),
        ];
        let mut filter = SearchState::default();
        let mut box_text = None;
        if let Source::Search(text) = &source {
            filter.edit(text);
            box_text = Some(text.clone());
        }
        let mut view = PicturesView {
            source,
            title,
            items: Vec::new(),
            shown: Vec::new(),
            sort: PictureSort::Gallery,
            filter,
            ui: FilterUi::default(),
            matched: None,
            search,
            box_text,
            reveal: Reveal::new(blur, window.is_window_active()),
            loading: false,
            problem: None,
            star_problem: None,
            thumbs: cx.new(|cx| Thumbs::new(lib.clone()).knobs(cx)),
            cover_thumbs: cx.new(|cx| Thumbs::new(lib.clone()).knobs(cx)),
            star_writes: HashMap::new(),
            sort_select,
            scroll: UniformListScrollHandle::new(),
            cols: 1,
            flow: Arc::default(),
            row_h: look::current(cx).metrics().tile,
            gap: 0.,
            flow_key: None,
            packing: None,
            shown_gen: 0,
            own: GalleryView::default(),
            own_read: false,
            sort_row: None,
            own_saving: false,
            own_latest: Arc::default(),
            selecting: false,
            selected: Selection::new(),
            boxing: None,
            reorder: None,
            sources: Arc::default(),
            downloads: None,
            source_cache: std::cell::RefCell::default(),
            focus: cx.focus_handle(),
            cursor: None,
            reveal_cursor: false,
            look_controls: None,
            tags: Arc::default(),
            ratings: Arc::default(),
            gallery: None,
            collage: None,
            gallery_starred: false,
            starred_galleries: Vec::new(),
            note_input: None,
            lib,
            _subscriptions: subscriptions,
        };
        view.load(cx);
        view
    }

    /// Lists the pictures on a background thread, the gallery (or every one, for Starred) brought in step with its
    /// files first. A load asked for while one runs is dropped: the running one reads the files as they are.
    #[allow(clippy::too_many_lines)] // the one listing: files, tags, ratings, the own view, then the sight check
    pub fn load(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.ui.sites_stale();
        let (lib, source) = (self.lib.clone(), self.source.clone());
        // a listing begun before the view changed (a reveal dropped, safe mode on) is never drawn
        let sight = lib.sight_generation();
        let own = match &source {
            Source::Gallery(name) => Some(name.clone()),
            _ => None,
        };
        // a gallery's own view, with its first listing (so it never draws in the defaults first)
        let read_view = own.clone().filter(|_| !self.own_read);
        let starred = source == Source::Starred;
        // the matches are read with the list, so the two agree
        let search = match source.scope() {
            Some(scope) if !self.filter.query.is_empty() => {
                Some((self.filter.bump(), scope, self.filter.query.clone()))
            }
            _ => None,
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let items: Vec<Item> = match source {
                        Source::Gallery(name) => {
                            lib.sync_gallery(&name)?;
                            let pictures = lib.pictures(&name)?;
                            Ok(pictures.into_iter().map(|p| (name.clone(), p)).collect())
                        }
                        Source::Starred => {
                            lib.sync()?;
                            lib.starred()
                        }
                        Source::Search(_) => {
                            lib.sync()?;
                            lib.play(None)
                        }
                        Source::Play(play) => {
                            lib.sync()?;
                            match play {
                                PlaySource::All => lib.play(None),
                                PlaySource::Galleries(names) => lib.play(Some(&names)),
                            }
                        }
                        Source::Looks(found) => looked_up(&lib, &found.hits),
                        // the one evaluator says which, `play` lists them in library order
                        Source::NewPictures => {
                            lib.sync()?;
                            let now = jiff::ZonedDateTime::now();
                            let new: HashSet<(String, String)> = lib
                                .pictures_matching(&PictureScope::Library, &crate::new_pictures::query(), &now)?
                                .into_iter()
                                .collect();
                            lib.play(None).map(|all| {
                                all.into_iter()
                                    .filter(|(g, p)| new.contains(&(g.clone(), p.file.clone())))
                                    .collect()
                            })
                        }
                    }?;
                    let matched = match search {
                        Some((generation, scope, q)) => {
                            let ids = lib.pictures_matching(&scope, &q, &jiff::ZonedDateTime::now())?;
                            Some((generation, matched(ids)))
                        }
                        None => None,
                    };
                    let tags = tag_lines(lib.tagged_pictures(own.as_deref())?);
                    // a labels file that won't open shows no ratings; the grid still lists
                    let ratings = lib.picture_ratings().unwrap_or_default();
                    let (gallery, collage) = match &own {
                        Some(name) => {
                            let all = lib.galleries()?;
                            let collage = crate::collage_view::made_from(&lib, name, &all);
                            (all.into_iter().find(|g| &g.name == name), collage)
                        }
                        None => (None, None),
                    };
                    // a views file that won't open shows the defaults; the grid still lists
                    let own_view = read_view.map(|name| {
                        lib.gallery_views()
                            .ok()
                            .and_then(|mut all| all.remove(&name))
                            .unwrap_or_default()
                    });
                    // a labels file that won't open shows no gallery star; the grid still lists
                    let own_star = own
                        .as_ref()
                        .is_some_and(|n| lib.gallery_marks().is_ok_and(|m| m.get(n).is_some_and(|m| m.star)));
                    let galleries = if starred { lib.starred_galleries()? } else { Vec::new() };
                    Ok::<_, mezzotint_core::paths::LibraryError>((
                        items,
                        matched,
                        tags,
                        ratings,
                        (gallery, collage),
                        own_view,
                        (own_star, galleries),
                    ))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.loading = false;
                if view.lib.sight_generation() != sight {
                    view.load(cx);
                    return;
                }
                match got {
                    Ok((mut items, matched, tags, ratings, (gallery, collage), own_view, (own_star, galleries))) => {
                        view.own_view_read(own_view);
                        view.gallery_starred = own_star;
                        view.starred_galleries = galleries;
                        view.tags = Arc::new(tags);
                        view.ratings = Arc::new(ratings);
                        view.gallery = gallery;
                        view.collage = collage;
                        if let Some((generation, m)) = matched
                            && view.filter.current(generation)
                        {
                            view.matched = Some(m);
                        }
                        // a star still being written shows as asked, not as the index had it when listed
                        for (g, p) in &mut items {
                            if let Some(&on) = view.star_writes.get(&(g.clone(), p.file.clone())) {
                                p.starred = on;
                            }
                        }
                        view.items = items;
                        view.source_cache.take();
                        view.problem = None;
                    }
                    // a gallery out of sight (hidden, or not safe in safe mode) is not available, as one gone is
                    Err(mezzotint_core::paths::LibraryError::OutOfSight) => {
                        view.items.clear();
                        view.problem = Some(crate::out_of_sight::NOT_AVAILABLE.into());
                    }
                    Err(e) => view.problem = Some(screens::problem_text(&e)),
                }
                view.refilter(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// The box's text changed: parsed at once (the error line follows), asked of the index after a pause when
    /// `pause` is set.
    /// Public for the typing bench, which types without a text field's keystrokes.
    #[doc(hidden)]
    pub fn search_changed(&mut self, text: &str, pause: bool, cx: &mut Context<Self>) {
        if let Some(generation) = self.filter.edit(text) {
            self.run_query(generation, pause, cx);
        }
        cx.notify();
    }

    /// Asks the index which pictures the query matches; an empty query shows every listed picture at once, with no
    /// SQL.
    fn run_query(&mut self, generation: u64, pause: bool, cx: &mut Context<Self>) {
        let scope = self.source.scope();
        let Some(scope) = scope.filter(|_| !self.filter.query.is_empty()) else {
            self.matched = None;
            self.refilter(cx);
            return;
        };
        let (lib, q) = (self.lib.clone(), self.filter.query.clone());
        run_search(
            cx,
            generation,
            pause,
            |v: &mut Self| &mut v.filter,
            move |now| lib.pictures_matching(&scope, &q, now).map(matched),
            |v, got, cx| {
                match got {
                    Ok(m) => {
                        v.matched = Some(m);
                        // a query that answers clears an earlier one's failure
                        v.problem = None;
                    }
                    Err(e) => v.problem = Some(screens::problem_text(&e)),
                }
                v.refilter(cx);
            },
        );
    }

    /// Puts the cursor in the search (`pictures.search`).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Whether the query asks for starred pictures: "Starred only" is on.
    #[must_use]
    pub fn starred_only(&self) -> bool {
        self.filter.query.of(Field::Starred).any(|c| !c.not)
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        // a drag holds places in the list as it was
        self.reorder = None;
        let before = self.signature();
        let pictures: Vec<&Picture> = self.items.iter().map(|(_, p)| p).collect();
        // the starred clause also filters here, so a star changed on a tile shows before the index is asked again
        self.shown = sort_pictures(&pictures, self.sort, self.starred_only());
        // and `-starred`: a tile starred under it leaves at once too
        if self.filter.query.of(Field::Starred).any(|c| c.not) {
            self.shown.retain(|&i| !pictures[i].starred);
        }
        if let Some(m) = &self.matched {
            let items = &self.items;
            self.shown
                .retain(|&i| m.get(&items[i].0).is_some_and(|files| files.contains(&items[i].1.file)));
        }
        // bulk actions act on what is shown
        if !self.selected.is_empty() {
            let shown: HashSet<(&str, &str)> = self
                .shown
                .iter()
                .map(|&i| (self.items[i].0.as_str(), self.items[i].1.file.as_str()))
                .collect();
            self.selected.retain(|(g, f)| shown.contains(&(g.as_str(), f.as_str())));
        }
        // the rows stay while the list is the same: a star, a refocus or an unchanged answer is no new list
        if before != self.signature() {
            self.new_list();
        }
        cx.notify();
    }

    /// What the rows depend on: which pictures are shown, in order, and each one's shape.
    fn signature(&self) -> Vec<(usize, Option<u32>)> {
        self.shown
            .iter()
            // `shown` may still name items that have just gone: the first signature is taken before it is rebuilt
            .map(|&i| (i, self.items.get(i).map(|(_, p)| aspect(p).to_bits())))
            .collect()
    }

    /// `shown` changed: the rows are laid out again, and a packing started for the old list can't land.
    fn new_list(&mut self) {
        self.shown_gen += 1;
        self.packing = None;
    }

    /// The picture shown at `at`, as a selection holds it.
    fn id_at(&self, at: usize) -> PictureId {
        let (g, p) = &self.items[self.shown[at]];
        (g.clone(), p.file.clone())
    }

    /// Starts picking pictures (`pictures.select`), with the keyboard here so Esc leaves it.
    pub fn start_selecting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selecting = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Stops picking; the picks go.
    pub fn leave_selecting(&mut self, cx: &mut Context<Self>) {
        self.selecting = false;
        self.selected.clear();
        self.boxing = None;
        cx.notify();
    }

    /// A click on the picture shown at `at` with these modifiers (a plain click while selecting toggles).
    pub fn click(&mut self, at: usize, mods: Mods, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.shown.len();
        if at >= len {
            return;
        }
        let (items, shown) = (&self.items, &self.shown);
        self.selected.click(at, mods, len, |i| {
            let (g, p) = &items[shown[i]];
            (g.clone(), p.file.clone())
        });
        self.start_selecting(window, cx);
    }

    /// Every shown picture, or none when all were.
    pub fn pick_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (items, shown) = (&self.items, &self.shown);
        self.selected.all(shown.len(), |i| {
            let (g, p) = &items[shown[i]];
            (g.clone(), p.file.clone())
        });
        self.start_selecting(window, cx);
    }

    /// A right-press on the picture shown at `at`: an unpicked one becomes the only pick.
    fn right_press(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if at >= self.shown.len() {
            return;
        }
        let id = self.id_at(at);
        if !self.selected.contains(&id) {
            self.selected.only(id, at);
        }
        self.start_selecting(window, cx);
    }

    /// The one picked picture's web page: its own page, else its gallery's first source; http(s) only.
    #[must_use]
    pub fn source_page(&self) -> Option<String> {
        if self.selected.len() != 1 {
            return None;
        }
        let pick = self.selected.keys().next()?;
        if let Some((at, page)) = &*self.source_cache.borrow()
            && at == pick
        {
            return page.clone();
        }
        let (g, f) = pick;
        let page = self
            .items
            .iter()
            .find(|(ig, p)| ig == g && &p.file == f)
            .and_then(|(_, p)| p.page.as_deref().and_then(web_page))
            .or_else(|| self.sources.get(g).and_then(|s| web_page(s)));
        *self.source_cache.borrow_mut() = Some((pick.clone(), page.clone()));
        page
    }

    /// Whether the registry action `id` can act on the picks now.
    #[must_use]
    pub fn available(&self, id: &str) -> bool {
        match id {
            "selection.star"
            | "selection.unstar"
            | "selection.toggle_star"
            | "selection.set_aside"
            | "selection.tag"
            | "selection.rate" => !self.selected.is_empty(),
            "gallery.star" => matches!(self.source, Source::Gallery(_)) && !self.gallery_starred,
            "gallery.unstar" => matches!(self.source, Source::Gallery(_)) && self.gallery_starred,
            "selection.open_source" => self.source_page().is_some(),
            "pictures.like_this" | "pictures.set_cover" | "selection.copy" => self.selected.len() == 1,
            // a list of many galleries' pictures: on a gallery's own grid it would go nowhere
            "pictures.go_gallery" => self.selected.len() == 1 && !matches!(self.source, Source::Gallery(_)),
            "gallery.blur_faces" | "gallery.unblur_faces" => {
                matches!(&self.source, Source::Gallery(g) if self.lib.face_blur_on(g) == (id == "gallery.unblur_faces"))
            }
            "pictures.upscale" => {
                self.selected.len() == 1 && self.selected.keys().all(|(_, f)| !mezzotint_core::gallery::is_video(f))
            }
            "pictures.split" => self.can_split() && !self.gallery_in_use(),
            "gallery.edit_note" => self.gallery.is_some(),
            "gallery.export" | "gallery.make_collages" | "gallery.auto_cover" | "gallery.reset_order" => {
                matches!(self.source, Source::Gallery(_)) && !self.items.is_empty()
            }
            "pictures.select" => !self.items.is_empty(),
            "pictures.go_through" => !self.shown.is_empty(),
            // 2 to 6 still pictures: a video has no frame to set beside the others
            "pictures.compare" => {
                (2..=crate::survey::MAX).contains(&self.selected.len())
                    && self.selected.keys().all(|(_, f)| !mezzotint_core::gallery::is_video(f))
            }
            "pictures.mark_seen" => self.source == Source::NewPictures && !self.shown.is_empty(),
            "pictures.starred_only" => self.source != Source::Starred,
            _ => false,
        }
    }

    /// **Mark all as seen**: every picture shown (not one a filter such as Starred only leaves out), for the app to
    /// mark seen and write.
    pub fn mark_seen(&mut self, cx: &mut Context<Self>) {
        if self.available("pictures.mark_seen") {
            cx.emit(MarkSeen(
                self.shown.iter().map(|&i| self.items[i].1.file.clone()).collect(),
            ));
        }
    }

    /// What a pass goes through: the picks in shown order, else every picture shown.
    #[must_use]
    pub fn pass_items(&self) -> Vec<Item> {
        let shown = self.shown.iter().map(|&i| &self.items[i]);
        let picked: Vec<Item> = shown
            .clone()
            .filter(|(g, p)| self.selected.contains(&(g.clone(), p.file.clone())))
            .cloned()
            .collect();
        if picked.is_empty() {
            shown.cloned().collect()
        } else {
            picked
        }
    }

    /// **Compare**: the picks in shown order, for the app's survey.
    pub fn compare_picked(&mut self, cx: &mut Context<Self>) {
        if !self.available("pictures.compare") {
            return;
        }
        let picks: Vec<(String, String)> = self
            .shown
            .iter()
            .map(|&i| (self.items[i].0.clone(), self.items[i].1.file.clone()))
            .filter(|id| self.selected.contains(id))
            .collect();
        if picks.len() >= 2 {
            cx.emit(CompareAsk(picks));
        }
    }

    /// The survey closed: the picks become the pictures still in it (those still picked here).
    pub fn set_picks(&mut self, keep: &[(String, String)], cx: &mut Context<Self>) {
        self.selected.retain(|id| keep.contains(id));
        cx.notify();
    }

    /// Some pictures of a gallery picked, not every one: the gallery would be left empty.
    fn can_split(&self) -> bool {
        matches!(self.source, Source::Gallery(_)) && !self.selected.is_empty() && self.selected.len() < self.items.len()
    }

    /// A download is writing to the gallery shown.
    fn gallery_in_use(&self) -> bool {
        let (Source::Gallery(name), Some(dl)) = (&self.source, &self.downloads) else {
            return false;
        };
        dl.galleries_in_use().contains(name)
    }

    /// Why the registry action `id` can't act on the picks now, said under its greyed menu row.
    #[must_use]
    pub fn blocked(&self, id: &str) -> Option<&'static str> {
        (id == "pictures.split" && self.can_split() && self.gallery_in_use()).then_some(IN_USE)
    }

    /// Asks the app to star (or unstar) every pick, in one write per gallery.
    pub fn star_selected(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        let stars = self.selected.keys().map(|(g, f)| (g.clone(), f.clone(), on)).collect();
        cx.emit(EditRequest(Edit::Stars(stars)));
    }

    /// `S` on the picks: stars them all, or unstars them when every one is starred already.
    pub fn toggle_star_selected(&mut self, cx: &mut Context<Self>) {
        let starred: HashSet<(&str, &str)> = self
            .items
            .iter()
            .filter(|(_, p)| p.starred)
            .map(|(g, p)| (g.as_str(), p.file.as_str()))
            .collect();
        let all = self
            .selected
            .keys()
            .all(|(g, f)| starred.contains(&(g.as_str(), f.as_str())));
        self.star_selected(!all, cx);
    }

    /// More's **Star gallery** (`on`) or **Unstar gallery**: the gallery on screen's own star, one edit (it undoes).
    pub fn star_gallery(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Source::Gallery(name) = &self.source {
            self.gallery_starred = on;
            cx.emit(EditRequest(Edit::GalleryStars(vec![(name.clone(), on)])));
            cx.notify();
        }
    }

    /// Rates the picks (`selection.rate_<n>`), one edit for them all: a picture's rating is by its file name, so the
    /// same picture in two galleries is one entry.
    pub fn rate_selected(&mut self, stars: u8, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        // one rating per file name: the same picture picked in two galleries is one picture (and one in the toast)
        let mut once = HashSet::new();
        let items = self
            .selected
            .keys()
            .map(|(_, f)| f)
            .filter(|f| once.insert(*f))
            .map(|f| (Rated::Picture(f.clone()), stars))
            .collect();
        cx.emit(EditRequest(Edit::Ratings(items)));
    }

    /// Asks the app to set the picks aside; they leave the grid when it lists again.
    pub fn set_aside_selected(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        let picks = self.selected.keys().cloned().collect();
        cx.emit(EditRequest(Edit::SetAside(picks)));
        self.leave_selecting(cx);
    }

    /// More like the one picked picture.
    pub fn like_this(&mut self, cx: &mut Context<Self>) {
        if self.selected.len() == 1
            && let Some((g, f)) = self.selected.keys().next()
        {
            cx.emit(LookAsk(LookSearch::LikeThis(g.clone(), f.clone())));
        }
    }

    /// Asks the app to put the one picked picture on the clipboard (`selection.copy`).
    pub fn copy_selected(&mut self, cx: &mut Context<Self>) {
        if self.selected.len() == 1
            && let Some((g, f)) = self.selected.keys().next()
        {
            cx.emit(CopyAsk {
                gallery: g.clone(),
                file: f.clone(),
            });
        }
    }

    /// The one picked picture, for Upscale.
    fn picked_ask(&self) -> Option<crate::upscale_view::PictureAsk> {
        if self.selected.len() != 1 {
            return None;
        }
        let (g, f) = self.selected.keys().next()?;
        Some(crate::upscale_view::PictureAsk {
            gallery: g.clone(),
            file: f.clone(),
            image: None,
        })
    }

    /// **Blur faces in this gallery** (`on`) or **Stop blurring faces**, for the gallery shown: the app does it.
    pub fn face_blur(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Source::Gallery(gallery) = &self.source {
            cx.emit(crate::faces_view::FaceBlurAsk {
                gallery: gallery.clone(),
                on,
            });
        }
    }

    /// **Make again** on a collage gallery's banner.
    pub fn collage_again(&mut self, cx: &mut Context<Self>) {
        if let (Source::Gallery(g), Some(made)) = (&self.source, &self.collage)
            && let Some(ask) = crate::collage_view::make_again(g, self.items.is_empty(), made)
        {
            cx.emit(ask);
        }
    }

    /// **Edit recipe…** on a collage gallery's banner.
    pub fn collage_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(ask) = self.collage.as_ref().and_then(crate::collage_view::edit_recipe) {
            cx.emit(ask);
        }
    }

    /// **Make collages…** of the gallery shown: the app opens the dialog.
    pub fn make_collages(&mut self, cx: &mut Context<Self>) {
        if let Source::Gallery(gallery) = &self.source {
            cx.emit(crate::collage_view::CollageAsk::new(
                gallery.clone(),
                self.title.clone(),
            ));
        }
    }

    /// Asks the app for Upscale's dialog over the one picked picture (`pictures.upscale`).
    pub fn upscale_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(ask) = self.picked_ask() {
            cx.emit(crate::upscale_view::UpscaleAsk(ask));
        }
    }

    /// Opens the tag editor over the picks.
    pub fn tag_selected(&mut self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let picks = self.selected.keys().cloned().collect();
            cx.emit(TagAsk(TagTarget::Pictures(picks)));
        }
    }

    /// **Move to new gallery**: the picks, to a new gallery named in a dialog.
    pub fn split_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("pictures.split")
            && let Source::Gallery(from) = &self.source
        {
            let files = (0..self.shown.len())
                .map(|k| self.id_at(k))
                .filter(|id| self.selected.contains(id))
                .map(|(_, f)| f)
                .collect();
            cx.emit(RegroupAsk(Regroup::Split {
                from: from.clone(),
                title: self.title.clone(),
                files,
            }));
        }
    }

    /// The one pick becomes its gallery's cover.
    pub fn set_cover_selected(&mut self, cx: &mut Context<Self>) {
        if self.selected.len() == 1
            && let Some((g, f)) = self.selected.keys().next()
        {
            cx.emit(EditRequest(Edit::Cover(g.clone(), Some(f.clone()))));
        }
    }

    fn automatic(&mut self, what: crate::tidy::Automatic, cx: &mut Context<Self>) {
        if let Source::Gallery(g) = &self.source {
            cx.emit(crate::tidy::AutomaticAsk(what, g.clone()));
        }
    }

    /// **Note**: the note opens in a field in place, with the keyboard.
    pub fn start_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = &self.gallery else { return };
        if self.note_input.is_some() {
            return;
        }
        let text = g.note.clone().unwrap_or_default();
        let input = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .placeholder("A note about this gallery")
                .auto_grow(2, 8);
            state.set_value(text, window, cx);
            state
        });
        let watch = cx.subscribe(&input, |v: &mut Self, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Blur) {
                v.finish_note(cx);
            }
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.note_input = Some((input, watch));
        cx.notify();
    }

    /// Leaving the note (blur, Esc, Done): it is written when the text changed.
    pub fn finish_note(&mut self, cx: &mut Context<Self>) {
        let Some((input, _)) = self.note_input.take() else {
            return;
        };
        let text = input.read(cx).value().to_string();
        if let Some(g) = &self.gallery
            && g.note.as_deref().unwrap_or_default() != text
        {
            // the header follows once it is written (the grid lists again after an edit); a write that fails leaves
            // the note it had
            cx.emit(EditRequest(Edit::Note(g.name.clone(), text)));
        }
        cx.notify();
    }

    /// The right-click menu's rows: `PICTURE_MENU`, less Go to gallery on a gallery's own grid.
    #[must_use]
    pub fn menu_ids(&self) -> Vec<&'static str> {
        PICTURE_MENU
            .iter()
            .copied()
            .filter(|id| *id != "pictures.go_gallery" || !matches!(self.source, Source::Gallery(_)))
            .collect()
    }

    /// **Go to gallery** over the one pick.
    pub fn go_gallery(&mut self, cx: &mut Context<Self>) {
        if self.available("pictures.go_gallery")
            && let Some(id) = self.selected.keys().next()
        {
            cx.emit(GoToGallery(id.clone()));
        }
    }

    /// Opens the one picked picture's web page in the browser.
    pub fn open_source(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.source_page() {
            cx.open_url(&url);
        }
    }

    /// The list's top-left on screen and how far it is scrolled down; none before it has been laid out.
    fn placed(&self) -> Option<(Point<Pixels>, f32)> {
        let state = self.scroll.0.borrow();
        state.last_item_size?;
        let base = &state.base_handle;
        Some((base.bounds().origin, -base.offset().y.as_f32()))
    }

    /// The rows' geometry, as drawn.
    fn geometry(&self) -> Flow<'_> {
        Flow {
            rows: &self.flow,
            height: self.row_h,
            gap: self.gap,
        }
    }

    /// Where the list is in the window, as last laid out (the bench aims its drag box with it).
    #[must_use]
    pub fn list_bounds(&self) -> gpui_kit::Bounds<Pixels> {
        self.scroll.0.borrow().base_handle.bounds()
    }

    /// The gallery's own view as the first listing read it; its sort shows at once (refiltered with the list).
    fn own_view_read(&mut self, own: Option<GalleryView>) {
        let Some(own) = own.filter(|_| !self.own_read) else {
            return;
        };
        self.own_read = true;
        if let Some(sort) = own.sort.as_deref().and_then(word::<PictureSort>) {
            self.sort = sort;
            self.sort_row = PictureSort::ALL.iter().position(|s| *s == sort);
        }
        self.own = own;
    }

    /// The thumbnail size in force: the gallery's own, else the default.
    #[must_use]
    pub fn size(&self, cx: &App) -> ThumbSize {
        self.own
            .size
            .as_deref()
            .and_then(word)
            .unwrap_or_else(|| look::current(cx).thumb_size)
    }

    /// The layout in force: the gallery's own, else the default.
    #[must_use]
    pub fn layout(&self, cx: &App) -> Layout {
        self.own
            .layout
            .as_deref()
            .and_then(Layout::from_name)
            .unwrap_or_else(|| look::current(cx).layout)
    }

    fn metrics(&self, cx: &App) -> Metrics {
        Look {
            thumb_size: self.size(cx),
            ..look::current(cx)
        }
        .metrics()
    }

    /// What a draw needs first: the sort select showing a sort set without a window, the rows laid out.
    fn before_draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.sort_row.take() {
            self.sort_select
                .update(cx, |s, cx| s.set_selected_index(Some(IndexPath::new(row)), window, cx));
        }
        self.lay_out(cx);
    }

    /// The rows are laid out for the list as shown now (a test waits for it).
    #[must_use]
    pub fn flow_ready(&self) -> bool {
        self.packing.is_none() && self.flow_key.is_some_and(|k| k.list == self.shown_gen)
    }

    /// Lays the rows out again when the list, the width, the size or the layout changed. Squares here (a few
    /// thousand short rows at most); justified rows off the UI thread, and until they land the rows drawn last stay
    /// while they still hold this list, else squares.
    fn lay_out(&mut self, cx: &mut Context<Self>) {
        let m = self.metrics(cx);
        let gap = f32::from(m.tile_gap);
        let measured = self.scroll.0.borrow().last_item_size.map(|s| s.item.width.as_f32());
        let width = measured
            .filter(|w| *w > gap * 2.)
            .or(self.flow_key.map(|k| k.width))
            .unwrap_or(FIRST_WIDTH);
        let layout = self.layout(cx);
        let want = FlowKey {
            list: self.shown_gen,
            width,
            tile: m.tile,
            gap,
            layout,
        };
        if self.flow_key == Some(want) {
            // a packing for something else (a resize there and back) must not replace these rows
            self.packing = None;
            return;
        }
        let key = if layout == Layout::Justified {
            if self.packing != Some(want) {
                self.pack(want, cx);
            }
            let squares = FlowKey {
                layout: Layout::Square,
                ..want
            };
            // the drawn rows hold as many pictures as are shown: their widths are a frame out of date at worst,
            // better than the whole grid flashing to squares and back
            let same_count = self.flow.last().map_or(0, grid_layout::Row::end) == self.shown.len();
            if (self.flow_key.is_some() && same_count) || self.flow_key == Some(squares) {
                return;
            }
            squares
        } else {
            want
        };
        let n = self.shown.len();
        self.flow = Arc::new(grid_layout::rows(
            &vec![1.; n],
            key.width,
            key.tile,
            key.gap,
            key.layout,
        ));
        self.set_flow_key(key);
    }

    fn set_flow_key(&mut self, key: FlowKey) {
        self.row_h = grid_layout::row_height(key.width, key.tile, key.gap, key.layout);
        self.cols = grid_layout::square(key.width, key.tile, key.gap).0;
        self.gap = key.gap;
        self.flow_key = Some(key);
    }

    /// Justified rows for `want`, packed off the UI thread; a newer packing asked for meanwhile wins.
    fn pack(&mut self, want: FlowKey, cx: &mut Context<Self>) {
        self.packing = Some(want);
        let aspects: Vec<f32> = self.shown.iter().map(|&i| aspect(&self.items[i].1)).collect();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let rows = cx
                .background_spawn(async move {
                    grid_layout::rows(&aspects, want.width, want.tile, want.gap, Layout::Justified)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if pack_accepted(v.packing, want, v.shown_gen) {
                    v.packing = None;
                    v.flow = Arc::new(rows);
                    v.set_flow_key(want);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A sort from the select (or a test): shown at once, and in a gallery remembered as its own.
    pub fn choose_sort(&mut self, sort: PictureSort, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = PictureSort::ALL.iter().position(|s| *s == sort) {
            self.sort_select
                .update(cx, |s, cx| s.set_selected_index(Some(IndexPath::new(row)), window, cx));
        }
        self.sort_chosen(sort, cx);
    }

    fn sort_chosen(&mut self, sort: PictureSort, cx: &mut Context<Self>) {
        self.sort = sort;
        if matches!(self.source, Source::Gallery(_)) {
            self.own.sort = word_of(sort);
            self.save_own(cx);
        }
        self.refilter(cx);
    }

    /// The View menu's Size: this gallery's own, or elsewhere the default.
    pub fn set_size(&mut self, size: ThumbSize, cx: &mut Context<Self>) {
        if matches!(self.source, Source::Gallery(_)) {
            self.own.size = word_of(size);
            self.save_own(cx);
            cx.notify();
        } else {
            cx.emit(DefaultView {
                size: Some(size),
                layout: None,
            });
        }
    }

    /// The View menu's Layout: this gallery's own, or elsewhere the default.
    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if matches!(self.source, Source::Gallery(_)) {
            self.own.layout = Some(layout.name().into());
            self.save_own(cx);
            cx.notify();
        } else {
            cx.emit(DefaultView {
                size: None,
                layout: Some(layout),
            });
        }
    }

    /// **Use the defaults**: the gallery's own sort, size and layout forgotten.
    pub fn use_defaults(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.source, Source::Gallery(_)) {
            return;
        }
        self.own = GalleryView::default();
        self.save_own(cx);
        if self.sort != PictureSort::Gallery {
            self.sort = PictureSort::Gallery;
            self.sort_row = Some(0);
            self.refilter(cx);
        }
        cx.notify();
    }

    /// Writes the gallery's own view off the UI thread (no undo: a view setting, not an edit), one write at a time.
    /// A change made while one runs replaces what waits, and the task goes on until nothing does, so the file ends
    /// as shown even if the grid is gone by then. A lock or close drops what waits (`drop_pending_view`) and the task
    /// holds the library weakly between writes, so nothing is written after it is let go.
    fn save_own(&mut self, cx: &mut Context<Self>) {
        let Source::Gallery(name) = &self.source else { return };
        *self
            .own_latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((name.clone(), self.own.clone()));
        if self.own_saving {
            return;
        }
        self.own_saving = true;
        let (lib, latest) = (Arc::downgrade(&self.lib), self.own_latest.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                let next = latest.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                let Some((name, own)) = next else { break };
                let Some(lib) = lib.upgrade() else { break };
                let saved = cx
                    .background_spawn(async move { lib.set_gallery_view(&name, Some(own)) })
                    .await;
                // the kind only: an error's text could carry a path
                if saved.is_err() {
                    eprintln!("mezzotint: a gallery's view wasn't saved");
                }
            }
            let _ = this.update(cx, |v, _| v.own_saving = false);
        })
        .detach();
    }

    /// A lock or close: the view change waiting behind a running write is dropped (the running one ends).
    pub(crate) fn drop_pending_view(&self) {
        self.own_latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }

    /// The View menu (beside the sort): Size, Layout, and in a gallery **Use the defaults**.
    fn view_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let (size, layout) = (self.size(cx), self.layout(cx));
        let gallery = matches!(self.source, Source::Gallery(_));
        let own = gallery && self.own != GalleryView::default();
        let view = cx.entity().downgrade();
        let button =
            Button::new("picture-view")
                .icon(IconName::LayoutGrid)
                .accessibility_label("View")
                .tooltip("View")
                .ghost()
                .compact()
                .flex_shrink_0()
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu.label("Size");
                    for (s, label) in [
                        (ThumbSize::Small, "Small"),
                        (ThumbSize::Medium, "Medium"),
                        (ThumbSize::Large, "Large"),
                    ] {
                        let v = view.clone();
                        menu = menu.item(PopupMenuItem::new(label).checked(s == size).on_click(move |_, _, cx| {
                            let _ = v.update(cx, |g, cx| g.set_size(s, cx));
                        }));
                    }
                    menu = menu.separator().label("Layout");
                    for l in Layout::ALL {
                        let v = view.clone();
                        menu = menu.item(PopupMenuItem::new(l.label()).checked(l == layout).on_click(
                            move |_, _, cx| {
                                let _ = v.update(cx, |g, cx| g.set_layout(l, cx));
                            },
                        ));
                    }
                    if gallery {
                        let v = view.clone();
                        menu =
                            menu.separator()
                                .item(PopupMenuItem::new("Use the defaults").disabled(!own).on_click(
                                    move |_, _, cx| {
                                        let _ = v.update(cx, PicturesView::use_defaults);
                                    },
                                ));
                    }
                    menu
                });
        crate::showme::anchor("picture-view", button).into_any_element()
    }

    /// A drag can arrange the pictures: a gallery's grid in Gallery order.
    #[must_use]
    pub fn can_reorder(&self) -> bool {
        matches!(self.source, Source::Gallery(_)) && self.sort == PictureSort::Gallery
    }

    /// A press on the grid's background starts a box; a press on a tile may start a drag to reorder (in Gallery
    /// order), else it is the tile's.
    pub fn box_start(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((origin, scroll_y)) = self.placed() else {
            return;
        };
        let p = selection::local(at, origin);
        let shown = self.shown.len();
        if let Some(i) = self
            .geometry()
            .tile_at(point(p.x, p.y + scroll_y))
            .filter(|&i| i < shown)
        {
            if self.can_reorder() {
                let id = self.id_at(i);
                // a picked tile takes every pick with it, in the order they are shown
                let moving = if self.selected.contains(&id) {
                    (0..self.shown.len())
                        .filter(|&k| self.selected.contains(&self.id_at(k)))
                        .collect()
                } else {
                    vec![i]
                };
                self.reorder = Some(Reorder {
                    from: i,
                    moving,
                    start: p,
                    at: p,
                    moved: false,
                });
            }
            return;
        }
        self.boxing = Some(Boxing::new(p, scroll_y, self.selected.snapshot()));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The pointer moved with the button down: the box follows and picks what it touches.
    pub fn box_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((origin, scroll_y)) = self.placed() else {
            return;
        };
        let flow = Flow {
            rows: &self.flow,
            height: self.row_h,
            gap: self.gap,
        };
        let Some(b) = &mut self.boxing else { return };
        let (from, to) = b.drag_to_content(selection::local(at, origin), scroll_y);
        let (items, shown) = (&self.items, &self.shown);
        // rows from an older list never point past what is shown
        let hits: Vec<usize> = flow
            .box_hits(from, to)
            .into_iter()
            .filter(|&i| i < shown.len())
            .collect();
        self.selected.boxed(&b.began, &hits, |i| {
            let (g, p) = &items[shown[i]];
            (g.clone(), p.file.clone())
        });
        if !hits.is_empty() {
            self.selecting = true;
        }
        cx.notify();
    }

    /// The pointer moved with a tile held: past `DRAG_START` it is a drag, and the tile follows it.
    pub fn reorder_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((origin, _)) = self.placed() else { return };
        let Some(r) = &mut self.reorder else { return };
        r.at = selection::local(at, origin);
        r.moved |= (r.at.x - r.start.x).hypot(r.at.y - r.start.y) > DRAG_START;
        if r.moved {
            cx.notify();
        }
    }

    /// The button came up: a drag drops its tiles at the slot under the pointer, as one `Edit::Order` with the
    /// gallery's whole order (`order_moving`, off the UI thread): the dragged pictures go just before the shown one
    /// they were dropped on, and every picture not shown (a search, hidden ones) keeps its place. A press that didn't
    /// move is the tile's click.
    pub fn reorder_end(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.reorder.take() else { return };
        cx.notify();
        let (Some((_, scroll_y)), Source::Gallery(gallery)) = (self.placed(), &self.source) else {
            return;
        };
        if !r.moved {
            return;
        }
        let slot = self
            .geometry()
            .insert_slot(point(r.at.x, r.at.y + scroll_y))
            .min(self.shown.len());
        let places = selection::reordered(self.shown.len(), &r.moving, slot);
        if places.iter().enumerate().all(|(k, &p)| k == p) {
            return;
        }
        let moving: Vec<String> = r.moving.iter().map(|&k| self.id_at(k).1).collect();
        // the block of moved tiles in the new order, and the shown tiles either side of it
        let at = places.iter().position(|k| r.moving.contains(k)).unwrap_or(0);
        let before = places.get(at + r.moving.len()).map(|&k| self.id_at(k).1);
        let after = at.checked_sub(1).map(|k| self.id_at(places[k]).1);
        // the tiles land at once; the relist after the write confirms it
        self.shown = places.iter().map(|&k| self.shown[k]).collect();
        self.shown_gen += 1;
        self.packing = None;
        let (lib, gallery) = (self.lib.clone(), gallery.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let g = gallery.clone();
            let order = cx
                .background_spawn(async move { lib.order_moving(&g, &moving, before.as_deref(), after.as_deref()) })
                .await;
            if let Ok(order) = order {
                let _ = this.update(cx, |_, cx| cx.emit(EditRequest(Edit::Order(gallery, order))));
            }
        })
        .detach();
    }

    /// The insertion line and the dragged tile under the pointer, while a drag is on.
    fn reorder_overlay(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(r) = self.reorder.as_ref().filter(|r| r.moved) else {
            return Vec::new();
        };
        let Some((_, scroll_y)) = self.placed() else {
            return Vec::new();
        };
        let theme = cx.theme();
        let flow = self.geometry();
        let (top, height) = flow.slot_line(flow.insert_slot(point(r.at.x, r.at.y + scroll_y)));
        let top = point(top.x, top.y - scroll_y);
        let line = div()
            .absolute()
            .left(px(top.x - 1.5))
            .top(px(top.y))
            .w(px(3.))
            .h(px(height))
            .rounded_full()
            .bg(theme.primary)
            .debug_selector(|| "reorder-line".into())
            .into_any_element();
        let side = self.row_h * 0.6;
        let picture = match self.painted(r.from, cx) {
            Tile::Ready(image) | Tile::Placeholder(image) => {
                img(image).size_full().object_fit(ObjectFit::Cover).into_any_element()
            }
            _ => div().into_any_element(),
        };
        let theme = cx.theme();
        let n = r.moving.len();
        let dragged = div()
            .absolute()
            .left(px(r.at.x - side / 2.))
            .top(px(r.at.y - side / 2.))
            .size(px(side))
            .opacity(0.85)
            .rounded(px(TILE_RADIUS))
            .overflow_hidden()
            .border_2()
            .border_color(theme.ring)
            .bg(theme.muted)
            .shadow_lg()
            .child(picture)
            .when(n > 1, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_1()
                        .right_1()
                        .px_1p5()
                        .rounded_full()
                        .bg(theme.primary)
                        .text_color(theme.primary_foreground)
                        .text_size(rems(0.75))
                        .child(n.to_string()),
                )
            })
            .debug_selector(|| "reorder-tile".into())
            .into_any_element();
        vec![line, dragged]
    }

    fn box_end(&mut self, cx: &mut Context<Self>) {
        if self.boxing.take().is_some() {
            cx.notify();
        }
    }

    /// "Starred only": adds or takes away the query's `starred` clause, and the box shows the new text. Nothing
    /// while the box doesn't parse: the typed text would be lost.
    pub fn set_starred_only(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.filter.error.is_some() {
            return;
        }
        let mut q = self.filter.query.clone();
        let starred = Clause {
            not: false,
            term: Term::Starred,
        };
        q.set(Field::Starred, if on { vec![starred] } else { Vec::new() });
        self.set_search(&q.to_string(), cx);
    }

    /// Where a search saved from here runs: Starred or across the library; none in one gallery or a Play mix.
    #[must_use]
    pub fn save_place(&self) -> Option<Place> {
        match self.source {
            Source::Starred => Some(Place::Starred),
            Source::Search(_) => Some(Place::Pictures),
            // one gallery, a mix, and any source added later: nothing to keep
            _ => None,
        }
    }

    /// Whether the search box (and the Filter toggle) is drawn: a mix to play has no search; elsewhere the box shows
    /// with pictures, and stays while it holds text, so a search can be undone.
    #[must_use]
    pub fn search_shown(&self) -> bool {
        self.source.scope().is_some() && (!self.items.is_empty() || !self.filter.text.is_empty())
    }

    fn valid_search(&self) -> bool {
        !self.filter.query.is_empty() && self.filter.error.is_none()
    }

    /// The Filter toggle (`grid.filter`): opens the bar, or closes it (it stays while the search holds a condition).
    pub fn toggle_filter(&mut self, cx: &mut Context<Self>) {
        self.ui.open = !self.ui.shown(&self.filter.query);
        cx.notify();
    }

    /// Picks the row `label` of the chip for `field` (`"on"` / `"off"` for Starred only), as a click on it does.
    /// Nothing while the box doesn't parse.
    pub fn pick_filter(&mut self, field: Field, label: &str, cx: &mut Context<Self>) {
        if self.filter.error.is_some() {
            return;
        }
        let q = &self.filter.query;
        if let Some(text) = filter_bar::pick_text(q, field, GridKind::Pictures, &self.ui.sites, label) {
            self.set_search(&text, cx);
        }
    }

    /// Save: opens the name field, the search's text in it.
    pub fn start_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_place().is_none() || self.ui.save_blocked(self.valid_search()).is_some() {
            return;
        }
        let text = self.filter.query.to_string();
        self.ui.naming = Some(filter_bar::naming_field(text, Self::confirm_save, window, cx));
        cx.notify();
    }

    /// The name field's Save (or Enter): the search is saved under that name (its text when left empty).
    pub fn confirm_save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _, query)) = self.ui.naming.take() else {
            return;
        };
        let name = input.read(cx).value().trim().to_string();
        if let Some(place) = self.save_place() {
            let name = if name.is_empty() { query.clone() } else { name };
            cx.emit(SaveSearch { name, query, place });
        }
        cx.notify();
    }

    /// Puts `text` in the box and searches at once, with no pause (nobody is typing).
    pub fn set_search(&mut self, text: &str, cx: &mut Context<Self>) {
        self.box_text = Some(text.to_string());
        self.search_changed(text, false, cx);
        // a starred clause also filters in memory: it shows before the index answers
        self.refilter(cx);
    }

    /// Empties the search (the empty search's **Clear search**).
    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.set_search("", cx);
    }

    /// Flips item `i`'s star at once and saves it in the background. Core decides what a key that isn't used means
    /// (a plain write).
    pub fn toggle_star(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((gallery, p)) = self.items.get(i) else {
            return;
        };
        let (gallery, file, on) = (gallery.clone(), p.file.clone(), !p.starred);
        self.set_star(&gallery, &file, on, cx);
    }

    /// Stars or unstars a picture through this grid's one writer per picture, whether or not the grid lists it now
    /// (the viewer's picture may have left it on a relist, and its star must still be saved).
    pub fn set_star(&mut self, gallery: &str, file: &str, on: bool, cx: &mut Context<Self>) {
        if let Some((_, p)) = self.items.iter_mut().find(|(g, p)| g == gallery && p.file == file) {
            p.starred = on;
        }
        let key = (gallery.to_string(), file.to_string());
        let pending = self.star_writes.insert(key.clone(), on).is_some();
        self.star_problem = None;
        self.refilter(cx);
        if !pending {
            self.write_star(key, cx);
        }
    }

    /// Writes the wanted star until the file holds the state last asked for. If a write fails, the tile is put back
    /// (only if it still shows the state that failed) and the header says so.
    fn write_star(&mut self, key: (String, String), cx: &mut Context<Self>) {
        let lib = self.lib.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                let Ok(Some(on)) = this.read_with(cx, |view, _| view.star_writes.get(&key).copied()) else {
                    return;
                };
                let ((dir, name), lib) = (key.clone(), lib.clone());
                let edit = Edit::Stars(vec![(dir, name, on)]);
                let label = undo::describe(&edit);
                let now = undo::now_ms();
                let saved = cx.background_spawn(async move { lib.apply(&edit, now) }).await;
                let again = this.update(cx, |view, cx| match saved {
                    Ok(applied) => {
                        if !applied.undo.is_empty() {
                            cx.emit(Edited {
                                label,
                                undo: applied.undo,
                            });
                        }
                        if view.star_writes.get(&key) == Some(&on) {
                            view.star_writes.remove(&key);
                            // a query on stars asked meanwhile read the index before this write: ask again
                            if view.filter.query.of(Field::Starred).next().is_some() {
                                let generation = view.filter.bump();
                                view.run_query(generation, false, cx);
                            }
                            false
                        } else {
                            true
                        }
                    }
                    Err(err) => {
                        view.star_writes.remove(&key);
                        let revert = match view.items.iter_mut().find(|(g, p)| *g == key.0 && p.file == key.1) {
                            Some((_, p)) if p.starred == on => {
                                p.starred = !on;
                                true
                            }
                            Some(_) => false,
                            // not listed: only the viewer shows it
                            None => true,
                        };
                        if revert {
                            // a viewer on this picture shows it back as it is
                            cx.emit(StarReverted {
                                gallery: key.0.clone(),
                                file: key.1.clone(),
                                starred: !on,
                            });
                        }
                        let what = if on { "starred" } else { "unstarred" };
                        view.star_problem = Some(format!("That picture couldn't be {what}: {err}"));
                        view.refilter(cx);
                        false
                    }
                });
                if !again.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Puts the keyboard on picture `id` and scrolls it into view as soon as the grid is listed and laid out (a
    /// picture no longer here leaves the grid at the top).
    pub fn set_cursor(&mut self, id: PictureId) {
        self.cursor = Some(id);
        self.reveal_cursor = true;
    }

    /// The cursor's place in `shown`, while it is shown.
    fn cursor_at(&self) -> Option<usize> {
        let (g, f) = self.cursor.as_ref()?;
        self.shown.iter().position(|&i| {
            let (ig, p) = &self.items[i];
            &p.file == f && ig == g
        })
    }

    /// Item `i` is the picture the keyboard is on.
    fn is_cursor(&self, i: usize) -> bool {
        self.cursor
            .as_ref()
            .is_some_and(|(g, f)| *f == self.items[i].1.file && *g == self.items[i].0)
    }

    /// Enter: the viewer opens on the picture the keyboard is on.
    fn open_cursor(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.cursor_at() {
            cx.emit(OpenViewer { index, play: false });
        }
    }

    /// Scrolls so the picture at `at` (an index into `shown`) is in view: the viewer closed on it.
    pub fn reveal(&mut self, at: usize) {
        self.scroll
            .scroll_to_item(self.geometry().row_of(at), ScrollStrategy::Center);
    }

    /// Where the tile at `at` is on screen and the picture it shows, for the viewer to open out of it; none before
    /// the list is laid out or while the tile has nothing drawn yet.
    pub fn opening_from(
        &self,
        at: usize,
        cx: &mut App,
    ) -> Option<(gpui_kit::Bounds<Pixels>, Arc<gpui_kit::RenderImage>)> {
        let (origin, scroll_y) = self.placed()?;
        let (x, y, w, h) = self.geometry().tile_rect(at)?;
        let image = match self.painted(at, cx) {
            Tile::Ready(image) | Tile::Placeholder(image) => image,
            Tile::Pending | Tile::NoPreview => return None,
        };
        let bounds = gpui_kit::Bounds::new(origin + point(px(x), px(y - scroll_y)), gpui_kit::size(px(w), px(h)));
        Some((bounds, image))
    }

    /// What the tile at `at` (a position in `shown`) paints now. With blur, only the placeholder until the pointer is
    /// over it. Hover is keyed by position, as the pointer is: after a relist the picture that moved away from the
    /// pointer is blurred again.
    pub fn painted(&self, at: usize, cx: &mut App) -> Tile {
        let (gallery, p) = &self.items[self.shown[at]];
        self.thumbs
            .update(cx, |t, _| self.reveal.painted(at, t, gallery, &p.file))
    }

    /// The list's rows in `range`, from `flow`. The list has laid itself out, so its width is known here: a width
    /// the rows weren't laid out for draws again (`lay_out` follows it).
    fn rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let width = self.scroll.0.borrow().last_item_size.map(|s| s.item.width.as_f32());
        match (width, self.flow_key) {
            (Some(width), Some(key)) if (width - key.width).abs() > 0.5 => cx.notify(),
            // listed and laid out for this width (a justified gallery's packing landed, not its square interim):
            // the cursor's row comes into view
            (Some(_), Some(_)) if self.reveal_cursor && !self.loading && self.flow_ready() => {
                self.reveal_cursor = false;
                if let Some(at) = self.cursor_at() {
                    self.reveal(at);
                    cx.notify();
                }
            }
            _ => {}
        }
        let flow = self.flow.clone();
        let total = self.shown.len();
        let range = range.start.min(flow.len())..range.end.min(flow.len());
        if let (Some(first), Some(last)) = (
            flow.get(range.start),
            range.end.checked_sub(1).and_then(|r| flow.get(r)),
        ) {
            let per_row = first.widths.len();
            let wanted = near_to_far(first.start..last.end(), total, OVERSCAN_ROWS * per_row)
                .into_iter()
                .map(|at| {
                    let (g, p) = &self.items[self.shown[at]];
                    (g.clone(), p.file.clone())
                })
                .collect();
            let widest = flow[range.clone()]
                .iter()
                .flat_map(|r| r.widths.iter().copied())
                .fold(0., f32::max);
            self.thumbs.update(cx, |t, cx| t.want(wanted, widest, window, cx));
            // the animated tiles on screen, top first, to their players
            let on_screen: Vec<_> = if self.thumbs.read(cx).any_animated() {
                (first.start..last.end().min(total))
                    .map(|at| {
                        let (g, p) = &self.items[self.shown[at]];
                        (at, (g.clone(), p.file.clone()))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            crate::moving::play_grid(&self.thumbs, &mut self.reveal, &on_screen, window, cx);
        }
        // own shape draws the whole picture in its cell; squares and justified rows crop to fill
        let contain = self.layout(cx) == Layout::Shape;
        let gap = px(self.gap);
        range
            .map(|r| {
                let row = &flow[r];
                div()
                    .w_full()
                    .flex()
                    .gap(gap)
                    .px(gap)
                    .pb(gap)
                    .h(px(self.row_h + self.gap))
                    .children(
                        row.widths
                            .iter()
                            .enumerate()
                            .map(|(k, &w)| (row.start + k, w))
                            .filter(|(at, _)| *at < total)
                            .map(|(at, w)| self.tile_at(at, w, contain, cx)),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// A tagged picture's tags, as one line of text over its foot: no element at all on an untagged one, and no
    /// lookup while nothing is tagged.
    fn tag_line(&self, i: usize) -> Option<gpui_kit::Div> {
        if self.tags.is_empty() {
            return None;
        }
        let (g, p) = &self.items[i];
        let line = self.tags.get(g)?.get(&p.file)?.clone();
        Some(
            div()
                .min_w_0()
                .px_1p5()
                .rounded(px(TILE_RADIUS))
                .bg(look::STAR_CHIP)
                .text_color(look::STAR_ON_CHIP)
                .text_size(rems(0.75))
                .truncate()
                .child(line),
        )
    }

    fn tile_at(&self, at: usize, width: f32, contain: bool, cx: &mut Context<Self>) -> AnyElement {
        let fit = if contain { ObjectFit::Contain } else { ObjectFit::Cover };
        let i = self.shown[at];
        let starred = self.items[i].1.starred;
        // only a picked tile carries more: on a 50k grid with nothing picked, nothing is added
        let picked = !self.selected.is_empty() && self.selected.contains(&self.id_at(at));
        let here = self.is_cursor(i);
        let picture = match self.painted(at, cx) {
            // placed over the cell, so a tall picture's own height never stretches its box: it is contained, or
            // cropped about its middle, not cut off at the bottom
            Tile::Ready(image) | Tile::Placeholder(image) => {
                img(image).absolute().size_full().object_fit(fit).into_any_element()
            }
            Tile::Pending => div().into_any_element(),
            Tile::NoPreview => screens::centred("No preview"),
        };
        let tag_line = self.tag_line(i);
        // a rating sits on the picture on the star's dark chip, drawn only when set
        let rating = self.ratings.get(&self.items[i].1.file).copied().unwrap_or(0);
        let stars =
            crate::rating::stars(("tile-rating", at), rating, look::mark(look::STAR_RATED, true), 11.).map(|s| {
                div()
                    .flex_shrink_0()
                    .ml_auto()
                    .px_1()
                    .py_0p5()
                    .rounded(px(TILE_RADIUS))
                    .bg(look::STAR_CHIP)
                    .child(s)
            });
        let star = tile_star(at, i, starred, cx);
        let animated = {
            let (g, p) = &self.items[i];
            let t = self.thumbs.read(cx);
            !picked && t.any_animated() && t.animated(g, &p.file)
        };
        let edge = crate::warmth::picture_edge(cx);
        let theme = cx.theme();
        let hover_ring = look::hover_ring(cx);
        let tile_id = ElementId::from(("picture-tile", at));
        crate::qa::note(&tile_id, crate::qa::Kind::Button, None);
        crate::qa::note(&ElementId::from(("picture-star", at)), crate::qa::Kind::Toggle, None);
        div()
            .id(tile_id)
            // no title of its own: its place in the grid names it, a screen reader hears whether it is picked
            .role(Role::Button)
            .aria_label(format!("Picture {} of {}", at + 1, self.shown.len()))
            .aria_selected(picked)
            .group("tile")
            .w(px(width))
            .min_w_0()
            .h_full()
            .relative()
            // a 1 px ring round the picture under the pointer, as the tile's own border so it costs no element (an
            // overlay per tile measurably slowed the 50k grid); it reveals nothing by itself (blur's reveal is the
            // hover listener below)
            .rounded(px(TILE_RADIUS))
            .border_1()
            // at rest the faint edge (`warmth::picture_edge`), on the same border: still no element of its own
            .border_color(edge)
            .hover(move |s| s.border_color(hover_ring))
            .when_some(tile_ring(picked, here, cx), |d, c| d.border_2().border_color(c))
            .cursor_pointer()
            .child(
                div()
                    .size_full()
                    .relative()
                    .overflow_hidden()
                    .rounded(px(TILE_RADIUS))
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .child(picture),
            )
            .child(star)
            .children(tile_foot(tag_line, stars))
            .when(picked, |d| d.child(picked_badge(cx)))
            .when(animated, |d| d.child(crate::moving::badge()))
            .on_hover(cx.listener(move |view, over: &bool, _, cx| {
                if view.reveal.hover(at, *over) {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |view, e: &ClickEvent, window, cx| {
                // the release of a drag to reorder (the area drops it after this)
                if view.reorder.as_ref().is_some_and(|r| r.moved) {
                    return;
                }
                let m = e.modifiers();
                let mods = Mods {
                    shift: m.shift,
                    toggle: m.secondary(cx) || view.selecting,
                };
                if mods.shift || mods.toggle {
                    view.click(at, mods, window, cx);
                } else {
                    cx.emit(OpenViewer { index: at, play: false });
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, _, window, cx| view.right_press(at, window, cx)),
            )
            .when(picked, |d| d.debug_selector(move || format!("picture-picked-{at}")))
            // findable by UI tests (a no-op in the app's own build)
            .test_support()
            .into_any_element()
    }
}

/// A query's matches, by gallery.
fn matched(ids: Vec<(String, String)>) -> Matched {
    let mut m = Matched::new();
    for (g, f) in ids {
        m.entry(g).or_default().insert(f);
    }
    m
}

/// A look search's hits as grid items, in rank order: each gallery listed once; a hit gone meanwhile, or in a gallery
/// out of sight now, is left out.
fn looked_up(lib: &OpenLibrary, hits: &[(String, String)]) -> Result<Vec<Item>, mezzotint_core::paths::LibraryError> {
    let mut galleries: HashMap<&str, HashMap<String, Picture>> = HashMap::new();
    for (g, _) in hits {
        if !galleries.contains_key(g.as_str()) {
            let pictures = match lib.pictures(g) {
                Ok(p) => p.into_iter().map(|p| (p.file.clone(), p)).collect(),
                Err(mezzotint_core::paths::LibraryError::OutOfSight) => HashMap::new(),
                Err(e) => return Err(e),
            };
            galleries.insert(g, pictures);
        }
    }
    Ok(hits
        .iter()
        .filter_map(|(g, f)| Some((g.clone(), galleries.get(g.as_str())?.get(f)?.clone())))
        .collect())
}

/// The check on a picked tile, in the theme's primary colours.
fn picked_badge(cx: &App) -> gpui_kit::Div {
    let theme = cx.theme();
    div()
        .absolute()
        .top_1p5()
        .left_1p5()
        .size(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.primary)
        .text_color(theme.primary_foreground)
        .child(Icon::new(IconName::CircleCheck).size(px(14.)))
}

impl PicturesView {
    /// The toolbar's buttons while picking: Select all, then the three most used (Star, Tag, Move to Trash) with their
    /// names, More for the rest (`PICTURE_BULK_MORE`), and Done.
    fn bulk_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.selected.len();
        let view = cx.entity().downgrade();
        let enabled = move |id: &str, cx: &App| view.upgrade().is_some_and(|v| v.read(cx).available(id));
        let buttons = vec![
            chrome::action_button("select-all", "pictures.select_all")
                .label("Select all")
                .on_click(cx.listener(|v, _, window, cx| v.pick_all(window, cx)))
                .into_any_element(),
            chrome::action_button("bulk-star", "selection.star")
                .label("Star")
                .disabled(n == 0)
                .on_click(cx.listener(|v, _, _, cx| v.star_selected(true, cx)))
                .into_any_element(),
            chrome::action_button("bulk-tag", "selection.tag")
                .label("Tag…")
                .disabled(n == 0)
                .on_click(cx.listener(|v, _, _, cx| v.tag_selected(cx)))
                .into_any_element(),
            chrome::action_button("bulk-set-aside", "selection.set_aside")
                .label("Move to Trash")
                .disabled(n == 0)
                .on_click(cx.listener(|v, _, _, cx| v.set_aside_selected(cx)))
                .into_any_element(),
            chrome::bulk_more(actions::PICTURE_BULK_MORE.to_vec(), self.focus.clone(), enabled),
            Button::new("select-done")
                .label("Done")
                .outline()
                .on_click(cx.listener(|v, _, _, cx| v.leave_selecting(cx)))
                .into_any_element(),
        ];
        chrome::bulk_bar(buttons)
    }

    /// The list, with the drag box over it and the right-click menu on it.
    fn grid_area(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = uniform_list(
            "pictures",
            self.flow.len(),
            cx.processor(|this, range: Range<usize>, window, cx| this.rows(range, window, cx)),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .pt(look::current(cx).metrics().tile_gap);
        let scroll_y = self.placed().map_or(0., |(_, s)| s);
        let drawn = self.boxing.as_ref().map(|b| chrome::select_box(b.rect(scroll_y), cx));
        let dragging = self.reorder_overlay(cx);
        let view = cx.entity().downgrade();
        let focus = self.focus.clone();
        div()
            .id("pictures-area")
            .flex_1()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .child(list)
            .children(drawn)
            .children(dragging)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &MouseDownEvent, window, cx| v.box_start(e.position, window, cx)),
            )
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                if v.reorder.is_some() {
                    if e.pressed_button == Some(MouseButton::Left) {
                        v.reorder_to(e.position, cx);
                    } else {
                        v.reorder_end(cx);
                    }
                }
                if v.boxing.is_some() {
                    if e.pressed_button == Some(MouseButton::Left) {
                        v.box_to(e.position, cx);
                    } else {
                        v.box_end(cx);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    v.reorder_end(cx);
                    v.box_end(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    // let go outside the grid: nothing moves
                    v.reorder = None;
                    v.box_end(cx);
                }),
            )
            .context_menu(move |menu, _, cx| {
                let Some(view) = view.upgrade() else { return menu };
                let v = view.read(cx);
                actions::menu_why(
                    menu,
                    &v.menu_ids(),
                    &focus,
                    |id| v.available(id),
                    |id| v.blocked(id),
                    cx,
                )
            })
            .into_any_element()
    }

    /// The toolbar's meta: how many pictures show, or how many starred ones when only starred ones show.
    fn meta(&self) -> String {
        let n = self.shown.len();
        if let Source::Looks(found) = &self.source {
            found.meta(n)
        } else if self.starred_only() || self.source == Source::Starred {
            format!("{n} starred")
        } else {
            plural(n, "picture", "pictures")
        }
    }

    /// The empty Starred screen and the empty "Starred only" filter; none while there is something to show.
    #[allow(clippy::too_many_lines)] // one state per case, top to bottom
    fn empty(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, state) = if self.items.is_empty()
            && self.source == Source::Starred
            && !self.starred_galleries.is_empty()
        {
            // the starred galleries' row shows above: only the pictures are missing
            ("empty-starred-pictures", screens::message("No starred pictures yet"))
        } else if self.items.is_empty() && self.source == Source::Starred {
            let open = crate::chrome::button("open-galleries", crate::qa::Kind::Navigates)
                .icon(IconName::Images)
                .label("Open Galleries")
                .primary()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(GoGalleries), cx));
            (
                "empty-starred",
                chrome::empty_state(
                    IconName::Star,
                    "Nothing starred yet",
                    &format!(
                        "Your starred galleries and pictures gather here. Press {} in the viewer, or the star on a \
                         gallery or a picture.",
                        crate::actions::keys_for("viewer.star", window)
                    ),
                    vec![open, chrome::learn_more("organising")],
                ),
            )
        } else if !self.items.is_empty()
            && self.shown.is_empty()
            && self.starred_only()
            && self.filter.query.clauses.len() == 1
        {
            let all = Button::new("show-all")
                .label("Show all")
                .outline()
                .on_click(cx.listener(|view, _, _, cx| view.set_starred_only(false, cx)));
            (
                "empty-starred-only",
                chrome::empty_state(
                    IconName::Star,
                    "No starred pictures in this gallery",
                    "Star a picture with the star on its tile, or show them all.",
                    Some(all),
                ),
            )
        } else if !self.items.is_empty() && self.shown.is_empty() && !self.filter.query.is_empty() {
            let clear = Button::new("clear-search")
                .label("Clear search")
                .outline()
                .on_click(cx.listener(|view, _, _, cx| view.clear_search(cx)));
            (
                "empty-search",
                chrome::empty_state(
                    IconName::Search,
                    "No pictures match this search",
                    "Try fewer conditions, or clear the search.",
                    Some(clear),
                ),
            )
        } else if self.items.is_empty() && !self.loading && self.problem.is_none() {
            // what to do differs: a gallery is downloaded again, a mix is picked again
            match self.source {
                Source::Looks(_) => (
                    "empty-looks",
                    chrome::empty_state(
                        IconName::Search,
                        "Nothing looks like that yet",
                        "Try another colour or other words. Pictures not looked at yet aren't found: Settings shows \
                         how far Search by look has got.",
                        None,
                    ),
                ),
                Source::NewPictures => (
                    "empty-new-pictures",
                    chrome::empty_state(
                        IconName::Inbox,
                        "Nothing new",
                        "Pictures you download or add wait here until you open them in the viewer. After 30 days \
                         they leave this list; they stay in their galleries.",
                        [],
                    ),
                ),
                Source::Play(_) => (
                    "empty-play",
                    chrome::empty_state(
                        IconName::Play,
                        "Nothing to play",
                        "These galleries have no pictures yet. Pick others on the Galleries screen.",
                        None,
                    ),
                ),
                _ => (
                    "empty-gallery",
                    chrome::empty_state(
                        IconName::Images,
                        "No pictures in this gallery",
                        "Paste its address on the Downloads screen to download its pictures again.",
                        Some(chrome::learn_more("downloading")),
                    ),
                ),
            }
        } else {
            return None;
        };
        Some(
            div()
                .id(id)
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(state)
                .test_support()
                .into_any_element(),
        )
    }
}

/// The tag line and the stars share a tile's foot, the line truncated before it reaches them; nothing when neither.
fn tile_foot(tag_line: Option<gpui_kit::Div>, stars: Option<gpui_kit::Div>) -> Option<gpui_kit::Div> {
    (tag_line.is_some() || stars.is_some()).then(|| {
        div()
            .absolute()
            .bottom_1()
            .left_1()
            .right_1()
            .flex()
            .items_end()
            .gap_1()
            .children(tag_line)
            .children(stars)
    })
}

impl PicturesView {
    /// A gallery's header under the toolbar: its tag chips (a click searches by the tag), **Edit tags**, **Note**
    /// and the note's first two lines, or the note's field while it is written.
    fn header(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = self.gallery.as_ref()?;
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        let tags = crate::tag_groups_settings::sorted(&g.tags, cx);
        let chips = tags.into_iter().enumerate().map(|(i, tag)| {
            let query = tag_query(tag);
            chip(
                gpui_kit::SharedString::from(format!("gallery-tag-{i}")),
                tag.clone(),
                cx,
            )
            .cursor_pointer()
            .on_click(cx.listener(move |v, _, _, cx| v.set_search(&query, cx)))
            .test_support()
            .into_any_element()
        });
        let name = g.name.clone();
        let edit = crate::chrome::button("gallery-edit-tags", crate::qa::Kind::Button)
            .icon(IconName::Tag)
            .label("Edit tags…")
            .ghost()
            .small()
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(TagAsk(TagTarget::Galleries(vec![name.clone()])))));
        let note = crate::chrome::button("gallery-note", crate::qa::Kind::Button)
            .icon(IconName::StickyNote)
            .label("Edit note")
            .ghost()
            .small()
            .on_click(cx.listener(|v, _, window, cx| v.start_note(window, cx)));
        let written = g.note.as_deref().unwrap_or_default();
        let body = if let Some((input, _)) = &self.note_input {
            div()
                .flex()
                .flex_col()
                .gap_1()
                // Esc leaves the field as a blur does
                .on_key_down(cx.listener(|v, e: &gpui_kit::KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        v.finish_note(cx);
                    }
                }))
                .child(Textarea::new(input))
                .child(
                    div().flex().justify_end().child(
                        Button::new("gallery-note-done")
                            .label("Done")
                            .outline()
                            .small()
                            .on_click(cx.listener(|v, _, _, cx| v.finish_note(cx))),
                    ),
                )
                .into_any_element()
                .into()
        } else if written.trim().is_empty() {
            // no note: no empty lines under the tags
            None
        } else {
            let lines: Vec<&str> = written.lines().take(2).collect();
            div()
                .id("gallery-note-text")
                .text_size(rems(0.875))
                .text_color(muted)
                .line_clamp(2)
                .child({
                    let text = gpui_kit::SharedString::from(lines.join("\n"));
                    text.clone().test_text(text)
                })
                .into_any_element()
                .into()
        };
        Some(
            div()
                .id("gallery-header")
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap_1()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(border)
                .child(crate::showme::anchor(
                    "gallery-tags",
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .children(chips)
                        .child(edit)
                        .child(note),
                ))
                .children(body)
                .test_support()
                .into_any_element(),
        )
    }

    /// Starred's first row: the starred galleries as cards (cover, title, count and the star that unstars), scrolled
    /// sideways, then the Pictures heading over the grid. None elsewhere, with none starred, or while a search is
    /// typed (the search finds pictures).
    fn starred_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.source != Source::Starred || self.starred_galleries.is_empty() || !self.filter.query.is_empty() {
            return None;
        }
        let m = look::current(cx).metrics();
        let (width, thumb) = (m.card_width, (m.card_width * 0.69).round());
        let wanted = self
            .starred_galleries
            .iter()
            .filter_map(|g| g.cover.clone().map(|c| (g.name.clone(), c)))
            .collect();
        self.cover_thumbs.update(cx, |t, cx| t.want(wanted, width, window, cx));
        let cards: Vec<AnyElement> = (0..self.starred_galleries.len())
            .map(|j| self.starred_card(j, width, thumb, cx))
            .collect();
        let muted = cx.theme().muted_foreground;
        let heading = |title: &'static str, meta: String| {
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(chrome::section_title(title))
                .child(div().text_size(rems(0.875)).text_color(muted).child(meta))
        };
        let pictures =
            (!self.items.is_empty()).then(|| heading("Pictures", plural(self.shown.len(), "picture", "pictures")));
        Some(
            div()
                .id("starred-galleries")
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap_2()
                .pt_3()
                .child(
                    div()
                        .px(m.card_gap)
                        .child(heading("Galleries", plural(cards.len(), "gallery", "galleries"))),
                )
                .child(
                    div()
                        .id("starred-galleries-row")
                        .flex()
                        .gap(m.card_gap)
                        .px(m.card_gap)
                        .pb_2()
                        .overflow_x_scroll()
                        .children(cards),
                )
                .children(pictures.map(|p| div().px(m.card_gap).pt_2().child(p)))
                .test_support()
                .into_any_element(),
        )
    }

    /// Starred gallery `j`'s card: a click opens the gallery, its star takes the star off (it undoes).
    fn starred_card(&self, j: usize, width: f32, thumb: f32, cx: &mut Context<Self>) -> AnyElement {
        let g = &self.starred_galleries[j];
        // blur's hover reveal counts these apart from the grid's tiles
        let at = usize::MAX - j;
        let cover = match &g.cover {
            Some(file) => match self
                .cover_thumbs
                .update(cx, |t, _| self.reveal.painted(at, t, &g.name, file))
            {
                Tile::Ready(image) | Tile::Placeholder(image) => {
                    img(image).size_full().object_fit(ObjectFit::Cover).into_any_element()
                }
                Tile::Pending => div().into_any_element(),
                Tile::NoPreview => screens::centred("No preview"),
            },
            None => screens::centred("No pictures"),
        };
        let (name, unstar) = (g.name.clone(), g.name.clone());
        let theme = cx.theme();
        let card_id = ElementId::from(("starred-gallery", j));
        let star_id = ElementId::from(("starred-gallery-star", j));
        crate::qa::note(&card_id, crate::qa::Kind::Navigates, None);
        crate::qa::note(&star_id, crate::qa::Kind::Toggle, None);
        let star = star_chip(star_id, "starred-card", true).on_click(cx.listener(move |v, _, _, cx| {
            // the card under it would open the gallery
            cx.stop_propagation();
            v.starred_galleries.retain(|g| g.name != unstar);
            cx.emit(EditRequest(Edit::GalleryStars(vec![(unstar.clone(), false)])));
            cx.notify();
        }));
        div()
            .id(card_id)
            .role(Role::Button)
            .aria_label(g.title.clone())
            .group("starred-card")
            .w(px(width))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
            .cursor_pointer()
            .child(
                div()
                    .h(px(thumb))
                    .w_full()
                    .relative()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .group_hover("starred-card", |s| s.border_color(look::hover_ring(cx)))
                    .child(cover)
                    .child(star.test_support()),
            )
            .child(
                div()
                    .truncate()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(chrome::text(g.title.clone())),
            )
            .child(
                div()
                    .truncate()
                    .text_size(rems(0.875))
                    .text_color(theme.muted_foreground)
                    .child(plural(g.count, "picture", "pictures")),
            )
            .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                if v.reveal.hover(at, *over) {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(crate::galleries::Open(name.clone()))))
            .test_support()
            .into_any_element()
    }

    /// More's **Export gallery…**: the Export dialog for this gallery.
    pub fn export_gallery(&mut self, cx: &mut Context<Self>) {
        if let Source::Gallery(name) = &self.source {
            cx.emit(ExportRequest(vec![(name.clone(), self.title.clone())]));
        }
    }

    /// New pictures' own two: go through what came (primary, with its name), or call it all seen.
    fn new_pictures_buttons(&self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let label = actions::find("pictures.go_through").map_or("", |d| d.label);
        [
            chrome::action_button("new-go-through", "pictures.go_through")
                .label(label)
                .primary()
                .flex_shrink_0()
                .disabled(self.shown.is_empty())
                .on_click(cx.listener(|_, _, _, cx| cx.emit(GoThrough)))
                .into_any_element(),
            chrome::action_button("new-mark-seen", "pictures.mark_seen")
                .flex_shrink_0()
                .on_click(cx.listener(|v, _, _, cx| v.mark_seen(cx)))
                .into_any_element(),
        ]
    }

    /// The toolbar's right side: a star that didn't save, the search, Starred only, Slideshow (or the bulk bar) and
    /// the sort.
    fn toolbar_actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut actions: Vec<AnyElement> = Vec::new();
        if let Some(text) = self.star_problem.clone() {
            actions.push(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(text)
                    .into_any_element(),
            );
        }
        // with nothing to show there is nothing to filter, play or sort, so the toolbar doesn't offer it
        let nothing = self.items.is_empty();
        let bulk = self.selecting && !nothing;
        // a mix to play has no search; elsewhere the box stays while it holds text, so a search can be undone, and
        // while picking, as on Galleries
        if self.search_shown() {
            let search = crate::showme::anchor(
                "pictures-search",
                div()
                    .w(rems(14.))
                    // while picking it gives way further, to the bar's buttons: all the way with Larger text in the
                    // smallest window, where Select all, the bar and Done need the room (the search still applies)
                    .min_w(rems(if bulk { 0. } else { 8. }))
                    .when(bulk, gpui_kit::Styled::overflow_hidden)
                    .child(Input::new(&self.search).prefix(Icon::new(IconName::Search))),
            )
            .into_any_element();
            let controls = self.look_controls.as_ref().filter(|_| !bulk);
            let (search, looks) = crate::looks_view::beside(search, controls, cx);
            actions.push(search);
            actions.extend(looks);
        }
        if self.search_shown() {
            actions.push(
                chrome::action_toggle("filter-toggle", "grid.filter", self.ui.shown(&self.filter.query))
                    .flex_shrink_0()
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_filter(cx)))
                    .into_any_element(),
            );
        }
        if self.save_place().is_some() && !bulk {
            actions.push(
                filter_bar::save_button(self.ui.save_blocked(self.valid_search()))
                    .on_click(cx.listener(|v, _, window, cx| v.start_save(window, cx)))
                    .into_any_element(),
            );
        }
        if self.source == Source::NewPictures && !nothing && !bulk {
            actions.extend(self.new_pictures_buttons(cx));
        }
        if bulk {
            actions.push(self.bulk_bar(cx));
        } else if !nothing {
            actions.push(
                crate::chrome::button("slideshow", crate::qa::Kind::Button)
                    .icon(IconName::Play)
                    // review 2026-12-11 K2: Play, as everywhere else; outline, since it isn't a default commit
                    .label("Play")
                    .outline()
                    .disabled(self.shown.is_empty())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenViewer { index: 0, play: true })))
                    .into_any_element(),
            );
        }
        if !nothing {
            // on a gallery under another sort, it says how to arrange by hand
            let hint = matches!(self.source, Source::Gallery(_)) && !self.can_reorder();
            actions.push(
                crate::showme::anchor(
                    "sort-pictures",
                    div()
                        .id("picture-sort")
                        .w(rems(10.))
                        .flex_shrink_0()
                        .child(crate::chrome::select(
                            "pictures-sort",
                            "Sort pictures",
                            Select::new(&self.sort_select),
                        ))
                        .when(hint, |d| {
                            d.tooltip(|window, cx| Tooltip::new(ARRANGE_HINT).build(window, cx))
                        })
                        .test_support(),
                )
                .into_any_element(),
            );
        }
        if !nothing && !bulk {
            actions.push(self.view_button(cx));
        }
        if !bulk {
            let bar = customise::current(cx).bar(customise::Place::Pictures);
            for id in &bar {
                actions.push(
                    customise::bar_button(id, (*id == "pictures.starred_only").then(|| self.starred_only()))
                        .disabled(!self.available(id))
                        .into_any_element(),
                );
            }
            actions.extend(self.more_button(&bar, cx));
        }
        actions
    }

    /// More (the … button): what the owner's bar leaves out of `candidates`, each row greyed out while it can't run.
    /// Drawn only with something in it.
    fn more_button(&self, bar: &[&str], cx: &mut Context<Self>) -> Option<AnyElement> {
        // of the on/off pair only the half that applies
        let mut ids = customise::more(customise::Place::Pictures, bar);
        ids.retain(|id| {
            !(id.ends_with("blur_faces") || id.starts_with("gallery.") && id.ends_with("star")) || self.available(id)
        });
        if ids.is_empty() {
            return None;
        }
        let (view, focus) = (cx.entity().downgrade(), self.focus.clone());
        let more = Button::new("pictures-more")
            .icon(IconName::Ellipsis)
            .accessibility_label("More")
            .tooltip("More")
            .ghost()
            .compact()
            .flex_shrink_0()
            .dropdown_menu(move |menu, _, cx| {
                let Some(view) = view.upgrade() else { return menu };
                actions::menu(menu, &ids, &focus, |id| view.read(cx).available(id), cx)
            });
        Some(crate::showme::anchor("pictures-more", more).into_any_element())
    }
}

/// A tile's 2 px ring: the pick's ring, or the keyboard's cursor in its own colour so a cursor never looks picked
/// (a picked tile also has its badge). None: only the hover ring.
#[must_use]
pub fn tile_ring(picked: bool, here: bool, cx: &App) -> Option<gpui_kit::Hsla> {
    let theme = cx.theme();
    if here {
        Some(theme.foreground)
    } else {
        picked.then_some(theme.ring)
    }
}

impl Render for PicturesView {
    #[allow(clippy::too_many_lines)] // the grid's one layout, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(text) = self.box_text.take() {
            self.search.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        self.before_draw(window, cx);
        let actions = self.toolbar_actions(cx);
        // while picking, the count is the title, whole: a gallery's name squeezed beside the bar read as "Gall…"
        let toolbar = if self.selecting && !self.items.is_empty() {
            chrome::picking_toolbar(self.selected.len(), actions, cx)
        } else {
            chrome::toolbar(self.title.clone(), Some(self.meta().into()), actions, cx)
        };
        let error = chrome::search_error(&self.filter, cx);
        let naming = self.ui.naming.as_ref().map(|(input, _, _)| {
            let (save, cancel) = (cx.entity().downgrade(), cx.entity().downgrade());
            filter_bar::naming_row(
                input,
                move |window, cx| {
                    let _ = save.update(cx, |v, cx| v.confirm_save(window, cx));
                },
                move |_, cx| {
                    let _ = cancel.update(cx, |v, cx| {
                        v.ui.naming = None;
                        cx.notify();
                    });
                },
                cx,
            )
        });
        let searchable = self.source.scope().is_some();
        if searchable && self.ui.sites_due(&self.filter.query) {
            filter_bar::load_sites(|v: &mut Self| &mut v.ui, self.lib.clone(), cx);
        }
        let bar = (searchable && self.ui.shown(&self.filter.query)).then(|| {
            let view = cx.entity().downgrade();
            filter_bar::filter_bar(
                &self.filter.query,
                GridKind::Pictures,
                &self.ui.sites,
                self.source != Source::Starred,
                self.filter.error.is_some(),
                move |text, _, cx| {
                    let _ = view.update(cx, |v, cx| v.set_search(&text, cx));
                },
                cx,
            )
        });
        let body = if let Some(problem) = &self.problem {
            screens::message(problem.clone())
        } else if self.items.is_empty() && self.loading {
            screens::message("Loading pictures…")
        } else if let Some(empty) = self.empty(window, cx) {
            empty
        } else {
            self.grid_area(cx)
        };
        let any = !self.shown.is_empty();
        let header = self.header(cx);
        let starred_row = self.starred_row(window, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            // `PICTURES` and `GRID`, both on the focused element
            .key_context("Pictures Grid")
            .on_action(cx.listener(|v, _: &LeavePictureSelect, _, cx| v.leave_selecting(cx)))
            // only while the box is drawn: the keyboard must never land in a field that isn't on screen
            .when(self.search_shown(), |d| {
                d.on_action(cx.listener(|v, _: &SearchPictures, window, cx| v.focus_search(window, cx)))
            })
            .when(any, |d| {
                d.on_action(cx.listener(|v, _: &SelectAllPictures, window, cx| v.pick_all(window, cx)))
            })
            .when(self.cursor.is_some(), |d| {
                // Enter typed in a field (the search box, a name, a note) is the field's, though it reaches here too
                d.on_action(cx.listener(|v, _: &OpenPicture, window, cx| {
                    if v.focus.is_focused(window) {
                        v.open_cursor(cx);
                    }
                }))
            })
            .when(self.available("selection.star"), |d| {
                d.on_action(cx.listener(|v, _: &StarSelected, _, cx| v.star_selected(true, cx)))
                    .on_action(cx.listener(|v, _: &UnstarSelected, _, cx| v.star_selected(false, cx)))
                    .on_action(cx.listener(|v, _: &ToggleStarSelected, _, cx| v.toggle_star_selected(cx)))
                    .on_action(cx.listener(|v, _: &SetAsideSelected, _, cx| v.set_aside_selected(cx)))
            })
            .when(self.available("selection.open_source"), |d| {
                d.on_action(cx.listener(|v, _: &OpenSourceSelected, _, cx| v.open_source(cx)))
            })
            .when(self.available("pictures.go_gallery"), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::GoGallerySelected, _, cx| v.go_gallery(cx)))
            })
            .when(self.available("pictures.like_this"), |d| {
                d.on_action(cx.listener(|v, _: &LikeThisSelected, _, cx| v.like_this(cx)))
                    .on_action(cx.listener(|v, _: &SetCoverSelected, _, cx| v.set_cover_selected(cx)))
                    .on_action(cx.listener(|v, _: &CopySelected, _, cx| v.copy_selected(cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::UpscaleSelected, _, cx| v.upscale_selected(cx)))
            })
            .when(self.available("selection.tag"), |d| {
                d.on_action(cx.listener(|v, _: &TagSelected, _, cx| v.tag_selected(cx)))
                    .on_action(cx.listener(|v, a: &RateSelected, _, cx| v.rate_selected(a.stars, cx)))
            })
            .when(self.available("gallery.star"), |d| {
                d.on_action(cx.listener(|v, _: &StarGallery, _, cx| v.star_gallery(true, cx)))
            })
            .when(self.available("gallery.unstar"), |d| {
                d.on_action(cx.listener(|v, _: &UnstarGallery, _, cx| v.star_gallery(false, cx)))
            })
            .when(self.available("gallery.export"), |d| {
                d.on_action(cx.listener(|v, _: &ExportGallery, _, cx| v.export_gallery(cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::AutoCover, _, cx| {
                        v.automatic(crate::tidy::Automatic::Cover, cx);
                    }))
                    .on_action(cx.listener(|v, _: &crate::actions::ResetOrder, _, cx| {
                        v.automatic(crate::tidy::Automatic::Order, cx);
                    }))
            })
            .when(self.available("gallery.blur_faces"), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::BlurGalleryFaces, _, cx| v.face_blur(true, cx)))
            })
            .when(self.available("gallery.make_collages"), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::MakeCollages, _, cx| v.make_collages(cx)))
            })
            .when(self.available("gallery.unblur_faces"), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::UnblurGalleryFaces, _, cx| v.face_blur(false, cx)))
            })
            .when(self.available("gallery.edit_note"), |d| {
                d.on_action(cx.listener(|v, _: &EditNote, window, cx| v.start_note(window, cx)))
            })
            .when(self.available("pictures.compare"), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::ComparePicked, _, cx| v.compare_picked(cx)))
            })
            .when(self.available("pictures.go_through"), |d| {
                d.on_action(cx.listener(|_, _: &crate::actions::GoThrough, _, cx| cx.emit(GoThrough)))
            })
            .when(self.available("pictures.split"), |d| {
                d.on_action(cx.listener(|v, _: &SplitPictures, _, cx| v.split_selected(cx)))
            })
            .when(self.available("pictures.mark_seen"), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::MarkAllSeen, _, cx| v.mark_seen(cx)))
            })
            .child(toolbar)
            .children(self.collage.as_ref().map(|m| crate::collage_view::banner(m, cx)))
            .children(header)
            .children(error)
            .children(naming)
            .children(bar)
            .children(starred_row)
            .child(body)
            .child(pointer_watch(cx.entity().downgrade(), |v: &mut PicturesView| {
                &mut v.reveal
            }))
    }
}

/// The star on a tile: an on/off checkbox to a screen reader.
fn tile_star(at: usize, i: usize, starred: bool, cx: &mut Context<PicturesView>) -> AnyElement {
    star_chip(ElementId::from(("picture-star", at)), "tile", starred)
        .on_click(cx.listener(move |view, _, _, cx| {
            // the tile under it would open the viewer
            cx.stop_propagation();
            view.toggle_star(i, cx);
        }))
        .test_support()
        .into_any_element()
}

/// A star on a picture or a gallery's cover, in its top corner: filled when starred, else shown only under the
/// pointer over `group` (the tile or card). The caller adds the click, which must stop there.
#[must_use]
pub fn star_chip(id: ElementId, group: &'static str, starred: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    // the star is white on a dark chip in both themes: it sits on a picture, not on the theme
    div()
        .id(id)
        .absolute()
        .top_1p5()
        .right_1p5()
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(look::STAR_CHIP)
        .text_color(look::STAR_ON_CHIP)
        .cursor_pointer()
        .child(Icon::new(if starred { IconName::StarFill } else { IconName::Star }).size(px(14.)))
        // on a 50k grid a star on every tile is noise: an unstarred one shows only under the pointer, as a style,
        // so it costs no state; it keeps its hitbox, so it is clickable whenever it shows
        .when(!starred, |d| d.opacity(0.).group_hover(group, |s| s.opacity(1.)))
        // a screen reader hears it as the on/off star it is
        .role(Role::CheckBox)
        .aria_label("Starred")
        .aria_toggled(if starred {
            gpui_kit::accesskit::Toggled::True
        } else {
            gpui_kit::accesskit::Toggled::False
        })
}

#[cfg(test)]
mod tests {
    use super::{FlowKey, Layout, pack_accepted};

    fn key(list: u64) -> FlowKey {
        FlowKey {
            list,
            width: 800.,
            tile: 200.,
            gap: 4.,
            layout: Layout::Justified,
        }
    }

    /// A packing for an older list never lands: the rows would index past what is shown now.
    #[test]
    fn stale_pack_refused() {
        assert!(pack_accepted(Some(key(3)), key(3), 3));
        assert!(!pack_accepted(Some(key(3)), key(3), 4), "the list changed");
        assert!(!pack_accepted(None, key(3), 3), "nothing asked for");
        assert!(!pack_accepted(Some(key(4)), key(3), 4), "a newer one was asked for");
    }
}
