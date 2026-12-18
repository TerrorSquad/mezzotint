//! The galleries grid: every gallery as a card, with its sorts and search, and picking galleries to act on (play,
//! set aside, open the source page) by click, range, drag box or right-click.

use crate::actions::{
    self, AddToCollection, ColourLabelSelected, ExportSelected, GALLERY_MENU, HideSelected, LeaveSelect,
    MarkSafeSelected, MergeGalleries, OpenSourceSelected, PlaySelected, RateSelected, RemoveFromCollection,
    RenameGallery, RepairGallery, SelectAllGalleries, SetAsideSelected, StarSelected, StartSelect, TagSelected,
    ToggleStarSelected, UnhideSelected, UnmarkSafeSelected, UnstarSelected,
};
use crate::chrome;
use crate::collections_view::{CollectionsAsk, Shown};
use crate::customise;
use crate::export_view::ExportRequest;
use crate::filter_bar::{self, FilterUi, GridKind, SaveSearch};
use crate::listing::{
    GallerySort, SearchState, columns, downloaded_on, meta_line, plural, run_search, sort_galleries, web_page,
};
use crate::look::{self, Look};
use crate::pictures::PlaySource;
use crate::privacy::{Reveal, pointer_watch};
use crate::regroup_dialogs::{IN_USE, Regroup, RegroupAsk};
use crate::schedule::{OVERSCAN_ROWS, grid_wanted};
use crate::screens;
use crate::selection::{self, Boxing, GridGeom, Mods, Selection};
use crate::smart_view::SmartShown;
use crate::tag_editor::{TagAsk, TagTarget, chip, tag_query};
use crate::thumbs::{Thumbs, Tile};
use crate::undo::EditRequest;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::component::{Disableable as _, IndexPath};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, ClickEvent, Context, ElementId, Entity, EventEmitter, FocusHandle,
    FontWeight, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit,
    ParentElement as _, Pixels, Point, Render, Role, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Subscription, UniformListScrollHandle, WeakEntity, Window, div, img, px, rems, uniform_list,
};
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::edits::Edit;
use mezzotint_core::gallery::GallerySummary;
use mezzotint_core::labels::{Colour, Rated};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::query::{Field, Query, Term};
use mezzotint_core::shown::Marks;
use mezzotint_core::smart::Place;
use mezzotint_core::smart::SmartFolder;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

type SortSelect = SelectState<Vec<&'static str>>;

/// A card was clicked: open this gallery (its folder name).
pub struct Open(pub String);

/// Continue where I was on the picked gallery: its viewer at its place.
pub struct ContinueAsk(pub String);

/// "Play all" or a selection's "Play N": play this mix.
pub struct Play(pub PlaySource);

/// The empty library's "Go to Downloads".
pub struct ShowDownloads;

/// The empty library's "Encrypt this library…": the app opens Settings' Encrypt dialog.
pub struct EncryptLibrary;

/// **Add sample pictures** ended: what the import made (the app records its undo and says so), or why not.
pub struct SamplesAdded(pub Result<mezzotint_core::import::ImportReport, String>);

/// What the toast says when the sample pictures are in.
#[must_use]
pub fn samples_text(r: &mezzotint_core::import::ImportReport) -> String {
    let mut text = match r.made.len() {
        0 => "The sample pictures are already in your library.".to_string(),
        1 => "Added 1 gallery of sample pictures.".to_string(),
        n => format!("Added {n} galleries of sample pictures."),
    };
    if let Some(e) = &r.error {
        text = format!("{text} It stopped early: {e}.");
    }
    text
}

/// What an empty plain library's Galleries says besides what the screen is for.
pub const NOT_ENCRYPTED: &str =
    "This library isn't encrypted; you can encrypt it now, while there is little to convert.";

/// **Colour label…** over these galleries (folder names): the app opens the picker.
pub struct ColourAsk(pub Vec<String>);
/// Repair the picked gallery (its folder name): the app asks the engine off the UI thread and says how it went.
pub struct RepairAsk(pub String);

/// **Show pictures** beside a search: every picture across the library that it matches (its canonical text).
pub struct ShowPictures(pub String);

pub struct GalleriesView {
    pub sort: GallerySort,
    /// The search box's text and query.
    pub filter: SearchState,
    /// The filter bar and Save beside the search.
    pub ui: FilterUi,
    /// The galleries the query matches, by folder name; none while the query is empty (every gallery shows).
    pub matched: Option<HashSet<String>>,
    /// Indexes into `list`: the galleries on screen, in order.
    pub shown: Vec<usize>,
    pub list: Vec<GallerySummary>,
    /// Each labelled gallery's (rating, colour label) by folder name, read with the list.
    pub labels: Arc<HashMap<String, (u8, Option<Colour>)>>,
    /// Each marked gallery's marks by folder name, read with the list: the star and, on a hidden card while revealed,
    /// the eye-off mark, and which of Star, Unstar, Hide, Unhide, Mark as safe and Unmark as safe can act.
    pub marks: Arc<HashMap<String, Marks>>,
    /// A sync or listing is running on a background thread.
    pub loading: bool,
    /// A refresh asked for while one runs (`Some(sync)`), run after it.
    again: Option<bool>,
    pub problem: Option<String>,
    pub search: Entity<InputState>,
    pub thumbs: Entity<Thumbs>,
    /// Thumbnail blur: a cover shows its placeholder until hovered.
    pub reveal: Reveal,
    /// Picking galleries: a card click picks instead of opening, and the bulk bar shows.
    pub selecting: bool,
    /// The picked galleries' folder names, in the order picked: that is the order they play in.
    pub selected: Selection<String>,
    /// A drag box from the grid's background, while the button is down.
    boxing: Option<Boxing<String>>,
    /// The open library's download engine (the app keeps it current): galleries it writes to can't be set aside.
    pub downloads: Option<Arc<Downloads>>,
    /// Has the keyboard while selecting, so Esc leaves it.
    pub focus: FocusHandle,
    sort_select: Entity<SortSelect>,
    scroll: UniformListScrollHandle,
    /// Cards per row at the list's last measured width.
    pub cols: usize,
    /// A row's height and the gap, as last drawn: the drag box's geometry.
    row_h: f32,
    gap: f32,
    /// By look, the colour and the drop target beside the search (the app makes them).
    pub look_controls: Option<Entity<crate::looks_view::LookControls>>,
    /// Each gallery's place, for Continue where I was (the app's writer, which the app sets).
    pub places: Option<Arc<mezzotint_core::places::PlaceWriter>>,
    /// On a collection's screen: its id, name and galleries, a fixed filter under the search (the app sets it).
    pub collection: Shown,
    /// On a smart folder's screen: the folder and the galleries it holds, refilled with every listing (the app sets
    /// the folder).
    pub smart: Option<SmartShown>,
    /// **Add sample pictures** while it runs: its stop, set when the view goes (a lock or close lets it go), as an
    /// import's is.
    adding: Option<Arc<mezzotint_core::verify::Progress>>,
    /// Rotate covers: the covers shown in turn, memory only.
    pub covers: crate::moving::Covers,
    /// Rotate covers' clock, while it is on.
    rotating: Option<gpui_kit::Task<()>>,
    /// A crossfade's frames, while one runs.
    fading: Option<gpui_kit::Task<()>>,
    /// The shown galleries (indexes into `shown`) on screen at the last frame, top first.
    on_screen: Range<usize>,
    lib: Arc<OpenLibrary>,
    _subscriptions: Vec<Subscription>,
}

impl Drop for GalleriesView {
    /// A lock or close lets the grid go: sample pictures still coming stop (the fetch with the engine, the import
    /// between files), and what they made never reaches a toast or the undo list of a library let go.
    fn drop(&mut self) {
        if let Some(p) = &self.adding {
            p.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl EventEmitter<Open> for GalleriesView {}
impl EventEmitter<ContinueAsk> for GalleriesView {}
impl EventEmitter<Play> for GalleriesView {}
impl EventEmitter<ShowDownloads> for GalleriesView {}
impl EventEmitter<EncryptLibrary> for GalleriesView {}
impl EventEmitter<SamplesAdded> for GalleriesView {}
impl EventEmitter<ShowPictures> for GalleriesView {}
impl EventEmitter<EditRequest> for GalleriesView {}
impl EventEmitter<SaveSearch> for GalleriesView {}
impl EventEmitter<ExportRequest> for GalleriesView {}
impl EventEmitter<TagAsk> for GalleriesView {}
impl EventEmitter<RegroupAsk> for GalleriesView {}
impl EventEmitter<CollectionsAsk> for GalleriesView {}
impl EventEmitter<ColourAsk> for GalleriesView {}
impl EventEmitter<RepairAsk> for GalleriesView {}
impl EventEmitter<crate::faces_view::FaceBlurAsk> for GalleriesView {}
impl EventEmitter<crate::collage_view::CollageAsk> for GalleriesView {}

impl GalleriesView {
    /// The grid for a library whose first sync has finished: it lists the galleries at once.
    pub fn new(lib: Arc<OpenLibrary>, blur: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search galleries"));
        let labels = GallerySort::ALL.map(GallerySort::label).to_vec();
        let sort_select = cx.new(|cx| SelectState::new(labels, Some(IndexPath::new(0)), window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this: &mut Self, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    this.search_changed(&text, cx);
                }
            }),
            cx.subscribe_in(
                &sort_select,
                window,
                |this: &mut Self, _, event: &SelectEvent<Vec<&'static str>>, _, cx| {
                    let SelectEvent::Confirm(Some(label)) = event else {
                        return;
                    };
                    if let Some(sort) = GallerySort::from_label(label) {
                        this.sort = sort;
                        this.refilter(cx);
                    }
                },
            ),
            // thumbnail size and density change the card size: rows and columns follow; Rotate covers starts or stops
            cx.observe_global::<Look>(|this, cx| {
                this.sync_rotation(cx);
                cx.notify();
            }),
            // coming back to the window picks up what changed meanwhile
            cx.observe_window_activation(window, |this, window, cx| {
                this.reveal.set_active(window.is_window_active());
                if window.is_window_active() {
                    this.refresh(true, cx);
                }
                cx.notify();
            }),
        ];
        let mut view = GalleriesView {
            sort: GallerySort::Newest,
            filter: SearchState::default(),
            ui: FilterUi::default(),
            matched: None,
            shown: Vec::new(),
            list: Vec::new(),
            labels: Arc::default(),
            marks: Arc::default(),
            loading: false,
            again: None,
            problem: None,
            search,
            thumbs: cx.new(|cx| Thumbs::new(lib.clone()).knobs(cx)),
            reveal: Reveal::new(blur, window.is_window_active()),
            selecting: false,
            selected: Selection::new(),
            boxing: None,
            downloads: None,
            focus: cx.focus_handle(),
            sort_select,
            scroll: UniformListScrollHandle::new(),
            cols: 1,
            row_h: 0.,
            look_controls: None,
            places: None,
            collection: None,
            smart: None,
            gap: 0.,
            adding: None,
            covers: crate::moving::Covers::default(),
            rotating: None,
            fading: None,
            on_screen: 0..0,
            lib,
            _subscriptions: subscriptions,
        };
        view.refresh(false, cx);
        view.sync_rotation(cx);
        view
    }

    /// Its search or its smart folder asks for `unseen`, so what shows changes when what was seen is written.
    #[must_use]
    pub fn asks_unseen(&self) -> bool {
        let unseen = |q: &Query| q.clauses.iter().any(|c| c.term == Term::Unseen);
        unseen(&self.filter.query)
            || self
                .smart
                .as_ref()
                .and_then(|s| mezzotint_core::query::parse(&s.folder.query).ok())
                .is_some_and(|q| unseen(&q))
    }

    /// Lists the galleries again on a background thread, after a sync when `sync` is set. `sync` holds the index
    /// for its whole scan, so nothing else reads through the handle until it ends; a refresh asked for meanwhile is
    /// dropped, the running one already picks up the files as they are.
    pub fn refresh(&mut self, sync: bool, cx: &mut Context<Self>) {
        if self.loading {
            // asked again mid-load (an edit landed): list once more after this one, so the change shows
            self.again = Some(self.again.unwrap_or(false) || sync);
            return;
        }
        self.loading = true;
        self.ui.sites_stale();
        let lib = self.lib.clone();
        // the matches are read with the list, so the two agree
        let search = (!self.filter.query.is_empty()).then(|| (self.filter.bump(), self.filter.query.clone()));
        // a smart folder fills again with every listing: an edit, a download arriving
        let smart = self.smart.as_ref().map(|s| s.folder.clone());
        // a listing begun before the view changed (a reveal dropped, safe mode on) is never drawn
        let sight = lib.sight_generation();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    if sync {
                        lib.sync()?;
                    }
                    let list = lib.galleries()?;
                    // a labels file that won't open shows no labels; the grid still lists
                    let labels = lib.gallery_labels().unwrap_or_default();
                    let marks = lib.gallery_marks().unwrap_or_default();
                    let matched = match search {
                        Some((generation, q)) => {
                            Some((generation, lib.galleries_matching(&q, &jiff::ZonedDateTime::now())?))
                        }
                        None => None,
                    };
                    let held = match smart {
                        Some(f) => Some((lib.smart_galleries(&f, &jiff::ZonedDateTime::now())?, f)),
                        None => None,
                    };
                    Ok::<_, mezzotint_core::paths::LibraryError>((list, labels, marks, matched, held))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.loading = false;
                if view.lib.sight_generation() != sight {
                    view.refresh(sync, cx);
                    return;
                }
                match got {
                    Ok((list, labels, marks, matched, held)) => {
                        view.list = list;
                        view.labels = Arc::new(labels);
                        view.marks = Arc::new(marks);
                        if let (Some((held, f)), Some(s)) = (held, view.smart.as_mut())
                            && s.folder == f
                        {
                            s.galleries = Some(held);
                        }
                        if let Some((generation, m)) = matched
                            && view.filter.current(generation)
                        {
                            view.matched = Some(m);
                        }
                        view.problem = None;
                    }
                    Err(e) => view.problem = Some(screens::problem_text(&e)),
                }
                view.refilter(cx);
                if let Some(sync) = view.again.take() {
                    view.refresh(sync, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The box's text changed: parsed at once (the error line follows), asked of the index after a pause.
    fn search_changed(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(generation) = self.filter.edit(text) {
            self.run_query(generation, true, cx);
        }
        cx.notify();
    }

    /// Asks the index which galleries the query matches; an empty query shows every gallery at once, with no SQL.
    fn run_query(&mut self, generation: u64, pause: bool, cx: &mut Context<Self>) {
        if self.filter.query.is_empty() {
            self.matched = None;
            self.refilter(cx);
            return;
        }
        let (lib, q): (_, Query) = (self.lib.clone(), self.filter.query.clone());
        run_search(
            cx,
            generation,
            pause,
            |v: &mut Self| &mut v.filter,
            move |now| lib.galleries_matching(&q, now),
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

    /// The collection on screen (or none, on Galleries): the grid shows only its galleries, and the picks go.
    pub fn set_collection(&mut self, collection: Shown, cx: &mut Context<Self>) {
        if self.collection != collection {
            if self.collection.as_ref().map(|c| &c.0) != collection.as_ref().map(|c| &c.0) {
                self.set_selecting(false, cx);
            }
            self.collection = collection;
            self.refilter(cx);
        }
    }

    /// The smart folder on screen (or none): its galleries are read again with the list, and the picks go when it's
    /// another folder. Its rules changed: it fills again.
    pub fn set_smart(&mut self, folder: Option<SmartFolder>, cx: &mut Context<Self>) {
        if self.smart.as_ref().map(|s| &s.folder) == folder.as_ref() {
            return;
        }
        if self.smart.as_ref().map(|s| &s.folder.id) != folder.as_ref().map(|f| &f.id) {
            self.set_selecting(false, cx);
        }
        self.smart = folder.map(|f| SmartShown {
            why: crate::smart_view::why_empty(&f),
            folder: f,
            galleries: None,
        });
        self.refilter(cx);
        if self.smart.is_some() {
            self.refresh(false, cx);
        }
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let (list, matched, only, smart) = (&self.list, &self.matched, &self.collection, &self.smart);
        self.shown = sort_galleries(list, self.sort)
            .into_iter()
            .filter(|&i| matched.as_ref().is_none_or(|m| m.contains(&list[i].name)))
            .filter(|&i| only.as_ref().is_none_or(|(_, _, c)| c.contains(&list[i].name)))
            // a folder not read yet holds nothing, never every gallery
            .filter(|&i| {
                smart
                    .as_ref()
                    .is_none_or(|s| s.galleries.as_ref().is_some_and(|g| g.contains(&list[i].name)))
            })
            .collect();
        // bulk actions act on what is shown
        if !self.selected.is_empty() {
            let shown: HashSet<&str> = self.shown.iter().map(|&i| self.list[i].name.as_str()).collect();
            self.selected.retain(|n| shown.contains(n.as_str()));
        }
        cx.notify();
    }

    /// Puts the cursor in the search (`galleries.search`).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Starts picking galleries (`galleries.select`).
    pub fn start_selecting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_selecting(true, cx);
        // Esc leaves selecting, so the keyboard comes here
        self.focus.focus(window, cx);
    }

    /// **Add sample pictures**: the pinned zip fetched on the engine's lanes, checked, and imported (Copy) off the UI
    /// thread (`demo::add_samples`); the app records its undo as an import's and says how it went.
    pub fn add_samples(&mut self, cx: &mut Context<Self>) {
        let Some(dl) = self.downloads.clone() else { return };
        if self.adding.is_some() || !mezzotint_core::demo::Source::current().open() {
            return;
        }
        let progress = Arc::new(mezzotint_core::verify::Progress::default());
        self.adding = Some(progress.clone());
        let lib = self.lib.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    mezzotint_core::demo::add_samples(&dl, &lib, &progress).map_err(|e| e.to_string())
                })
                .await;
            // the view gone means the library was let go (a lock or close): nothing lands
            let _ = this.update(cx, |v, cx| {
                v.adding = None;
                cx.emit(SamplesAdded(got));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Empties the search, showing every gallery again.
    pub fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_search("", window, cx);
    }

    /// Puts `text` in the box and searches at once, with no pause (nobody is typing).
    pub fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |s, cx| s.set_value(text.to_string(), window, cx));
        if let Some(generation) = self.filter.edit(text) {
            self.run_query(generation, false, cx);
        }
        cx.notify();
    }

    /// The Filter toggle (`grid.filter`): opens the bar, or closes it (it stays while the search holds a condition).
    pub fn toggle_filter(&mut self, cx: &mut Context<Self>) {
        self.ui.open = !self.ui.shown(&self.filter.query);
        cx.notify();
    }

    /// Picks the row `label` of the chip for `field` (`"on"` / `"off"` for Starred only), as a click on it does:
    /// the new text goes in the box. Nothing while the box doesn't parse (the chips are greyed out then).
    pub fn pick_filter(&mut self, field: Field, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter.error.is_some() {
            return;
        }
        let q = &self.filter.query;
        if let Some(text) = filter_bar::pick_text(q, field, GridKind::Galleries, &self.ui.sites, label) {
            self.set_search(&text, window, cx);
        }
    }

    /// Save: opens the name field, the search's text in it.
    pub fn start_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ui.save_blocked(self.can_show_pictures()).is_some() {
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
        let name = if name.is_empty() { query.clone() } else { name };
        cx.emit(SaveSearch {
            name,
            query,
            place: Place::Galleries,
        });
        cx.notify();
    }

    /// Whether **Show pictures** is offered: the box holds a search that parses.
    #[must_use]
    pub fn can_show_pictures(&self) -> bool {
        !self.filter.query.is_empty() && self.filter.error.is_none()
    }

    /// Opens every picture the search matches, across the library (`galleries.show_pictures`).
    pub fn show_pictures(&mut self, cx: &mut Context<Self>) {
        if self.can_show_pictures() {
            cx.emit(ShowPictures(self.filter.query.to_string()));
        }
    }

    /// Selecting on or off; off drops the selection.
    pub fn set_selecting(&mut self, on: bool, cx: &mut Context<Self>) {
        self.selecting = on;
        if !on {
            self.selected.clear();
            self.boxing = None;
        }
        cx.notify();
    }

    /// A click on shown gallery `i` with these modifiers (a plain click while selecting toggles).
    pub fn click(&mut self, i: usize, mods: Mods, window: &mut Window, cx: &mut Context<Self>) {
        let (list, shown) = (&self.list, &self.shown);
        self.selected
            .click(i, mods, shown.len(), |i| list[shown[i]].name.clone());
        self.start_selecting(window, cx);
    }

    /// Picks shown gallery `i`, or unpicks it if it is picked.
    pub fn pick(&mut self, i: usize, cx: &mut Context<Self>) {
        let (list, shown) = (&self.list, &self.shown);
        let toggle = Mods {
            shift: false,
            toggle: true,
        };
        self.selected
            .click(i, toggle, shown.len(), |i| list[shown[i]].name.clone());
        cx.notify();
    }

    /// "All": with every shown gallery picked, unpicks everything; otherwise the selection becomes exactly the shown
    /// galleries, in shown order.
    pub fn pick_all(&mut self, cx: &mut Context<Self>) {
        let (list, shown) = (&self.list, &self.shown);
        self.selected.all(shown.len(), |i| list[shown[i]].name.clone());
        cx.notify();
    }

    /// A right-press on shown gallery `i`: the menu acts on the picks, so an unpicked one becomes the only pick.
    fn right_press(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.shown.get(i).map(|&at| self.list[at].name.clone()) else {
            return;
        };
        if !self.selected.contains(&name) {
            self.selected.only(name, i);
        }
        self.start_selecting(window, cx);
    }

    /// The one picked gallery's web page: its first source, when that is an http(s) address.
    #[must_use]
    pub fn source_page(&self) -> Option<String> {
        if self.selected.len() != 1 {
            return None;
        }
        let name = self.selected.keys().next()?;
        let g = self.list.iter().find(|g| &g.name == name)?;
        web_page(g.sources.first()?)
    }

    /// Why Repair can't act on the one picked gallery now (the menu says so under its greyed row); `None` when it
    /// can, or when not exactly one gallery is picked. From memory only: it is asked as the menu draws.
    #[must_use]
    pub fn repair_blocked(&self) -> Option<&'static str> {
        if self.selected.len() != 1 {
            return None;
        }
        let name = self.selected.keys().next()?;
        let g = self.list.iter().find(|g| &g.name == name)?;
        if g.sources.is_empty() {
            Some(mezzotint_core::download::queue::REPAIR_NO_SOURCE)
        } else if self.downloads.as_ref().is_some_and(|d| d.repair_busy(name)) {
            Some(mezzotint_core::download::queue::REPAIR_IN_USE)
        } else {
            None
        }
    }

    /// Why the registry action `id` can't act on the picks now, said under its greyed menu row: Repair's reasons, and
    /// Rename and Merge into… over a gallery a download is writing to (the edit would leave it out).
    #[must_use]
    pub fn blocked(&self, id: &str) -> Option<&'static str> {
        match id {
            "gallery.repair" => self.repair_blocked(),
            "galleries.rename" => (self.selected.len() == 1 && self.picks_in_use()).then_some(IN_USE),
            "galleries.merge" => (self.can_merge() && self.picks_in_use()).then_some(IN_USE),
            _ => None,
        }
    }

    /// A download is writing to one of the picks.
    fn picks_in_use(&self) -> bool {
        let Some(dl) = &self.downloads else { return false };
        let busy = dl.galleries_in_use();
        self.selected.keys().any(|n| busy.contains(n))
    }

    /// Somewhere to merge the picks into.
    fn can_merge(&self) -> bool {
        !self.selected.is_empty() && self.list.len() > self.selected.len()
    }

    /// Asks the app to repair the one picked gallery.
    pub fn repair_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("gallery.repair")
            && let Some(name) = self.selected.keys().next()
        {
            cx.emit(RepairAsk(name.clone()));
        }
    }

    /// Whether the registry action `id` can act on the picks now (its handler is drawn, its menu row enabled).
    #[must_use]
    pub fn available(&self, id: &str) -> bool {
        match id {
            "galleries.play_selected"
            | "galleries.export"
            | "selection.tag"
            | "collections.add"
            | "selection.colour_label"
            | "selection.rate"
            | "selection.hide"
            | "selection.mark_safe"
            | "selection.toggle_star"
            // a gallery a download is writing to doesn't grey Move to Trash: `apply_edit` leaves it out and the
            // toast says how many stayed, so the rest of a big pick still goes
            | "selection.set_aside" => !self.selected.is_empty(),
            // the app's own screens and dialogs, listed in More: always there to open
            "galleries.import"
            | "library.surprise"
            | "rules.open"
            | "app.plugins"
            | "library.import_from"
            | "library.export_to"
            | "library.switch" => true,
            // one pick that has a place
            "gallery.continue" => self.continue_pick().is_some(),
            "galleries.rename" => self.selected.len() == 1 && !self.picks_in_use(),
            "gallery.make_collages" => self.selected.len() == 1,
            // one gallery: its faces blurred, or not yet
            "gallery.blur_faces" | "gallery.unblur_faces" => {
                self.selected.len() == 1
                    && self
                        .selected
                        .keys()
                        .all(|g| self.lib.face_blur_on(g) == (id == "gallery.unblur_faces"))
            }
            "galleries.merge" => self.can_merge() && !self.picks_in_use(),
            "collections.remove" => self.collection.is_some() && !self.selected.is_empty(),
            "selection.open_source" => self.source_page().is_some(),
            // of the pair, the half that changes a pick (both when the picks are mixed)
            "selection.star" => !self.selected.is_empty() && !self.picked_all(|m| m.star),
            "selection.unstar" => self.picked_marked(|m| m.star),
            // only a revealed gallery can be picked to unhide
            "selection.unhide" => self.lib.shown().reveal && self.picked_marked(|m| m.hide),
            "selection.unmark_safe" => self.picked_marked(|m| m.safe),
            "galleries.play_all" | "galleries.select" => !self.list.is_empty(),
            "galleries.show_pictures" => self.can_show_pictures(),
            "gallery.repair" => self.selected.len() == 1 && self.downloads.is_some() && self.repair_blocked().is_none(),
            _ => false,
        }
    }

    /// The one picked gallery, when it has a place to continue from.
    fn continue_pick(&self) -> Option<&String> {
        let places = self.places.as_ref()?;
        let mut picks = self.selected.keys();
        let only = picks.next().filter(|_| picks.next().is_none())?;
        places.get(only).is_some().then_some(only)
    }

    /// Continue where I was: the app opens the picked gallery's viewer at its place.
    fn continue_picked(&mut self, cx: &mut Context<Self>) {
        if let Some(name) = self.continue_pick().cloned() {
            cx.emit(ContinueAsk(name));
            self.set_selecting(false, cx);
        }
    }

    /// Every picked gallery has the mark `has` looks for.
    fn picked_all(&self, has: impl Fn(&Marks) -> bool) -> bool {
        self.selected.keys().all(|n| self.marks.get(n).is_some_and(&has))
    }

    /// **Star** (`on`) or **Unstar** the picked galleries, one edit for them all (it undoes); `S` (`on` None) stars
    /// them, or unstars them when every one is starred. The cards show it at once.
    pub fn star_selected(&mut self, on: Option<bool>, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        let on = on.unwrap_or_else(|| !self.picked_all(|m| m.star));
        let names: Vec<(String, bool)> = self.selected.keys().map(|n| (n.clone(), on)).collect();
        self.show_stars(&names, cx);
        cx.emit(EditRequest(Edit::GalleryStars(names)));
    }

    /// The star on shown gallery `i`'s card, clicked: it turns over, one edit (it undoes).
    pub fn toggle_star(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(name) = self.shown.get(i).map(|&at| self.list[at].name.clone()) else {
            return;
        };
        let on = !self.marks.get(&name).is_some_and(|m| m.star);
        let names = vec![(name, on)];
        self.show_stars(&names, cx);
        cx.emit(EditRequest(Edit::GalleryStars(names)));
    }

    /// The stars as asked, before the edit lands: the listing after it reads them from the file again.
    fn show_stars(&mut self, names: &[(String, bool)], cx: &mut Context<Self>) {
        let marks = Arc::make_mut(&mut self.marks);
        for (name, on) in names {
            marks.entry(name.clone()).or_default().star = *on;
        }
        cx.notify();
    }

    /// Some picked gallery has the mark `has` looks for.
    fn picked_marked(&self, has: impl Fn(&Marks) -> bool) -> bool {
        self.selected.keys().any(|n| self.marks.get(n).is_some_and(&has))
    }

    /// **Hide** (`on`) or **Unhide** the picked galleries, one edit for them all (it undoes).
    /// Hidden galleries leave the grid, so the picks go and selecting ends, as Set aside does: a right-click's Hide
    /// left "0 selected" and Done on a grid that never chose Select.
    pub fn hide_selected(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.available(if on { "selection.hide" } else { "selection.unhide" }) {
            let names = self.selected.keys().map(|n| (n.clone(), on)).collect();
            cx.emit(EditRequest(Edit::Hide(names)));
            if on {
                self.set_selecting(false, cx);
            }
        }
    }

    /// **Blur faces in this gallery** (`on`) or **Stop blurring faces**, for the one picked gallery: the app does it.
    pub fn face_blur(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(gallery) = self.selected.keys().next().filter(|_| self.selected.len() == 1) {
            cx.emit(crate::faces_view::FaceBlurAsk {
                gallery: gallery.clone(),
                on,
            });
        }
    }

    /// **Make collages…** of the one picked gallery: the app opens the dialog.
    pub fn make_collages(&mut self, cx: &mut Context<Self>) {
        if let Some(gallery) = self.selected.keys().next().filter(|_| self.selected.len() == 1) {
            let title = self
                .list
                .iter()
                .find(|s| &s.name == gallery)
                .map_or_else(|| gallery.clone(), |s| s.title.clone());
            cx.emit(crate::collage_view::CollageAsk::new(gallery.clone(), title));
        }
    }

    /// **Mark as safe** (`on`) or **Unmark as safe** the picked galleries, one edit (it undoes).
    pub fn safe_selected(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.available(if on {
            "selection.mark_safe"
        } else {
            "selection.unmark_safe"
        }) {
            let names = self.selected.keys().map(|n| (n.clone(), on)).collect();
            cx.emit(EditRequest(Edit::Safe(names)));
        }
    }

    /// Plays the picked galleries, in the order picked.
    pub fn play_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("galleries.play_selected") {
            let picked = self.selected.keys().cloned().collect();
            self.play(PlaySource::Galleries(picked), cx);
        }
    }

    /// Asks the app to set the picked galleries aside (refused while a download writes to one of them).
    pub fn set_aside_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("selection.set_aside") {
            let names = self.selected.keys().cloned().collect();
            cx.emit(EditRequest(Edit::TrashGalleries(names)));
            self.set_selecting(false, cx);
        }
    }

    /// Asks the app for the export dialog for the picked galleries, in the order picked. The picks stay, as Tag…'s
    /// do: a cancelled Export leaves them as they were.
    pub fn export_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("galleries.export") {
            let picked = self
                .selected
                .keys()
                .map(|n| {
                    let title = self.list.iter().find(|g| &g.name == n).map_or(n, |g| &g.title);
                    (n.clone(), title.clone())
                })
                .collect();
            cx.emit(ExportRequest(picked));
        }
    }

    /// Rates the picked galleries (`selection.rate_<n>`), one edit for them all.
    pub fn rate_selected(&mut self, stars: u8, cx: &mut Context<Self>) {
        if self.available("selection.rate") {
            let items = self
                .selected
                .keys()
                .map(|n| (Rated::Gallery(n.clone()), stars))
                .collect();
            cx.emit(EditRequest(Edit::Ratings(items)));
        }
    }

    /// **Colour label…**: the picker over the picked galleries.
    pub fn colour_label_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("selection.colour_label") {
            cx.emit(ColourAsk(self.selected.keys().cloned().collect()));
        }
    }

    /// Opens the tag editor over the picked galleries.
    pub fn tag_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("selection.tag") {
            let names = self.selected.keys().cloned().collect();
            cx.emit(TagAsk(TagTarget::Galleries(names)));
        }
    }

    /// **Rename**: the one picked gallery's title in a dialog.
    pub fn rename_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("galleries.rename")
            && let Some(name) = self.selected.keys().next()
            && let Some(g) = self.list.iter().find(|g| &g.name == name)
        {
            cx.emit(RegroupAsk(Regroup::Rename {
                gallery: g.name.clone(),
                title: g.title.clone(),
            }));
        }
    }

    /// **Merge into…**: the picked galleries, to merge into one picked in a dialog.
    pub fn merge_selected(&mut self, cx: &mut Context<Self>) {
        if self.available("galleries.merge") {
            let from = self.selected.keys().cloned().collect();
            cx.emit(RegroupAsk(Regroup::Merge { from }));
        }
    }

    /// **Add to collection…**: the picker over the picked galleries.
    pub fn add_to_collection(&mut self, cx: &mut Context<Self>) {
        if self.available("collections.add") {
            cx.emit(CollectionsAsk::Add(self.selected.keys().cloned().collect()));
        }
    }

    /// **Remove from collection**: the picks leave the collection on screen (not the library).
    pub fn remove_from_collection(&mut self, cx: &mut Context<Self>) {
        if self.available("collections.remove")
            && let Some((id, _, _)) = &self.collection
        {
            cx.emit(CollectionsAsk::Remove(
                id.clone(),
                self.selected.keys().cloned().collect(),
            ));
            self.set_selecting(false, cx);
        }
    }

    /// **Play all**: every gallery, or on a collection its galleries.
    pub fn play_all(&mut self, cx: &mut Context<Self>) {
        let play = if self.collection.is_some() || self.smart.is_some() {
            PlaySource::Galleries(self.shown.iter().map(|&i| self.list[i].name.clone()).collect())
        } else {
            PlaySource::All
        };
        self.play(play, cx);
    }

    /// Opens the one picked gallery's web page in the browser: one click, one page.
    pub fn open_source(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.source_page() {
            cx.open_url(&url);
        }
    }

    /// The grid's geometry now and its top-left on screen; none before the list has been laid out.
    fn geom(&self) -> Option<(Point<Pixels>, GridGeom)> {
        let state = self.scroll.0.borrow();
        let width = state.last_item_size?.item.width.as_f32();
        let base = &state.base_handle;
        #[allow(clippy::cast_precision_loss)] // a handful of columns
        let pitch = gpui_kit::size((width - self.gap) / self.cols.max(1) as f32, self.row_h);
        let g = GridGeom {
            columns: self.cols,
            pitch,
            gap: self.gap,
            scroll_y: -base.offset().y.as_f32(),
            count: self.shown.len(),
        };
        Some((base.bounds().origin, g))
    }

    /// A press on the grid's background starts a box; a press on a card is the card's.
    fn box_start(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((origin, g)) = self.geom() else { return };
        let p = selection::local(at, origin);
        if selection::tile_at(&g, p).is_some() {
            return;
        }
        self.boxing = Some(Boxing::new(p, g.scroll_y, self.selected.snapshot()));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The pointer moved with the button down: the box follows and picks what it touches.
    pub fn box_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((origin, g)) = self.geom() else { return };
        let Some(b) = &mut self.boxing else { return };
        let hits = b.drag_to(selection::local(at, origin), &g);
        let (list, shown) = (&self.list, &self.shown);
        self.selected.boxed(&b.began, &hits, |i| list[shown[i]].name.clone());
        if !hits.is_empty() {
            self.selecting = true;
        }
        cx.notify();
    }

    fn box_end(&mut self, cx: &mut Context<Self>) {
        if self.boxing.take().is_some() {
            cx.notify();
        }
    }

    /// Plays `source`; starting to play ends selecting.
    pub fn play(&mut self, source: PlaySource, cx: &mut Context<Self>) {
        self.set_selecting(false, cx);
        cx.emit(Play(source));
    }

    /// The list's rows in `range`. The list calls it with the rows in view (and once with row 0 to measure), after
    /// laying itself out, so its width is known here.
    fn rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let m = look::current(cx).metrics();
        let gap = f32::from(m.card_gap);
        let width = self.scroll.0.borrow().last_item_size.map(|s| s.item.width.as_f32());
        if let Some(cols) = width.map(|w| columns(w, m.card_width + gap))
            && cols != self.cols
        {
            // the row count came from the old width: draw again with the new one
            self.cols = cols;
            cx.notify();
        }
        // the thumbnail from the card's drawn width, and the row's height from that
        let m = look::Metrics {
            card_thumb: look::card_thumb(&m, width, self.cols),
            ..m
        };
        let row_height = look::card_row_height(&m, window.rem_size());
        (self.row_h, self.gap) = (row_height, gap);
        let (cols, total) = (self.cols, self.shown.len());
        let mut wanted: Vec<_> = grid_wanted(range.clone(), cols, total, OVERSCAN_ROWS)
            .into_iter()
            .filter_map(|i| self.cover_item(i))
            .collect();
        // a cover's next turn loads with them, and shows once it has
        wanted.extend(self.covers.next.clone());
        // a card's picture is its whole width
        let widest = m.card_thumb / 0.69;
        self.thumbs.update(cx, |t, cx| t.want(wanted, widest, window, cx));
        self.on_screen = (range.start * cols).min(total)..(range.end * cols).min(total);
        self.next_cover_landed(cx);
        let on_screen: Vec<_> = if self.thumbs.read(cx).any_animated() {
            self.on_screen
                .clone()
                .filter_map(|i| self.cover_item(i).map(|item| (i, item)))
                .collect()
        } else {
            Vec::new()
        };
        crate::moving::play_grid(&self.thumbs, &mut self.reveal, &on_screen, window, cx);
        range
            .map(|row| {
                let start = (row * cols).min(total);
                let end = (start + cols).min(total);
                div()
                    .w_full()
                    .flex()
                    .gap(m.card_gap)
                    .px(m.card_gap)
                    .pb(m.card_gap)
                    .h(px(row_height))
                    .children((start..end).map(|i| self.card(i, m.card_thumb, cx)))
                    // empty slots keep the last row's cards as wide as the others
                    .children((end..start + cols).map(|_| div().flex_1()))
                    .into_any_element()
            })
            .collect()
    }

    /// What shown gallery `i`'s cover paints now (none: no pictures). Under blur, the placeholder until hovered.
    pub fn painted(&self, i: usize, cx: &mut App) -> Option<Tile> {
        let (gallery, cover) = self.cover_item(i)?;
        Some(
            self.thumbs
                .update(cx, |t, _| self.reveal.painted(i, t, &gallery, &cover)),
        )
    }

    /// Shown gallery `i`'s (folder, cover) as it shows now: its listed cover, or the one taking its turn.
    fn cover_item(&self, i: usize) -> Option<(String, String)> {
        let g = &self.list[self.shown[i]];
        let listed = g.cover.as_deref()?;
        Some((g.name.clone(), self.covers.cover(&g.name, listed).to_string()))
    }

    /// Starts Rotate covers' clock when it is on, stops it when it is off (the covers shown go back: memory only).
    fn sync_rotation(&mut self, cx: &mut Context<Self>) {
        let on = look::current(cx).rotate_covers;
        if !on {
            self.rotating = None;
            self.fading = None;
            self.covers = crate::moving::Covers::default();
        } else if self.rotating.is_none() {
            self.rotating = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(crate::moving::ROTATE_EVERY).await;
                    if this.update(cx, Self::rotate_step).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    /// One turn: the next gallery on screen moves its cover to its next picture whose thumbnails are made (a look
    /// off the UI thread, nothing made or decoded in full), unless the owner chose its cover. Nothing moves while
    /// paused (`moving::paused`).
    pub fn rotate_step(&mut self, cx: &mut Context<Self>) {
        if crate::moving::paused(cx, self.reveal.active()) || self.covers.next.is_some() {
            return;
        }
        let on_screen: Vec<usize> = self
            .on_screen
            .clone()
            .filter(|&i| i < self.shown.len() && self.list[self.shown[i]].count > 1)
            .collect();
        let Some(k) = crate::moving::turn(self.covers.step, on_screen.len()) else {
            return;
        };
        self.covers.step += 1;
        let Some((gallery, now)) = self.cover_item(on_screen[k]) else {
            return;
        };
        let (lib, size) = (self.lib.clone(), self.thumbs.read(cx).size());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let g = gallery.clone();
            let next = cx
                .background_spawn(async move {
                    if lib.pinned_cover(&g).ok()?.is_some() {
                        return Some(None);
                    }
                    let files: Vec<String> = lib.pictures(&g).ok()?.into_iter().map(|p| p.file).collect();
                    let ready = |f: &str| {
                        lib.has_thumbnail(&g, f, mezzotint_core::thumbs::Size::Lqip) && lib.has_thumbnail(&g, f, size)
                    };
                    Some(crate::moving::next_cover(&files, &now, ready).map(String::from))
                })
                .await;
            let _ = this.update(cx, |v, cx| match next {
                // the owner chose its cover: it never moves
                Some(None) => {
                    v.covers.shown.remove(&gallery);
                    cx.notify();
                }
                Some(Some(file)) => {
                    v.thumbs.update(cx, |t, _| t.existing_only(&gallery, &file));
                    v.covers.next = Some((gallery, file));
                    cx.notify();
                }
                None => {}
            });
        })
        .detach();
    }

    /// The next cover's thumbnail has loaded: it shows, the old one fading out over it (a cut under Reduce motion).
    fn next_cover_landed(&mut self, cx: &mut Context<Self>) {
        let Some((gallery, file)) = self.covers.next.clone() else {
            return;
        };
        let tile = self.thumbs.update(cx, |t, _| t.get(&gallery, &file));
        match tile {
            Tile::Ready(_) => {}
            Tile::NoPreview => {
                self.covers.next = None;
                return;
            }
            Tile::Pending | Tile::Placeholder(_) => return,
        }
        self.covers.next = None;
        let Some(listed) = self
            .list
            .iter()
            .find(|g| g.name == gallery)
            .and_then(|g| g.cover.clone())
        else {
            return;
        };
        let old = self.covers.cover(&gallery, &listed).to_string();
        self.covers.shown.insert(gallery.clone(), (listed, file));
        if cx.reduce_motion() {
            return;
        }
        self.covers.fade = Some((gallery, old, cx.background_executor().now()));
        self.fading = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(crate::moving::FADE_STEP).await;
                let on = this
                    .update(cx, |v, cx| {
                        cx.notify();
                        let left = v.covers.fade.as_ref().and_then(|(_, _, at)| {
                            crate::moving::fade_left(cx.background_executor().now() - *at, cx.reduce_motion())
                        });
                        if left.is_none() {
                            v.covers.fade = None;
                        }
                        left.is_some()
                    })
                    .unwrap_or(false);
                if !on {
                    break;
                }
            }
        }));
    }

    /// The cover gallery `name` leaves, over the new one while the crossfade runs.
    fn fading_cover(&self, name: &str, cx: &mut App) -> Option<AnyElement> {
        let (g, old, at) = self.covers.fade.as_ref().filter(|(g, _, _)| g == name)?;
        let opacity = crate::moving::fade_left(cx.background_executor().now() - *at, cx.reduce_motion())?;
        let Tile::Ready(image) = self.thumbs.update(cx, |t, _| t.get(g, old)) else {
            return None;
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .opacity(opacity)
                .child(img(image).size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
        )
    }

    /// What sits over a card's picture: the hover ring or the pick ring, and in selection mode the pick badge.
    fn overlays(&self, i: usize, picked: bool, cx: &App) -> (gpui_kit::Div, Option<gpui_kit::Div>) {
        let theme = cx.theme();
        // the hover ring and the pick ring sit over the picture, so neither moves the layout
        let hover_ring = look::hover_ring(cx);
        let ring = div().absolute().inset_0().rounded(crate::warmth::COVER_RADIUS);
        let ring = if picked {
            ring.border_2().border_color(theme.ring)
        } else {
            ring.border_1()
                // at rest the cover's faint edge (`warmth::picture_edge`)
                .border_color(crate::warmth::picture_edge(cx))
                .group_hover("card", move |s| s.border_color(hover_ring))
        };
        let badge = |icon: IconName| {
            div()
                .absolute()
                .top_2()
                .left_2()
                .size(rems(1.5))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .child(Icon::new(icon).size(rems(1.)))
        };
        let badge = if picked {
            let shown = i;
            Some(
                badge(IconName::CircleCheck)
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground)
                    .debug_selector(move || format!("gallery-badge-{shown}")),
            )
        } else {
            // an unpicked card says it can be picked, only under the pointer
            self.selecting.then(|| {
                badge(IconName::Circle)
                    .bg(theme.background.opacity(0.7))
                    .text_color(theme.foreground)
                    .invisible()
                    .group_hover("card", gpui_kit::Styled::visible)
            })
        };
        (ring, badge)
    }

    #[allow(clippy::too_many_lines)] // one card, top to bottom
    fn card(&self, i: usize, thumb: f32, cx: &mut Context<Self>) -> AnyElement {
        let g = &self.list[self.shown[i]];
        let tile = self.painted(i, cx);
        let picked = self.selected.contains(&g.name);
        let cover = match tile {
            Some(Tile::Ready(image) | Tile::Placeholder(image)) => {
                img(image).size_full().object_fit(ObjectFit::Cover).into_any_element()
            }
            Some(Tile::Pending) => div().into_any_element(),
            Some(Tile::NoPreview) => screens::centred("No preview"),
            None => screens::centred("No pictures"),
        };
        let (ring, badge) = self.overlays(i, picked, cx);
        let fading = self.fading_cover(&g.name, cx);
        // an animated cover's ▶, where the pick badge isn't
        let animated = !self.selecting
            && self
                .cover_item(i)
                .is_some_and(|(g, c)| self.thumbs.read(cx).any_animated() && self.thumbs.read(cx).animated(&g, &c));
        // a hidden gallery shows only while revealed, and says so
        let marks = self.marks.get(&g.name).copied().unwrap_or_default();
        let hidden = marks.hide.then(|| {
            let theme = cx.theme();
            div()
                .debug_selector(move || format!("gallery-hidden-{i}"))
                .absolute()
                .top_1p5()
                // beside the star's corner (24 px and its 6 px inset), never under it
                .right(px(34.))
                .size(rems(1.5))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.background.opacity(0.8))
                .text_color(theme.foreground)
                .child(Icon::new(IconName::EyeOff).size(rems(1.)))
        });
        // the line heights card_row_height counts on
        let (name_line, meta_line_height) = (rems(1.5), rems(1.3125));
        let date = downloaded_on(g);
        let name = g.name.clone();
        let (rating, colour) = self.labels.get(&g.name).copied().unwrap_or_default();
        let dark = cx.theme().is_dark();
        // a label and a rating lead the line under the title, drawn only when set: an unlabelled card is as it was
        let dot = colour.map(|c| crate::rating::dot(("tile-label", i), look::mark(look::label_pair(c), dark), 10.));
        let stars = crate::rating::stars(("tile-rating", i), rating, look::mark(look::STAR_RATED, dark), 12.)
            // the first card's stars are a Show me anchor
            .map(|s| {
                if i == 0 {
                    crate::showme::anchor("tile-rating-0", s).into_any_element()
                } else {
                    s
                }
            });
        // ponytail: three chips at most on a card; the rest are in the tag editor
        // grouped tags first, so the three shown are the ones with a colour
        let tags: Vec<AnyElement> = crate::tag_groups_settings::sorted(&g.tags, cx)
            .into_iter()
            .take(3)
            .enumerate()
            .map(|(j, tag)| {
                let query = tag_query(tag);
                chip(
                    gpui_kit::SharedString::from(format!("card-tag-{i}-{j}")),
                    tag.clone(),
                    cx,
                )
                .cursor_pointer()
                .on_click(cx.listener(move |v, _, window, cx| {
                    // the tag searches; the card under it doesn't open
                    cx.stop_propagation();
                    v.set_search(&query, window, cx);
                }))
                .test_support()
                .into_any_element()
            })
            .collect();
        let star_id = ElementId::from(("gallery-star", i));
        crate::qa::note(&star_id, crate::qa::Kind::Toggle, None);
        let star = crate::pictures::star_chip(star_id, "card", marks.star)
            .on_click(cx.listener(move |v, _, _, cx| {
                // the card under it would open the gallery
                cx.stop_propagation();
                v.toggle_star(i, cx);
            }))
            .test_support();
        let theme = cx.theme();
        let card_id = ElementId::from(("gallery-card", i));
        crate::qa::note(&card_id, crate::qa::Kind::Navigates, None);
        div()
            .id(card_id)
            // its title names it, a screen reader hears whether it is picked
            .role(Role::Button)
            .aria_label(g.title.clone())
            .aria_selected(picked)
            .group("card")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .cursor_pointer()
            .child(
                div()
                    .h(px(thumb))
                    .w_full()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .rounded(crate::warmth::COVER_RADIUS)
                    .relative()
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .child(cover)
                    .children(fading)
                    .when(animated, |d| d.child(crate::moving::badge()))
                    .child(ring)
                    .children(hidden)
                    .child(star)
                    .children(badge),
            )
            .child(
                div()
                    .debug_selector(move || format!("gallery-title-{i}"))
                    .truncate()
                    .line_height(name_line)
                    .font_weight(FontWeight::MEDIUM)
                    // findable among the painted text: tests check a hidden title is drawn nowhere
                    .child(chrome::text(g.title.clone())),
            )
            .child(
                // the tags first, then the meta in what room is left: one line, so every card keeps its height
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .h(meta_line_height)
                    .children(dot)
                    .children(stars)
                    .children(tags)
                    .child(
                        div()
                            .id(("gallery-meta", i))
                            .font_features(crate::chrome::tabular())
                            .min_w_0()
                            .truncate()
                            .text_size(rems(0.875))
                            .line_height(meta_line_height)
                            .text_color(theme.muted_foreground)
                            .child(meta_line(g))
                            .when_some(date, |d, date| {
                                let tip = format!("Last downloaded {date}");
                                d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                            }),
                    ),
            )
            .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                if v.reveal.hover(i, *over) {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |v, e: &ClickEvent, window, cx| {
                let m = e.modifiers();
                let mods = Mods {
                    shift: m.shift,
                    toggle: m.secondary(cx) || v.selecting,
                };
                if mods.shift || mods.toggle {
                    v.click(i, mods, window, cx);
                } else {
                    cx.emit(Open(name.clone()));
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, _, window, cx| v.right_press(i, window, cx)),
            )
            .when(picked, |d| d.debug_selector(move || format!("gallery-picked-{i}")))
            // findable by UI tests (a no-op in the app's own build)
            .test_support()
            .into_any_element()
    }

    /// The toolbar's buttons: Select (Play all and Import a folder are in More), or while selecting All, Done and Play N.
    fn actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.list.is_empty() {
            // nothing to play or pick
            Vec::new()
        } else if self.selecting {
            vec![self.bulk_bar(cx)]
        } else {
            customise::current(cx)
                .bar(customise::Place::Galleries)
                .into_iter()
                .map(|id| match id {
                    "galleries.select" => crate::showme::anchor(
                        "select",
                        Button::new("select")
                            .icon(IconName::SquareCheck)
                            .label("Select")
                            .ghost()
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(StartSelect), cx)),
                    )
                    .into_any_element(),
                    id => customise::bar_button(id, None)
                        .disabled(!self.available(id))
                        .into_any_element(),
                })
                .collect()
        }
    }
}

impl GalleriesView {
    /// The toolbar's buttons while picking: All, then the three most used (Play, Tag, Move to Trash) with their
    /// names, More for the rest of what acts on the picks (`GALLERY_BULK_MORE`), and Done.
    fn bulk_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.selected.len();
        // Remove from collection only on a collection's screen
        let more: Vec<&'static str> = actions::GALLERY_BULK_MORE
            .iter()
            .copied()
            .filter(|id| *id != "collections.remove" || self.collection.is_some())
            .collect();
        let view = cx.entity().downgrade();
        let enabled = move |id: &str, cx: &gpui_kit::App| view.upgrade().is_some_and(|v| v.read(cx).available(id));
        let buttons = vec![
            chrome::action_button("select-all", "galleries.select_all")
                .label("Select all")
                .on_click(cx.listener(|v, _, _, cx| v.pick_all(cx)))
                .into_any_element(),
            chrome::action_button("play-selected", "galleries.play_selected")
                .label("Play")
                .disabled(n == 0)
                .on_click(cx.listener(|v, _, _, cx| v.play_selected(cx)))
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
            chrome::bulk_more(more, self.focus.clone(), enabled),
            Button::new("select-done")
                .label("Done")
                .outline()
                .on_click(cx.listener(|v, _, _, cx| v.set_selecting(false, cx)))
                .into_any_element(),
        ];
        chrome::bulk_bar(buttons)
    }

    /// The right-click menu's ids: `GALLERY_MENU` with Remove from collection only on a collection's screen, and of
    /// each on/off pair only the half that can change a pick (both when the picks are mixed).
    #[must_use]
    pub fn menu_ids(&self) -> Vec<&'static str> {
        let all = |has: fn(&Marks) -> bool| self.selected.keys().all(|n| self.marks.get(n).is_some_and(has));
        GALLERY_MENU
            .iter()
            .copied()
            .filter(|id| match *id {
                "collections.remove" => self.collection.is_some(),
                "selection.hide" => !all(|m| m.hide),
                "selection.mark_safe" => !all(|m| m.safe),
                // the half of each pair that applies (face blur's only for one gallery)
                "selection.star"
                | "selection.unstar"
                | "selection.unhide"
                | "selection.unmark_safe"
                | "gallery.blur_faces"
                | "gallery.unblur_faces" => self.available(id),
                _ => true,
            })
            .collect()
    }

    /// The toolbar: the title and count, the search (with Show pictures beside a search that reads), the sort and
    /// the buttons.
    fn toolbar(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        // the search gives way to the buttons when the window is narrow or the text large, down to 8 rem
        let search = crate::showme::anchor(
            "galleries-search",
            // 13 rem leaves "Galleries" whole beside the filter and Save in a 1024 px window
            div()
                .w(rems(13.))
                // while picking it gives way further, to the bar's buttons: all the way with Larger text in the
                // smallest window, where Select all, the bar and Done need the room (the search still applies)
                .min_w(rems(if self.selecting { 0. } else { 8. }))
                .when(self.selecting, gpui_kit::Styled::overflow_hidden)
                .child(Input::new(&self.search).prefix(Icon::new(IconName::Search))),
        )
        .into_any_element();
        let (search, looks) = crate::looks_view::beside(search, self.look_controls.as_ref(), cx);
        let filter = crate::showme::anchor(
            "filter-toggle",
            chrome::action_toggle("filter-toggle", "grid.filter", self.ui.shown(&self.filter.query))
                .flex_shrink_0()
                .on_click(cx.listener(|v, _, _, cx| v.toggle_filter(cx))),
        )
        .into_any_element();
        // while picking, Save and the sort (which don't act on the picks) give their room to the bar: not built, so
        // the control registry lists only what is drawn
        let save_sort = (!self.selecting).then(|| {
            let save = crate::showme::anchor(
                "search-save",
                filter_bar::save_button(self.ui.save_blocked(self.can_show_pictures()))
                    .on_click(cx.listener(|v, _, window, cx| v.start_save(window, cx))),
            )
            .into_any_element();
            // the sort gives way too, down to 7 rem ("Most pictures" still reads)
            let sort = div()
                .w(rems(10.))
                .min_w(rems(7.))
                .child(crate::chrome::select(
                    "galleries-sort",
                    "Sort galleries",
                    Select::new(&self.sort_select),
                ))
                .into_any_element();
            [save, sort]
        });
        let actions = self.actions(cx);
        let more = (!self.selecting).then(|| self.more_button(cx));
        let meta = plural(self.shown.len(), "gallery", "galleries");
        let title = match (&self.collection, &self.smart) {
            (Some(c), _) => c.1.clone(),
            (_, Some(s)) => s.folder.name.clone(),
            _ => "Galleries".to_string(),
        };
        let actions = [search]
            .into_iter()
            .chain(looks)
            .chain([filter])
            .chain(save_sort.into_iter().flatten())
            .chain(actions)
            .chain(more);
        // while picking, the count is the title, whole: "Galleries" squeezed beside the bar read as "Gall…"
        if self.selecting && !self.list.is_empty() {
            chrome::picking_toolbar(self.selected.len(), actions, cx)
        } else {
            chrome::toolbar(title, Some(meta.into()), actions, cx)
        }
    }

    /// More (the … button): the menu of `GALLERIES_MORE` (one of its two Import rows), each row greyed out while it
    /// can't run. New Galleries
    /// actions go here, not on the full toolbar.
    fn more_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let (view, focus) = (cx.entity().downgrade(), self.focus.clone());
        let more = crate::chrome::button("galleries-more", crate::qa::Kind::Menu)
            .icon(IconName::Ellipsis)
            .accessibility_label("More")
            .tooltip("More")
            .ghost()
            .compact()
            .flex_shrink_0()
            .dropdown_menu(move |menu, _, cx| {
                let Some(view) = view.upgrade() else { return menu };
                let picked = crate::looks_view::colour_picked(view.read(cx).look_controls.as_ref(), cx);
                let bar = customise::current(cx).bar(customise::Place::Galleries);
                // one Import row: Import from… (A folder… beside the plugins' importers) when a plugin imports,
                // else Import a folder
                #[cfg(feature = "plugins")]
                let importers = !crate::plugin_menus::importers(&crate::plugin_menus::offers(cx)).is_empty();
                #[cfg(not(feature = "plugins"))]
                let importers = false;
                let other_import = if importers {
                    "galleries.import"
                } else {
                    "library.import_from"
                };
                let ids: Vec<&str> = customise::more(customise::Place::Galleries, &bar)
                    .into_iter()
                    .filter(|id| picked.is_some() || !id.starts_with("looks."))
                    .filter(|id| *id != other_import)
                    .collect();
                actions::menu(
                    menu,
                    &ids,
                    &focus,
                    |id| {
                        if id.starts_with("looks.") {
                            picked == Some(true)
                        } else {
                            view.read(cx).available(id)
                        }
                    },
                    cx,
                )
            });
        crate::showme::anchor("galleries-more", more).into_any_element()
    }

    /// Under the toolbar: Save's name field while naming, then the filter bar while it shows (its sites asked for
    /// the first time it does).
    fn filter_rows(&mut self, cx: &mut Context<Self>) -> (Option<AnyElement>, Option<AnyElement>) {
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
        if self.ui.sites_due(&self.filter.query) {
            filter_bar::load_sites(|v: &mut Self| &mut v.ui, self.lib.clone(), cx);
        }
        let bar = self.ui.shown(&self.filter.query).then(|| {
            let view = cx.entity().downgrade();
            filter_bar::filter_bar(
                &self.filter.query,
                GridKind::Galleries,
                &self.ui.sites,
                true,
                self.filter.error.is_some(),
                move |text, window, cx| {
                    let _ = view.update(cx, |v, cx| v.set_search(&text, window, cx));
                },
                cx,
            )
        });
        (naming, bar)
    }

    /// The list, with the drag box over it and the right-click menu on it.
    fn grid_area(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = uniform_list(
            "galleries",
            self.shown.len().div_ceil(self.cols),
            cx.processor(|this, range: Range<usize>, window, cx| this.rows(range, window, cx)),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .pt(look::current(cx).metrics().card_gap);
        let scroll_y = self.geom().map_or(0., |(_, g)| g.scroll_y);
        let drawn = self.boxing.as_ref().map(|b| chrome::select_box(b.rect(scroll_y), cx));
        let view = cx.entity().downgrade();
        let focus = self.focus.clone();
        div()
            .id("galleries-area")
            .flex_1()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .child(list)
            .children(drawn)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &MouseDownEvent, window, cx| v.box_start(e.position, window, cx)),
            )
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                if v.boxing.is_some() {
                    if e.pressed_button == Some(MouseButton::Left) {
                        v.box_to(e.position, cx);
                    } else {
                        v.box_end(cx);
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, cx| v.box_end(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, _, _, cx| v.box_end(cx)))
            .context_menu(move |menu, _, cx| {
                let Some(view) = view.upgrade() else { return menu };
                let v = view.read(cx);
                let ids = v.menu_ids();
                // why a row is greyed out says so right under it
                actions::menu_why(menu, &ids, &focus, |id| v.available(id), |id| v.blocked(id), cx)
            })
            .into_any_element()
    }
}

impl GalleriesView {
    /// Rename, Merge into…, Add to collection… and Remove from collection, while they can act on the picks.
    fn regroup_actions(&self, d: gpui_kit::Div, cx: &mut Context<Self>) -> gpui_kit::Div {
        d.when(self.available("gallery.continue"), |d| {
            d.on_action(cx.listener(|v, _: &actions::ContinueGallery, _, cx| v.continue_picked(cx)))
        })
        .when(self.available("galleries.rename"), |d| {
            d.on_action(cx.listener(|v, _: &RenameGallery, _, cx| v.rename_selected(cx)))
        })
        .when(self.available("galleries.merge"), |d| {
            d.on_action(cx.listener(|v, _: &MergeGalleries, _, cx| v.merge_selected(cx)))
        })
        .when(self.available("collections.add"), |d| {
            d.on_action(cx.listener(|v, _: &AddToCollection, _, cx| v.add_to_collection(cx)))
        })
        .when(self.available("collections.remove"), |d| {
            d.on_action(cx.listener(|v, _: &RemoveFromCollection, _, cx| v.remove_from_collection(cx)))
        })
        .when(self.available("gallery.repair"), |d| {
            d.on_action(cx.listener(|v, _: &RepairGallery, _, cx| v.repair_selected(cx)))
        })
    }
}

impl GalleriesView {
    /// A collection or smart folder showing nothing with no search: its own empty state (a smart folder's says
    /// why when its rules no longer read).
    fn fixed_empty(&self) -> Option<(&'static str, AnyElement)> {
        if !self.shown.is_empty() || !self.filter.query.is_empty() {
            return None;
        }
        if self.collection.is_some() {
            return Some((
                "empty-collection",
                chrome::empty_state(
                    IconName::Folder,
                    "Nothing in this collection yet",
                    "Pick galleries on Galleries, then choose Add to collection… from the bar or their right-click \
                     menu.",
                    None::<Button>,
                ),
            ));
        }
        let s = self.smart.as_ref()?;
        let (title, words) = match &s.why {
            Some(why) => (
                "These rules don't read",
                format!("{why}. Right-click the smart folder in the sidebar and choose Edit conditions."),
            ),
            None => (
                "Nothing matches these rules yet",
                "Galleries show here as soon as they match: rate them, label them or tag them.".to_string(),
            ),
        };
        Some((
            "empty-smart",
            chrome::empty_state(IconName::Funnel, title, &words, None::<Button>),
        ))
    }
}

impl Render for GalleriesView {
    #[allow(clippy::too_many_lines)] // the screen's states in order, then one listener per action
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = self.toolbar(cx);
        let error = chrome::search_error(&self.filter, cx);
        let (naming, bar) = self.filter_rows(cx);
        let empty = |id: &'static str, state: AnyElement| {
            div()
                .id(id)
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(state)
                .test_support()
                .into_any_element()
        };
        let body = if let Some(problem) = &self.problem {
            screens::message(problem.clone())
        } else if self.list.is_empty() && self.loading {
            screens::message("Loading galleries…")
        } else if self.list.is_empty() && self.lib.marks_unknown() && !self.lib.shown().reveal {
            empty(
                "empty-marks",
                chrome::empty_state(
                    IconName::EyeOff,
                    "No gallery shows now",
                    crate::out_of_sight::MARKS_UNKNOWN,
                    None::<Button>,
                ),
            )
        } else if self.list.is_empty() && self.lib.shown().safe_only {
            empty(
                "empty-safe",
                chrome::empty_state(
                    IconName::ShieldCheck,
                    crate::out_of_sight::NO_SAFE,
                    "Turn Safe mode off in the sidebar, pick galleries, and choose Mark as safe from their right-click \
                     menu.",
                    Some(chrome::learn_more("privacy")),
                ),
            )
        } else if self.list.is_empty() {
            let go = chrome::button("go-downloads", crate::qa::Kind::Button)
                .icon(IconName::Download)
                .label("Go to Downloads")
                // the welcome over it has the one primary button
                .map(|b| {
                    if crate::chrome::welcome_up(cx) {
                        b.outline()
                    } else {
                        b.primary()
                    }
                })
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ShowDownloads)));
            // pictures already on disk come in through the Import screen, as its registry action takes them there
            let import = chrome::button("import-pictures", crate::qa::Kind::Button)
                .icon(IconName::FolderOpen)
                .label("Import pictures\u{2026}")
                .outline()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::ImportFolder), cx));
            let mut body = String::from(
                "Every gallery in your library shows here. Paste gallery addresses on the Downloads screen, and \
                 they arrive here; or import a folder of pictures you already have.",
            );
            let mut actions = vec![go, import];
            // shown whenever the sample pictures may be fetched (`demo::Source::current().open()`: `demo::ENABLED`,
            // on since the `demo-1` release asset, or a test's source). The guide's getting-started page names it.
            if self.downloads.is_some() && mezzotint_core::demo::Source::current().open() {
                let adding = self.adding.is_some();
                actions.push(
                    chrome::button("add-samples", crate::qa::Kind::Button)
                        .icon(IconName::Images)
                        .label(if adding {
                            "Adding sample pictures\u{2026}"
                        } else {
                            "Add sample pictures"
                        })
                        .outline()
                        .loading(adding)
                        .disabled(adding)
                        .on_click(cx.listener(|v, _, _, cx| v.add_samples(cx))),
                );
            }
            // a plain library, at the start: the cheapest moment to encrypt (little to convert yet; hidden galleries count)
            if self.lib.key_state() != mezzotint_core::key::KeyState::Ok {
                body.push(' ');
                body.push_str(NOT_ENCRYPTED);
                actions.push(
                    chrome::button("empty-encrypt", crate::qa::Kind::Button)
                        .label("Encrypt this library\u{2026}")
                        .outline()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(EncryptLibrary))),
                );
            }
            actions.push(chrome::learn_more("downloading"));
            empty(
                "empty-galleries",
                chrome::empty_state(IconName::Images, "No galleries yet", &body, actions),
            )
        } else if let Some((id, state)) = self.fixed_empty() {
            empty(id, state)
        } else if self.shown.is_empty() {
            let clear = Button::new("clear-search")
                .label("Clear search")
                .outline()
                .on_click(cx.listener(|v, _, window, cx| v.clear_search(window, cx)));
            empty(
                "empty-search",
                chrome::empty_state(
                    IconName::Search,
                    "No galleries match this search",
                    "Try another word (a title, a tag, an address or a note), or fewer conditions.",
                    Some(clear),
                ),
            )
        } else {
            self.grid_area(cx)
        };
        let any = !self.list.is_empty();
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            // `GALLERIES` and `GRID`, both on the focused element
            .key_context("Galleries Grid")
            .on_action(cx.listener(|v, _: &LeaveSelect, _, cx| v.set_selecting(false, cx)))
            .when(any, |d| {
                d.on_action(cx.listener(|v, _: &SelectAllGalleries, window, cx| {
                    v.pick_all(cx);
                    v.start_selecting(window, cx);
                }))
            })
            .when(self.available("galleries.play_selected"), |d| {
                d.on_action(cx.listener(|v, _: &PlaySelected, _, cx| v.play_selected(cx)))
                    .on_action(cx.listener(|v, _: &ExportSelected, _, cx| v.export_selected(cx)))
            })
            .when(self.available("selection.set_aside"), |d| {
                d.on_action(cx.listener(|v, _: &SetAsideSelected, _, cx| v.set_aside_selected(cx)))
            })
            .when(self.available("selection.open_source"), |d| {
                d.on_action(cx.listener(|v, _: &OpenSourceSelected, _, cx| v.open_source(cx)))
            })
            .when(self.available("selection.tag"), |d| {
                d.on_action(cx.listener(|v, _: &TagSelected, _, cx| v.tag_selected(cx)))
                    .on_action(cx.listener(|v, a: &RateSelected, _, cx| v.rate_selected(a.stars, cx)))
                    .on_action(cx.listener(|v, _: &ColourLabelSelected, _, cx| v.colour_label_selected(cx)))
            })
            .when(self.available("selection.star"), |d| {
                d.on_action(cx.listener(|v, _: &StarSelected, _, cx| v.star_selected(Some(true), cx)))
            })
            .when(self.available("selection.unstar"), |d| {
                d.on_action(cx.listener(|v, _: &UnstarSelected, _, cx| v.star_selected(Some(false), cx)))
            })
            .when(self.available("selection.toggle_star"), |d| {
                d.on_action(cx.listener(|v, _: &ToggleStarSelected, _, cx| v.star_selected(None, cx)))
            })
            .when(self.available("selection.hide"), |d| {
                d.on_action(cx.listener(|v, _: &HideSelected, _, cx| v.hide_selected(true, cx)))
                    .on_action(cx.listener(|v, _: &MarkSafeSelected, _, cx| v.safe_selected(true, cx)))
            })
            .when(self.available("selection.unhide"), |d| {
                d.on_action(cx.listener(|v, _: &UnhideSelected, _, cx| v.hide_selected(false, cx)))
            })
            .when(self.available("selection.unmark_safe"), |d| {
                d.on_action(cx.listener(|v, _: &UnmarkSafeSelected, _, cx| v.safe_selected(false, cx)))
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
            .map(|d| self.regroup_actions(d, cx))
            .child(toolbar)
            .children(error)
            .children(naming)
            .children(bar)
            .child(body)
            .child(pointer_watch(cx.entity().downgrade(), |v: &mut GalleriesView| {
                &mut v.reveal
            }))
    }
}
