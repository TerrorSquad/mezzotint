//! The root view: which screen is up, the open library, and the steps from start to an open library.

use crate::actions::{
    self, Back, FocusAddresses, FocusSearch, GoDownloads, GoGalleries, GoStarred, GoTrash, Group, Help, ImportFolder,
    OpenHelp, OpenSettings, Palette as PaletteAction, PlayAll, Quit, Redo, SelectPictures, ShowKeys, ShowPictures,
    StarredOnly, StartSelect, ToggleBlur, ZoomIn, ZoomOut, ZoomReset,
};
use crate::actions::{SimilarColour, ToggleFilter};
use crate::cheat_sheet::{self, Search};
use crate::chrome;
use crate::clipboard::{self, CopyAsk};
use crate::collections_view::{self, CollectionPicker, CollectionsAsk, PickerClosed};
use crate::customise::{self, SidebarPrefs, StartScreen, Toolbars};
use crate::downloads::{
    DownloadsView, JobEnded, OpenJobGallery, PatternChanged, ReportSite, Retiring, ShowJobLog, TestOnSites,
};
use crate::duplicates_screen::{
    AskKeepBigger, BiggerCounted, ChoiceUndone, DuplicatesProblem, DuplicatesView, PairSettled, Settle,
};
use crate::export_view::{ExportClosed, ExportRequest, ExportView};
use crate::faces_view::FaceBlurAsk;
use crate::filter_bar::SaveSearch;
use crate::find_screen::FindEvent;
use crate::galleries::{
    ColourAsk, ContinueAsk, EncryptLibrary, GalleriesView, Open, Play, RepairAsk, SamplesAdded, ShowDownloads,
    ShowPictures as ShowPicturesEvent,
};
use crate::gestures::GesturePrefs;
use crate::going_through::Pass;
use crate::import_view::{ImportView, Imported};
use crate::instance::{self, LIBRARY_BUSY, LibraryBusy};
use crate::lock;
use crate::look::{self, Look};
use crate::looks_view::{EmbedFn, LookAsk, LookControls, LookResults, LooksHandle};
use crate::palette::Entry as PaletteEntry;
use crate::palette_view::Palette;
use crate::panic::{self, Panic};
use crate::pictures::{
    CompareAsk, DefaultView, GoThrough, GoToGallery, Item, MarkSeen, OpenViewer, PicturesView, PlaySource, Source,
    StarReverted,
};
use crate::prefs::{AutoLock, HideKey, Prefs};
use crate::privacy::{self, QuickHide};
use crate::regroup_dialogs::{RegroupAsk, RegroupClosed, RegroupDialog};
use crate::screen_watch::{self, Reaction, ScreenEvent};
use crate::screens;
use crate::send::Arrival;
use crate::settings::{self, SettingsState};
use crate::showme::Place;
use crate::showme::{self, NOT_ON_SCREEN, RING_FOR, Ring, Seen};
use crate::site_editor::SiteEditor;
use crate::sites::EditSite;
use crate::slideshow::SlidePrefs;
use crate::smart_view::{self, SmartClosed, SmartDialog};
use crate::startup::{self, DataDir, KEYCHAIN_URL, KEYCHAIN_USER};
use crate::stats_screen::{OpenGallery, SearchGalleries, StatsView};
use crate::tag_editor::{TagAsk, TagEditor, TagTarget, TagsClosed, tag_query};
use crate::trash_screen::TrashView;
use crate::tray::{self, Tray, TrayState};
use crate::undo::{self, EditRequest, EditRequestAs, Edited, Step, Undo};
use crate::viewer::{Opening, Viewer, ViewerEvent};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, App, AppContext as _, AsyncApp, Context, DispatchPhase, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, NavigationDirection,
    ParentElement as _, PathPromptOptions, Render, RenderImage, Role, ScrollEvent, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, TitlebarOptions, WeakEntity,
    Window, WindowAppearance, WindowOptions, anchored, canvas, deferred, div, px, rems,
};
use mezzotint_core::download::Stop;
use mezzotint_core::download::job::JobStatus;
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::edits::{Applied, Edit};
use mezzotint_core::key::{Key, KeyState};
use mezzotint_core::labels::{Colour, TagGroup};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::LookSearch;
use mezzotint_core::looks::duplicates::Picture;
use mezzotint_core::paths::{LibraryError, remember_data_dir, remembered_data_dir};
use mezzotint_core::places::{Place as Spot, PlaceWriter};
use mezzotint_core::seen::SeenWriter;
use mezzotint_core::smart::{MAX_SMART, Place as SmartPlace, SmartFolder};
use mezzotint_core::surprise;
use std::cell::Cell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// The environment, injected so tests never touch the process's own.
pub type Env = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub use crate::privacy::TITLE;

pub const KEY_UNUSED: &str = "A key is set, but this library isn't encrypted. Mezzotint uses it without the key.";
pub const WRONG_KEY: &str = "This recovery key doesn't open this library";
/// How often the cover redraws its clock: often enough that it never shows a minute that has passed.
pub const CLOCK_TICK: Duration = Duration::from_secs(30);
pub const NOT_A_KEY: &str = "That isn't a recovery key: a recovery key is 44 characters of base64.";
/// The sidebar's switch while downloads run: `app.pause_everything`'s label.
pub const PAUSE_LABEL: &str = "Pause everything";
/// The sidebar's line while Pause everything is on, beside its **Resume**: the paused state's one name.
pub const PAUSED_LABEL: &str = "Everything paused";
/// The foot's hint at the command palette, its key beside it.
pub const PALETTE_HINT: &str = "Find anything";
/// The title of **Show pictures**' screen (every picture a search matches), whatever was searched.
pub const SEARCH_TITLE: &str = "Pictures";

/// Unlock with the field empty where there is no presence-checked keychain item to fall back on.
pub const TYPE_THE_KEY: &str = "Type the passphrase or recovery key to unlock.";
/// The key field's placeholder (and accessible name) for a library with a passphrase (ADR 0016, amended 2026-12-22).
pub const PASSPHRASE_PLACEHOLDER: &str = "Passphrase";
/// The same field after **Use the recovery key**, or for a library without a passphrase.
pub const RECOVERY_PLACEHOLDER: &str = "Recovery key";
/// A typed text that is neither the key nor the passphrase: one message for both, so it says nothing of which.
pub const WRONG_KEY_OR_PASSPHRASE: &str = "That passphrase or recovery key doesn't open this library.";
pub const PASSPHRASE_DAMAGED: &str = "The passphrase file is damaged. Type the recovery key.";
/// How often the window looks for a plugin call's result.
#[cfg(feature = "plugins")]
const PLUGIN_POLL: Duration = Duration::from_millis(50);

/// A tour's ring stays until the tour moves on, not Show me's few seconds: as good as for ever.
const TOUR_RING: Duration = Duration::from_hours(24 * 365);

/// Why a plugin call is refused, or stopped, under quick-hide's cover.
#[cfg(feature = "plugins")]
const COVERED: &str = "Not while Mezzotint is hidden";

/// How long the toast stays, on the executor's clock, unless the next one replaces it.
pub const TOAST_FOR: Duration = Duration::from_secs(5);
/// What was seen is written at most this often (and when the viewer closes).
pub const SEEN_EVERY: Duration = Duration::from_secs(30);
/// How long after an open's first sync the purge starts, on the executor's clock: the first screen's listing and
/// thumbnails go first.
pub const PURGE_AFTER: Duration = Duration::from_secs(5);
/// How often the idle watcher looks again while a slideshow holds the lock off. Going to the back is noted at once
/// (the activation observer), so the lock still comes exactly the idle minutes after.
pub const HOLD_CHECK: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// The start screen: the first start, a library that isn't where it was left, Switch library… (M42).
    Start(crate::start_screen::StartState),
    KeyNeeded {
        data_dir: PathBuf,
        state: KeyState,
        /// The library locked itself (auto-lock): only a typed key, or the presence-checked keychain item, opens it.
        after_lock: bool,
    },
    Problem(String),
    Galleries,
    /// What to look at next: where you left off, what's new, what you starred, a surprise (M46, `home_view.rs`).
    Home,
    /// Pictures not opened yet from the last 30 days (M47, `new_pictures.rs`).
    NewPictures,
    Gallery(String),
    Starred,
    /// Library overview: where the library came from, and its numbers (`stats_screen.rs`).
    Overview,
    /// A mix of galleries to play (Play all, or picked galleries).
    Play(PlaySource),
    /// Every picture in the library a search matches (**Show pictures**), from its text.
    Search(String),
    Downloads,
    /// The site definitions, the address Test and each site's health (review 2026-12-11 L1: once a section of
    /// Downloads).
    Sites,
    Settings,
    /// What was set aside, to restore.
    Trash,
    /// Every address worked with (ADR 0035).
    History,
    /// What each download and Find read did, a step at a time.
    Log,
    /// The galleries favourites folders and organizers point at, to tick and download (`find_screen.rs`).
    Find,
    /// A look search's ranked hits.
    Looks(Arc<LookResults>),
    /// Near copies, a pair at a time.
    Duplicates,
    /// A conversion (encrypting, or a new key) is under way: the library stays closed (ADR 0016).
    Converting,
    /// Import a folder as galleries.
    Import,
    /// A collection's galleries (its id): the Galleries grid with a fixed filter.
    Collection(String),
    /// A smart folder's galleries (its id): the Galleries grid limited to what its rules match now.
    SmartFolder(String),
    /// The automation rules (ADR 0025).
    Rules,
    /// The installed plugins, their permissions, and Install from file… (ADR 0023).
    #[cfg(feature = "plugins")]
    Plugins,
    /// The definition editor, on the owner's file it opened (none: new text, not saved yet).
    SiteEditor(Option<PathBuf>),
}

/// The most screens **Go back** (and **Go forward**) remember: the oldest goes first.
pub const TRAIL_MAX: usize = 50;

/// One step of the back and forward trails: a screen, for a gallery the picture the keyboard was on, and where its
/// **Back** went and which list's row was current (a gallery or search opened from a list keeps them when stepped
/// back to from anywhere).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visit {
    pub screen: Screen,
    pub picture: Option<(String, String)>,
    pub back_to: Option<Screen>,
    pub from_root: Option<Screen>,
}

/// Whether a move to or from `screen` goes on the trails: not the start screen, Key needed, a problem, a conversion,
/// a mix playing or the definition editor (left only through its own Leave).
#[must_use]
pub fn on_trail(screen: &Screen) -> bool {
    !matches!(
        screen,
        Screen::Start(_)
            | Screen::KeyNeeded { .. }
            | Screen::Problem(_)
            | Screen::Converting
            | Screen::Play(_)
            | Screen::SiteEditor(_)
    )
}

/// What an edit carries beside its undo entry's words: a longer toast for when it is first made (what a drop left
/// out), and how a gallery it makes came, for the rules (a plugin's at its depth, or a drop's or paste's: an import).
/// Carried with the edit, so an edit that fails or waits its turn keeps its own.
#[derive(Debug, Default, Clone)]
pub struct EditExtra {
    pub toast: Option<String>,
    pub made: Option<(mezzotint_core::rules::events::How, u8)>,
}

/// A new edit waiting its turn: its undo entry's words, the edit and what it carries.
type NewEdit = (String, Edit, EditExtra);

/// An edit back from the background: which way it ran, its words, what was asked, what happened, and how many
/// galleries it left alone because a download is writing to them.
struct EditDone {
    step: Step,
    label: String,
    edit: Edit,
    extra: EditExtra,
    got: Result<Applied, LibraryError>,
    busy: usize,
}

/// How long an Undo of added galleries waits for their downloads to stop before it leaves the busy ones alone.
const UNDO_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The picture the viewer opens on, growing out of its tile; drawn over the viewer until `_done` clears it.
struct OpeningZoom {
    from: gpui_kit::Bounds<gpui_kit::Pixels>,
    image: Arc<RenderImage>,
    key: u64,
    _done: Task<()>,
}

/// What an edit did, in the notice slot for `TOAST_FOR`; an Undo button after a set-aside.
pub struct Toast {
    pub text: SharedString,
    /// The undo entry its Undo button takes back: shown only while that entry is still on top, so a later edit
    /// recorded without a toast (a star) is never what it undoes.
    pub undo: Option<u64>,
    /// A pair just settled ("not the same", or "keep both"): its Undo clears the mark (not an edit, so not on the
    /// undo stack).
    pub settled: Option<(Settle, Picture, Picture)>,
    /// A download started from elsewhere (a Repair): its **Show in Downloads** button goes there.
    pub show_downloads: bool,
    /// Copy picture asked in a blurred gallery: its **Copy anyway** button copies the picture whole.
    pub copy_anyway: Option<CopyAsk>,
    /// A "Read before" row just removed: its Undo brings the folder back (`DownloadsView::undo`; not an edit, so not
    /// on the undo stack).
    pub folder_undo: bool,
    /// A Settings page just reset (`settings_reset`): its Undo puts the page's values back (not an edit, so not on
    /// the undo stack).
    pub reset: Option<Box<crate::settings_reset::Replaced>>,
    /// Its time is up and it fades out (`warmth::TOAST_OUT`), then goes. Only the timeout fades: the cover, a lock or
    /// an Undo take it in the same frame.
    leaving: bool,
    _timer: Task<()>,
}

// the flags are independent screen states (busy, hidden, refocus, open_first)
#[allow(clippy::struct_excessive_bools)]
pub struct MezzotintApp {
    pub screen: Screen,
    /// Where **Back** goes from a gallery, a picture search or a look search: the screen it was opened from
    /// (`note_parent`); none when it opened from elsewhere (the start screen, a smart folder's pictures).
    back_to: Option<Screen>,
    /// The list (Galleries, Starred, a collection or smart folder) that `back_to`'s trail began on: its sidebar row
    /// stays the current one under the screens opened from it (`here`).
    from_root: Option<Screen>,
    /// **Go back**'s trail (M46 decision 6): the screens left, newest last, at most `TRAIL_MAX`; memory only, dropped
    /// at a lock, a close, the panic key and a narrowing view.
    trail_back: Vec<Visit>,
    /// **Go forward**'s trail: what Go back stepped back from, newest last; a new move forgets it.
    trail_fwd: Vec<Visit>,
    /// Go back or Go forward is moving: `go` doesn't record that move as a new one.
    stepping: bool,
    /// Counts the moves between screens: the key of the new screen's fade in (`warmth::SCREEN_IN`).
    screen_moves: u64,
    /// Where the traffic lights were last put (`chrome::lights_at`): moved only when the toolbar's height changes.
    #[cfg(target_os = "macos")]
    lights_at: Option<(gpui_kit::Pixels, gpui_kit::Pixels)>,
    /// The viewer opening out of the tile clicked: its picture growing from the tile to the stage
    /// (`warmth::ZOOM_IN`), gone once it lands.
    zoom_in: Option<OpeningZoom>,
    pub library: Option<Arc<OpenLibrary>>,
    pub prefs: Prefs,
    /// Quick-hide is on: the window shows only the cover.
    pub hidden: bool,
    /// The keyboard cheat-sheet (`app.keys`) is open.
    pub cheat_sheet: bool,
    /// The cheat-sheet's search, made when it shows and let go when it closes, so each opening starts empty.
    pub cheat: Option<Search>,
    /// The cheat-sheet's own focus: it has the keyboard while it shows, so keys don't act on the screen under it.
    sheet_focus: FocusHandle,
    /// What had the keyboard when the cheat-sheet opened, which has it again when the sheet closes.
    sheet_return: Option<FocusHandle>,
    /// Take a tour…'s card is open: drawn like the cheat-sheet, in its focus.
    pub tours_card: bool,
    /// The cheat-sheet or the Tours card took the keyboard (`sheet_overlay`), to hand back when it closes.
    sheet_up: bool,
    /// What had the keyboard when the cover went up, so it has it again after (a text field, the viewer).
    restore_focus: Option<FocusHandle>,
    /// The root's own focus. GPUI dispatches a key or an action from the focused element up, and with nothing focused
    /// (or only something on a screen just left) it reaches none of the root's handlers: so the root takes the
    /// keyboard then, and the registry's keys work on every screen.
    focus: FocusHandle,
    /// The screen changed: what had the keyboard is gone with it, so the root takes it on the next frame.
    refocus: bool,
    /// Redraws the cover's clock while hidden; dropped (so stopped) when the cover comes down.
    clock: Option<Task<()>>,
    /// The quick-hide key the keymap holds now, so keys are bound once and again only on a change.
    bound_key: HideKey,
    /// A `prefs.json` write is running; a change meanwhile sets `save_again`, so the latest state is what ends up
    /// on disk and writes never overlap.
    saving: bool,
    /// The sidebar's edge is being dragged: where the pointer was pressed (window x) and the width then, in rem.
    sidebar_drag: Option<(f32, f32)>,
    /// The sidebar's Privacy popover is open.
    pub privacy_open: bool,
    save_again: bool,
    /// Opening the library or its first sync is running; nothing reads through the handle meanwhile.
    pub busy: bool,
    /// A dismissable notice (the key that isn't used).
    pub notice: Option<SharedString>,
    /// A notice for the next open (what a conversion has to say), shown once the library is up.
    pending_notice: Option<SharedString>,
    /// "Updated to <version>" is due: decided once per open (`opened`), gone when dismissed.
    pub whats_new: bool,
    /// What the Key needed screen says about the typed key.
    pub key_message: Option<SharedString>,
    /// A typed passphrase is being tried (Argon2, about half a second): Unlock spins and takes no second press.
    pub unlocking: bool,
    data_dir: Option<PathBuf>,
    /// The start screen's recent rows, as last drawn, for its arrow keys.
    start_rows: Vec<FocusHandle>,
    /// Bumped by every open: an open's (or its sync's) result that isn't the latest is ignored, so overlapping opens
    /// can't leave an older library up.
    generation: u64,
    /// Surprise me's draws: random when shipped; a fixed sequence per window with `test-support`, so a seeded QA walk
    /// replays the same picks.
    chance: u64,
    pub(crate) env: Env,
    /// The key field: made with the window (on the frame that needs it) and let go with it, and made anew whenever
    /// a key was taken from it or the library closed.
    key_input: Option<Entity<InputState>>,
    /// The window while one is open: closing it may keep Mezzotint running in the tray (`background`), with this
    /// state outliving it; reopening attaches a new one.
    window: Option<gpui_kit::AnyWindowHandle>,
    /// A window is being opened (`open_window` finishes later): a second Open or arrival meanwhile raises nothing
    /// rather than opening another.
    opening: bool,
    /// The open window's observers (its bounds, appearance, activation and closing), let go with it.
    window_watch: Vec<Subscription>,
    /// The per-user desktop settings (`desktop.json`): keep running, the plain tray icon.
    pub desktop: crate::background::DesktopPrefs,
    /// Our start-at-login file is there (read at start, changed by Settings' switch).
    pub start_at_login: bool,
    /// The browsers the extension's host is registered with (read at start, changed by Settings' Connect browsers).
    pub browsers: Vec<crate::install::Browser>,
    /// A Connect or Disconnect browsers write is under way.
    pub browsers_writing: bool,
    /// Closing the window ended the app (no tray, the setting off, or no library open).
    pub quitting: bool,
    /// The galleries grid, made once the library is open and synced, kept while it stays open.
    pub galleries: Option<Entity<GalleriesView>>,
    /// The menu bar's checked switches as last set (`refresh_menus`).
    menus_checked: Option<Vec<&'static str>>,
    /// The ☰ menu while it is open (ADR 0028, not on macOS).
    pub app_menu: Option<crate::app_menu::Open>,
    /// This frame draws the window's own title bar, the ☰ button in it (`app_menu::title_bar`).
    title_bar: bool,
    /// The ☰ button's keyboard focus: Esc in the menu it opened comes back here.
    pub menu_focus: FocusHandle,
    /// A press on the ☰ button while its menu was open: that press closed the menu, so its click doesn't open it again.
    menu_press: bool,
    /// The fold button's keyboard focus, shared by the sidebar's fold button and the toolbar's unfold button: a press
    /// keeps the keyboard on the switch as it moves.
    pub fold_focus: FocusHandle,
    /// A press took away a ring that held a folded sidebar out: it stays out until that press's click has acted
    /// (`release_sidebar`), so the click lands on the control under it (the ringed row, the fold button).
    sidebar_held: bool,
    /// Where the ☰ button was drawn last frame (its Show me anchor), for the menu to open above it (below it in a
    /// toolbar, the sidebar folded); none without the button (the viewer), when the menu opens at the window's top
    /// left.
    menu_at: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
    /// A zoom just asked for, said in a toast once the next frame knows how much of it the width allows.
    zoom_said: Option<look::Zoom>,
    /// The galleries grid's events: open a gallery, play a mix.
    open_gallery: Vec<Subscription>,
    /// The picture grid of the gallery or Starred on screen, made when the screen opens and let go when it closes.
    pub pictures: Option<Entity<PicturesView>>,
    /// The picture grid's events (open the viewer) and its changes (a gallery's first picture to view, below).
    grid_watch: Vec<Subscription>,
    /// The viewer over the picture grid, on the grid's shown order.
    pub viewer: Option<Entity<Viewer>>,
    viewer_events: Vec<Subscription>,
    /// Compare what you picked (M47 C3): the survey over a picture grid's picks, drawn over the main area.
    pub survey: Option<Entity<crate::survey_view::SurveyView>>,
    survey_watch: Option<Subscription>,
    /// A viewer to open at the first picture once the grid has listed them, playing or not: Shift+← → went to
    /// another gallery (`Some(false)`), or Play all / a selection's Slideshow (`Some(true)`).
    open_first: Option<bool>,
    /// **Go to gallery**'s picture: the gallery's grid about to be made opens with the keyboard on it, in view.
    go_to: Option<(String, String)>,
    /// A slideshow put the window in full screen, and the person hasn't toggled it since: closing leaves it.
    pub entered_fullscreen: bool,
    /// The window has been seen full screen since the slideshow asked for it. On X11 the new size can come before
    /// the window manager's full-screen state, so "not full screen" only means "left" once it was seen.
    seen_fullscreen: bool,
    /// Thumbnails of a grid let go without a window at hand, dropped from the GPU atlas on the next frame.
    retired: Vec<Arc<RenderImage>>,
    /// The download engine of the open library: started once it has synced, never for a locked one, and shut down
    /// when the library closes or the app quits.
    pub downloads: Option<Arc<Downloads>>,
    /// The Downloads screen, made on the first frame after the engine starts.
    pub downloads_view: Option<Entity<DownloadsView>>,
    downloads_watch: Option<Subscription>,
    /// The Downloads rows read for the sidebar that grows: Sites joins with the first (M46).
    downloads_grow_watch: Option<Subscription>,
    /// What grows the sidebar, asked off the UI thread (`probe_growth`): the one running, stopped only when the
    /// library goes (a stopped hash of pictures keeps nothing, so a newer ask never stops it). None starts under the
    /// cover, but one already running when the cover goes up keeps hashing under it (it shows nothing; what it finds
    /// grows rows drawn once the cover lifts).
    growth_probe: Option<Stop>,
    /// A probe was asked while one ran or under the cover: it runs once more when that lands or the cover lifts.
    probe_again: bool,
    /// Probes that have landed (for the tests).
    probes_landed: usize,
    /// A finished download's Open: its gallery's screen.
    open_gallery_watch: Option<Subscription>,
    /// A failed row's Test on Sites: the Sites screen, its Test box filled.
    test_on_sites_watch: Option<Subscription>,
    /// The Find screen's asks: show it, Esc back to Downloads, Save to Settings.
    find_watch: Option<Subscription>,
    pattern_watch: Option<Subscription>,
    /// Why the engine didn't start (a sealed job or settings file that won't open), shown on the Downloads screen.
    downloads_problem: Option<String>,
    /// What arrived from outside (a `mezzotint://` link, a second launch) and waits, in memory only, for the library
    /// to open and the cover to come down before it goes to the arrivals panel.
    pub inbox: Arrival,
    /// The plain viewer (M48): a picture opened from outside the library ("Open with"), drawn over the screen and
    /// every dialog, under the cover. It holds no library and writes nothing.
    pub loose: Option<Entity<crate::loose_viewer::LooseViewer>>,
    loose_watch: Option<Subscription>,
    /// **Report this site…**'s preview over Downloads (M48), and the focus to give back when it closes. Closed by the
    /// cover (and so the panic key), a lock and a close; let go in `detach`.
    pub report: Option<Entity<crate::report_site::ReportSiteView>>,
    report_watch: Option<Subscription>,
    report_back: Option<FocusHandle>,
    /// A failed row's **Report this site…**: the preview for that download.
    report_row_watch: Option<Subscription>,
    /// How many of the inbox's addresses the Downloads screen has already said can't be acted on (the engine didn't
    /// start), so only new ones take over the screen again.
    stranded: usize,
    /// The open library's lock against a second Mezzotint process (`instance::lock_library`), let go with it.
    library_lock: Option<std::fs::File>,
    /// The Settings screen's sliders and selects, made when it opens and let go when it closes.
    pub settings: Option<SettingsState>,
    /// Settings' values changed under its controls (a reset or its undo): they are made again on the next frame.
    pub(crate) settings_stale: bool,
    /// The Settings page last opened, kept for the session (memory only) so Settings comes back where it was left.
    pub settings_category: settings::Category,
    /// Settings' Security opens Encrypt's dialog on its next paint (the empty Galleries' **Encrypt this library…**).
    pub open_encrypt: Cell<bool>,
    /// The window's light or dark, as the system last reported it: what the System theme follows.
    pub system: WindowAppearance,
    /// When the window last saw a key, a pointer move, a click or a scroll, on the executor's clock.
    last_input: Instant,
    /// Settings › Desktop's writes: one at a time (`flush_desktop`), what is still to write.
    desktop_saving: bool,
    desktop_dirty: bool,
    login_pending: Option<bool>,
    /// The library locked itself and hasn't opened since: whatever screen shows meanwhile (a problem, another
    /// folder's Key needed), no key comes from the environment, `.env` or the plain keychain entry.
    locked: bool,
    /// Why it locked last: the Locked card names it.
    lock_cause: lock::LockCause,
    /// Return in the key field: kept with the field it watches.
    key_enter: Option<Subscription>,
    /// Locks the library after the idle minutes; running only while an encrypted library is open with the idle lock
    /// on, dropped (so stopped) on lock, close or the setting changing, and made again by the next frame.
    idle_watch: Option<Task<()>>,
    /// Kept: any keystroke counts as input for the idle lock.
    _keys_watch: Subscription,
    /// Kept: the computer going to sleep locks the library (when on).
    _sleep_watch: Subscription,
    /// Show me's ring over a named control, until it times out, a click or a key, or the screen changes.
    pub ring: Option<Ring>,
    /// Takes the ring away after `RING_FOR`; replaced by the next Show me.
    ring_timer: Option<Task<()>>,
    /// A guided tour on screen (ADR 0028): memory only, ended by the cover, a lock, the panic key, a narrowing view
    /// and the window's close, each returning to where it began.
    pub tour: Option<crate::tour_view::Touring>,
    /// Engines of libraries let go, shut down one after another before the next engine starts.
    retiring: Arc<Retiring>,
    /// This session's undo and redo, in memory only: dropped on lock and when another library opens.
    pub undo: Undo,
    pub toast: Option<Toast>,
    /// New edits, undos and redos asked for while one runs, run in turn after it: one edit at a time. An undo
    /// pressed during a long set-aside waits for it and then takes it back, rather than doing nothing.
    queued: Vec<(Step, Option<NewEdit>)>,
    /// A Starred smart folder's text, for the Starred grid about to be made.
    pending_query: Option<String>,
    /// The Trash screen, made when it opens and let go when it closes.
    pub trash: Option<Entity<TrashView>>,
    /// The History screen while it shows, and its asks.
    pub history: Option<(Entity<crate::history_view::HistoryView>, Subscription)>,
    /// The Log screen while it shows, and its copies said.
    pub log: Option<(Entity<crate::log_view::LogView>, Subscription)>,
    /// A job row's **Show log**: the download (its id and name) the Log opens on.
    log_for: Option<(String, String)>,
    show_log_watch: Option<Subscription>,
    trash_watch: Option<Subscription>,
    /// Library overview's view, made when the screen opens and let go (its read stopped) when it closes.
    pub stats: Option<Entity<StatsView>>,
    stats_watch: Vec<Subscription>,
    /// Home's view, made when the screen opens and let go (its covers leaving the atlas) when it closes.
    pub home: Option<Entity<crate::home_view::HomeView>>,
    home_watch: Vec<Subscription>,
    /// New pictures' count for its sidebar badge (M47 D2): made once the open library is synced, counted again with
    /// Home's shelves (`refresh_shelves`), let go with the library. Memory only; never in the tray, the dock or the
    /// title.
    pub new_count: Option<Entity<crate::new_pictures::NewCount>>,
    new_count_watch: Option<Subscription>,
    /// The open library's plugin host (ADR 0023), made when first needed and let go with the library.
    #[cfg(feature = "plugins")]
    pub plugin_host: Option<Arc<mezzotint_plugins::host::PluginHost>>,
    /// The Plugins screen, made when it opens and let go when it closes.
    #[cfg(feature = "plugins")]
    pub plugins: Option<Entity<crate::plugins_screen::PluginsView>>,
    /// The plugin directory's list as last fetched (only ever on a click): memory only, kept while the library is
    /// open, let go at a lock or close with the plugin host.
    #[cfg(feature = "plugins")]
    pub directory: Option<Entity<crate::directory_view::Directory>>,
    /// The plugin call under way (one at a time), shown in the banner with **Stop**.
    #[cfg(feature = "plugins")]
    pub plugin_run: Option<crate::plugin_menus::PluginRun>,
    /// Counts runs and stops: a result whose count is no longer the latest was stopped, and is dropped.
    #[cfg(feature = "plugins")]
    plugin_runs: u64,
    /// **Import from** or **Export to**'s chooser, while it shows.
    #[cfg(feature = "plugins")]
    pub choosing: Option<crate::plugin_menus::Choosing>,
    /// The chooser's keyboard: Esc closes it.
    #[cfg(feature = "plugins")]
    chooser_focus: FocusHandle,
    #[cfg(feature = "plugins")]
    plugin_export_watch: Option<Subscription>,
    /// The Duplicates screen: made when it first opens, kept (its list in memory) while the library is open.
    pub duplicates: Option<Entity<DuplicatesView>>,
    duplicates_watch: Vec<Subscription>,
    /// The palette, while it is open; made anew each time.
    pub palette: Option<Palette>,
    /// The tag editor, while it is open (made anew each time), and its close watch.
    pub tag_editor: Option<Entity<TagEditor>>,
    tag_watch: Option<Subscription>,
    /// The tag editor is open over a pass's picture: its Done is folded into the pass, not applied.
    tags_into_pass: bool,
    /// The viewer's pass card is up (`Viewer::pass_card`, followed by the viewer's watch): a dialog for the keys.
    pass_card: bool,
    /// Stops the 30-day purge of the library open now: set by a lock, another open and quitting.
    purge_stop: Arc<AtomicBool>,
    /// Search by look while its switch is on: the indexer, its progress and the loaded model; let go with the
    /// library (lock, close, quit, another folder).
    pub looks: Option<LooksHandle>,
    /// The look search running now (its Stop), and whether it says "Searching…" with a Stop button meanwhile.
    pub looking: Option<(Stop, bool)>,
    /// The open library's collections, read off the UI thread with its galleries grid (as the smart folders are);
    /// none before and with no library. Changed at once when an edit is asked for, read again when edits land.
    pub collections: Option<Vec<mezzotint_core::collections::Collection>>,
    /// Counts reads of the collections: only the newest may land (a test counts them too).
    pub collections_read: u64,
    /// A collection being named in the sidebar (its id, or none for a new one), its field and the field's watch.
    pub collection_naming: Option<(Option<String>, Entity<InputState>, Subscription)>,
    /// Add to collection…'s picker, while open, and its close watch.
    pub collection_picker: Option<(Entity<CollectionPicker>, Subscription)>,
    /// The open library's smart folders, read as the collections are; none until read (or when it won't read).
    pub smart_folders: Option<Vec<SmartFolder>>,
    /// Counts reads of the smart folders: only the newest may land.
    pub smart_read: u64,
    /// New smart folder, Edit conditions or Rename, while open, and its close watch.
    pub smart_dialog: Option<(Entity<SmartDialog>, Subscription)>,
    /// The open library's rules machinery (`rules_run.rs`): its bus, plans and plugin actions waiting.
    pub rules: Option<crate::rules_run::RulesRun>,
    /// Events carried across a conversion's close, for the next open's bus (memory only; a lock drops them).
    pub rules_carried: Vec<mezzotint_core::rules::events::Event>,
    /// The open library's rules, read at open; none until read (or when they won't read: then none run).
    pub rule_list: Option<Vec<mezzotint_core::rules::Rule>>,
    /// Counts reads of the rules: only the newest may land.
    pub rules_read: u64,
    /// The Rules screen while it shows, and its change watch.
    pub rules_view: Option<(Entity<crate::rules_screen::RulesView>, Subscription)>,
    /// The open library's tag groups, read as the collections are; none until read.
    pub tag_groups: Option<Vec<TagGroup>>,
    pub tag_groups_read: u64,
    /// A tag group being renamed in Settings: its id, its field and the field's watch.
    pub tag_group_naming: Option<(String, Entity<InputState>, Subscription)>,
    /// Rename, Merge into… or Move to new gallery, while open, and its close watch.
    pub regroup: Option<(Entity<RegroupDialog>, Subscription)>,
    /// Tests only: the indexer's picture-to-vector stand-in, used instead of the model.
    #[doc(hidden)]
    pub looks_embed: Option<EmbedFn>,
    /// The words tower's stand-in for suggested tags, a test hook (the model's files otherwise).
    pub looks_words: Option<crate::suggest_view::Words>,
    /// The conversion under way, kept while Help is read over it; let go when the library opens again.
    pub converting: Option<Entity<crate::converting::Conversion>>,
    /// The Import screen, made when it first shows and kept (an import may run while another screen is up) until the
    /// library closes.
    pub import: Option<Entity<ImportView>>,
    import_watch: Option<Subscription>,
    /// The Export dialog while it is open; made anew for each export, so its warning shows every time.
    pub export: Option<Entity<ExportView>>,
    export_watch: Option<Subscription>,
    /// What was opened, held until the next write (`SEEN_EVERY`, or the viewer closing); dropped unwritten on lock,
    /// quick-hide and quit.
    pub seen: Arc<SeenWriter>,
    /// Writes what was seen every `SEEN_EVERY` while a library is open.
    seen_timer: Option<Task<()>>,
    /// Where each gallery was left (ADR 0020): read at open, set by a gallery's viewer, written with what was seen
    /// and dropped with it; let go whole on lock and close.
    pub places: Arc<PlaceWriter>,
    /// This session's Surprise me picks, newest last (memory only, let go on lock and close).
    surprised: Vec<String>,
    /// Continue where I was: the viewer to open at this place once the gallery's grid has listed.
    continue_at: Option<Spot>,
    /// The colour picker over these galleries (folder names), while open, and what had the keyboard before.
    pub colour_picker: Option<(Vec<String>, Option<FocusHandle>)>,
    colour_focus: FocusHandle,
    /// Settings › About's update check: the session's part (memory only) and its timer while it may run.
    pub update: crate::about::UpdateState,
    update_watch: Option<Task<()>>,
    /// The rebuild file's scheduled writes (ADR 0031): their state and their timer while a library is open.
    pub rebuild_writes: crate::rebuild_view::Writes,
    rebuild_watch: Option<Task<()>>,
    /// **Open rebuild file…**'s dialog, and its watch.
    pub rebuild: Option<(Entity<crate::rebuild_view::RebuildDialog>, Subscription)>,
    /// Choose folder's **Rebuild from a file…**: the dialog opens once the new library is open and downloading.
    pub rebuild_after_open: bool,
    /// **Try the recovery key…**'s dialog (M46 decision 9), and its watch.
    pub recovery: Option<(Entity<crate::recovery_check::RecoveryDialog>, Subscription)>,
    /// A finished Encrypt or Rotate is reopening the library: the recovery key check is due a week after it opens.
    recovery_after_convert: bool,
    /// The open library has a passphrase, for the recovery banner's words: read off the UI thread at open and each
    /// time Galleries shows (Settings › Security may have set or removed one meanwhile).
    recovery_passphrase: bool,
    /// The licence or the third-party list, in its dialog; where the keyboard was before it opened.
    pub about_text: Option<crate::about::Shown>,
    about_focus: FocusHandle,
    about_back: Option<FocusHandle>,
    pub about_scroll: gpui_kit::UniformListScrollHandle,
    /// The sidebar's scrolled rows and lists: a ring on a row below their fold (a small window, Larger text) brings it
    /// in.
    sidebar_scroll: gpui_kit::ScrollHandle,
    /// Settings' **Clear what I've seen** is asking first.
    pub clear_seen_ask: bool,
    /// **Set up sign-in…**'s card over Downloads, while it shows (memory only).
    pub sign_in_help: Option<crate::sign_in_help::Card>,
    /// What had the keyboard when Clear what I've seen asked: it has it again after the answer.
    clear_seen_back: Option<FocusHandle>,
    /// Delete now… or Empty the Trash… is asking first (ADR 0029): what it would delete for good.
    pub delete_now_ask: Option<mezzotint_core::trash::TrashPick>,
    /// What had the keyboard when Delete now asked.
    delete_now_back: Option<FocusHandle>,
    /// **Keep all the bigger ones…** is asking first: how alike a pair must be, in percent.
    pub keep_bigger_ask: Option<u32>,
    /// What had the keyboard when Keep all the bigger ones asked.
    keep_bigger_back: Option<FocusHandle>,
    /// Start over's dialog (ADR 0028), and its watch.
    pub start_over: Option<(Entity<crate::start_over_view::StartOverDialog>, Subscription)>,
    /// Start over's steps are running: the library is closed and the window says so until they end.
    pub starting_over: bool,
    /// This view, for a seen write (asked for where only `App` is at hand) to refresh what shows `unseen`.
    me: WeakEntity<Self>,
    /// The definition editor while it shows (it holds the engine: let go with it), and the text it opens on, kept
    /// until a frame with a window makes it.
    pub site_editor: Option<Entity<SiteEditor>>,
    editor_seed: Option<EditSite>,
    sites_watch: Option<Subscription>,
    /// The reveal's passphrase prompt (`library.reveal_hidden` with a passphrase set), while it is up.
    pub reveal_prompt: Option<crate::out_of_sight::RevealPrompt>,
    /// Moves each time the view narrows: Settings' Restore and Verify lists are filtered again (their runs go on).
    pub narrowings: u64,
    /// Settings › Security's **Verify the library**, held while the library is open so what it found reaches the
    /// Galleries banner; let go on lock and close.
    pub verify: Option<Entity<crate::security_settings::Verify>>,
    /// The Galleries banner for Verify's findings was dismissed (until the next run).
    pub verify_banner_off: bool,
    /// Settings › Customise: the toolbars whose More-menu rows are shown (memory only, for the session).
    pub more_open: Vec<customise::Place>,
    /// Key needed's **Where Mezzotint looked** is open (the places a key is read from, in order).
    pub key_places_shown: bool,
    /// **Lost the key?** is open, on Key needed or Locked (Locked's only says where the key may be: no delete after a
    /// lock, ADR 0028 amended 2026-12-22).
    pub key_lost_shown: bool,
    /// **Remember on this computer** is ticked: Open or Unlock saves the key that opens the library in the keychain
    /// first (the key a passphrase unwraps, never the passphrase). Memory only, unticked whenever the card comes up.
    pub remember_key: bool,
    /// This library's own keychain entry exists, though it didn't open it: said under **Lost the key?** (read only
    /// when that opens, never after a lock).
    pub key_lost_keychain: bool,
    /// The library on Key needed (or locked) has a passphrase: its field asks for that first. Read when the screen
    /// comes up (`key_needed_for`).
    pub key_passphrase: bool,
    /// **Use the recovery key** pressed: the same field asks for the recovery key (until the screen comes up again).
    pub key_recovery: bool,
    /// What the key field was last told to ask for (its placeholder and name), so a render changes it only once.
    key_field_label: &'static str,
    /// The sidebar beside the viewer: folded away by default so the picture has the window, shown when the owner
    /// brings it back there (`viewer.sidebar`), and remembered for the next viewer this session.
    pub sidebar_in_viewer: bool,
    /// A panic or a screen lock that came while an open, or its engine's start, was still running: what the open
    /// owes it when it lands (`opened`, `start_downloads`).
    interrupted: Option<Interrupted>,
    /// The engine start in flight's pause switch (`start_downloads`), which the panic sets.
    engine_pause: Arc<AtomicBool>,
    /// Copy picture's read and decode, while it runs (let go with the library).
    copying: Option<Task<()>>,
    /// The face pass looking through a blurred gallery, or waiting to check again (`faces_view`): dropped with the
    /// library and by the cover.
    pub face_pass: Option<crate::faces_view::FacePass>,
    /// The face model's download, while it runs, and why the last one failed (Settings › Search by look).
    pub(crate) face_fetch: Option<(
        Arc<mezzotint_core::download::queue::ModelFetch>,
        mezzotint_core::download::Stop,
    )>,
    pub(crate) face_problem: Option<String>,
    /// Upscale's dialog, its run and the model's download (`upscale_view`): let go with the library.
    pub upscale: crate::upscale_view::State,
    /// Make collages' dialog and its make (`collage_view`): let go with the library.
    pub collage: crate::collage_view::State,
    /// The picture Copy picture put on the clipboard last, while it may still be there.
    copied: Option<Copied>,
    /// Copies made this session, never reset (a lock or another library's open neither): `Copied::count`.
    copies: u64,
    /// A copy from the reveal that a narrowing took (`sight_changed`): read off the clipboard once the narrowed view
    /// is drawn (`clear_after_cover`), as the panic does.
    clear_drawn: Option<[u8; 32]>,
    /// Where the screen-lock watch sends what the desktop says (tests send on it too).
    pub screen_events: async_channel::Sender<ScreenEvent>,
    /// Kept: reads `screen_events` into `screen_event`.
    _screen_events: Task<()>,
    /// The desktop's screen-lock watch, while Lock when the screen locks is on; dropping it ends it.
    screen_watch: Option<screen_watch::Watch>,
    /// The tray or menu-bar icon, where the desktop has one.
    tray: Option<Tray>,
    /// Keeps the tray and the Dock's percentage current, tray or not.
    _tick: Task<()>,
}

/// A picture on the clipboard from Copy picture: the digest of what was written, the copy's number (so an older
/// copy's minute never clears a newer one), whether it leaves by itself (copied from an encrypted library), and
/// whether hidden galleries were revealed then (a narrowing takes it).
#[derive(Debug, Clone, Copy)]
struct Copied {
    ours: [u8; 32],
    count: u64,
    keyed: bool,
    revealed: bool,
}

/// What an open hands back: the library, its prefs, the folder's lock, its imported themes and whether `prefs.json`
/// was there (with no galleries, none makes a new library: its sidebar grows with use).
type Opened = (
    Arc<OpenLibrary>,
    Prefs,
    Option<std::fs::File>,
    Vec<crate::themes::Imported>,
    bool,
);

/// A panic or a screen lock that came for the open of `generation` before it (or its engine) landed: a keyed
/// library is locked the moment it opens; with `pause` (the panic's) a plain library's engine starts with its jobs
/// stopped, and one let go meanwhile is stopped before it shuts down; without it, a plain library is covered.
#[derive(Debug, Clone, Copy)]
struct Interrupted {
    generation: u64,
    pause: bool,
}

/// Why an open didn't give a library.
enum OpenFailed {
    Library(LibraryError),
    /// Another Mezzotint process has it open.
    Busy,
}

impl From<LibraryError> for OpenFailed {
    fn from(e: LibraryError) -> Self {
        Self::Library(e)
    }
}

impl From<LibraryBusy> for OpenFailed {
    fn from(_: LibraryBusy) -> Self {
        Self::Busy
    }
}

/// The Downloads screen's note when downloading didn't start but addresses arrived.
#[must_use]
pub fn stranded_note(addresses: usize) -> Option<String> {
    match addresses {
        0 => None,
        1 => Some("1 address arrived; it can be downloaded once downloading starts.".into()),
        n => Some(format!(
            "{n} addresses arrived; they can be downloaded once downloading starts."
        )),
    }
}

/// A bounds change against the full screen a slideshow entered: `(entered, seen)` after it. Full screen seen is
/// remembered; not full screen clears `entered` (left some other way) only once full screen was seen, since an X11
/// window manager can send the new size before it reports the window full screen.
#[must_use]
pub fn fullscreen_seen(entered: bool, seen: bool, fullscreen: bool) -> (bool, bool) {
    match (fullscreen, seen) {
        (true, _) => (entered, entered),
        (false, true) => (false, false),
        (false, false) => (entered, false),
    }
}

/// The sidebar row that grows when `screen` is visited (M46): the rows a new library's sidebar doesn't start with.
fn row_of_screen(screen: &Screen) -> Option<&'static str> {
    Some(match screen {
        Screen::NewPictures => "nav.new",
        Screen::Overview => "nav.overview",
        Screen::Sites | Screen::SiteEditor(_) => "nav.sites",
        Screen::Trash => "nav.trash",
        Screen::Duplicates => "nav.duplicates",
        Screen::Rules => "nav.rules",
        #[cfg(feature = "plugins")]
        Screen::Plugins => "nav.plugins",
        _ => return None,
    })
}

/// The screen to open on for `want` (`customise::start` with every place assumed there): None for Galleries, and for
/// a collection or smart folder that is gone. Reads the lists from disk: off the UI thread.
fn start_screen(lib: &OpenLibrary, want: StartScreen) -> Option<Screen> {
    match want {
        // with no galleries Home has nothing to show: Galleries' empty state offers samples and Import
        StartScreen::Home => lib.galleries().is_ok_and(|g| !g.is_empty()).then_some(Screen::Home),
        StartScreen::Starred => Some(Screen::Starred),
        StartScreen::Downloads => Some(Screen::Downloads),
        StartScreen::Collection { id } => lib
            .collections()
            .is_ok_and(|l| l.iter().any(|c| c.id == id))
            .then_some(Screen::Collection(id)),
        // a pictures folder opens on its grid with its text (a Starred one on Starred, its text left out)
        StartScreen::Smart { id } => {
            lib.smart_folders()
                .ok()?
                .into_iter()
                .find(|f| f.id == id)
                .map(|f| match f.place {
                    SmartPlace::Galleries => Screen::SmartFolder(id),
                    SmartPlace::Pictures => Screen::Search(f.query),
                    SmartPlace::Starred => Screen::Starred,
                })
        }
        StartScreen::Galleries | StartScreen::Last => None,
    }
}

/// The Save beside a search's label (its toast and undo entry); its failure reads "Couldn't save the search".
const SAVED_AS_SMART: &str = "Saved the search as a smart folder";

/// How often the tray and the Dock read the app's state.
const TRAY_EVERY: Duration = Duration::from_secs(1);

/// How long `--background` waits for a panel to show the tray before it opens the window instead (at login the
/// panel may come up after Mezzotint).
pub const PANEL_WAIT: Duration = Duration::from_secs(10);

/// Applies the tray's clicks as they come, window or not, until the channel goes.
pub fn follow_tray(rx: async_channel::Receiver<tray::Command>, app: Entity<MezzotintApp>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Ok(command) = rx.recv().await {
            app.update(cx, |app, cx| app.tray_command(command, cx));
        }
    })
    .detach();
}

/// Hands what arrives on the socket (a later launch, `mezzotint-cli download`) to `app` as it comes (`arrive`).
pub fn follow_socket(rx: async_channel::Receiver<Vec<String>>, app: Entity<MezzotintApp>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Ok(message) = rx.recv().await {
            // up to 1 MiB of text: parsed off the UI thread so a big one can't stall a frame
            let arrival = cx
                .background_spawn(async move { crate::send::parse_args(&message) })
                .await;
            cx.update(|cx| arrive(&app, arrival, cx));
        }
    })
    .detach();
}

/// Something arrived from outside. With the window open, `receive` as always. With it closed the window opens
/// (unless quick-hide's cover is up: under it nothing comes forward), and the addresses wait in the inbox for the
/// arrivals panel, where nothing starts without a click.
pub fn arrive(app: &Entity<MezzotintApp>, a: Arrival, cx: &mut App) {
    if let Some(window) = app.read(cx).window {
        let held = std::rc::Rc::new(std::cell::RefCell::new(Some(a)));
        let taken = held.clone();
        let handle = app.clone();
        let done = window.update(cx, move |_, window, cx| {
            if let Some(a) = taken.borrow_mut().take() {
                handle.update(cx, |app, cx| app.receive(a, window, cx));
            }
        });
        // a window that went away under us: the addresses wait in the inbox, never dropped
        if done.is_err()
            && let Some(a) = held.borrow_mut().take()
        {
            app.update(cx, |app, _| app.inbox.merge(a));
        }
        return;
    }
    let show = app.update(cx, |app, cx| {
        app.inbox.merge(a);
        cx.notify();
        !app.hidden
    });
    if show && let Some(opening) = open_or_raise(app, false, cx) {
        opening.detach();
    }
}

/// Brings the window to the front, opening one around `app` when it was closed: the owner's own doing (the tray's
/// Open, macOS's Dock icon, the first window), which counts as input for auto-lock. What arrives from outside opens
/// it through `arrive`, which doesn't. When a window is being opened, the task says whether it opened (gpui-kit 0.13
/// opens it later, so `window_open` is still false on return).
pub fn show_window(app: &Entity<MezzotintApp>, cx: &mut App) -> Option<Task<bool>> {
    open_or_raise(app, true, cx)
}

fn open_or_raise(app: &Entity<MezzotintApp>, owner: bool, cx: &mut App) -> Option<Task<bool>> {
    if owner {
        app.update(cx, |app, cx| app.last_input = cx.background_executor().now());
    }
    let mut opening = None;
    if let Some(window) = app.read(cx).window {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    } else if !app.read(cx).opening {
        app.update(cx, |app, _| app.opening = true);
        let built = app.clone();
        let opened = gpui_kit::open_window(window_options(), cx, move |window, cx| {
            built.update(cx, |app, cx| app.attach(window, cx));
            built
        });
        let app = app.clone();
        opening = Some(cx.spawn(async move |cx| {
            let failed = opened.await.is_err();
            app.update(cx, |app, _| app.opening = false);
            if failed {
                eprintln!("mezzotint: the window didn't open");
            }
            !failed
        }));
    }
    cx.activate(true);
    opening
}

/// `--background` (start at login): no window while a panel shows the tray, so a library that opens without asking
/// runs its downloads unseen and one that needs a typed key waits for Open. With no panel within `PANEL_WAIT`
/// there would be no way to the window, so it opens.
pub fn start_windowless(app: Entity<MezzotintApp>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let step = Duration::from_millis(250);
        let mut waited = Duration::ZERO;
        loop {
            let shown = app.read_with(cx, |app, _| app.tray.as_ref().is_some_and(Tray::shown));
            if shown {
                return;
            }
            if waited >= PANEL_WAIT {
                if let Some(opening) = cx.update(|cx| show_window(&app, cx)) {
                    opening.await;
                }
                return;
            }
            cx.background_executor().timer(step).await;
            waited += step;
        }
    })
    .detach();
}

/// The app state `main` keeps for the whole run: the window may close and Mezzotint run on (and macOS's Dock icon
/// opens it again).
pub struct MainApp(pub Entity<MezzotintApp>);

impl gpui_kit::Global for MainApp {}

/// The app's key bindings, in the library so the tests bind exactly what `main` does.
pub fn bind_keys(cx: &mut App) {
    actions::learn_field_keys(cx);
    let keys = actions::bindings(cx);
    cx.bind_keys(keys);
    cx.bind_keys(actions::hide_bindings(HideKey::default()));
    // app-level, so always available: under the cover too, and before a library opens
    cx.on_action(|_: &Quit, cx| cx.quit());
}

#[must_use]
pub fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.into()),
            // on macOS the bars are the title bar (`chrome::UNIFIED`)
            appears_transparent: chrome::UNIFIED,
            traffic_light_position: chrome::UNIFIED.then(|| gpui_kit::point(chrome::LIGHTS_AT.0, chrome::LIGHTS_AT.1)),
        }),
        // on Linux the window draws its own title bar with the ☰ menu in it, where the desktop allows
        // (`app_menu::title_bar`); otherwise the window manager's bar stays
        window_decorations: cfg!(target_os = "linux").then_some(gpui_kit::WindowDecorations::Client),
        // matches the window to the desktop entry (StartupWMClass) and its icon on Wayland and X11
        app_id: Some(crate::install::SCHEME.into()),
        // the frosted sidebar's blur (`warmth::FROSTED`); the root paints everything else opaque
        window_background: if crate::warmth::FROSTED {
            gpui_kit::WindowBackgroundAppearance::Blurred
        } else {
            gpui_kit::WindowBackgroundAppearance::Opaque
        },
        // X11 shows this in the title bar and task switcher before (or without) an installed desktop entry
        icon: image::load_from_memory(crate::install::WINDOW_ICON)
            .ok()
            .map(|i| Arc::new(i.to_rgba8())),
        ..Default::default()
    }
}

/// Tests: an in-memory keychain in place of the platform's (the test platform's keeps nothing), by entry URL.
#[cfg(feature = "test-support")]
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct MemoryKeychain(pub Arc<std::sync::Mutex<std::collections::HashMap<String, Zeroizing<Vec<u8>>>>>);
#[cfg(feature = "test-support")]
impl gpui_kit::Global for MemoryKeychain {}

/// Tests: the key the presence-checked keychain item hands over (`unlock::read`), which the test platform has none of.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub struct PresenceItem(pub Zeroizing<String>);
#[cfg(feature = "test-support")]
impl gpui_kit::Global for PresenceItem {}

/// The in-memory keychain a test put in place, if any; a shipped window always has none.
#[cfg(feature = "test-support")]
fn memory_keychain(cx: &mut AsyncApp) -> Option<MemoryKeychain> {
    cx.update(|cx| cx.try_global::<MemoryKeychain>().cloned())
}

#[cfg(not(feature = "test-support"))]
fn memory_keychain(_: &mut AsyncApp) -> Option<NoKeychain> {
    None
}

/// Stands in for `MemoryKeychain` in a shipped window: never made.
#[cfg(not(feature = "test-support"))]
struct NoKeychain(Arc<std::sync::Mutex<std::collections::HashMap<String, Zeroizing<Vec<u8>>>>>);

/// This library's entry under `base` (`startup::keychain_url`), worked out off the UI thread.
pub(crate) async fn chain_url(base: &'static str, data_dir: &Path, make: bool, cx: &mut AsyncApp) -> Option<String> {
    let d = data_dir.to_path_buf();
    cx.background_spawn(async move { startup::keychain_url(base, &d, make) })
        .await
}

/// The library key's keychain entry, this library's own.
pub(crate) async fn read_keychain(data_dir: &Path, cx: &mut AsyncApp) -> Option<Zeroizing<String>> {
    read_keychain_for(KEYCHAIN_URL, data_dir, cx).await
}

/// This library's entry under `base`. When it has none (no id yet, or a copied or moved folder whose id was made
/// for another folder), the entries it may have had elsewhere are tried: its earlier ids'. A key from there is
/// used only when it opens this library (`key-check`, or `key-check-next` for a next key), and is then copied into
/// this library's own entry; the entry it came from is never changed or removed (another library may need it).
pub(crate) async fn read_keychain_for(
    base: &'static str,
    data_dir: &Path,
    cx: &mut AsyncApp,
) -> Option<Zeroizing<String>> {
    if let Some(url) = chain_url(base, data_dir, false, cx).await
        && let Some(v) = read_keychain_at(&url, cx).await
    {
        return Some(v);
    }
    let d = data_dir.to_path_buf();
    let elsewhere = cx
        .background_spawn(async move { startup::keychain_fallbacks(base, &d) })
        .await;
    for url in elsewhere {
        let Some(v) = read_keychain_at(&url, cx).await else {
            continue;
        };
        let (d, t) = (data_dir.to_path_buf(), v.clone());
        let fits = cx
            .background_spawn(async move { startup::opens_as(base, &d, &t) })
            .await;
        if !fits {
            continue;
        }
        if let Some(own) = chain_url(base, data_dir, true, cx).await
            && !write_keychain_at(&own, v.as_bytes(), cx).await
        {
            eprintln!("mezzotint: the keychain didn't take the key under this library's own entry");
        }
        return Some(v);
    }
    None
}

/// A keychain entry's value, or none: an error there is no key, logged without the secret or the error's text.
pub(crate) async fn read_keychain_at(url: &str, cx: &mut AsyncApp) -> Option<Zeroizing<String>> {
    let memory = memory_keychain(cx);
    let read = match memory {
        Some(m) => Ok(m
            .0
            .lock()
            .ok()
            .and_then(|m| m.get(url).map(|b| (String::new(), b.to_vec())))),
        None => cx.update(|cx| cx.read_credentials(url)).await,
    };
    match read.map(|o| o.map(|(_, b)| Zeroizing::new(b))) {
        Ok(Some(bytes)) => std::str::from_utf8(&bytes).ok().map(|s| Zeroizing::new(s.to_string())),
        Ok(None) => None,
        Err(_) => {
            eprintln!("mezzotint: the keychain didn't answer; going on without it");
            None
        }
    }
}

/// Tests: the in-memory keychain's writes wait while this is set (a keychain behind an unlock prompt), on the
/// executor's clock.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static KEYCHAIN_WAITS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Writes a keychain entry; whether the keychain took it.
pub(crate) async fn write_keychain_at(url: &str, secret: &[u8], cx: &mut AsyncApp) -> bool {
    if let Some(m) = memory_keychain(cx) {
        #[cfg(feature = "test-support")]
        while KEYCHAIN_WAITS.load(Ordering::SeqCst) {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(10))
                .await;
        }
        #[cfg(feature = "test-support")]
        if crate::converting::KEYCHAIN_FORGETS_MAIN.load(Ordering::SeqCst)
            && url.starts_with(&format!("{KEYCHAIN_URL}/"))
        {
            return true;
        }
        return m
            .0
            .lock()
            .map(|mut m| m.insert(url.into(), Zeroizing::new(secret.to_vec())))
            .is_ok();
    }
    let url = url.to_string();
    cx.update(|cx| cx.write_credentials(&url, KEYCHAIN_USER, secret))
        .await
        .is_ok()
}

/// Removes a keychain entry (best effort).
pub(crate) async fn delete_keychain_at(url: &str, cx: &mut AsyncApp) {
    if let Some(m) = memory_keychain(cx) {
        if let Ok(mut m) = m.0.lock() {
            m.remove(url);
        }
        return;
    }
    let url = url.to_string();
    let _ = cx.update(|cx| cx.delete_credentials(&url)).await;
}

/// Writes a key that opens the library to the keychain, and to the item that opens it after an auto-lock where the
/// OS checks the person first. A refusal is logged without the secret; the library opens with the key anyway.
/// Whether the keychain took it.
pub(crate) async fn save_key_in_keychain(data_dir: &Path, key: &Key, cx: &mut AsyncApp) -> bool {
    let text = key.to_text();
    let Some(url) = chain_url(KEYCHAIN_URL, data_dir, true, cx).await else {
        eprintln!("mezzotint: the library's id couldn't be made; the key isn't saved in the keychain");
        return false;
    };
    let saved = write_keychain_at(&url, text.as_bytes(), cx).await;
    if !saved {
        eprintln!("mezzotint: the keychain didn't take the key; opening with it anyway");
    }
    if crate::unlock::available()
        && cx
            .background_spawn(async move { crate::unlock::save(&text) })
            .await
            .is_err()
    {
        eprintln!("mezzotint: the keychain didn't take the key for unlocking after a lock");
    }
    saved
}

/// Tests: how many times the window was minimised (the test platform can't minimise a window).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static MINIMISED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn minimise(window: &mut Window) {
    // Replaced whole under `test-support`: the test platform's `minimize_window` is `unimplemented!()`. Only the
    // dev-dependency turns the feature on (`test_support_test_only`), so a shipped window always minimises; nextest
    // runs each test in its own process, so the global count is per test.
    #[cfg(feature = "test-support")]
    {
        let _ = window;
        MINIMISED.fetch_add(1, Ordering::SeqCst);
    }
    #[cfg(not(feature = "test-support"))]
    window.minimize_window();
}

/// The panic's clipboard step. Reading the clipboard can wait on another program (seconds on X11, when another
/// program holds it), so it runs only once the cover is drawn: a next-frame callback runs before that frame's draw,
/// so the read waits for the frame after. A window that draws no frame (minimised first) reads after `COVER_WAIT`.
fn clear_after_cover(ours: [u8; 32], window: &Window, cx: &mut App) {
    let left = Rc::new(Cell::new(Some(ours)));
    let clear = |left: &Cell<Option<[u8; 32]>>, cx: &mut App| {
        if let Some(ours) = left.take() {
            clipboard::clear_if_ours(cx, &ours);
        }
    };
    let l = left.clone();
    window.on_next_frame(move |window, _| window.on_next_frame(move |_, cx| clear(&l, cx)));
    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.background_executor().timer(clipboard::COVER_WAIT).await;
        cx.update(|cx| clear(&left, cx));
    })
    .detach();
}

impl MezzotintApp {
    /// The app's state, with no window yet (`attach` gives it one; `--background` may never). It opens the library
    /// it finds, as the window would.
    #[allow(clippy::too_many_lines)] // the watchers, then one line per field in the order the struct lists them
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let found = startup::data_dir(&|k: &str| env(k), remembered_data_dir(&|k: &str| env(k)));
        // a dev build's usage diary, only with MEZZOTINT_DIARY=1 (nothing without the `diary` feature)
        crate::diary::start(cx);
        // quick-hide works from every screen, with or without focus, so it is an app-level action
        let this = cx.weak_entity();
        App::on_action(cx, move |_: &QuickHide, cx: &mut App| {
            let _ = this.update(cx, Self::toggle_hidden);
        });
        // the panic key too, with or without a window: the cover goes up in the key's own update, and the other
        // steps run right after it, with the window open then (if any), looked up then: one closed and opened again
        // since is a new window
        let this = cx.weak_entity();
        App::on_action(cx, move |_: &Panic, cx: &mut App| {
            let _ = this.update(cx, Self::cover);
            let this = this.clone();
            cx.defer(move |cx| {
                let _ = this.update(cx, Self::panic);
            });
        });
        // the plugins' offers are read again after every change on the Plugins screen: the decoders, the site hook and
        // `net`'s engine follow them (ADR 0025)
        #[cfg(feature = "plugins")]
        cx.observe_global::<crate::plugin_menus::Offers>(Self::sync_plugin_ports)
            .detach();
        // read with or without a window: with Mezzotint in the tray, a screen lock locks the library too
        let (screen_events, events) = async_channel::unbounded::<ScreenEvent>();
        let screen_events_task = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |app, cx| app.screen_event(event, cx)).is_err() {
                    return;
                }
            }
        });
        // jobs that are running are saved as queued, to resume on the next start
        // The future's first poll comes after GPUI has closed the windows, so the wait for running jobs to stop
        // never shows as a frozen window; it runs to the end however long that is, so every job is saved.
        cx.on_app_quit(|app: &mut Self, cx| {
            // what was seen since the last write goes unwritten (a write under way ends: `settle` waits for it)
            app.seen.drop_pending();
            app.places.forget();
            app.retire_plugins(cx);
            app.purge_stop.store(true, Ordering::Relaxed);
            app.looks = None;
            app.screen_watch = None;
            crate::dock::clear();
            crate::converting::clear_copied_key(cx);
            if app.copied.is_some_and(|c| c.keyed) {
                app.clear_copied(cx);
            }
            if let Some(dl) = app.downloads.take() {
                app.retiring.push(dl);
            }
            let retiring = app.retiring.clone();
            let export = app.export.as_ref().map(|e| e.read(cx).stop_for_quit());
            async move {
                drop(retiring.settle());
                // a stopped export removes its `.part` before the process ends
                if let Some(one) = export {
                    drop(one.lock());
                }
            }
        })
        .detach();
        let system = cx.window_appearance();
        let keys_watch = cx.observe_keystrokes(|app: &mut Self, _, _, cx| app.key_seen(cx));
        // GPUI gives the process little time before suspend: this only locks, and the engine's shutdown finishes
        // on wake if it must. With or without a window.
        let this = cx.weak_entity();
        let sleep_watch = cx.on_system_sleep(move |cx| {
            let _ = this.update(cx, Self::system_sleep);
        });
        // nothing sealed can be read before the library opens, so until then the look is the default one
        look::apply(Look::default(), system, cx);
        let desktop = crate::background::load(&|k: &str| env(k));
        let start_at_login = crate::background::starts_at_login(&|k: &str| env(k));
        let browsers = crate::install::browsers_connected(&|k: &str| env(k));
        let mut app = MezzotintApp {
            screen: Screen::Galleries,
            library: None,
            prefs: Prefs::default(),
            hidden: false,
            cheat_sheet: false,
            cheat: None,
            sheet_focus: cx.focus_handle(),
            sheet_return: None,
            tours_card: false,
            sheet_up: false,
            restore_focus: None,
            focus: cx.focus_handle(),
            refocus: false,
            clock: None,
            bound_key: HideKey::default(),
            saving: false,
            sidebar_drag: None,
            privacy_open: false,
            save_again: false,
            busy: false,
            notice: None,
            pending_notice: None,
            whats_new: false,
            key_message: None,
            data_dir: None,
            start_rows: Vec::new(),
            generation: 0,
            chance: if cfg!(feature = "test-support") {
                0x9e37_79b9_7f4a_7c15
            } else {
                rand::random()
            },
            env,
            key_input: None,
            window: None,
            opening: false,
            window_watch: Vec::new(),
            desktop,
            start_at_login,
            browsers,
            browsers_writing: false,
            quitting: false,
            unlocking: false,
            galleries: None,
            open_gallery: Vec::new(),
            pictures: None,
            grid_watch: Vec::new(),
            viewer: None,
            viewer_events: Vec::new(),
            survey: None,
            survey_watch: None,
            open_first: None,
            go_to: None,
            entered_fullscreen: false,
            seen_fullscreen: false,
            retired: Vec::new(),
            downloads: None,
            downloads_view: None,
            downloads_watch: None,
            downloads_grow_watch: None,
            growth_probe: None,
            probe_again: false,
            probes_landed: 0,
            open_gallery_watch: None,
            test_on_sites_watch: None,
            find_watch: None,
            pattern_watch: None,
            downloads_problem: None,
            retiring: Arc::default(),
            inbox: Arrival::default(),
            loose: None,
            report: None,
            report_watch: None,
            report_back: None,
            report_row_watch: None,
            loose_watch: None,
            stranded: 0,
            library_lock: None,
            menus_checked: None,
            app_menu: None,
            title_bar: false,
            menu_focus: cx.focus_handle(),
            menu_press: false,
            fold_focus: cx.focus_handle(),
            sidebar_held: false,
            menu_at: None,
            zoom_said: None,
            settings: None,
            settings_stale: false,
            settings_category: settings::Category::default(),
            back_to: None,
            trail_back: Vec::new(),
            trail_fwd: Vec::new(),
            stepping: false,
            screen_moves: 0,
            #[cfg(target_os = "macos")]
            lights_at: None,
            zoom_in: None,
            from_root: None,
            open_encrypt: Cell::new(false),
            system,
            last_input: cx.background_executor().now(),
            desktop_saving: false,
            desktop_dirty: false,
            login_pending: None,
            locked: false,
            lock_cause: lock::LockCause::Manual,
            key_enter: None,
            idle_watch: None,
            _keys_watch: keys_watch,
            _sleep_watch: sleep_watch,
            ring: None,
            ring_timer: None,
            tour: None,
            undo: Undo::default(),
            toast: None,
            queued: Vec::new(),
            pending_query: None,
            trash: None,
            history: None,
            log: None,
            log_for: None,
            show_log_watch: None,
            trash_watch: None,
            duplicates: None,
            duplicates_watch: Vec::new(),
            stats: None,
            stats_watch: Vec::new(),
            home: None,
            home_watch: Vec::new(),
            new_count: None,
            new_count_watch: None,
            #[cfg(feature = "plugins")]
            plugin_host: None,
            #[cfg(feature = "plugins")]
            plugins: None,
            #[cfg(feature = "plugins")]
            directory: None,
            #[cfg(feature = "plugins")]
            plugin_run: None,
            #[cfg(feature = "plugins")]
            plugin_runs: 0,
            #[cfg(feature = "plugins")]
            choosing: None,
            #[cfg(feature = "plugins")]
            chooser_focus: cx.focus_handle(),
            #[cfg(feature = "plugins")]
            plugin_export_watch: None,
            palette: None,
            tag_editor: None,
            tag_watch: None,
            tags_into_pass: false,
            pass_card: false,
            collections: None,
            collections_read: 0,
            collection_naming: None,
            collection_picker: None,
            smart_folders: None,
            smart_read: 0,
            smart_dialog: None,
            rules: None,
            rules_carried: Vec::new(),
            rule_list: None,
            rules_read: 0,
            rules_view: None,
            tag_groups: None,
            tag_groups_read: 0,
            tag_group_naming: None,
            regroup: None,
            purge_stop: Arc::default(),
            looks: None,
            looks_embed: None,
            looks_words: None,
            looking: None,
            converting: None,
            import: None,
            import_watch: None,
            site_editor: None,
            editor_seed: None,
            sites_watch: None,
            export: None,
            export_watch: None,
            seen: Arc::default(),
            seen_timer: None,
            places: Arc::default(),
            surprised: Vec::new(),
            continue_at: None,
            colour_picker: None,
            colour_focus: cx.focus_handle(),
            update: crate::about::UpdateState::default(),
            update_watch: None,
            rebuild_writes: crate::rebuild_view::Writes::default(),
            rebuild_watch: None,
            rebuild: None,
            recovery: None,
            recovery_after_convert: false,
            recovery_passphrase: false,
            rebuild_after_open: false,
            about_text: None,
            about_focus: cx.focus_handle(),
            about_back: None,
            about_scroll: gpui_kit::UniformListScrollHandle::new(),
            sidebar_scroll: gpui_kit::ScrollHandle::new(),
            clear_seen_ask: false,
            sign_in_help: None,
            clear_seen_back: None,
            delete_now_ask: None,
            delete_now_back: None,
            keep_bigger_ask: None,
            keep_bigger_back: None,
            start_over: None,
            starting_over: false,
            me: cx.weak_entity(),
            reveal_prompt: None,
            screen_events,
            _screen_events: screen_events_task,
            screen_watch: None,
            narrowings: 0,
            verify: None,
            verify_banner_off: false,
            key_places_shown: false,
            remember_key: false,
            key_lost_shown: false,
            key_lost_keychain: false,
            key_passphrase: false,
            key_recovery: false,
            key_field_label: RECOVERY_PLACEHOLDER,
            more_open: Vec::new(),
            sidebar_in_viewer: false,
            interrupted: None,
            engine_pause: Arc::default(),
            copying: None,
            face_pass: None,
            face_fetch: None,
            face_problem: None,
            upscale: crate::upscale_view::State::default(),
            collage: crate::collage_view::State::default(),
            copied: None,
            copies: 0,
            clear_drawn: None,
            tray: None,
            // ponytail: one wake a second for the whole run, downloads or not; tie it to the engine's own progress
            // events if that wake ever matters
            _tick: cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(TRAY_EVERY).await;
                    if this.update(cx, |app, cx| app.refresh_tray(cx)).is_err() {
                        return;
                    }
                }
            }),
        };
        // where a row's address menu runs its actions (`addresses`)
        cx.set_global(crate::addresses::Root(app.focus.clone()));
        match found {
            DataDir::Found(dir) => app.open(dir, cx),
            DataDir::Ask { suggestion } => app.screen = app.start(None, true, suggestion),
        }
        app
    }

    /// A window for this state: its observers, its appearance, and the keyboard on the screen (made on its first
    /// frame, as every screen's views are). The screen is the one the window closed on, rebuilt.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        // left full screen some other way (the window manager, the OS's own key): closing must not toggle it back on
        let bounds = cx.observe_window_bounds(window, |app: &mut Self, window, _| {
            (app.entered_fullscreen, app.seen_fullscreen) =
                fullscreen_seen(app.entered_fullscreen, app.seen_fullscreen, window.is_fullscreen());
        });
        // the System theme follows the desktop live
        let appearance = cx.observe_window_appearance(window, |app: &mut Self, window, cx| {
            app.system_appearance(window.appearance(), cx);
        });
        // the moment the window goes to the back counts as the last input, so a slideshow that held the idle lock
        // off in front locks exactly the idle minutes after
        let activation = cx.observe_window_activation(window, |app: &mut Self, window, cx| {
            if !window.is_window_active() {
                app.last_input = cx.background_executor().now();
            }
        });
        let (id, this) = (window.window_handle().window_id(), cx.weak_entity());
        let closed = cx.on_window_closed(move |cx, closed| {
            if closed == id {
                let _ = this.update(cx, Self::window_closed);
            }
        });
        self.window_watch = vec![bounds, appearance, activation, closed];
        // Hide from screen sharing is per NSWindow, and a window opened again is a new one: set now, and again on
        // its first frame, when it is surely among the app's windows
        let hide = self.prefs.privacy.hide_from_sharing;
        crate::sharing::apply(hide);
        window.on_next_frame(move |_, _| crate::sharing::apply(hide));
        self.system_appearance(window.appearance(), cx);
        self.refocus = true;
        self.refresh_tray(cx);
        cx.notify();
    }

    /// The window closed: Mezzotint runs on in the tray when `background::keep_running` says so (what the window
    /// drew is let go), else the app quits, as closing always did.
    fn window_closed(&mut self, cx: &mut Context<Self>) {
        let tray = self.tray.as_ref().is_some_and(Tray::shown);
        if crate::background::keep_running(tray, self.desktop.keep_running, self.library.is_some()) {
            self.detach(cx);
        } else {
            self.quitting = true;
            cx.quit();
        }
    }

    /// Lets go of what the window drew: the grids, the viewer, their thumbnails and atlas images, the screens' views,
    /// menus, dialogs and the key field. The library, the engine and its subscriptions, the look indexer, an import
    /// or export under way and auto-lock's idle timer stay. Arrivals waiting in the panel go back to the inbox, to
    /// show again when the window does. A reveal ends here, and an encrypted library's copied picture leaves.
    pub fn detach(&mut self, cx: &mut Context<Self>) {
        // a tour ends with its window, back where it began
        self.end_tour(true, cx);
        // a reveal and its passphrase prompt end with the window, as they did when closing quit (ADR 0019's "close"):
        // the tray's Open asks nothing. A picture copied from an encrypted library leaves the clipboard, as quitting
        // took it; one copied during the reveal leaves now, with no frame to wait for
        self.reveal_prompt = None;
        self.set_reveal(false, cx);
        if self.encrypted() {
            self.clear_copied(cx);
        } else if let Some(ours) = self.clear_drawn.take() {
            clipboard::clear_if_ours(cx, &ours);
        }
        self.window = None;
        self.app_menu = None;
        self.window_watch.clear();
        self.panel_to_inbox(cx);
        // the plain viewer and a picture waiting for it go with the window, as does Report this site…'s preview
        self.retire_loose(cx);
        self.retire_report();
        self.report_row_watch = None;
        // the viewer and the definition editor's unsaved text aren't rebuilt: the window comes back on Galleries
        if self.viewer.is_some() || matches!(self.screen, Screen::SiteEditor(_)) {
            self.screen = Screen::Galleries;
        }
        self.entered_fullscreen = false;
        self.seen_fullscreen = false;
        self.retire_grid(cx);
        self.retire_views(cx);
        self.downloads_watch = None;
        self.downloads_grow_watch = None;
        self.open_gallery_watch = None;
        self.show_log_watch = None;
        self.log = None;
        self.test_on_sites_watch = None;
        self.find_watch = None;
        self.pattern_watch = None;
        self.sites_watch = None;
        self.site_editor = None;
        self.editor_seed = None;
        self.downloads_view = None;
        self.cheat_sheet = false;
        self.cheat = None;
        self.sheet_return = None;
        self.tours_card = false;
        self.sheet_up = false;
        self.restore_focus = None;
        self.colour_picker = None;
        self.clear_seen_ask = false;
        self.sign_in_help = None;
        self.delete_now_ask = None;
        self.keep_bigger_ask = None;
        self.about_text = None;
        self.key_input = None;
        // the atlas went with the window
        self.retired.clear();
        self.refresh_tray(cx);
    }

    /// The window is open.
    #[must_use]
    pub fn window_open(&self) -> bool {
        self.window.is_some()
    }

    /// The open window, if any.
    #[must_use]
    pub fn window(&self) -> Option<gpui_kit::AnyWindowHandle> {
        self.window
    }

    /// The key field (made with the window's first frame on a screen that shows it).
    ///
    /// # Panics
    /// With no window: there is no field then.
    /// Makes the key field anew; Return in it does what the card's main button does (Unlock after a lock, else Try
    /// again).
    fn new_key_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.key_field_label = self.key_label();
        let input = key_field(self.key_field_label, window, cx);
        self.key_enter = Some(cx.subscribe_in(
            &input,
            window,
            |app, _, e: &gpui_kit::component::input::InputEvent, window, cx| {
                if matches!(e, gpui_kit::component::input::InputEvent::PressEnter { .. }) {
                    match app.screen {
                        Screen::KeyNeeded { after_lock: true, .. } => app.unlock(window, cx),
                        Screen::KeyNeeded { .. } => app.try_again(window, cx),
                        _ => {}
                    }
                }
            },
        ));
        self.key_input = Some(input);
    }

    /// What the key field asks for: the passphrase when the library has one, else (or after **Use the recovery
    /// key**) the recovery key. The field takes either whatever it says ("one field, one answer").
    #[must_use]
    pub fn key_label(&self) -> &'static str {
        if self.key_passphrase && !self.key_recovery {
            PASSPHRASE_PLACEHOLDER
        } else {
            RECOVERY_PLACEHOLDER
        }
    }

    /// Key needed (or the lock) is coming up for `data_dir`: whether it has a passphrase, read once here (a plain
    /// file, readable without the key), and the field back to asking for it.
    fn key_needed_for(&mut self, data_dir: &Path) {
        self.key_passphrase =
            mezzotint_core::passphrase::has_passphrase(&data_dir.join(mezzotint_core::paths::OWN_DIR));
        self.key_recovery = false;
        self.key_lost_shown = false;
        self.remember_key = false;
    }

    /// **Use the recovery key** / **Use the passphrase**: the field asks for the other, made anew.
    pub fn toggle_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.key_recovery = !self.key_recovery;
        self.new_key_field(window, cx);
        cx.notify();
    }

    #[must_use]
    pub fn key_input(&self) -> &Entity<InputState> {
        self.key_input
            .as_ref()
            .expect("the key field exists while a window is open")
    }

    /// Opens the library at `data_dir` off the UI thread, with the key from env, `.env` or the keychain.
    /// The owner's own open (a folder picked, Key needed's Open): nothing a panic recorded before it is owed to it.
    pub fn open(&mut self, data_dir: PathBuf, cx: &mut Context<Self>) {
        self.interrupted = None;
        self.open_with(data_dir, None, cx);
    }

    fn open_with(&mut self, data_dir: PathBuf, typed: Option<Key>, cx: &mut Context<Self>) {
        // whatever opens next, the grid on screen and the downloads belong to the library before it
        self.retire_grid(cx);
        self.retire_home(cx);
        self.retire_downloads(cx);
        self.stop_looks(cx);
        self.retire_duplicates(cx);
        self.stop_growth_probe();
        self.retire_new_count();
        // Try the recovery key's dialog belongs to the library before it, and so does a finished conversion's ask for
        // the check (a conversion's own open sets it again after this call: `conversion_finished`)
        self.recovery = None;
        self.recovery_after_convert = false;
        self.recovery_passphrase = false;
        // where the window has been was in the library before it
        self.drop_trail();
        // let go first: reopening this same library takes the lock again
        self.library_lock = None;
        self.stop_purge();
        self.busy = true;
        // a panic or screen lock recorded for the screen this open replaces is owed to this open: an open that a
        // running task starts (Save in keychain's, a conversion's end) comes after it; the owner's own clicks clear it
        if let Some(i) = &mut self.interrupted
            && i.generation == self.generation
        {
            i.generation += 1;
        }
        self.generation += 1;
        let generation = self.generation;
        self.data_dir = Some(data_dir.clone());
        // Lost the key? belongs to the folder it was opened for
        self.key_lost_shown = false;
        self.key_lost_keychain = false;
        let env = self.env.clone();
        let was_typed = typed.is_some();
        let sources = lock::unlock_sources(self.locked);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            // a Start over cut short is finished before anything reads `library-id.json` or `passphrase.json` (the
            // keychain's lookup below would make a new id while the old one is still inside the cut)
            let d = data_dir.clone();
            cx.background_spawn(async move {
                if mezzotint_core::start_over::finish_interrupted(&d).is_err() {
                    eprintln!("mezzotint: an earlier Start over couldn't be finished; the open says why");
                }
            })
            .await;
            crate::converting::tidy_next_places(data_dir.clone(), env.clone(), cx).await;
            let key = match typed {
                Some(k) => Some(k),
                None if sources.stored => resolve_key(&env, &data_dir, cx).await,
                None => None,
            };
            let dir = data_dir.clone();
            let opened = cx
                .background_spawn(async move {
                    let lib = OpenLibrary::open(dir.clone(), &|k: &str| env(k), key)?;
                    // ponytail: locked after the index opens (the key must be known first); SQLite keeps the two
                    // processes' index opens safe meanwhile (an open writes the index only: its label and seen
                    // cache), and no library file is written before this
                    let lock = instance::lock_library(&dir)?;
                    let (prefs, prefs_found) = Prefs::load_noting(&lib);
                    // a blurred gallery's first thumbnails are drawn in the library's style
                    crate::face_blur::set_style(prefs.face_blur.style());
                    // safe mode applies before anything lists; every open starts with hidden galleries hidden
                    lib.set_shown(mezzotint_core::shown::Shown {
                        reveal: false,
                        safe_only: prefs.safe_mode,
                    });
                    // the imported themes, so the first frame is drawn in the chosen one
                    let themes = crate::themes::stored(&lib).unwrap_or_else(|_| {
                        eprintln!("mezzotint: themes.json didn't open; Mezzotint's own theme is used");
                        Vec::new()
                    });
                    Ok::<_, OpenFailed>((Arc::new(lib), prefs, lock, themes, prefs_found))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation == generation {
                    app.opened(data_dir, opened, was_typed, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    #[allow(clippy::too_many_lines)] // each way an open can end, the open library's setup in order
    fn opened(&mut self, data_dir: PathBuf, opened: Result<Opened, OpenFailed>, typed: bool, cx: &mut Context<Self>) {
        let interrupted = self.interrupted.filter(|i| i.generation == self.generation);
        match opened {
            // the panic, or a screen lock with its setting on, came first: let it go before anything lists, as a
            // lock does (the instance lock with it)
            Ok((lib, prefs, _, _, _))
                if interrupted.is_some_and(|i| i.pause || prefs.auto_lock.on_screen_lock)
                    && lib.key_state() == KeyState::Ok =>
            {
                // the panic's Pause everything, as it sets it on an open library: written off the UI thread, the
                // library let go once it is
                if interrupted.is_some_and(|i| i.pause) && !prefs.downloads.pause_all {
                    let mut prefs = prefs;
                    prefs.downloads.pause_all = true;
                    cx.background_spawn(async move {
                        if prefs.save(&lib).is_err() {
                            eprintln!("mezzotint: couldn't save prefs.json");
                        }
                    })
                    .detach();
                } else {
                    drop(lib);
                }
                self.interrupted = None;
                self.locked = true;
                self.lock_cause = if interrupted.is_some_and(|i| i.pause) {
                    lock::LockCause::Panic
                } else {
                    lock::LockCause::ScreenLock
                };
                self.fail(
                    Screen::KeyNeeded {
                        data_dir,
                        state: KeyState::Missing,
                        after_lock: true,
                    },
                    cx,
                );
            }
            Ok((lib, prefs, lock, themes, prefs_found)) => {
                if interrupted.is_some_and(|i| !i.pause && prefs.auto_lock.on_screen_lock) {
                    self.cover(cx);
                }
                self.locked = false;
                self.library_lock = lock;
                self.undo.clear();
                self.close_tags(None, cx);
                self.queued.clear();
                self.toast = None;
                self.notice = self
                    .pending_notice
                    .take()
                    .or_else(|| lib.key_unused().then(|| KEY_UNUSED.into()))
                    .or_else(|| lib.marks_unknown().then(|| crate::out_of_sight::MARKS_UNKNOWN.into()));
                self.bind_hide_key(prefs.hide_key, cx);
                #[cfg(feature = "plugins")]
                self.refresh_plugin_offers(cx);
                crate::sharing::apply(prefs.privacy.hide_from_sharing);
                // the update card once after an update, and the welcome first: when both are due, the card waits for
                // the next open. The first run only remembers this version: a new owner missed nothing.
                self.whats_new = prefs.welcomed && crate::screens::updated(prefs.last_version.as_deref());
                let first_run = prefs.last_version.is_none();
                actions::rebind(&prefs.keys, cx);
                self.prefs = prefs;
                // the open a finished Encrypt or Rotate asked for: the new key is checked a week from now
                let recheck = std::mem::take(&mut self.recovery_after_convert) && lib.key_state() == KeyState::Ok;
                if recheck {
                    self.prefs.security.recovery_check = Some(crate::recovery_check::after_conversion(undo::now_ms()));
                }
                cx.set_global(crate::themes::Installed(themes));
                cx.set_global(self.prefs.toolbars.clone());
                look::apply(self.prefs.appearance.clone(), self.system, cx);
                self.key_message = None;
                self.screen = Screen::Galleries;
                self.library = Some(lib.clone());
                self.read_recovery_passphrase(cx);
                if recheck {
                    self.save_prefs(cx);
                }
                self.start_rules(&lib, cx);
                // a panic while it opened: Pause everything, as the panic sets it on an open library
                if interrupted.is_some_and(|i| i.pause) {
                    self.set_pause_everything(true, cx);
                }
                self.seen.drop_pending();
                self.read_places(&lib, cx);
                self.seen_timer = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                    loop {
                        cx.background_executor().timer(SEEN_EVERY).await;
                        if this.update(cx, |app, cx| app.flush_seen(cx)).is_err() {
                            return;
                        }
                    }
                }));
                if first_run {
                    // held, and written with the next save (the welcome's Skip at the latest): opening writes
                    // nothing, and until then every open is a first run again, which shows nothing either
                    self.prefs.last_version = Some(mezzotint_core::update::CURRENT.into());
                }
                // only the latest open is remembered (stale ones never get here), off the UI thread
                let env = self.env.clone();
                let now = undo::now_ms();
                cx.background_spawn(async move {
                    let env = |k: &str| env(k);
                    if remember_data_dir(&env, &data_dir).is_err() {
                        eprintln!("mezzotint: couldn't remember the data folder for next time");
                    }
                    let encrypted = startup::wants_keychain(&data_dir);
                    if mezzotint_core::recents::note_opened(&env, &data_dir, encrypted, now).is_err() {
                        eprintln!("mezzotint: couldn't remember the recent libraries");
                    }
                })
                .detach();
                self.sync(lib, !prefs_found, cx);
            }
            Err(OpenFailed::Library(LibraryError::Locked(state))) => {
                // a typed key that doesn't open it is the typed key's fault, not the one Mezzotint found; a Delete this
                // library… that stopped says why here, since no library opens to show its notice
                self.key_message = (typed && state == KeyState::Wrong)
                    .then(|| WRONG_KEY.into())
                    .or_else(|| self.pending_notice.take());
                // a wrong key after a lock leaves it locked: still no env, .env or plain keychain
                let after_lock = self.after_lock();
                self.fail(
                    Screen::KeyNeeded {
                        data_dir,
                        state,
                        after_lock,
                    },
                    cx,
                );
            }
            // a journal: the Converting screen finds the keys and carries on; nothing is opened meanwhile
            Err(OpenFailed::Library(LibraryError::Converting)) => self.fail(Screen::Converting, cx),
            Err(OpenFailed::Busy) => self.fail(Screen::Problem(LIBRARY_BUSY.into()), cx),
            // not where it was left: the start screen says so and offers Find it…
            Err(OpenFailed::Library(LibraryError::NotFound(_))) => {
                let suggestion = startup::suggestion(&|k: &str| (self.env)(k));
                let screen = self.start(Some(data_dir), false, suggestion);
                self.fail(screen, cx);
            }
            Err(OpenFailed::Library(e)) => self.fail(Screen::Problem(screens::problem_text(&e)), cx),
        }
        cx.notify();
    }

    /// An open or sync that failed: the old library is let go too, so the sidebar can't lead back to it.
    fn fail(&mut self, screen: Screen, cx: &mut App) {
        self.busy = false;
        self.drop_trail();
        self.stop_purge();
        self.retire_trash(cx);
        self.retire_home(cx);
        self.stats = None;
        self.stats_watch.clear();
        self.retire_transfers();
        self.idle_watch = None;
        self.update_watch = None;
        self.rebuild_watch = None;
        self.rebuild_after_open = false;
        self.recovery_after_convert = false;
        self.recovery = None;
        self.open_first = None;
        self.open_encrypt.set(false);
        self.retire_grid(cx);
        self.retire_downloads(cx);
        self.stop_looks(cx);
        self.retire_duplicates(cx);
        self.stop_growth_probe();
        self.retire_new_count();
        self.retire_plugins(cx);
        // the bus and what waits on it go (a conversion carries them: `begin_conversion`)
        let carried = std::mem::take(&mut self.rules_carried);
        self.stop_rules(false);
        self.rules_carried = carried;
        self.library = None;
        self.library_lock = None;
        self.reveal_prompt = None;
        // the owner's keys belong to their library: the defaults until one opens
        actions::rebind(&actions::Overrides::new(), cx);
        cx.set_global(Toolbars::default());
        self.notice = None;
        self.whats_new = false;
        // a ring points into the library's screens, which are gone, and so does a tour
        self.ring = None;
        self.sidebar_held = false;
        self.ring_timer = None;
        self.tour = None;
        if let Screen::KeyNeeded { data_dir, .. } = &screen {
            self.key_needed_for(&data_dir.clone());
        }
        self.screen = screen;
        look::apply(self.look(), self.system, cx);
    }

    /// The look to draw in: the library's own, or the default before one is open.
    #[must_use]
    pub fn look(&self) -> Look {
        // after a lock the look stays: changing it would show under the cover, and it says nothing of the library
        if self.library.is_some() || self.after_lock() {
            self.prefs.appearance.clone()
        } else {
            Look::default()
        }
    }

    /// The system's light or dark changed: a System theme follows it, a chosen one stays.
    pub fn system_appearance(&mut self, appearance: WindowAppearance, cx: &mut Context<Self>) {
        self.system = appearance;
        let look = self.look();
        if look.theme == look::ThemePref::System {
            look::apply(look, appearance, cx);
        }
    }

    /// A new look from Settings: drawn at once, then saved.
    pub fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        self.prefs.appearance = look;
        look::apply(self.look(), self.system, cx);
        self.save_prefs(cx);
        cx.notify();
    }

    /// Brings the index in step with the files. It holds the index for the whole scan, so the app shows it's busy
    /// and reads nothing until it ends.
    /// The start screen is chosen with it (a collection or smart folder is looked for on disk), so the window goes
    /// straight there when the sync ends, with no Galleries drawn first.
    /// `no_prefs`: the library had no `prefs.json`; with no galleries either it is a new one, which opens on Home
    /// from now on and whose sidebar grows with use (M46): both saved once it is synced.
    fn sync(&self, lib: Arc<OpenLibrary>, no_prefs: bool, cx: &mut Context<Self>) {
        let generation = self.generation;
        let want = customise::start(&self.prefs.start_screen, self.prefs.last_screen.as_ref(), |_| true);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let synced = cx
                .background_spawn(async move {
                    lib.sync().map(|_| {
                        // every gallery, hidden ones too: a library of hidden galleries isn't a new one (and one
                        // that won't list isn't either)
                        let new = no_prefs && lib.every_gallery().is_ok_and(|g| g.is_empty());
                        let want = if new { StartScreen::Home } else { want };
                        (start_screen(&lib, want), new)
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation != generation {
                    return;
                }
                match synced {
                    Ok((start, new)) => {
                        app.busy = false;
                        if new && app.library.is_some() {
                            app.prefs.sidebar.grown = Some(Vec::new());
                            app.prefs.start_screen = StartScreen::Home;
                            app.save_prefs(cx);
                        }
                        if let Some(lib) = app.library.clone() {
                            app.start_purge(&lib, cx);
                            app.start_downloads(lib.clone(), cx);
                            app.start_looks(cx);
                            app.run_face_pass(cx);
                            app.start_new_count(lib, cx);
                            app.apply_start(start, cx);
                            app.probe_growth(cx);
                            // a window's frame would start them too; with none (`--background`) they start here
                            app.watch_idle(cx);
                            app.watch_screen();
                        }
                    }
                    Err(e) => app.fail(Screen::Problem(screens::problem_text(&e)), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The 30-day purge (ADR 0013), once per open after the first sync, off the UI thread. A lock, another open or
    /// quitting stops it between galleries. Its report isn't shown: there is nothing to act on; an open Trash screen
    /// reads its list again, so a row the purge took doesn't stay to be restored.
    fn start_purge(&mut self, lib: &Arc<OpenLibrary>, cx: &mut Context<Self>) {
        let stop = Arc::new(AtomicBool::new(false));
        self.purge_stop = stop.clone();
        let timer = cx.background_executor().timer(PURGE_AFTER);
        // weak while it waits: a lock meanwhile lets the library go at once
        let lib = Arc::downgrade(lib);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            timer.await;
            let ran = cx
                .background_spawn(async move {
                    let lib = lib.upgrade().filter(|_| !stop.load(Ordering::Relaxed))?;
                    Some(lib.purge(undo::now_ms(), &stop))
                })
                .await;
            if ran.is_some() {
                let _ = this.update(cx, |app, cx| {
                    if let Some(trash) = &app.trash {
                        trash.update(cx, TrashView::refresh);
                    }
                });
            }
        })
        .detach();
    }

    fn stop_purge(&self) {
        self.purge_stop.store(true, Ordering::Relaxed);
    }

    /// Lets the Trash screen go; its thumbnails leave the atlas on the next frame.
    fn retire_trash(&mut self, cx: &mut App) {
        self.trash_watch = None;
        if let Some(trash) = self.trash.take() {
            self.retired.extend(trash.update(cx, |t, _| t.take_images()));
        }
    }

    /// Lets the Duplicates screen go with its list (the library is let go); a find running stops.
    fn retire_duplicates(&mut self, cx: &mut App) {
        self.duplicates_watch.clear();
        if let Some(view) = self.duplicates.take() {
            self.retired.extend(view.update(cx, |v, cx| v.take_images(true, cx)));
        }
    }

    /// The Duplicates screen while it shows, made once the library is synced. Off the screen it keeps its list
    /// and lets its two pictures leave the atlas.
    fn duplicates_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<DuplicatesView>> {
        let shown = self.screen == Screen::Duplicates;
        if let Some(view) = &self.duplicates {
            let images = view.update(cx, |v, cx| v.take_images(!shown, cx));
            self.retired.extend(images);
        }
        if !shown {
            return None;
        }
        if self.duplicates.is_none()
            && !self.busy
            && let Some(lib) = self.library.clone()
        {
            let blur = self.prefs.blur;
            let view = cx.new(|cx| DuplicatesView::new(lib, blur, window, cx));
            self.duplicates_watch = vec![
                cx.subscribe(&view, |app, _, EditRequest(edit), cx| app.apply_edit(edit.clone(), cx)),
                cx.subscribe(&view, |app, _, EditRequestAs(label, edit), cx| {
                    app.apply_edit_as(label.clone(), edit.clone(), cx);
                }),
                cx.subscribe(&view, |app, _, PairSettled(kind, a, b), cx| {
                    app.show_toast(kind.toast().into(), false, cx);
                    if let Some(t) = &mut app.toast {
                        t.settled = Some((*kind, a.clone(), b.clone()));
                    }
                }),
                cx.subscribe(&view, |app, _, ChoiceUndone(kind, a, b), cx| {
                    app.clear_settled((*kind, a.clone(), b.clone()), cx);
                }),
                cx.subscribe(&view, |app, _, DuplicatesProblem(text), cx| {
                    app.show_toast(text.clone(), false, cx);
                }),
                cx.subscribe(&view, |app, _, GoToGallery(id), cx| app.go_to_picture(id.clone(), cx)),
                cx.subscribe_in(&view, window, |app, _, AskKeepBigger, window, cx| {
                    app.ask_keep_bigger(window, cx);
                }),
                cx.subscribe(&view, |_, _, BiggerCounted, cx| cx.notify()),
            ];
            self.duplicates = Some(view);
        }
        self.duplicates.clone()
    }

    /// A removed "Read before" row's toast Undo: the folder comes back through the Downloads screen's Undo.
    fn undo_folder(&mut self, cx: &mut Context<Self>) {
        self.toast = None;
        if let Some(view) = &self.downloads_view {
            let find = view.read(cx).find_screen.clone();
            find.update(cx, crate::find_screen::FindScreen::undo);
        }
        cx.notify();
    }

    /// A settled pair's toast Undo: the mark is cleared off the UI thread, and the pair is undecided again.
    fn clear_settled(&mut self, (kind, a, b): (Settle, Picture, Picture), cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        self.toast = None;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let pair = [(a.clone(), b.clone())];
            let got = cx
                .background_spawn(async move {
                    match kind {
                        Settle::NotSame => lib.set_not_same(&pair, false),
                        Settle::KeptBoth => lib.set_kept_both(&pair, false),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| match got {
                Ok(()) => {
                    if let Some(view) = &app.duplicates {
                        view.update(cx, |v, cx| v.settled_cleared(kind, &a, &b, cx));
                    }
                }
                Err(e) => app.show_toast(format!("Couldn't undo it: {}", screens::problem_text(&e)), false, cx),
            });
        })
        .detach();
        cx.notify();
    }

    /// The Import screen and the Export dialog go with the library (a running import or export stops).
    fn retire_transfers(&mut self) {
        self.import = None;
        self.import_watch = None;
        self.export = None;
        self.export_watch = None;
    }

    /// The Import screen once it has been asked for, made once the library is synced.
    fn import_screen(&mut self, cx: &mut Context<Self>) -> Option<Entity<ImportView>> {
        if self.import.is_none()
            && self.screen == Screen::Import
            && !self.busy
            && let Some(lib) = self.library.clone()
        {
            let weak = cx.weak_entity();
            let view = cx.new(|_| ImportView::new(lib, weak));
            self.import_watch = Some(cx.subscribe(&view, |app, _, Imported { made, text }, cx| {
                app.imported(made.clone(), text.clone(), cx);
            }));
            self.import = Some(view);
        }
        self.import.clone()
    }

    /// An import ended: its undo sets the new galleries aside (the originals of a Move stay removed: the toast says
    /// so), the grid lists them, and the toast says what it made.
    /// A pass with a mark stays where it is (the grid and the toast catch up under it): a background import ending
    /// never drops what the owner decided.
    fn imported(&mut self, made: Vec<String>, text: String, cx: &mut Context<Self>) {
        if !self.pass_marked(cx) {
            self.go_unheld(Screen::Galleries, cx);
        }
        self.galleries_added("Import", made, text, cx);
    }

    /// Galleries an import or a restore added: their undo sets them aside, the grid lists them, the toast says so.
    pub fn galleries_added(&mut self, verb: &str, made: Vec<String>, text: String, cx: &mut Context<Self>) {
        let names = made.clone();
        self.galleries_added_with(verb, &names, Edit::TrashGalleries(made), text, cx);
    }

    /// `galleries_added` with its own undo (a rebuild's also puts the collections back as they were).
    pub fn galleries_added_with(
        &mut self,
        verb: &str,
        made: &[String],
        undo: Edit,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let any = !made.is_empty();
        if any {
            // "Import 2 galleries": read in "Undone: …" and "Couldn't …" as every label is
            let n = made.len();
            let label = format!("{verb} {n} {}", if n == 1 { "gallery" } else { "galleries" });
            self.undo.record(label, undo);
        }
        if let Some(grid) = &self.galleries {
            grid.update(cx, |g, cx| g.refresh(true, cx));
        }
        self.refresh_shelves(cx);
        if any {
            self.probe_growth(cx);
        }
        self.show_toast(text, any, cx);
    }

    /// The Export dialog for these galleries, made anew (an earlier one, done, goes).
    pub fn open_export(&mut self, galleries: Vec<(String, String)>, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        if galleries.is_empty() || self.export.as_ref().is_some_and(|e| e.read(cx).running()) {
            return;
        }
        let encrypted = self.encrypted();
        let view = cx.new(|_| ExportView::new(lib, galleries, encrypted));
        self.export_watch = Some(cx.subscribe(&view, |app, _, ExportClosed, cx| {
            app.export = None;
            app.export_watch = None;
            cx.notify();
        }));
        #[cfg(feature = "plugins")]
        {
            self.plugin_export_watch = Some(cx.subscribe(
                &view,
                |app, _, e: &crate::export_view::PluginExportStart, cx| {
                    app.start_plugin_export(e, cx);
                },
            ));
        }
        self.export = Some(view);
        cx.notify();
    }

    /// Lets go of the plugin host and the Plugins screen (a lock, a close, a failed open): every compiled plugin goes
    /// with them, and the host's hold on the library.
    #[cfg_attr(not(feature = "plugins"), allow(clippy::unused_self, unused_variables))]
    fn retire_plugins(&mut self, cx: &mut App) {
        #[cfg(feature = "plugins")]
        {
            // a call still running ends now, its writes dropped, before the host's hold on the library goes
            self.stop_plugins();
            self.choosing = None;
            self.plugins = None;
            self.directory = None;
            // the ports go before the host: nothing the library or the engine keeps leads back to a plugin
            if let Some(lib) = &self.library {
                lib.set_decoders(None);
            }
            if let Some(dl) = &self.downloads {
                dl.set_site_hook(None);
            }
            if let Some(host) = self.plugin_host.take() {
                host.set_downloads(None);
            }
            cx.set_global(crate::plugin_menus::Offers::default());
        }
    }

    /// Fills the plugin ports from the host (ADR 0025): the on decoders on the open library, the site plugins and
    /// `net`'s engine on the download engine. Read off the UI thread; a library, host or engine let go meanwhile has
    /// its port cleared again.
    #[cfg(feature = "plugins")]
    pub fn sync_plugin_ports(&mut self, cx: &mut Context<Self>) {
        let (Some(lib), Some(host)) = (self.library.clone(), self.plugin_host.clone()) else {
            return;
        };
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (l, h, d) = (lib.clone(), host.clone(), dl.clone());
            cx.background_spawn(async move {
                // a plugins.json that won't read offers no decoder (the Plugins screen says why)
                let decoders = mezzotint_plugins::decoder_hook::PluginDecoders::new(&h)
                    .ok()
                    .map(|d| Arc::new(d) as Arc<dyn mezzotint_core::decoders::Decoders>);
                l.set_decoders(decoders);
                if let Some(d) = d {
                    h.set_downloads(Some(d.clone()));
                    d.set_site_hook(Some(Arc::new(mezzotint_plugins::site_hook::PluginSites::new(h))));
                }
            })
            .await;
            let _ = this.update(cx, |app, cx| {
                app.retry_plugin_pictures(cx);
                let same = |a: Option<&Arc<OpenLibrary>>| a.is_some_and(|a| Arc::ptr_eq(a, &lib));
                let host_now = app.plugin_host.as_ref().is_some_and(|h| Arc::ptr_eq(h, &host));
                if !(same(app.library.as_ref()) && host_now) {
                    lib.set_decoders(None);
                }
                if let Some(d) = &dl
                    && !(host_now && app.downloads.as_ref().is_some_and(|n| Arc::ptr_eq(n, d)))
                {
                    d.set_site_hook(None);
                    host.set_downloads(if host_now { app.downloads.clone() } else { None });
                }
            });
        })
        .detach();
    }

    /// The open library's plugin host, made the first time it is asked for.
    #[cfg(feature = "plugins")]
    pub fn plugin_host(&mut self) -> Option<Arc<mezzotint_plugins::host::PluginHost>> {
        if self.plugin_host.is_none() {
            let lib = self.library.clone()?;
            match mezzotint_plugins::host::PluginHost::new(lib) {
                Ok(h) => self.plugin_host = Some(Arc::new(h)),
                // the engine didn't start: the screen says so; nothing a plugin carries is logged
                Err(_) => return None,
            }
        }
        self.plugin_host.clone()
    }

    /// The Plugins screen while it shows.
    #[cfg(feature = "plugins")]
    fn plugins_screen(&mut self, cx: &mut Context<Self>) -> Option<Entity<crate::plugins_screen::PluginsView>> {
        if self.screen != Screen::Plugins {
            self.plugins = None;
            return None;
        }
        if self.plugins.is_none()
            && !self.busy
            && let Some(host) = self.plugin_host()
        {
            let directory = self
                .directory
                .get_or_insert_with(|| cx.new(|_| crate::directory_view::Directory::default()))
                .clone();
            let on = self.prefs.directory.on;
            self.plugins = Some(cx.new(|cx| crate::plugins_screen::PluginsView::new(host, directory, on, cx)));
        }
        self.plugins.clone()
    }

    /// The Plugins screen at its **Directory** tab.
    #[cfg(feature = "plugins")]
    fn open_directory(&mut self, cx: &mut Context<Self>) -> Option<Entity<crate::plugins_screen::PluginsView>> {
        self.go(Screen::Plugins, cx);
        let view = self.plugins_screen(cx)?;
        view.update(cx, |v, cx| v.show_tab(crate::plugins_screen::Tab::Directory, cx));
        Some(view)
    }

    /// **Install from file…** from anywhere: the Plugins screen, then its file picker.
    #[cfg(feature = "plugins")]
    fn install_plugin(&mut self, cx: &mut Context<Self>) {
        self.go(Screen::Plugins, cx);
        if let Some(view) = self.plugins_screen(cx) {
            view.update(cx, crate::plugins_screen::PluginsView::pick);
        }
    }

    /// A narrowing view or the panic key: a plugin call under way stops and applies nothing.
    #[cfg_attr(not(feature = "plugins"), allow(clippy::unused_self))]
    fn plugins_stop_for_sight(&mut self) {
        #[cfg(feature = "plugins")]
        self.stop_plugins();
    }

    /// Quick-hide's cover up or down: up, a call under way stops and the host refuses every call until it is down.
    #[cfg_attr(not(feature = "plugins"), allow(clippy::unused_self, unused_variables))]
    fn plugins_covered(&mut self, covered: bool) {
        #[cfg(feature = "plugins")]
        {
            if covered {
                self.stop_plugins();
                self.choosing = None;
            }
            if let Some(host) = &self.plugin_host {
                host.refuse(covered.then_some(COVERED));
            }
        }
    }

    /// Stops the plugin call under way, if any: the host interrupts it, and its result, whatever it is, is dropped.
    #[cfg(feature = "plugins")]
    pub fn stop_plugins(&mut self) {
        if let Some(host) = &self.plugin_host {
            host.stop_all();
        }
        self.plugin_runs += 1;
        self.plugin_run = None;
    }

    /// **Stop** on the banner (`plugins.cancel`): the call stops, and the toast says nothing was kept.
    #[cfg(feature = "plugins")]
    fn cancel_plugin(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.plugin_run.as_ref().map(|r| r.label.clone()) {
            self.stop_plugins();
            self.show_toast(format!("Stopped {run}: nothing it did was kept"), false, cx);
        }
    }

    /// Runs a plugin off the UI thread; when it ends cleanly its writes are applied as one edit through `apply_edit`
    /// (one call, one undo step, with a toast), named `label`. Refused while covered, locked or converting, and while
    /// another call runs. `done` is the toast for a call that ends with nothing to apply (an export).
    #[cfg(feature = "plugins")]
    pub fn run_plugin(
        &mut self,
        plugin: String,
        run: mezzotint_plugins::host::Run,
        label: String,
        done: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.run_plugin_with(plugin, run, label, done, 0, cx);
    }

    /// A rule's plugin action (`rules_run.rs`): `run_plugin`, a gallery it makes reaching the rules `depth` deep.
    #[cfg(feature = "plugins")]
    pub(crate) fn run_plugin_at(
        &mut self,
        plugin: String,
        run: mezzotint_plugins::host::Run,
        label: String,
        depth: u8,
        cx: &mut Context<Self>,
    ) {
        self.run_plugin_with(plugin, run, label, None, depth, cx);
    }

    #[cfg(feature = "plugins")]
    fn run_plugin_with(
        &mut self,
        plugin: String,
        run: mezzotint_plugins::host::Run,
        label: String,
        done: Option<String>,
        depth: u8,
        cx: &mut Context<Self>,
    ) {
        let refused = if self.hidden {
            Some(COVERED)
        } else if self.locked || self.library.is_none() || self.busy {
            Some("Plugins run only with the library open")
        } else if self.screen == Screen::Converting {
            Some("Not while the library is being converted")
        } else if self.plugin_run.is_some() {
            Some("A plugin is running: wait for it, or stop it")
        } else {
            None
        };
        if let Some(why) = refused {
            self.show_toast(why.into(), false, cx);
            return;
        }
        let Some(host) = self.plugin_host() else {
            self.show_toast("Plugins can't run in this library".into(), false, cx);
            return;
        };
        self.plugin_runs += 1;
        let at = self.plugin_runs;
        // its own thread, not the executor's pool: a call may run for minutes (an importer) and must never hold up
        // the window's other background work; the stop reaches it through the host whichever thread it is on
        // the result is looked for on the executor's clock (a wake from a foreign thread would bypass it)
        let slot = Arc::new(std::sync::Mutex::new(None));
        let put = Arc::clone(&slot);
        let spawned = std::thread::Builder::new()
            .name("mezzotint-plugin".into())
            .spawn(move || {
                let got = host.call(&plugin, run);
                *put.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(got);
            });
        if spawned.is_err() {
            self.show_toast("Couldn't start the plugin".into(), false, cx);
            return;
        }
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = loop {
                cx.background_executor().timer(PLUGIN_POLL).await;
                if let Some(got) = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
                    break got;
                }
            };
            let _ = this.update(cx, |app, cx| app.plugin_done(at, got, done, cx));
        });
        self.plugin_run = Some(crate::plugin_menus::PluginRun { label, depth, task });
        cx.notify();
    }

    /// A plugin call ended: applied through `apply_edit` when it ended cleanly with writes; dropped when it was
    /// stopped meanwhile.
    #[cfg(feature = "plugins")]
    fn plugin_done(
        &mut self,
        at: u64,
        got: Result<Option<Edit>, mezzotint_plugins::host::HostError>,
        done: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if at != self.plugin_runs || self.hidden {
            return;
        }
        let Some(run) = self.plugin_run.take() else { return };
        match got {
            Ok(Some(edit)) => {
                let made = undo::leaves(&edit)
                    .iter()
                    .any(|e| matches!(e, Edit::Imported { .. }))
                    .then_some((mezzotint_core::rules::events::How::Plugin, run.depth));
                let extra = EditExtra { toast: None, made };
                self.apply_edit_with(run.label, edit, extra, cx);
            }
            Ok(None) => {
                let text = done.unwrap_or_else(|| format!("{}: nothing to change", run.label));
                self.show_toast(text, false, cx);
            }
            Err(e) => self.show_toast(format!("{}: {e}", run.label), false, cx),
        }
        // a rule's next plugin action, if one waits
        self.drain_rules(cx);
        cx.notify();
    }

    /// Reads again what the open library's plugins offer the menus, the palette, Import from and Export to.
    #[cfg(feature = "plugins")]
    pub fn refresh_plugin_offers(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = self.plugin_host() {
            crate::plugin_menus::refresh(host, cx);
        }
    }

    /// A plugin action from a right-click menu or the palette: on the picture the viewer shows, else the picked
    /// pictures or galleries (as the action applies to), in one call.
    #[cfg(feature = "plugins")]
    pub fn run_plugin_action(&mut self, plugin: String, action: String, cx: &mut Context<Self>) {
        use mezzotint_plugins::host::{On, Run};
        use mezzotint_plugins::manifest::AppliesTo;
        let offers = crate::plugin_menus::offers(cx);
        let Some(a) = offers
            .iter()
            .filter(|o| o.plugin == plugin && o.granted.contains(&mezzotint_plugins::Permission::UiMenu))
            .find_map(|o| o.manifest.actions.iter().find(|a| a.id == action))
        else {
            return;
        };
        let on = match a.applies_to {
            AppliesTo::Pictures => {
                let shown = self.viewer.as_ref().and_then(|v| {
                    let v = v.read(cx);
                    v.items.get(v.target()).map(|(g, p)| (g.clone(), p.file.clone()))
                });
                let picked = || {
                    self.pictures
                        .as_ref()
                        .map_or_default(|g| g.read(cx).selected.keys().cloned().collect::<Vec<_>>())
                };
                On::Pictures(shown.map_or_else(picked, |one| vec![one]))
            }
            AppliesTo::Galleries => On::Galleries(
                self.galleries
                    .as_ref()
                    .map_or_default(|g| g.read(cx).selected.keys().cloned().collect()),
            ),
        };
        if matches!(&on, On::Pictures(l) if l.is_empty()) || matches!(&on, On::Galleries(l) if l.is_empty()) {
            self.show_toast(format!("{}: pick something first", a.label), false, cx);
            return;
        }
        let label = a.label.clone();
        self.run_plugin(plugin, Run::Action { action, on }, label, None, cx);
    }

    /// **Import from**'s plugin row: the owner picks a folder or file, which is all the importer sees.
    #[cfg(feature = "plugins")]
    pub fn run_importer(&mut self, plugin: String, importer: String, cx: &mut Context<Self>) {
        self.choosing = None;
        let offers = crate::plugin_menus::offers(cx);
        let Some(item) = crate::plugin_menus::importers(&offers)
            .into_iter()
            .find(|i| i.plugin == plugin && i.id == importer)
        else {
            return;
        };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Import this".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(mut paths))) = picked.await else { return };
            let Some(source) = paths.pop() else { return };
            let _ = this.update(cx, |app, cx| {
                let run = mezzotint_plugins::host::Run::Import { importer, source };
                app.run_plugin(plugin, run, format!("Import with {}", item.label), None, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// The galleries Export to exports: the picked ones, else every gallery the grid lists.
    #[cfg(feature = "plugins")]
    fn export_targets(&self, cx: &App) -> Vec<(String, String)> {
        let Some(grid) = &self.galleries else { return Vec::new() };
        let g = grid.read(cx);
        g.list
            .iter()
            .filter(|s| g.selected.is_empty() || g.selected.contains(&s.name))
            .map(|s| (s.name.clone(), s.title.clone()))
            .collect()
    }

    /// **Export to**'s rows: the built-in Export dialog ("A folder…"), or the same dialog for a plugin's exporter (its
    /// folder pick, the refusal of a folder inside the library and, for an encrypted library, the warning).
    #[cfg(feature = "plugins")]
    pub fn run_exporter(&mut self, exporter: Option<(String, String)>, cx: &mut Context<Self>) {
        self.choosing = None;
        let galleries = self.export_targets(cx);
        if galleries.is_empty() {
            self.show_toast("No galleries to export".into(), false, cx);
            return;
        }
        let Some((plugin, exporter)) = exporter else {
            self.open_export(galleries, cx);
            return;
        };
        let offers = crate::plugin_menus::offers(cx);
        let Some(item) = crate::plugin_menus::exporters(&offers)
            .into_iter()
            .find(|i| i.plugin == plugin && i.id == exporter)
        else {
            return;
        };
        self.open_export(galleries, cx);
        if let Some(view) = &self.export {
            view.update(cx, |v, _| {
                v.plugin = Some(crate::export_view::PluginExport {
                    plugin: item.plugin,
                    exporter: item.id,
                    label: item.palette,
                });
            });
        }
    }

    /// The Export dialog's plugin export: the folder is picked and allowed; the call runs and the dialog goes.
    #[cfg(feature = "plugins")]
    fn start_plugin_export(&mut self, e: &crate::export_view::PluginExportStart, cx: &mut Context<Self>) {
        let run = mezzotint_plugins::host::Run::Export {
            exporter: e.exporter.exporter.clone(),
            galleries: e.galleries.clone(),
            dest: e.dest.clone(),
        };
        self.export = None;
        self.export_watch = None;
        let label = e.exporter.label.clone();
        self.run_plugin(
            e.exporter.plugin.clone(),
            run,
            format!("Export with {label}"),
            Some(format!("Exported with {label}")),
            cx,
        );
    }

    /// **Import from** or **Export to**'s chooser over the screen, while it shows.
    #[cfg(feature = "plugins")]
    fn chooser_overlay(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let kind = self.choosing?;
        Some(crate::plugin_menus::chooser(kind, &self.chooser_focus, window, cx))
    }

    /// The chooser overlay, none without the plugin host.
    #[cfg_attr(not(feature = "plugins"), allow(clippy::unused_self, unused_variables))]
    fn plugin_chooser(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        #[cfg(feature = "plugins")]
        return self.chooser_overlay(window, cx);
        #[cfg(not(feature = "plugins"))]
        None
    }

    /// The banner while a plugin call runs: its name and **Stop**. Under the cover the window draws none of it.
    #[cfg(feature = "plugins")]
    fn plugin_banner(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let run = self.plugin_run.as_ref()?;
        Some(screens::plugin_running(&run.label, cx))
    }

    /// Library overview's view while it shows, made once the library is synced.
    fn stats_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.stats_shown() {
            self.stats_watch.clear();
            self.stats = None;
            return;
        }
        if self.stats.is_none()
            && !self.busy
            && let Some(lib) = self.library.clone()
        {
            let view = cx.new(|cx| StatsView::new(lib, cx));
            self.stats_watch = vec![
                cx.subscribe(&view, |app, _, OpenGallery(name), cx| {
                    app.go(Screen::Gallery(name.clone()), cx);
                }),
                // a site's or a month's galleries, by the same search a person would type
                cx.subscribe_in(&view, window, |app, _, SearchGalleries(query), window, cx| {
                    app.search_galleries(query, window, cx);
                }),
            ];
            self.stats = Some(view);
        }
    }

    /// Library overview shows.
    fn stats_shown(&self) -> bool {
        self.screen == Screen::Overview
    }

    /// The Rules screen while it shows, made once the library is synced; given the rules and the plugin actions on
    /// offer each frame.
    fn rules_screen(&mut self, cx: &mut Context<Self>) -> Option<Entity<crate::rules_screen::RulesView>> {
        if self.screen != Screen::Rules {
            self.rules_view = None;
            return None;
        }
        if self.rules_view.is_none()
            && !self.busy
            && let Some(lib) = self.library.clone()
        {
            let view = cx.new(|_| crate::rules_screen::RulesView::new(lib));
            let watch = cx.subscribe(&view, |app, _, crate::rules_screen::RulesChanged(label, list), cx| {
                app.change_rules(label.clone(), list.clone(), cx);
            });
            self.rules_view = Some((view, watch));
        }
        let view = self.rules_view.as_ref()?.0.clone();
        let list = self.rule_list.clone();
        let missed = self.rules.as_ref().map_or(0, |r| r.bus.missed());
        #[cfg(feature = "plugins")]
        let offered: Vec<(String, String, String)> = {
            let offers = crate::plugin_menus::offers(cx);
            [
                mezzotint_plugins::manifest::AppliesTo::Galleries,
                mezzotint_plugins::manifest::AppliesTo::Pictures,
            ]
            .into_iter()
            .flat_map(|on| crate::plugin_menus::actions(&offers, on))
            .map(|i| (i.plugin, i.id, i.palette))
            .collect()
        };
        #[cfg(not(feature = "plugins"))]
        let offered = Vec::new();
        view.update(cx, |v, _| {
            v.list = list;
            v.missed = missed;
            v.plugin_actions = offered;
        });
        Some(view)
    }

    /// **New rule**: the Rules screen with the editor open on a new rule.
    fn new_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.is_none() {
            return;
        }
        self.go(Screen::Rules, cx);
        if let Some(view) = self.rules_screen(cx) {
            view.update(cx, |v, cx| v.edit(None, window, cx));
        }
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn is_locked(&self) -> bool {
        self.locked
    }

    /// What the Trash screen lists while it shows and lists something: what Empty the Trash… asks about.
    fn trash_listed<'a>(&self, cx: &'a App) -> Option<&'a mezzotint_core::trash::TrashList> {
        let trash = self.trash.as_ref().filter(|_| self.screen == Screen::Trash)?;
        let list = trash.read(cx).list.as_ref()?;
        (!list.galleries.is_empty() || !list.pictures.is_empty()).then_some(list)
    }

    /// The Trash screen while it shows, made once the library is synced.
    fn trash_screen(&mut self, cx: &mut Context<Self>) -> Option<Entity<TrashView>> {
        if self.screen != Screen::Trash {
            self.retire_trash(cx);
            return None;
        }
        if self.trash.is_none()
            && !self.busy
            && let Some(lib) = self.library.clone()
        {
            let view = cx.new(|cx| TrashView::new(lib, cx));
            self.trash_watch = Some(cx.subscribe(&view, |app, _, EditRequest(edit), cx| {
                app.apply_edit(edit.clone(), cx);
            }));
            self.trash = Some(view);
        }
        self.trash.clone()
    }

    /// Lets Home go; its covers leave the atlas on the next frame.
    fn retire_home(&mut self, cx: &mut App) {
        self.home_watch.clear();
        if let Some(home) = self.home.take() {
            let thumbs = home.read(cx).thumbs.clone();
            self.retired.extend(thumbs.update(cx, |t, _| t.take_images()));
        }
    }

    /// Home while it shows, made once the library is synced; let go off its screen.
    fn home_screen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::home_view::HomeView>> {
        use crate::home_view::{ContinueGallery, HomeView, OpenGallery as HomeOpen, ShowAll};
        if self.screen != Screen::Home {
            self.retire_home(cx);
            return None;
        }
        if self.home.is_none()
            && !self.busy
            && let Some(lib) = self.library.clone()
        {
            let (places, blur) = (self.places.clone(), self.prefs.blur);
            let view = cx.new(|cx| HomeView::new(lib, places, blur, window, cx));
            self.home_watch = vec![
                cx.subscribe(&view, |app, _, HomeOpen(name), cx| {
                    app.go(Screen::Gallery(name.clone()), cx);
                }),
                cx.subscribe(&view, |app, _, ContinueGallery(name), cx| {
                    app.continue_gallery(name, cx);
                }),
                cx.subscribe_in(&view, window, |app, _, ShowAll(query), window, cx| {
                    app.search_galleries(query, window, cx);
                }),
            ];
            self.home = Some(view);
        }
        self.home.clone()
    }

    /// Home builds its shelves again and New pictures counts again (an edit, what was seen written, a download, a
    /// narrower or wider view): both read what is new.
    fn refresh_shelves(&self, cx: &mut App) {
        if let Some(home) = &self.home {
            home.update(cx, crate::home_view::HomeView::refresh);
        }
        if let Some(count) = &self.new_count {
            count.update(cx, crate::new_pictures::NewCount::refresh);
        }
    }

    /// New pictures' count, made for the synced library and counted at once; a count above 0 grows its row.
    fn start_new_count(&mut self, lib: Arc<OpenLibrary>, cx: &mut Context<Self>) {
        let count = cx.new(|_| crate::new_pictures::NewCount::new(lib));
        self.new_count_watch = Some(cx.subscribe(&count, |app, _, crate::new_pictures::Counted(n), cx| {
            if *n > 0 {
                app.grow("nav.new", cx);
            }
            cx.notify();
        }));
        count.update(cx, crate::new_pictures::NewCount::refresh);
        self.new_count = Some(count);
    }

    /// New pictures' count goes with the library (a count on its way lands nowhere: its entity is gone).
    fn retire_new_count(&mut self) {
        self.new_count = None;
        self.new_count_watch = None;
    }

    /// The count on New pictures' row: none until one lands, and none with no library.
    #[must_use]
    pub fn new_pictures_count(&self, cx: &App) -> Option<usize> {
        self.library.as_ref()?;
        self.new_count.as_ref()?.read(cx).count
    }

    /// **Mark all as seen**: every picture New pictures lists is seen, written at once. Not an `Edit`, no Undo: seen
    /// marks are history (ADR 0017); Settings' **Clear what I've seen** starts them over.
    fn mark_all_seen(&mut self, files: &[String], cx: &mut Context<Self>) {
        if self.library.is_none() || files.is_empty() {
            return;
        }
        for f in files {
            self.seen.picture(f);
        }
        self.flush_seen(cx);
        let n = files.len();
        self.show_toast(
            format!("Marked {} as seen.", crate::listing::plural(n, "picture", "pictures")),
            false,
            cx,
        );
    }

    /// Starts the download engine on the open library, off the UI thread (it reads its jobs and settings). An engine
    /// that comes back for a library no longer open is shut down at once.
    fn start_downloads(&mut self, lib: Arc<OpenLibrary>, cx: &mut Context<Self>) {
        let generation = self.generation;
        let (env, retiring) = (self.env.clone(), self.retiring.clone());
        // the panic's pause, set by `interrupt` while this start runs: read the moment the engine is made, so its jobs
        // stop before the answer's trip to the UI thread
        let pause = Arc::new(AtomicBool::new(
            self.interrupted.is_some_and(|i| i.generation == generation && i.pause),
        ));
        self.engine_pause = pause.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let started = cx
                .background_spawn(async move {
                    // the engine before it has saved its jobs and cookies first, so the two never write at once
                    let _settled = retiring.settle();
                    let started = Downloads::start(lib, &env);
                    // ponytail: `start` resumes the saved jobs itself, so a request may still go out between it and
                    // this Stop; an engine option that starts with jobs stopped closes that (an engine change)
                    if let Ok(dl) = &started
                        && pause.load(Ordering::SeqCst)
                    {
                        crate::downloads::pause_all(dl);
                    }
                    started
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let current = app.generation == generation && app.library.is_some();
                // a panic before it landed: its jobs stop as the panic's pause stops them
                let paused = app.interrupted.is_some_and(|i| i.generation == generation && i.pause);
                match started {
                    Ok(dl) if current => {
                        // the engine read them from prefs.json as it started; the window's own may be newer
                        dl.apply_prefs(&app.prefs.downloads);
                        if paused {
                            let engine = dl.clone();
                            cx.background_spawn(async move { crate::downloads::pause_all(&engine) })
                                .detach();
                        }
                        app.downloads = Some(dl);
                        // the site plugins and `net` reach the network only through this engine
                        #[cfg(feature = "plugins")]
                        app.sync_plugin_ports(cx);
                    }
                    Ok(dl) if paused => {
                        app.retiring.push_paused(dl);
                        let retiring = app.retiring.clone();
                        cx.background_spawn(async move { drop(retiring.settle()) }).detach();
                    }
                    Ok(dl) => app.retire_engine(dl, cx),
                    Err(e) if current => {
                        app.downloads_problem = Some(format!("Downloading couldn't start: {e}"));
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets the engine and its screen go; the engine shuts down off the UI thread (it waits for running jobs to
    /// stop and saves them as queued).
    fn retire_downloads(&mut self, cx: &mut App) {
        self.downloads_watch = None;
        self.downloads_grow_watch = None;
        self.open_gallery_watch = None;
        self.test_on_sites_watch = None;
        self.report_row_watch = None;
        self.find_watch = None;
        self.pattern_watch = None;
        self.sites_watch = None;
        self.site_editor = None;
        self.editor_seed = None;
        self.downloads_view = None;
        self.history = None;
        self.log = None;
        self.log_for = None;
        self.show_log_watch = None;
        self.downloads_problem = None;
        self.stranded = 0;
        if let Some(dl) = self.downloads.take() {
            self.retire_engine(dl, cx);
        }
    }

    fn retire_engine(&self, dl: Arc<Downloads>, cx: &mut App) {
        self.unhook_engine(&dl);
        self.retiring.push(dl);
        let retiring = self.retiring.clone();
        cx.background_spawn(async move { drop(retiring.settle()) }).detach();
    }

    /// The viewer asks again for the pictures a decoder plugin reads that didn't decode (the cover was up, or no
    /// decoder was on).
    fn retry_plugin_pictures(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = &self.viewer {
            v.update(cx, Viewer::retry_plugin_formats);
        }
    }

    /// An engine let go keeps no plugin: its site hook goes (it holds the host, which holds the library), and the
    /// host's hold on it for `net`.
    #[cfg_attr(not(feature = "plugins"), allow(clippy::unused_self, unused_variables))]
    fn unhook_engine(&self, dl: &Arc<Downloads>) {
        #[cfg(feature = "plugins")]
        {
            dl.set_site_hook(None);
            if let Some(host) = &self.plugin_host {
                host.set_downloads(None);
            }
        }
    }

    /// The Downloads screen for the running engine, made once a window is at hand.
    fn downloads_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<DownloadsView>> {
        if self.downloads_view.is_none()
            && let Some(dl) = self.downloads.clone()
        {
            let pattern = self.prefs.gallery_pattern.clone();
            let lib = self.library.clone()?;
            let view = cx.new(|cx| DownloadsView::new(dl, lib, &pattern, window, cx));
            self.pattern_watch = Some(cx.subscribe(&view, |app, _, PatternChanged(p): &PatternChanged, cx| {
                if *p != app.prefs.gallery_pattern {
                    app.prefs.gallery_pattern.clone_from(p);
                    app.save_prefs(cx);
                }
            }));
            // the first row on Downloads grows Sites into a sidebar that grows
            self.downloads_grow_watch = Some(cx.observe(&view, |app, view, cx| {
                if !view.read(cx).rows.is_empty() {
                    app.grow("nav.sites", cx);
                }
            }));
            // a download that ended may have added a gallery or pictures: the grid lists again
            self.downloads_watch = Some(cx.subscribe(&view, |app, view, JobEnded, cx| {
                if let Some(grid) = &app.galleries {
                    grid.update(cx, |g, cx| g.refresh(false, cx));
                }
                app.refresh_shelves(cx);
                app.reload_new_pictures(cx);
                // and the sidebar that grows looks for a gallery and a near-copy pair
                app.probe_growth(cx);
                // and the Find screen says the gallery is in the library now
                view.update(cx, DownloadsView::refresh_known);
            }));
            self.open_gallery_watch = Some(cx.subscribe(&view, |app, _, OpenJobGallery(name), cx| {
                app.go(Screen::Gallery(name.clone()), cx);
            }));
            self.show_log_watch = Some(cx.subscribe(&view, |app, _, ShowJobLog { id, title }, cx| {
                app.show_log(Some((id.clone(), title.clone())), cx);
            }));
            self.test_on_sites_watch =
                Some(
                    cx.subscribe_in(&view, window, |app, view, TestOnSites(address), window, cx| {
                        app.go(Screen::Sites, cx);
                        if matches!(app.screen, Screen::Sites) {
                            let sites = view.read(cx).sites.clone();
                            sites.update(cx, |s, cx| {
                                s.show(cx);
                                s.prefill_test(address, window, cx);
                            });
                        }
                    }),
                );
            self.report_row_watch = Some(cx.subscribe_in(&view, window, |app, _, ReportSite(job), window, cx| {
                app.open_report(Some(job), window, cx);
            }));
            let find = view.read(cx).find_screen.clone();
            self.find_watch = Some(
                cx.subscribe_in(&find, window, |app, _, e: &FindEvent, window, cx| match e {
                    FindEvent::Show => app.show_find(window, cx),
                    FindEvent::Back => app.go(Screen::Downloads, cx),
                    FindEvent::SaveWords(w) => {
                        let w = w.clone();
                        app.change_downloads(
                            |d| {
                                d.skip_words = w.skip;
                                d.only_words = w.only;
                            },
                            cx,
                        );
                    }
                    // a Read before row's remove: the toast says so, with Undo (`undo_folder`)
                    FindEvent::Forgotten(line) => {
                        app.show_toast(line.clone(), false, cx);
                        if let Some(t) = &mut app.toast {
                            t.folder_undo = true;
                        }
                    }
                    FindEvent::Queued | FindEvent::Ended | FindEvent::Watched => {}
                }),
            );
            let sites = view.read(cx).sites.clone();
            self.sites_watch = Some(cx.subscribe(&sites, |app, _, e: &EditSite, cx| {
                app.open_site_editor(e.text.clone(), e.path.clone(), cx);
            }));
            self.downloads_view = Some(view);
        }
        self.downloads_view.clone()
    }

    /// The History screen while it shows, for the running engine; let go on any other screen (its rows with it).
    fn history_screen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::history_view::HistoryView>> {
        use crate::history_view::{HistoryAsk, HistoryView};
        if self.screen != Screen::History {
            self.history = None;
            return None;
        }
        if self.history.is_none()
            && let Some(dl) = self.downloads.clone()
        {
            let view = cx.new(|cx| HistoryView::new(dl, window, cx));
            let watch = cx.subscribe_in(&view, window, |app, _, ask: &HistoryAsk, window, cx| match ask {
                HistoryAsk::Open(name) => app.go(Screen::Gallery(name.clone()), cx),
                HistoryAsk::Again { url, find } => {
                    // through the Downloads box, so a click here follows the box's rules
                    app.go(Screen::Downloads, cx);
                    if let Some(view) = app.downloads_screen(window, cx) {
                        view.update(cx, |v, cx| v.again(url.clone(), *find, window, cx));
                    }
                }
            });
            self.history = Some((view, watch));
        }
        self.history.as_ref().map(|(v, _)| v.clone())
    }

    /// The Log screen while it shows, for the running engine; let go on any other screen (its rows with it).
    fn log_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<crate::log_view::LogView>> {
        use crate::log_view::{LogCopied, LogView};
        if self.screen != Screen::Log {
            self.log = None;
            return None;
        }
        if self.log.is_none()
            && let Some(dl) = self.downloads.clone()
        {
            let job = self.log_for.take();
            let view = cx.new(|cx| {
                let mut v = LogView::new(dl, window, cx);
                if job.is_some() {
                    v.show_job(job, cx);
                }
                v
            });
            let watch = cx.subscribe(&view, |app, _, LogCopied(n): &LogCopied, cx| {
                let lines = crate::listing::plural(*n, "step", "steps");
                app.show_toast(format!("Copied {lines}, every address replaced"), false, cx);
            });
            self.log = Some((view, watch));
        }
        self.log.as_ref().map(|(v, _)| v.clone())
    }

    /// Shows the Find screen (Find its galleries, Check for new, the palette, the Downloads line's Open), its folders
    /// read before and Settings' words looked at again. Nothing is read from a site.
    pub fn show_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.downloads_screen(window, cx) else {
            self.go(Screen::Downloads, cx);
            return;
        };
        let find = view.read(cx).find_screen.clone();
        find.update(cx, |f, cx| f.opened(window, cx));
        self.go(Screen::Find, cx);
    }

    /// Opens the Log: one download's steps (a job row's **Show log**: its id and name), or every download's.
    pub fn show_log(&mut self, job: Option<(String, String)>, cx: &mut Context<Self>) {
        if let Some((view, _)) = &self.log {
            view.update(cx, |v, cx| v.show_job(job, cx));
        } else {
            self.log_for = job;
        }
        self.go(Screen::Log, cx);
    }

    /// Opens the definition editor on `text` (from the owner's file `path`, or new); made on the next frame.
    pub fn open_site_editor(&mut self, text: String, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.downloads.is_none() || matches!(self.screen, Screen::SiteEditor(_)) {
            return;
        }
        self.site_editor = None;
        self.editor_seed = Some(EditSite {
            text,
            path: path.clone(),
        });
        self.go(Screen::SiteEditor(path), cx);
    }

    /// The editor once asked for, made where a window is at hand.
    fn site_editor_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<SiteEditor>> {
        if matches!(self.screen, Screen::SiteEditor(_))
            && let Some(seed) = self.editor_seed.take()
            && let Some(dl) = self.downloads.clone()
        {
            let app = cx.weak_entity();
            self.site_editor = Some(cx.new(|cx| SiteEditor::new(dl, app, &seed.text, seed.path, window, cx)));
        }
        self.site_editor.clone()
    }

    /// Sites reads its list again (a definition was saved in the editor).
    pub fn refresh_sites(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.downloads_view {
            let sites = view.read(cx).sites.clone();
            sites.update(cx, |s, cx| {
                if s.open {
                    s.load(cx);
                }
            });
        }
    }

    /// **Import…** from anywhere: the Sites screen, and the file picker.
    fn import_site(&mut self, cx: &mut Context<Self>) {
        self.go(Screen::Sites, cx);
        if !matches!(self.screen, Screen::Sites) {
            return;
        }
        if let Some(view) = &self.downloads_view {
            let sites = view.read(cx).sites.clone();
            sites.update(cx, |s, cx| {
                s.show(cx);
                s.import(cx);
            });
        }
    }

    /// Lets the grid (and so its `Thumbs` and their hold on the library) go; its images leave the atlas next frame.
    fn retire_grid(&mut self, cx: &mut App) {
        self.open_gallery.clear();
        // they belong to the library let go
        self.pending_query = None;
        self.collections = None;
        self.collection_naming = None;
        self.collection_picker = None;
        self.smart_folders = None;
        self.smart_dialog = None;
        self.tag_groups = None;
        self.tag_group_naming = None;
        crate::tag_groups_settings::publish(None, cx);
        self.regroup = None;
        if let Some(grid) = self.galleries.take() {
            let thumbs = grid.read(cx).thumbs.clone();
            self.retired.extend(thumbs.update(cx, |t, _| t.take_images()));
        }
        self.retire_pictures(cx);
    }

    /// Lets the picture grid go, as `retire_grid` does the galleries grid.
    fn retire_pictures(&mut self, cx: &mut App) {
        self.grid_watch.clear();
        self.retire_viewer(cx);
        if let Some(grid) = self.pictures.take() {
            let thumbs = grid.read(cx).thumbs.clone();
            self.retired.extend(thumbs.update(cx, |t, _| t.take_images()));
        }
    }

    /// A pass is open in the viewer, marked or not.
    fn pass_up(&self, cx: &App) -> bool {
        self.viewer.as_ref().is_some_and(|v| v.read(cx).pass.is_some())
    }

    /// Undo and Redo wait while a pass is up: they would write to the library mid-pass, and taking back a Move to
    /// Trash could drop the picture on screen and end a marked pass with no card. The toast says so.
    fn pass_refuses_undo(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.pass_up(cx) {
            return false;
        }
        self.show_toast(crate::viewer::PASS_REFUSES.into(), false, cx);
        true
    }

    /// A pass with a mark is open in the viewer.
    fn pass_marked(&self, cx: &App) -> bool {
        self.viewer
            .as_ref()
            .is_some_and(|v| v.read(cx).pass.as_ref().is_some_and(Pass::any))
    }

    /// A pass with a mark is open in the viewer: its card comes up in place of the owner's move elsewhere (Go back, a
    /// sidebar row, a key, the palette, a tag in the details), so no decision goes unasked. Lock, close, the panic key
    /// and a narrowing let the viewer go without asking (`retire_viewer`); the cover keeps it, pass and all.
    fn pass_holds(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.pass_marked(cx) {
            return false;
        }
        let Some(viewer) = self.viewer.clone() else {
            return false;
        };
        viewer.update(cx, Viewer::pass_done);
        self.pass_card = true;
        cx.notify();
        true
    }

    /// **Compare**: the survey over `items` (a shown grid's picks), with the keyboard in it. Never under the cover,
    /// locked or without a library.
    fn open_survey(&mut self, items: Vec<(String, String)>, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden || self.locked || self.viewer.is_some() {
            return;
        }
        let Some(lib) = self.library.clone() else { return };
        self.retire_survey(cx);
        let survey = cx.new(|cx| crate::survey_view::SurveyView::new(lib, items, cx));
        self.survey_watch = Some(
            cx.subscribe(&survey, |app, _, e: &crate::survey_view::SurveyClosed, cx| {
                let (keep, trash) = (e.keep.clone(), e.trash.clone());
                app.retire_survey(cx);
                if let Some(grid) = &app.pictures {
                    grid.update(cx, |g, cx| g.set_picks(&keep, cx));
                }
                if let Some(trash) = trash {
                    app.trash_still_listed(trash, cx);
                }
                // the grid has the keyboard again
                app.refocus = true;
                cx.notify();
            }),
        );
        let focus = survey.read(cx).focus.clone();
        focus.focus(window, cx);
        self.survey = Some(survey);
        cx.notify();
    }

    /// The pictures listed now in `galleries` (off the UI thread), handed to `then` unless the library changed
    /// meanwhile (a lock, a close). A gallery that won't list lists nothing.
    fn with_listed(
        &mut self,
        galleries: std::collections::BTreeSet<String>,
        then: impl FnOnce(&mut Self, &std::collections::HashSet<(String, String)>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(lib) = self.library.clone() else { return };
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let listed = cx
                .background_spawn(async move {
                    let mut listed = std::collections::HashSet::new();
                    for g in galleries {
                        for p in lib.pictures(&g).unwrap_or_default() {
                            listed.insert((g.clone(), p.file));
                        }
                    }
                    listed
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation == generation && app.library.is_some() {
                    then(app, &listed, cx);
                }
            });
        })
        .detach();
    }

    /// **Apply** on a pass's card: its marks as one batch, those on a picture that left the library meanwhile left
    /// out, so the rest isn't refused with it.
    fn apply_pass(&mut self, mut pass: Pass, cx: &mut Context<Self>) {
        let galleries = pass.marked_galleries();
        self.with_listed(
            galleries,
            move |app, listed, cx| {
                pass.retain_listed(|id| listed.contains(id));
                if let Some(edit) = pass.edit() {
                    app.apply_edit_as(pass.label(), edit, cx);
                }
            },
            cx,
        );
    }

    /// The survey's **Move the others to the Trash**: one set-aside of those still in the library.
    fn trash_still_listed(&mut self, mut items: Vec<(String, String)>, cx: &mut Context<Self>) {
        let galleries = items.iter().map(|(g, _)| g.clone()).collect();
        self.with_listed(
            galleries,
            move |app, listed, cx| {
                items.retain(|id| listed.contains(id));
                if !items.is_empty() {
                    app.apply_edit(Edit::SetAside(items), cx);
                }
            },
            cx,
        );
    }

    /// Lets the survey go, written nothing; its decodes and thumbnails leave the atlas on the next frame.
    fn retire_survey(&mut self, cx: &mut App) {
        self.survey_watch = None;
        if let Some(survey) = self.survey.take() {
            self.retired.extend(survey.update(cx, |s, cx| s.take_images(cx)));
            // what was under it has the keyboard again
            self.refocus = true;
        }
    }

    /// Lets the viewer go; its images leave the atlas on the next frame.
    fn retire_viewer(&mut self, cx: &mut App) {
        self.viewer_events.clear();
        self.pass_card = false;
        if let Some(viewer) = self.viewer.take() {
            self.retired.extend(viewer.update(cx, |v, cx| v.take_images(cx)));
            // closing the viewer writes what it showed
            self.flush_seen(cx);
        }
        self.sync_looks_pause(cx);
    }

    /// Opens the viewer at `index` into the grid's shown pictures, with the keyboard on it. Playing, it goes full
    /// screen unless the window already is.
    fn show_viewer(
        &mut self,
        grid: &Entity<PicturesView>,
        index: usize,
        play: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (items, from_gallery, title, sources) = {
            let g = grid.read(cx);
            let items: Vec<Item> = g.shown.iter().map(|&i| g.items[i].clone()).collect();
            (
                items,
                matches!(g.source, Source::Gallery(_)),
                g.title.clone(),
                g.sources.clone(),
            )
        };
        // open out of the tile (not for a show, which goes full screen; not under reduce motion)
        self.zoom_in = None;
        if !play
            && crate::warmth::transitions(cx)
            && let Some((from, image)) = grid.update(cx, |g, cx| g.opening_from(index, cx))
        {
            self.screen_moves += 1;
            let key = self.screen_moves;
            let done = cx.spawn(async move |app, cx| {
                cx.background_executor().timer(crate::warmth::ZOOM_IN).await;
                app.update(cx, |app, cx| {
                    if app.zoom_in.as_ref().is_some_and(|z| z.key == key) {
                        app.zoom_in = None;
                        cx.notify();
                    }
                })
                .ok();
            });
            self.zoom_in = Some(OpeningZoom {
                from,
                image,
                key,
                _done: done,
            });
        }
        self.open_viewer_on(items, index, play, from_gallery, title, sources, None, window, cx);
    }

    /// The picture growing out of its tile into the stage, over a stage that darkens behind it; the viewer
    /// underneath takes over where it lands.
    fn zoom_overlay(&self, window: &Window) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::StyledImage as _;
        let zoom = self.zoom_in.as_ref().filter(|_| self.viewer.is_some())?;
        let (from, image) = (zoom.from, zoom.image.clone());
        let window_size = window.viewport_size();
        let aspect = {
            let s = image.size(0);
            #[allow(clippy::cast_precision_loss)] // pixel counts
            let a = s.width.0 as f32 / s.height.0.max(1) as f32;
            a
        };
        let to = crate::warmth::fit(aspect, window_size.width.as_f32(), window_size.height.as_f32());
        Some(
            div()
                .id("zoom-in")
                // found by the test that it opens out of the tile and goes once it lands
                .debug_selector(|| "zoom-in".into())
                .absolute()
                .inset_0()
                // for its short flight it takes the pointer: nothing under it is clicked by accident
                .occlude()
                .with_animation(
                    ("zoom-in", zoom.key),
                    gpui_kit::Animation::new(crate::warmth::ZOOM_IN).with_easing(gpui_kit::ease_out_quint()),
                    move |d, t| {
                        let (x, y, w, h) = crate::warmth::lerp_rect(
                            (
                                from.origin.x.as_f32(),
                                from.origin.y.as_f32(),
                                from.size.width.as_f32(),
                                from.size.height.as_f32(),
                            ),
                            to,
                            t,
                        );
                        d.bg(look::STAGE.opacity(t)).child(
                            gpui_kit::img(image.clone())
                                .absolute()
                                .left(px(x))
                                .top(px(y))
                                .w(px(w))
                                .h(px(h))
                                .object_fit(gpui_kit::ObjectFit::Cover),
                        )
                    },
                )
                .into_any_element(),
        )
    }

    /// **Go through one by one**: the viewer on the grid's picks in shown order, else every picture shown, with a
    /// pass. No place is written.
    fn go_through(&mut self, grid: &Entity<PicturesView>, window: &mut Window, cx: &mut Context<Self>) {
        let (items, from_gallery, title, sources) = {
            let g = grid.read(cx);
            (
                g.pass_items(),
                matches!(g.source, Source::Gallery(_)),
                g.title.clone(),
                g.sources.clone(),
            )
        };
        if items.is_empty() {
            return;
        }
        let pass = Pass::new(items.iter().map(|(g, p)| (g.clone(), p.file.clone())).collect());
        self.open_viewer_on(items, 0, false, from_gallery, title, sources, Some(pass), window, cx);
    }

    /// Opens the viewer at `index` into `items`, with the keyboard on it. Playing, it goes full screen unless the
    /// window already is. With a pass, the pictures go in the order given and no place is written.
    #[allow(clippy::too_many_arguments)] // what the viewer opens on, each from the grid
    fn open_viewer_on(
        &mut self,
        items: Vec<Item>,
        index: usize,
        play: bool,
        from_gallery: bool,
        title: String,
        sources: Arc<std::collections::HashMap<String, String>>,
        pass: Option<Pass>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(lib) = self.library.clone() else { return };
        self.retire_viewer(cx);
        // the viewer takes the screen: a survey up meanwhile goes, written nothing (the grid keeps its picks)
        self.retire_survey(cx);
        // Shift+← → walk the galleries grid as it's shown now (never in a pass)
        let names = (from_gallery && pass.is_none())
            .then_some(self.galleries.as_ref())
            .flatten()
            .map(|g| {
                let g = g.read(cx);
                Arc::new(g.shown.iter().map(|&i| g.list[i].name.clone()).collect::<Vec<_>>())
            });
        let mut prefs = self.prefs.viewer;
        if pass.is_some() {
            // a pass goes through the grid's order, never a shuffle
            prefs.order = crate::slideshow::Order::Gallery;
        }
        let open = Opening {
            items: Arc::new(items),
            index,
            gallery_names: names,
            blur: self.prefs.blur,
            prefs,
            play,
            title,
            sources,
        };
        let seen = self.seen.clone();
        // only a gallery's own viewer leaves a place: not a mix, Starred, a search, a look's results or a pass
        let places = (from_gallery && pass.is_none()).then(|| self.places.clone());
        let gestures = self.prefs.gestures;
        let spread = self.prefs.spread;
        let viewer = cx.new(|cx| {
            let mut v = Viewer::new(open, lib, window, cx);
            v.seen = Some(seen);
            v.places = places;
            v.in_gallery = from_gallery;
            v.gestures = gestures;
            v.spread = spread;
            v.pass = pass;
            v.mark_seen();
            v
        });
        if play && !window.is_fullscreen() {
            window.toggle_fullscreen();
            self.entered_fullscreen = true;
            self.seen_fullscreen = false;
        }
        self.viewer_events = vec![
            cx.subscribe_in(&viewer, window, |app, viewer, event, window, cx| {
                app.viewer_event(viewer, event, window, cx);
            }),
            cx.subscribe(&viewer, |app, _, EditRequest(edit), cx| {
                app.apply_edit(edit.clone(), cx);
            }),
            cx.subscribe_in(&viewer, window, |app, viewer, TagAsk(target), window, cx| {
                let in_pass = viewer.read(cx).pass.is_some();
                // the tags a pass already holds for the picture, not written yet: the editor starts from them
                let pending = match target {
                    TagTarget::Pictures(ids) => viewer.read(cx).pass.as_ref().and_then(|p| {
                        ids.iter()
                            .map(|id| p.mark(id).and_then(|m| m.tags.clone()))
                            .collect::<Option<Vec<_>>>()
                    }),
                    _ => None,
                };
                app.open_tags(target.clone(), window, cx);
                // set after: opening the editor starts afresh
                app.tags_into_pass = in_pass;
                if let (Some(editor), Some(pending)) = (&app.tag_editor, pending) {
                    editor.update(cx, |e, _| e.pending = Some(pending));
                }
            }),
            cx.subscribe(&viewer, |app, _, ask: &CopyAsk, cx| app.copy_picture(ask.clone(), cx)),
            cx.subscribe_in(
                &viewer,
                window,
                |app, _, ask: &crate::upscale_view::UpscaleAsk, window, cx| {
                    app.ask_upscale(ask.clone(), window, cx);
                },
            ),
            // a slideshow playing pauses the look indexer
            cx.observe(&viewer, |app, viewer, cx| {
                app.pass_card = viewer.read(cx).pass_card;
                app.sync_looks_pause(cx);
                app.upscale_yields_to_show(cx);
            }),
        ];
        let focus = viewer.read(cx).focus.clone();
        focus.focus(window, cx);
        self.viewer = Some(viewer);
        self.sync_looks_pause(cx);
        self.upscale_yields_to_show(cx);
        cx.notify();
    }

    fn viewer_event(
        &mut self,
        viewer: &Entity<Viewer>,
        event: &ViewerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = |a: &Item, gallery: &str, file: &str| a.0 == gallery && a.1.file == file;
        match event {
            ViewerEvent::Close(index) => {
                let item = viewer.read(cx).items.get(*index).cloned();
                self.retire_viewer(cx);
                if self.entered_fullscreen && window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
                self.entered_fullscreen = false;
                self.seen_fullscreen = false;
                if let (Some(grid), Some((gallery, p))) = (&self.pictures, item) {
                    grid.update(cx, |g, _| {
                        if let Some(at) = g.shown.iter().position(|&i| same(&g.items[i], &gallery, &p.file)) {
                            g.reveal(at);
                        }
                        // the keyboard is on the picture the viewer closed on
                        g.cursor = Some((gallery, p.file));
                    });
                }
                cx.notify();
            }
            ViewerEvent::Star { gallery, file, on } => {
                // through the grid's own star, so one writer per picture saves it, listed there or not
                if let Some(grid) = &self.pictures {
                    grid.update(cx, |g, cx| g.set_star(gallery, file, *on, cx));
                }
            }
            ViewerEvent::GoGallery { gallery, file } => {
                // the viewer goes as closing it would, full screen with it when a show put it there
                if self.entered_fullscreen && window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
                self.entered_fullscreen = false;
                self.seen_fullscreen = false;
                self.go_to_picture((gallery.clone(), file.clone()), cx);
            }
            ViewerEvent::Gallery(name) => {
                self.go(Screen::Gallery(name.clone()), cx);
                self.open_first = Some(false);
            }
            ViewerEvent::Sidebar => {
                self.sidebar_in_viewer = !self.sidebar_in_viewer;
                cx.notify();
            }
            ViewerEvent::AddBlur { gallery, file, rect } => {
                self.add_face_blur(gallery.clone(), file.clone(), *rect, cx);
            }
            ViewerEvent::RemoveBlur { gallery, file, index } => {
                self.remove_face_blur(gallery.clone(), file.clone(), *index, cx);
            }
            ViewerEvent::Refused(why) => self.show_toast((*why).into(), false, cx),
            ViewerEvent::PassDone(done) => {
                // the viewer goes as Esc would close it, then the pass's changes are made as one
                let index = viewer.read(cx).index;
                self.viewer_event(viewer, &ViewerEvent::Close(index), window, cx);
                // the card's button had the keyboard: the grid has it again, so Undo is a key away
                self.refocus = true;
                if let Some(pass) = done {
                    self.apply_pass(pass.clone(), cx);
                }
            }
            ViewerEvent::Fullscreen => {
                window.toggle_fullscreen();
                // the person took it over: closing the viewer leaves it as they put it
                self.entered_fullscreen = false;
                self.seen_fullscreen = false;
            }
            ViewerEvent::Prefs(p) => self.set_slide_prefs(*p, cx),
            ViewerEvent::Spread(p) => {
                if *p != self.prefs.spread {
                    self.prefs.spread = *p;
                    self.save_prefs(cx);
                }
            }
            ViewerEvent::SearchTag(tag) => {
                // a pass with something decided asks first, as any move elsewhere does
                if self.pass_holds(cx) {
                    return;
                }
                // the viewer closes, as Esc would, and the grid under it searches the tag
                let index = viewer.read(cx).index;
                self.viewer_event(viewer, &ViewerEvent::Close(index), window, cx);
                self.search_tag(tag, window, cx);
            }
            ViewerEvent::LikeThis { gallery, file } => {
                // the results replace the viewer, as closing it would
                if self.entered_fullscreen && window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
                self.entered_fullscreen = false;
                self.seen_fullscreen = false;
                let q = LookSearch::LikeThis(gallery.clone(), file.clone());
                self.look_search(q, cx);
            }
        }
    }

    /// The picture grid the screen wants (a gallery's or Starred), made once the library is synced; a grid for
    /// another screen is let go first.
    /// A pictures grid's title.
    fn grid_title(&self, source: &Source, cx: &App) -> String {
        match source {
            // the title is in the galleries grid already (with a key the folder name is only an id)
            Source::Gallery(name) => self
                .galleries
                .as_ref()
                .and_then(|g| {
                    g.read(cx)
                        .list
                        .iter()
                        .find(|s| &s.name == name)
                        .map(|s| s.title.clone())
                })
                .unwrap_or_else(|| self.unlisted_title(name, cx)),
            Source::Starred => "Starred".into(),
            Source::NewPictures => "New pictures".into(),
            Source::Play(play) => self.play_label(play, cx),
            // the screen's name, whatever is searched: the query shows in the box and its chips, not as a title
            Source::Search(_) => SEARCH_TITLE.into(),
            Source::Looks(found) => found.asked.header(),
        }
    }

    #[allow(clippy::too_many_lines)] // one grid per screen, its place, search and watches set up in order
    fn pictures_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<PicturesView>> {
        let want = match &self.screen {
            Screen::Gallery(name) => Some(Source::Gallery(name.clone())),
            Screen::Starred => Some(Source::Starred),
            Screen::NewPictures => Some(Source::NewPictures),
            Screen::Play(play) => Some(Source::Play(play.clone())),
            Screen::Search(text) => Some(Source::Search(text.clone())),
            Screen::Looks(found) => Some(Source::Looks(found.clone())),
            _ => None,
        };
        if self.pictures.as_ref().map(|p| p.read(cx).source.clone()) != want {
            self.retire_pictures(cx);
        }
        if self.pictures.is_none()
            && !self.busy
            && let Some(source) = want
            && let Some(lib) = self.library.clone()
        {
            let title = self.grid_title(&source, cx);
            let blur = self.prefs.blur;
            // each gallery's first source, for Open the source page on a picture with no page of its own
            let sources: Arc<std::collections::HashMap<String, String>> =
                Arc::new(self.galleries.as_ref().map_or_else(Default::default, |g| {
                    g.read(cx)
                        .list
                        .iter()
                        .filter_map(|s| Some((s.name.clone(), s.sources.first()?.clone())))
                        .collect()
                }));
            let pending = matches!(source, Source::Starred)
                .then(|| self.pending_query.take())
                .flatten();
            let in_gallery = matches!(source, Source::Gallery(_));
            // a gallery opens at its place: that picture in view, with the keyboard on it
            let place = match &source {
                Source::Gallery(name) => {
                    // a gallery's screen opened: it is seen (written with the next flush)
                    self.seen.gallery(name);
                    // Go to gallery's picture over the place it was left at
                    self.go_to
                        .take()
                        .filter(|(g, _)| g == name)
                        .or_else(|| self.places.get(name).map(|p| (name.clone(), p.file)))
                }
                _ => None,
            };
            let controls = in_gallery.then(|| cx.new(|cx| LookControls::new(None, window, cx)));
            let grid = cx.new(|cx| {
                let mut grid = PicturesView::new(lib, source, title, blur, window, cx);
                grid.sources = sources;
                grid.downloads.clone_from(&self.downloads);
                grid.look_controls.clone_from(&controls);
                if let Some(text) = pending {
                    grid.set_search(&text, cx);
                }
                if let Some(id) = place {
                    grid.set_cursor(id);
                }
                grid
            });
            self.grid_watch = vec![
                cx.subscribe(&grid, |app, _, EditRequest(edit), cx| app.apply_edit(edit.clone(), cx)),
                cx.subscribe(&grid, |app, _, save: &SaveSearch, cx| app.save_search(save, cx)),
                cx.subscribe(&grid, |app, _, Edited { label, undo }, _| {
                    app.undo.record(label.clone(), undo.clone());
                }),
                cx.subscribe(&grid, |app, _, ExportRequest(g), cx| app.open_export(g.clone(), cx)),
                cx.subscribe_in(&grid, window, |app, grid, OpenViewer { index, play }, window, cx| {
                    app.show_viewer(grid, *index, *play, window, cx);
                }),
                cx.subscribe_in(&grid, window, |app, grid, _: &GoThrough, window, cx| {
                    app.go_through(grid, window, cx);
                }),
                cx.subscribe_in(&grid, window, |app, _, CompareAsk(items), window, cx| {
                    app.open_survey(items.clone(), window, cx);
                }),
                cx.subscribe(&grid, |app, _, MarkSeen(files), cx| app.mark_all_seen(files, cx)),
                cx.subscribe(&grid, |app, _, LookAsk(q), cx| app.look_search(q.clone(), cx)),
                cx.subscribe(&grid, |app, _, GoToGallery(id), cx| app.go_to_picture(id.clone(), cx)),
                // a starred gallery's card on Starred
                cx.subscribe(&grid, |app, _, crate::galleries::Open(name), cx| {
                    app.go(Screen::Gallery(name.clone()), cx);
                }),
                cx.subscribe(&grid, |app, _, ask: &CopyAsk, cx| app.copy_picture(ask.clone(), cx)),
                cx.subscribe(&grid, |app, _, ask: &FaceBlurAsk, cx| {
                    app.set_face_blur(ask.clone(), cx);
                }),
                cx.subscribe(&grid, |app, _, ask: &crate::tidy::AutomaticAsk, cx| {
                    app.back_to_automatic(ask.0, ask.1.clone(), cx);
                }),
                cx.subscribe_in(
                    &grid,
                    window,
                    |app, _, ask: &crate::collage_view::CollageAsk, window, cx| {
                        app.ask_collage(ask.clone(), window, cx);
                    },
                ),
                cx.subscribe_in(
                    &grid,
                    window,
                    |app, _, ask: &crate::upscale_view::UpscaleAsk, window, cx| {
                        app.ask_upscale(ask.clone(), window, cx);
                    },
                ),
                cx.subscribe_in(&grid, window, |app, _, TagAsk(target), window, cx| {
                    app.open_tags(target.clone(), window, cx);
                }),
                cx.subscribe_in(&grid, window, |app, _, RegroupAsk(kind), window, cx| {
                    app.open_regroup(kind.clone(), window, cx);
                }),
                cx.subscribe(&grid, |app, _, DefaultView { size, layout }, cx| {
                    let mut look = app.prefs.appearance.clone();
                    look.thumb_size = size.unwrap_or(look.thumb_size);
                    look.layout = layout.unwrap_or(look.layout);
                    app.set_look(look, cx);
                }),
                cx.subscribe(&grid, |app, _, StarReverted { gallery, file, starred }, cx| {
                    if let Some(viewer) = &app.viewer {
                        viewer.update(cx, |v, cx| v.set_star(gallery, file, *starred, cx));
                    }
                }),
                cx.observe_in(&grid, window, |app, grid, window, cx| {
                    let listed = { !grid.read(cx).loading };
                    if let Some(play) = app.open_first
                        && listed
                    {
                        app.open_first = None;
                        if !grid.read(cx).shown.is_empty() {
                            app.show_viewer(&grid, 0, play, window, cx);
                        }
                    }
                    if listed && let Some(place) = app.continue_at.take() {
                        app.continue_in(&grid, &place, window, cx);
                    }
                }),
            ];
            if let Some(c) = &controls {
                self.grid_watch
                    .push(cx.subscribe(c, |app, _, LookAsk(q), cx| app.look_search(q.clone(), cx)));
            }
            self.pictures = Some(grid);
        }
        if let Some(grid) = &self.pictures {
            let saved = self.smart_folders.as_ref().map(Vec::len);
            grid.update(cx, |g, _| g.ui.saved = saved);
        }
        self.pictures.clone()
    }

    /// The Play grid's header: "All N galleries", or the picked galleries' titles. In the view only, never the OS.
    fn play_label(&self, play: &PlaySource, cx: &App) -> String {
        let list = self.galleries.as_ref().map(|g| &g.read(cx).list);
        match play {
            PlaySource::All => match list.map_or(0, Vec::len) {
                1 => "All 1 gallery".into(),
                n => format!("All {n} galleries"),
            },
            PlaySource::Galleries(names) => names
                .iter()
                .map(|name| {
                    list.and_then(|l| l.iter().find(|s| &s.name == name))
                        .map_or_else(|| name.clone(), |s| s.title.clone())
                })
                .collect::<Vec<_>>()
                .join(", "),
        }
    }

    /// The grid for the open library, made on the first frame that has the library synced.
    fn grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<GalleriesView>> {
        if self.galleries.is_none()
            && !self.busy
            && let Some(lib) = self.library.clone()
        {
            let blur = self.prefs.blur;
            let grid = cx.new(|cx| GalleriesView::new(lib, blur, window, cx));
            let places = self.places.clone();
            grid.update(cx, |g, _| g.places = Some(places));
            let search = grid.read(cx).search.clone();
            let controls = cx.new(|cx| LookControls::new(Some(search), window, cx));
            grid.update(cx, |g, _| g.look_controls = Some(controls.clone()));
            self.open_gallery = vec![
                cx.subscribe(&controls, |app, _, LookAsk(q), cx| app.look_search(q.clone(), cx)),
                cx.subscribe(&grid, |app, _, Open(name), cx| {
                    app.go(Screen::Gallery(name.clone()), cx);
                }),
                cx.subscribe(&grid, |app, _, ContinueAsk(name), cx| app.continue_gallery(name, cx)),
                cx.subscribe(&grid, |app, _, Play(play), cx| {
                    app.go(Screen::Play(play.clone()), cx);
                    // the button that got here already says play
                    app.open_first = Some(true);
                }),
                cx.subscribe(&grid, |app, _, ShowDownloads, cx| app.go(Screen::Downloads, cx)),
                cx.subscribe(&grid, |app, _, SamplesAdded(got), cx| match got {
                    Ok(r) => app.galleries_added("Add", r.made.clone(), crate::galleries::samples_text(r), cx),
                    Err(e) => app.show_toast(e.clone(), false, cx),
                }),
                cx.subscribe(&grid, |app, _, EncryptLibrary, cx| app.open_encrypt_dialog(cx)),
                cx.subscribe(&grid, |app, _, RepairAsk(name), cx| app.repair(name.clone(), cx)),
                cx.subscribe(&grid, |app, _, ask: &FaceBlurAsk, cx| {
                    app.set_face_blur(ask.clone(), cx);
                }),
                cx.subscribe_in(
                    &grid,
                    window,
                    |app, _, ask: &crate::collage_view::CollageAsk, window, cx| {
                        app.ask_collage(ask.clone(), window, cx);
                    },
                ),
                cx.subscribe(&grid, |app, _, ShowPicturesEvent(text), cx| {
                    app.go(Screen::Search(text.clone()), cx);
                }),
                cx.subscribe(&grid, |app, _, EditRequest(edit), cx| app.apply_edit(edit.clone(), cx)),
                cx.subscribe(&grid, |app, _, save: &SaveSearch, cx| app.save_search(save, cx)),
                cx.subscribe(&grid, |app, _, ExportRequest(g), cx| app.open_export(g.clone(), cx)),
                cx.subscribe_in(&grid, window, |app, _, TagAsk(target), window, cx| {
                    app.open_tags(target.clone(), window, cx);
                }),
                cx.subscribe_in(&grid, window, |app, _, RegroupAsk(kind), window, cx| {
                    app.open_regroup(kind.clone(), window, cx);
                }),
                cx.subscribe_in(&grid, window, |app, _, ask: &CollectionsAsk, window, cx| {
                    app.collections_ask(ask, window, cx);
                }),
                cx.subscribe_in(&grid, window, |app, _, ColourAsk(names), window, cx| {
                    app.open_colour_picker(names.clone(), window, cx);
                }),
                // the first gallery grows Overview into a sidebar that grows
                cx.observe(&grid, |app, grid, cx| {
                    if !grid.read(cx).list.is_empty() {
                        app.grow("nav.overview", cx);
                    }
                }),
            ];
            self.galleries = Some(grid);
            self.load_collections(cx);
            self.load_smart_folders(cx);
            self.load_tag_groups(cx);
        }
        if let Some(grid) = &self.galleries {
            // galleries a download writes to can't be set aside
            let dl = self.downloads.clone();
            let saved = self.smart_folders.as_ref().map(Vec::len);
            let only = collections_view::shown(&self.screen, self.collections.as_deref());
            let smart = smart_view::shown(&self.screen, self.smart_folders.as_deref());
            grid.update(cx, |g, cx| {
                g.downloads = dl;
                g.ui.saved = saved;
                // a search typed on Galleries doesn't follow into a collection or smart folder: it showed one
                // just made as "No galleries match this search" (review 2026-12-02, x-collections.png)
                let entering = only
                    .as_ref()
                    .is_some_and(|c| g.collection.as_ref().map(|o| &o.0) != Some(&c.0))
                    || smart
                        .as_ref()
                        .is_some_and(|f| g.smart.as_ref().map(|o| &o.folder.id) != Some(&f.id));
                g.set_collection(only, cx);
                g.set_smart(smart, cx);
                if entering {
                    g.clear_search(window, cx);
                }
            });
        }
        self.galleries.clone()
    }

    /// Choose folder's **Start a new library**: the suggested folder is one Mezzotint proposes, not one the owner
    /// made, so taking it makes it (a missing folder the owner chose is still reported, never made), then opens it.
    pub fn start_new_library(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if let Err(e) = mezzotint_core::fsio::create_dir_all(&folder) {
            self.go(
                Screen::Problem(format!("Mezzotint couldn't make the folder {}: {e}", folder.display())),
                cx,
            );
            return;
        }
        self.open(folder, cx);
    }

    /// Whether `library.switch` is offered now: not after a lock (the Locked card offers only the key), during a
    /// conversion or while Start over's steps run.
    #[must_use]
    pub fn may_switch(&self) -> bool {
        !self.after_lock() && !self.starting_over && self.screen != Screen::Converting
    }

    /// The folder picker (Switch library…, Open a library…, Key needed's **Open another folder…**), then opens what was
    /// picked. Not during a conversion or Start over's steps.
    pub fn choose_folder(&mut self, cx: &mut Context<Self>) {
        if self.starting_over || self.screen == Screen::Converting {
            return;
        }
        let locked = self.after_lock();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use this folder".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(mut paths))) = picked.await
                && let Some(dir) = paths.pop()
            {
                let _ = this.update(cx, |app, cx| {
                    // a lock, a conversion or a Start over since the picker opened: the pick lands nowhere
                    if app.after_lock() != locked || app.starting_over || app.screen == Screen::Converting {
                        return;
                    }
                    // Switch library…: the open one closes as a lock closes it (key, engine and views let go) before
                    // the picked one opens; picking the same folder leaves it open
                    if app.data_dir.as_deref() == Some(dir.as_path()) && app.library.is_some() {
                        return;
                    }
                    if app.library.is_some() {
                        app.close_library(cx);
                    }
                    app.open(dir, cx);
                });
            }
        })
        .detach();
    }

    /// The start screen's state: `missing` the library asked for that isn't there, the recent libraries read now
    /// (a small file beside `data-dir`), each folder looked at once (is it still there).
    #[must_use]
    pub fn start(&self, missing: Option<PathBuf>, first_run: bool, suggestion: PathBuf) -> Screen {
        // the rows as the file has them; their folders are looked at off the UI thread once drawn (`check_start`)
        let recents = mezzotint_core::recents::read(&|k: &str| (self.env)(k))
            .into_iter()
            .map(|r| (r, false))
            .collect();
        let open_now = self.library.as_ref().and(self.data_dir.clone());
        Screen::Start(crate::start_screen::StartState {
            missing: missing.map(|p| (p, mezzotint_core::paths::Missing::Moved)),
            suggestion,
            first_run,
            said: None,
            other: None,
            recents,
            shown: Vec::new(),
            open_now,
            existing: false,
            checked: false,
        })
    }

    /// The start screen's look at the disk, once per screen and off the UI thread (a row on a dead network mount
    /// can take as long as it likes): which rows' folders are gone, why the missing library is (an unplugged drive?),
    /// and whether a library already sits in the suggested folder. Lands only on the same screen.
    fn check_start(&mut self, cx: &mut Context<Self>) {
        let Screen::Start(s) = &mut self.screen else { return };
        if std::mem::replace(&mut s.checked, true) {
            return;
        }
        let rows: Vec<PathBuf> = s.recents.iter().map(|(r, _)| r.path.clone()).collect();
        let missing = s.missing.as_ref().map(|m| m.0.clone());
        let suggestion = s.suggestion.clone();
        let check = cx.background_spawn({
            let (rows, missing, suggestion) = (rows.clone(), missing.clone(), suggestion.clone());
            async move {
                let gone: Vec<bool> = rows.iter().map(|p| !p.is_dir()).collect();
                let why = missing.map(|p| mezzotint_core::paths::why_missing(&p, &|m: &Path| m.is_dir()));
                (gone, why, crate::start_screen::is_library(&suggestion))
            }
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (gone, why, existing) = check.await;
            let _ = this.update(cx, |app, cx| {
                let Screen::Start(s) = &mut app.screen else { return };
                if s.suggestion != suggestion || s.missing.as_ref().map(|m| &m.0) != missing.as_ref() {
                    return;
                }
                for (r, g) in &mut s.recents {
                    if let Some(i) = rows.iter().position(|p| *p == r.path) {
                        *g = gone[i];
                    }
                }
                if let (Some(m), Some(why)) = (&mut s.missing, why) {
                    m.1 = why;
                }
                s.existing = existing;
                cx.notify();
            });
        })
        .detach();
    }

    /// Switch library…: the start screen, its recent libraries and the three ways in; the open library stays open
    /// until another is picked.
    pub fn switch_library(&mut self, cx: &mut Context<Self>) {
        let suggestion = startup::suggestion(&|k: &str| (self.env)(k));
        let screen = self.start(None, false, suggestion);
        self.go(screen, cx);
    }

    fn start_state(&mut self) -> Option<&mut crate::start_screen::StartState> {
        match &mut self.screen {
            Screen::Start(s) => Some(s),
            _ => None,
        }
    }

    /// **Try again**: the missing library opened again as it was asked for (a drive just plugged in).
    pub fn retry_missing(&mut self, cx: &mut Context<Self>) {
        if let Screen::Start(s) = &self.screen
            && let Some((path, _)) = s.missing.clone()
        {
            self.open(path, cx);
        }
    }

    /// A recent row (or **Open this library**): a folder that's gone becomes the missing one, with Find it…; the open
    /// library is closed first, and picking it again just goes back to it.
    pub fn open_recent(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.starting_over || self.screen == Screen::Converting {
            return;
        }
        // a row the check found gone: the missing state, with no disk read here (a dead mount would hang the window)
        let gone = matches!(&self.screen, Screen::Start(s) if s.recents.iter().any(|(r, g)| *g && r.path == path));
        if gone {
            let suggestion = startup::suggestion(&|k: &str| (self.env)(k));
            let screen = self.start(Some(path), false, suggestion);
            self.go(screen, cx);
            return;
        }
        if self.data_dir.as_deref() == Some(path.as_path()) && self.library.is_some() {
            self.go(Screen::Galleries, cx);
            return;
        }
        if self.library.is_some() {
            self.close_library(cx);
        }
        self.open(path, cx);
    }

    /// **Open anyway**: the other library **Find it…** turned up, opened as any picked folder is.
    pub fn open_other(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_recent(path, cx);
    }

    /// **Remove from this list**: the row goes; the folder is never touched.
    pub fn forget_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        if mezzotint_core::recents::forget(&|k: &str| (self.env)(k), path).is_err() {
            eprintln!("mezzotint: couldn't change the recent libraries");
        }
        if let Some(s) = self.start_state() {
            s.recents.retain(|(r, _)| r.path != path);
        }
        cx.notify();
    }

    /// **Show path** on an encrypted library's row: shown while this screen is (memory only).
    pub fn show_recent_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(s) = self.start_state() {
            s.shown.push(path.to_path_buf());
        }
        cx.notify();
    }

    /// **Find it…**: the folder picker, then the picked folder checked. The same library (by its id, ADR 0019) opens
    /// and its new place is remembered; another library is said and waits for **Open anyway**; a folder that holds no
    /// library is said and nothing changes. Only the picked folder is read.
    pub fn find_it(&mut self, cx: &mut Context<Self>) {
        let Screen::Start(s) = &self.screen else { return };
        let Some((missing, _)) = s.missing.clone() else { return };
        let id = s
            .recents
            .iter()
            .find(|(r, _)| r.path == missing)
            .and_then(|(r, _)| r.id.clone());
        let env = self.env.clone();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use this folder".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(mut paths))) = picked.await else { return };
            let Some(dir) = paths.pop() else { return };
            let (check, from) = (dir.clone(), missing.clone());
            let found = cx
                .background_spawn(async move {
                    if !crate::start_screen::is_library(&check) {
                        return None;
                    }
                    let same = mezzotint_core::recents::same_library(id.as_deref(), &check);
                    // its row follows it (a true fact whatever happens next), before the open notes it
                    if same && mezzotint_core::recents::moved(&|k: &str| env(k), &from, &check).is_err() {
                        eprintln!("mezzotint: couldn't change the recent libraries");
                    }
                    Some(same)
                })
                .await;
            let _ = this.update(cx, |app, cx| app.found(&missing, dir, found, cx));
        })
        .detach();
    }

    /// What **Find it…** picked: `None` no library, `Some(true)` the missing one, `Some(false)` another.
    fn found(&mut self, missing: &Path, dir: PathBuf, found: Option<bool>, cx: &mut Context<Self>) {
        // the screen moved on (a lock, the cover, another open) since the picker opened: the pick lands nowhere
        let still = matches!(&self.screen, Screen::Start(s) if s.missing.as_ref().is_some_and(|m| m.0 == missing));
        if !still || self.hidden {
            return;
        }
        match found {
            // the open remembers the new place once it opens
            Some(true) => self.open_recent(dir, cx),
            Some(false) => {
                if let Some(s) = self.start_state() {
                    s.said = Some(crate::start_screen::OTHER_LIBRARY.into());
                    s.other = Some(dir);
                }
            }
            None => {
                if let Some(s) = self.start_state() {
                    s.said = Some(crate::start_screen::NOT_A_LIBRARY.into());
                    s.other = None;
                }
            }
        }
        cx.notify();
    }

    /// Something arrived from outside: the addresses go to the arrivals panel once the library is open, its engine
    /// runs and the cover is down (at once, or whenever that is last), and only new ones bring the window forward.
    /// An empty arrival (a plain second launch) only brings the window forward. A picture file (`open`) goes to the
    /// plain viewer before the addresses, whatever the library's state, once the cover is down (`deliver`). Nothing
    /// here downloads or requests anything.
    pub fn receive(&mut self, a: Arrival, window: &mut Window, cx: &mut Context<Self>) {
        // behind the cover nothing comes forward: a page sending link after link mustn't keep taking the focus
        if a.is_empty() && !self.hidden {
            cx.activate(true);
            window.activate_window();
        }
        self.inbox.merge(a);
        self.deliver(window, cx);
        cx.notify();
    }

    /// Whether a drop on the main area or a paste on a grid may bring anything in now: a library open and shown, not
    /// under the cover, locked, opening, converting, behind a dialog or in the viewer (M46 decision 5). Not on a screen
    /// that isn't the library's: Start (Switch library…), a problem, Key needed, Converting or the definition editor.
    #[must_use]
    pub fn takes_drops(&self) -> bool {
        let library_screen = !matches!(
            self.screen,
            Screen::Start(_)
                | Screen::Problem(_)
                | Screen::KeyNeeded { .. }
                | Screen::Converting
                | Screen::SiteEditor(_)
        );
        self.library.is_some()
            && !self.hidden
            && !self.locked
            && !self.busy
            && !self.starting_over
            && library_screen
            && self.viewer.is_none()
            && !self.dialog_open()
    }

    /// Files or folders dropped on the main area (M46 decision 5). Folders open the Import screen planned from them
    /// (Import still waits for its own click); picture files are read into memory off the UI thread and land as one
    /// edit: into the gallery on screen, else a new gallery named after their folder. Refused silently when
    /// `takes_drops` says no. No temporary file, and no path recorded or shown.
    pub fn dropped(&mut self, paths: &ExternalPaths, _: &mut Window, cx: &mut Context<Self>) {
        if !self.takes_drops() {
            return;
        }
        let paths = paths.paths().to_vec();
        let generation = self.generation;
        let on = match &self.screen {
            Screen::Gallery(g) => Some(g.clone()),
            _ => None,
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (dirs, read, title) = cx
                .background_spawn(async move {
                    let (dirs, files) = crate::bring_in::split(&paths);
                    let read = (!files.is_empty()).then(|| crate::bring_in::read_pictures(&files));
                    (dirs, read, crate::bring_in::title_for(&files))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                // a lock, another library, the cover or the viewer meanwhile: nothing comes in
                if app.generation != generation || !app.takes_drops() {
                    return;
                }
                // folders take the screen to Import, so loose pictures beside them make their own gallery
                let on = if dirs.is_empty() { on } else { None };
                let importing = app.import.as_ref().is_some_and(|v| v.read(cx).progress.is_some());
                if !dirs.is_empty() && importing {
                    // the running import's rows stay: the folders wait for it to end
                    app.show_toast(crate::bring_in::IMPORT_RUNNING.into(), false, cx);
                } else if !dirs.is_empty() {
                    app.go(Screen::Import, cx);
                    if let Some(view) = app.import_screen(cx) {
                        view.update(cx, |v, cx| v.plan_many(dirs, cx));
                    }
                }
                match read {
                    None => {}
                    Some(Err(crate::bring_in::TooMany)) => {
                        app.show_toast(crate::bring_in::TOO_MANY.into(), false, cx);
                    }
                    Some(Ok((pictures, left_out))) if pictures.is_empty() => {
                        app.show_toast(crate::bring_in::left_out_text(left_out), false, cx);
                    }
                    Some(Ok((pictures, left_out))) => {
                        let came = crate::bring_in::Came::Dropped;
                        app.bring_in(came, on.as_deref(), &title, pictures, left_out, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `library.paste` on a grid (M46 decision 5): a copied picture comes in as one dropped file would (into the
    /// gallery on screen, else a new "Pasted picture" gallery); otherwise the addresses in the clipboard's text go to
    /// the arrivals panel, where they wait for Download as any arrival does. Nothing usable says so.
    pub fn paste_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.takes_drops() {
            return;
        }
        let item = cx.read_from_clipboard();
        let entries = item.as_ref().map_or(&[][..], gpui_kit::ClipboardItem::entries);
        let picture = entries.iter().find_map(|e| match e {
            gpui_kit::ClipboardEntry::Image(img) => crate::bring_in::pasted_picture(&img.bytes),
            _ => None,
        });
        if let Some(picture) = picture {
            let on = match &self.screen {
                Screen::Gallery(g) => Some(g.clone()),
                _ => None,
            };
            let came = crate::bring_in::Came::Pasted;
            return self.bring_in(came, on.as_deref(), crate::bring_in::PASTED_TITLE, vec![picture], 0, cx);
        }
        // one address alone comes in too: a grid has no box for it to stay in, as the Downloads box keeps it
        let text = item.and_then(|i| i.text());
        if text.as_ref().is_some_and(|t| t.len() > crate::send::MAX_TEXT) {
            return self.show_toast(crate::bring_in::TOO_MUCH_TEXT.into(), false, cx);
        }
        match text.map(|t| crate::send::parse_text(&t)) {
            Some(a) if !a.addresses.is_empty() => self.receive(a, window, cx),
            _ => self.show_toast(crate::bring_in::NOTHING_TO_PASTE.into(), false, cx),
        }
    }

    /// Dropped or pasted pictures as one edit through `apply_edit`, its toast saying what came in and what was left
    /// out. A new gallery reaches the rules as an import's does.
    fn bring_in(
        &mut self,
        came: crate::bring_in::Came,
        on: Option<&str>,
        title: &str,
        pictures: Vec<mezzotint_core::edits::PictureBytes>,
        left_out: usize,
        cx: &mut Context<Self>,
    ) {
        let n = pictures.len();
        // the undo entry keeps the short words; the toast says what was left out too
        let label = crate::bring_in::done_label(came, on.is_some(), n);
        let toast = crate::bring_in::done_text(came, on.is_some(), n, left_out, self.prefs.safe_mode);
        let edit = crate::bring_in::edit_for(on, title, pictures);
        let made = matches!(edit, Edit::Imported { .. }).then_some((mezzotint_core::rules::events::How::Import, 0));
        let toast = (toast != label).then_some(toast);
        self.apply_edit_with(label, edit, EditExtra { toast, made }, cx);
    }

    /// Hands the inbox to the arrivals panel when it can be shown. Only addresses the panel didn't already list take
    /// over the screen; the same link sent again just updates the panel. When downloading didn't start, the
    /// addresses wait and the Downloads screen says why, taking over the screen once for each new one.
    fn deliver(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // a picture file opens whatever the library's state (none, locked, converting), but never under the cover
        if !self.hidden
            && let Some(path) = self.inbox.open.take()
        {
            cx.activate(true);
            window.activate_window();
            self.open_loose(path, window, cx);
        }
        if self.inbox.is_empty() || self.hidden || self.busy || self.library.is_none() {
            return;
        }
        let Some(view) = self.downloads_screen(window, cx) else {
            if self.downloads_problem.is_some() && self.inbox.addresses.len() > self.stranded {
                self.stranded = self.inbox.addresses.len();
                self.take_over(window, cx);
            }
            return;
        };
        let inbox = std::mem::take(&mut self.inbox);
        self.stranded = 0;
        let arrivals = view.read(cx).arrivals.clone();
        let added = arrivals.update(cx, |p, cx| {
            cx.notify();
            p.add(inbox)
        });
        if added > 0 {
            self.take_over(window, cx);
        }
    }

    /// Opens a picture file from outside the library in the plain viewer, with the keyboard in it, whatever the
    /// library's state. What it covers stays as it was underneath (a go-through pass included, marks and all), and
    /// shows again as it closes. A second picture opens in the same viewer. The one exception: addresses arriving
    /// with the picture (`deliver`) take the screen underneath to Downloads, as any arrival does, closing a library
    /// viewer or slideshow there; they wait in the arrivals panel, under the plain viewer, for a click.
    pub fn open_loose(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden {
            // never under the cover: it waits in the inbox like an arrival (`deliver` takes it once the cover is down)
            self.inbox.open = Some(path);
            return;
        }
        // a tour's card would hold the keyboard under it: the tour ends, back where it began
        self.end_tour(true, cx);
        // a slideshow under it stops, so no tick moves on (or marks a picture seen) behind the plain viewer
        if let Some(viewer) = &self.viewer {
            viewer.update(cx, |v, cx| v.set_playing(false, cx));
        }
        if let Some(loose) = &self.loose {
            loose.update(cx, |l, cx| l.open(path, cx));
        } else {
            let loose = cx.new(|cx| crate::loose_viewer::LooseViewer::new(path, cx));
            self.loose_watch = Some(
                cx.subscribe(&loose, |app, _, e: &crate::loose_viewer::LooseEvent, cx| match e {
                    crate::loose_viewer::LooseEvent::Close => app.retire_loose(cx),
                    crate::loose_viewer::LooseEvent::Import(folder) => app.loose_import(folder.clone(), cx),
                }),
            );
            self.loose = Some(loose);
        }
        if let Some(loose) = &self.loose {
            loose.read(cx).focus.clone().focus(window, cx);
        }
        cx.notify();
    }

    /// Lets the plain viewer go, and a picture still waiting for it; its decodes leave the atlas on the next frame.
    /// What it covered has the keyboard again.
    pub(crate) fn retire_loose(&mut self, cx: &mut App) {
        self.inbox.open = None;
        self.loose_watch = None;
        if let Some(loose) = self.loose.take() {
            self.retired.extend(loose.update(cx, |l, _| l.take_images()));
            // Report this site…'s preview under it takes the keyboard back, so its Esc still closes it
            match &self.report {
                Some(report) => self.restore_focus = Some(report.read(cx).focus.clone()),
                None => self.refocus = true,
            }
        }
    }

    /// The plain viewer's **Import this folder** can show: a library open, unlocked and not converting.
    fn loose_imports(&self) -> bool {
        self.library.is_some() && !self.locked && !self.busy && self.screen != Screen::Converting
    }

    /// **Import this folder**: the viewer closes and Import opens with `folder` planned; nothing is copied until
    /// Import is pressed there. A pass with a mark holds the move behind its card, as every move elsewhere: the plain
    /// viewer then stays (drawn again once the card is answered), so Import this folder can be pressed again.
    fn loose_import(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if !self.loose_imports() {
            return;
        }
        self.go(Screen::Import, cx);
        if self.screen != Screen::Import {
            cx.notify();
            return;
        }
        self.retire_loose(cx);
        if self.import.as_ref().is_some_and(|v| v.read(cx).progress.is_some()) {
            // the running import's rows stay
            self.show_toast(crate::bring_in::IMPORT_RUNNING.into(), false, cx);
        } else if let Some(view) = self.import_screen(cx) {
            view.update(cx, |v, cx| v.plan(folder, cx));
        }
        cx.notify();
    }

    /// An arrival worth seeing: the window comes forward, a slideshow's full screen goes (as closing the viewer
    /// would), and Downloads shows.
    fn take_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.activate(true);
        window.activate_window();
        // a pass with something decided stays as it is, card unasked: the arrival waits on Downloads
        if self.pass_marked(cx) {
            return;
        }
        if self.viewer.is_some() && self.entered_fullscreen && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.entered_fullscreen = false;
        self.seen_fullscreen = false;
        // the definition editor with unsaved text stays: only the owner's own move asks to leave it
        let unsaved = matches!(self.screen, Screen::SiteEditor(_))
            && self.site_editor.as_ref().is_some_and(|e| e.read(cx).unsaved(cx));
        if !unsaved {
            self.go(Screen::Downloads, cx);
        }
    }

    /// Shows `screen`: the owner's move (a sidebar row, a key, the palette, a link on a screen). A pass with something
    /// decided holds it behind its card (`pass_holds`).
    pub fn go(&mut self, screen: Screen, cx: &mut Context<Self>) {
        // a pass with something decided isn't left by a move: its card asks first
        if self.pass_holds(cx) {
            return;
        }
        self.go_unheld(screen, cx);
    }

    /// `go` for the window's own moves, not the owner's (an import's end, the gallery on screen trashed, a tour's end,
    /// the open's start screen): never held by a pass, which goes with the viewer, unwritten.
    pub(crate) fn go_unheld(&mut self, screen: Screen, cx: &mut Context<Self>) {
        // "a gallery" (Show me into a gallery's screen): the one on screen, else the first listed
        let screen = match screen {
            Screen::Gallery(name) if name.is_empty() => match &self.screen {
                Screen::Gallery(on) => Screen::Gallery(on.clone()),
                _ => match self.galleries.as_ref().and_then(|g| {
                    let g = g.read(cx);
                    g.shown.first().map(|&i| g.list[i].name.clone())
                }) {
                    Some(first) => Screen::Gallery(first),
                    None => Screen::Galleries,
                },
            },
            s => s,
        };
        // leaving the editor with unsaved text asks first; the editor's Leave comes back here once it is let go
        if matches!(self.screen, Screen::SiteEditor(_)) && !matches!(screen, Screen::SiteEditor(_)) {
            if let Some(editor) = &self.site_editor
                && editor.read(cx).unsaved(cx)
            {
                editor.update(cx, |e, cx| e.ask_leave(screen, cx));
                return;
            }
            self.site_editor = None;
            self.editor_seed = None;
        }
        // a real move between navigable screens goes on Go back's trail, and forgets Go forward's (a tour's moves
        // are its own: it ends where it began)
        if !self.stepping && self.tour.is_none() && self.screen != screen && on_trail(&self.screen) && on_trail(&screen)
        {
            let here = self.visit_here(cx);
            self.trail_back.push(here);
            if self.trail_back.len() > TRAIL_MAX {
                self.trail_back.remove(0);
            }
            self.trail_fwd.clear();
        }
        // only a real move takes the keyboard back: an arrival's go(Downloads) while the owner types in the
        // addresses box must leave the box focused
        self.refocus |= self.screen != screen || self.viewer.is_some();
        // the ring points at a control on the screen being left, and the cheat-sheet listed its keys
        self.ring = None;
        if self.screen != screen {
            self.screen_moves += 1;
            self.cheat_sheet = false;
            self.tours_card = false;
            self.sign_in_help = None;
            self.retire_report();
            self.retire_survey(cx);
        }
        self.retire_viewer(cx);
        // a look now, rather than at the next slow poll
        if let Some(view) = &self.downloads_view {
            view.update(cx, DownloadsView::refresh);
        }
        self.open_first = None;
        self.go_to = None;
        self.continue_at = None;
        // a saved Starred search's text is for the Starred grid about to be made, not a later visit
        if screen != Screen::Starred {
            self.pending_query = None;
        }
        self.note_parent(&screen);
        self.screen = screen;
        // the recovery banner names the passphrase only while the library has one (Settings may have changed it)
        if self.screen == Screen::Galleries {
            self.read_recovery_passphrase(cx);
        }
        // a screen visited by any route (its row, the palette, a key, a link) grows its row; a tour's steps don't
        if self.tour.is_none()
            && let Some(row) = row_of_screen(&self.screen)
        {
            self.grow(row, cx);
        }
        // remembered only for "The last screen I used": otherwise a trail of screens on disk for nothing
        if self.library.is_some()
            && self.prefs.start_screen == StartScreen::Last
            && let Some(top) = Self::start_of(&self.screen)
            && self.prefs.last_screen.as_ref() != Some(&top)
        {
            self.prefs.last_screen = Some(top);
            self.save_prefs(cx);
        }
        cx.notify();
    }

    /// Notes where **Back** goes from `to` and which list's row stays current (review 2026-12-11 N2): a gallery or
    /// a search opened from a list remembers it, one opened from another of them keeps the list; anything else forgets.
    fn note_parent(&mut self, to: &Screen) {
        if *to == self.screen {
            return;
        }
        let list = |s: &Screen| {
            matches!(
                s,
                Screen::Galleries
                    | Screen::Home
                    | Screen::NewPictures
                    | Screen::Starred
                    | Screen::Collection(_)
                    | Screen::SmartFolder(_)
            )
        };
        let child = |s: &Screen| matches!(s, Screen::Gallery(_) | Screen::Search(_) | Screen::Looks(_));
        if child(to) && list(&self.screen) {
            self.back_to = Some(self.screen.clone());
            self.from_root = Some(self.screen.clone());
        } else if child(to) && child(&self.screen) {
            self.back_to = Some(self.screen.clone());
        } else {
            self.back_to = None;
            self.from_root = None;
        }
    }

    /// The screen above this one, where **Back** goes: Downloads over History, Log and Find, Sites over the
    /// definition editor, Galleries over a collection or smart folder, and the list a gallery's search came from.
    /// None on a top-level screen and in a gallery (its bar has no room; Esc and
    /// the sidebar's highlighted row lead back).
    #[must_use]
    pub fn parent(&self) -> Option<Screen> {
        match &self.screen {
            Screen::History | Screen::Log | Screen::Find => Some(Screen::Downloads),
            Screen::SiteEditor(_) => Some(Screen::Sites),
            Screen::Collection(_) | Screen::SmartFolder(_) => Some(Screen::Galleries),
            Screen::Search(_) | Screen::Looks(_) => self.back_to.clone(),
            _ => None,
        }
    }

    /// The screen whose sidebar row is current: the screen itself, or the one a sub-screen sits under ("you are
    /// here", review 2026-12-11 N2 and C4).
    #[must_use]
    pub fn here(&self) -> &Screen {
        match &self.screen {
            Screen::History | Screen::Log | Screen::Find => &Screen::Downloads,
            Screen::SiteEditor(_) => &Screen::Sites,
            Screen::Gallery(_) | Screen::Search(_) | Screen::Looks(_) => {
                self.from_root.as_ref().unwrap_or(&self.screen)
            }
            s => s,
        }
    }

    /// **Back** at a toolbar's start: the rule editor goes back to the rules, any other sub-screen to its parent.
    pub fn go_up(&mut self, cx: &mut Context<Self>) {
        if self.screen == Screen::Rules
            && let Some((rules, _)) = &self.rules_view
            && rules.read(cx).editing()
        {
            rules.update(cx, crate::rules_screen::RulesView::close_editor);
            return;
        }
        if let Some(parent) = self.parent() {
            self.go(parent, cx);
        }
    }

    /// What a toolbar's **Back** names: the place it goes to.
    fn back_label(&self, cx: &App) -> Option<SharedString> {
        if self.screen == Screen::Rules {
            let editing = self.rules_view.as_ref().is_some_and(|(r, _)| r.read(cx).editing());
            return editing.then(|| "Back to Rules".into());
        }
        let name = match self.parent()? {
            Screen::Downloads => "Downloads",
            Screen::Sites => "Sites",
            Screen::Galleries => "Galleries",
            Screen::Home => "Home",
            Screen::NewPictures => "New pictures",
            Screen::Starred => "Starred",
            Screen::Collection(_) => "the collection",
            Screen::SmartFolder(_) => "the smart folder",
            Screen::Gallery(_) => "the gallery",
            Screen::Search(_) => "the pictures",
            Screen::Looks(_) => "the look search",
            Screen::Settings => "Settings",
            Screen::Trash => "the Trash",
            Screen::Duplicates => "Duplicates",
            Screen::Import => "Import",
            Screen::Rules => "Rules",
            _ => "the last screen",
        };
        Some(format!("Back to {name}").into())
    }

    /// **Go to gallery**: the picture's gallery, with the keyboard on the picture and its tile in view (the viewer
    /// closes with the move). A gallery out of sight says it isn't available, as any stale route to it does.
    pub fn go_to_picture(&mut self, id: (String, String), cx: &mut Context<Self>) {
        if self.pass_holds(cx) {
            return;
        }
        self.go_unheld(Screen::Gallery(id.0.clone()), cx);
        self.go_to = Some(id);
    }

    /// The screen on show as a step of the trails: a gallery keeps the picture its grid's keyboard is on.
    fn visit_here(&self, cx: &App) -> Visit {
        let picture = match &self.screen {
            Screen::Gallery(name) => self
                .pictures
                .as_ref()
                .and_then(|g| g.read(cx).cursor.clone())
                .filter(|(g, _)| g == name),
            _ => None,
        };
        Visit {
            screen: self.screen.clone(),
            picture,
            back_to: self.back_to.clone(),
            from_root: self.from_root.clone(),
        }
    }

    /// How many screens **Go back** and **Go forward** would step through now.
    #[must_use]
    pub fn trail_lens(&self) -> (usize, usize) {
        (self.trail_back.len(), self.trail_fwd.len())
    }

    /// Forgets both trails: a lock, a close, the panic key and a narrowing view (memory only, and a step back may
    /// name a gallery now out of sight).
    fn drop_trail(&mut self) {
        self.trail_back.clear();
        self.trail_fwd.clear();
    }

    /// Forgets the look searches' results on both trails (Search by look turned off: they are stale).
    pub(crate) fn drop_look_visits(&mut self) {
        for trail in [&mut self.trail_back, &mut self.trail_fwd] {
            trail.retain(|v| !matches!(v.screen, Screen::Looks(_)));
        }
    }

    /// **Go back** (`back`) or **Go forward**: in the viewer Go back closes it first (zoomed or not); else the
    /// last screen of one trail shows (a gallery with the keyboard on its picture again) and the screen left goes on
    /// the other. A gallery since gone says it isn't available, as any stale route to it does.
    pub fn step_trail(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        // a tour moves the window itself and returns to its own place when it ends
        if self.tour.is_some() {
            return;
        }
        if self.pass_holds(cx) {
            return;
        }
        if back && self.viewer_shown() {
            if let Some(viewer) = self.viewer.clone() {
                let index = viewer.read(cx).index;
                self.viewer_event(&viewer, &ViewerEvent::Close(index), window, cx);
                self.refocus = true;
            }
            return;
        }
        let from = if back {
            &mut self.trail_back
        } else {
            &mut self.trail_fwd
        };
        // a step to the screen already on show (reached by a move the trail doesn't hold) is no step
        let Some(visit) = std::iter::from_fn(|| from.pop()).find(|v| v.screen != self.screen) else {
            return;
        };
        let here = on_trail(&self.screen).then(|| self.visit_here(cx));
        self.stepping = true;
        self.go(visit.screen.clone(), cx);
        self.stepping = false;
        if self.screen != visit.screen {
            // the definition editor asked to keep its unsaved text: nothing moved, the step stays
            let from = if back {
                &mut self.trail_back
            } else {
                &mut self.trail_fwd
            };
            from.push(visit);
            return;
        }
        if let Some(here) = here {
            let to = if back {
                &mut self.trail_fwd
            } else {
                &mut self.trail_back
            };
            to.push(here);
            if to.len() > TRAIL_MAX {
                to.remove(0);
            }
        }
        // a gallery or search keeps where its Back went and its list's row, whatever screen the step came from
        if matches!(visit.screen, Screen::Gallery(_) | Screen::Search(_) | Screen::Looks(_)) {
            self.back_to = visit.back_to;
            self.from_root = visit.from_root;
        }
        if let Some(picture) = visit.picture {
            // the gallery's grid is made anew on the next frame, opening with the keyboard on it (`go_to`)
            self.go_to = Some(picture);
        }
    }

    /// The cheat-sheet or the Tours card is up: one is open and no viewer is (the viewer keeps its own dark list of
    /// keys).
    fn sheet_shown(&self) -> bool {
        (self.cheat_sheet || self.tours_card) && self.viewer.is_none()
    }

    /// A dialog or chooser is over the screen: it holds the keyboard as it holds the pointer, so the root's actions
    /// (Starred, Help, Undo, a screen's own) wait until it closes. Esc, the palette's own key and Hide again (which
    /// only narrows what shows, closing the dialog) stay free.
    pub fn dialog_open(&self) -> bool {
        #[cfg(feature = "plugins")]
        let choosing = self.choosing.is_some();
        #[cfg(not(feature = "plugins"))]
        let choosing = false;
        self.export.is_some()
            || choosing
            || self.palette.is_some()
            || self.tag_editor.is_some()
            || self.regroup.is_some()
            || self.upscale.dialog_open()
            || self.collage.dialog_open()
            || self.smart_dialog.is_some()
            || self.colour_picker.is_some()
            || self.clear_seen_ask
            || self.sign_in_help.is_some()
            || self.report.is_some()
            || self.delete_now_ask.is_some()
            || self.keep_bigger_ask.is_some()
            || self.start_over.is_some()
            || self.rebuild.is_some()
            || self.recovery.is_some()
            || self.about_text.is_some()
            || self.reveal_prompt.is_some()
            || self.collection_picker.is_some()
            // a tour holds the keyboard as a dialog does: keys bound everywhere wait
            || self.tour.is_some()
            // Go through one by one's card asks what to do with the pass, as a dialog does
            || self.pass_card
    }

    /// The ☰ menu is open with the keyboard in it: a key bound everywhere waits, as under a dialog. A row's own
    /// action is sent once the menu has handed the keyboard back to where it opened from, so it still runs.
    fn menu_has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.app_menu
            .as_ref()
            .is_some_and(|m| gpui_kit::Focusable::focus_handle(m.menu.read(cx), cx).contains_focused(window, cx))
    }

    /// `listener`, doing nothing while a dialog holds the keyboard (`dialog_open`): a key bound everywhere (secondary-2,
    /// F1) would otherwise change the screen behind the dialog that a click on the sidebar can't reach.
    fn held<A: 'static>(
        cx: &mut Context<Self>,
        listener: impl Fn(&mut Self, &A, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        cx.listener(move |app, a, window, cx| {
            if !app.dialog_open() && !app.menu_has_keyboard(window, cx) {
                listener(app, a, window, cx);
            }
        })
    }

    /// The registry group of the screen on show, which the cheat-sheet lists first; none before a library opens.
    fn screen_group(&self) -> Option<Group> {
        self.library.as_ref()?;
        match self.screen {
            Screen::Galleries | Screen::Collection(_) | Screen::SmartFolder(_) => Some(Group::Galleries),
            Screen::Gallery(_)
            | Screen::Starred
            | Screen::NewPictures
            | Screen::Play(_)
            | Screen::Search(_)
            | Screen::Looks(_) => Some(Group::Pictures),
            Screen::Downloads | Screen::Find => Some(Group::Downloads),
            Screen::Duplicates => Some(Group::Duplicates),
            _ => None,
        }
    }

    /// `app.back` (Esc): ends a tour, else closes the cheat-sheet or the Tours card. Its handler is drawn only while
    /// one of them is up. A text field's own Esc goes on to it, and the sheet has the keyboard while it shows, so a
    /// grid's Esc can't take it.
    fn back(&mut self, cx: &mut Context<Self>) {
        if self.tour.is_some() {
            self.end_tour(true, cx);
        } else {
            self.cheat_sheet = false;
            self.tours_card = false;
            cx.notify();
        }
    }

    /// Opens the ☰ menu (`app.menu`: the button, or F10) for what has the keyboard now, or closes it. `from_button`:
    /// its Esc gives the keyboard back to the button (with F10, it stays where it was). Not over a dialog or a
    /// conversion, and only on a system that draws the button (`app_menu::shown`).
    pub fn toggle_app_menu(&mut self, from_button: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.app_menu.take() {
            open.target.focus(window, cx);
            cx.notify();
            return;
        }
        if !crate::app_menu::shown(cx)
            || self.library.is_none()
            || self.screen == Screen::Converting
            || self.dialog_open()
        {
            return;
        }
        let target = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        let menu = crate::app_menu::build(&target, self.switches_on(), window, cx);
        let dismissed = cx.subscribe_in(&menu, window, |app, _, _: &gpui_kit::DismissEvent, window, cx| {
            // a row ran or a click elsewhere closed it: the menu gave the keyboard back already; Esc hands it on to
            // the button it opened from
            if let Some(open) = app.app_menu.take()
                && open.escaped
                && let Some(back) = open.back
            {
                back.focus(window, cx);
            }
            cx.notify();
        });
        gpui_kit::Focusable::focus_handle(menu.read(cx), cx).focus(window, cx);
        self.app_menu = Some(crate::app_menu::Open {
            menu,
            target,
            back: from_button.then(|| self.menu_focus.clone()),
            escaped: false,
            dismissed,
        });
        cx.notify();
    }

    /// The open ☰ menu, above its button at the sidebar's foot, below it in a toolbar (the sidebar folded), or at the
    /// window's top left when neither is drawn (the viewer).
    fn app_menu_overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let open = self.app_menu.as_ref()?;
        let gap = px(4.);
        let placed = match self.menu_at {
            Some(b) if !self.sidebar_shown() => anchored()
                .anchor(gpui_kit::Anchor::TopLeft)
                .position(gpui_kit::point(b.origin.x, b.bottom() + gap)),
            Some(b) => anchored()
                .anchor(gpui_kit::Anchor::BottomLeft)
                .position(gpui_kit::point(b.origin.x, b.origin.y - gap)),
            None => anchored().position(gpui_kit::point(px(8.), px(8.))),
        };
        Some(
            deferred(
                placed.snap_to_window_with_margin(px(8.)).child(
                    div()
                        .id("app-menu-popup")
                        .test_support()
                        // Esc reaches the menu's own Cancel after this: noted, so the dismissal knows it was Esc
                        .capture_action(cx.listener(|app, _: &gpui_kit::base::actions::Cancel, _, _| {
                            if let Some(open) = &mut app.app_menu {
                                open.escaped = true;
                            }
                        }))
                        .child(open.menu.clone()),
                ),
            )
            .with_priority(POPUP_LAYER)
            .into_any_element(),
        )
    }

    /// The ☰ button, first in the sidebar's foot (or beside the unfold button in a toolbar, folded).
    /// The window's own title bar (`app_menu::title_bar`): the ☰ button and the app's name, with the window's
    /// buttons at the end in the desktop's order. gpui-kit's `TitleBar` drags, zooms on a double click and opens the
    /// window menu on a right click. Under the cover only the name and the window's buttons.
    fn title_bar_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let menu =
            (!self.hidden).then(|| menu_button(cx.weak_entity(), self.app_menu.is_some(), &self.menu_focus, None));
        let muted = cx.theme().muted_foreground;
        gpui_kit::component::TitleBar::new().child(
            div()
                .id("title-bar-lead")
                .flex()
                .items_center()
                .gap_2()
                .children(menu)
                .child(div().text_sm().text_color(muted).child(crate::privacy::TITLE)),
        )
    }

    fn app_menu_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let side = look::current(cx).metrics().nav_row;
        menu_button(cx.weak_entity(), self.app_menu.is_some(), &self.menu_focus, Some(side))
    }

    /// Whether the sidebar is drawn: in the viewer only when its `B` asked (`sidebar_in_viewer`); elsewhere unless
    /// folded away (`app.toggle_sidebar`), when a Show me ring or a tour pointing into it unfolds it for their span.
    #[must_use]
    pub fn sidebar_shown(&self) -> bool {
        if self.viewer_shown() {
            return self.sidebar_in_viewer;
        }
        let inside = |id: &str| SIDEBAR_ANCHORS.contains(&id);
        // a tour keeps it out from its first step into it to its end, so it doesn't come and go between steps
        !self.prefs.sidebar.folded
            || self.sidebar_held
            || self.ring.is_some_and(|r| inside(r.id))
            || self
                .tour
                .as_ref()
                .is_some_and(|t| t.steps.iter().take(t.at + 1).any(|s| inside(s.anchor)))
    }

    /// The press that took a ring away has come up: a folded sidebar it held out goes, once the control's click has
    /// acted. Deferred: the action a click sends is itself deferred, and a frame drawn before it ran would drop the
    /// control it came from (and with it the way to the root's handler).
    fn release_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.sidebar_held {
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = this.update(cx, |app, cx| {
                    app.sidebar_held = false;
                    cx.notify();
                });
            });
        }
    }

    /// `app.toggle_sidebar`: folds the sidebar away, or brings it back, and remembers it (`sidebar.folded`). Not in
    /// the viewer, whose own `B` shows it for one viewing.
    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.viewer_shown() {
            return;
        }
        // the ☰ menu opened from the button that is moving: it goes, rather than hang where the button was
        self.app_menu = None;
        let sidebar = SidebarPrefs {
            folded: !self.prefs.sidebar.folded,
            ..self.prefs.sidebar.clone()
        };
        self.set_sidebar(sidebar, cx);
    }

    /// The unfold button and, on Linux, the ☰ beside it: what the toolbars draw first while the sidebar is folded.
    fn toolbar_lead(&self, cx: &mut Context<Self>) -> Option<std::rc::Rc<dyn Fn() -> Vec<gpui_kit::AnyElement>>> {
        let app = cx.weak_entity();
        let folded = !self.sidebar_shown();
        let menu = (folded && crate::app_menu::shown(cx) && !self.title_bar)
            .then(|| (self.app_menu.is_some(), self.menu_focus.clone()));
        let fold = self.fold_focus.clone();
        let back = self.back_label(cx);
        if !folded && back.is_none() {
            return None;
        }
        Some(std::rc::Rc::new(move || {
            let mut lead = Vec::new();
            if folded {
                lead.push(fold_button(true, false, &fold).into_any_element());
            }
            if let Some((open, focus)) = &menu {
                lead.push(menu_button(app.clone(), *open, focus, None).into_any_element());
            }
            if let Some(label) = &back {
                let app = app.clone();
                lead.push(
                    chrome::button("toolbar-back", crate::qa::Kind::Navigates)
                        .icon(IconName::ChevronLeft)
                        .ghost()
                        .compact()
                        .tooltip(label.clone())
                        .accessibility_label("Back")
                        .on_click(move |_, _, cx| {
                            app.update(cx, MezzotintApp::go_up).ok();
                        })
                        .into_any_element(),
                );
            }
            lead
        }))
    }

    /// Opens the palette over the screen, or closes it (`app.palette`).
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // a conversion under way: nothing to go to, nothing to run (ADR 0016)
        if self.screen == Screen::Converting {
            return;
        }
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        // not over another dialog: it holds the keyboard
        if self.dialog_open() {
            return;
        }
        // only an open library's galleries, and only from memory
        let list = self.galleries.as_ref().map(|g| g.read(cx).list.clone());
        let saved = self.smart_folders.clone();
        let library = self.library.as_ref().map(|_| {
            (
                list.as_deref().unwrap_or_default(),
                saved.as_deref().unwrap_or_default(),
            )
        });
        self.palette = Some(Palette::open(library, window, cx));
        cx.notify();
    }

    /// Opens the tag editor over `target`, with the keyboard in its field.
    pub fn open_tags(&mut self, target: TagTarget, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let editor = cx.new(|cx| TagEditor::new(lib, target, window, cx));
        self.tag_watch = Some(
            cx.subscribe_in(&editor, window, |app, _, TagsClosed(done), window, cx| {
                let into_pass = std::mem::take(&mut app.tags_into_pass);
                app.close_tags(Some(window), cx);
                match (done, &app.viewer) {
                    // a pass's tags wait for its Apply
                    (Some((_, Edit::PictureTags(list))), Some(viewer)) if into_pass => {
                        viewer.update(cx, |v, cx| v.pass_tags(list.clone(), cx));
                    }
                    (Some((label, edit)), _) if !into_pass => app.apply_edit_as(label.clone(), edit.clone(), cx),
                    _ => {}
                }
            }),
        );
        self.tags_into_pass = false;
        let input = editor.read(cx).input.clone();
        input.update(cx, |s, cx| s.focus(window, cx));
        self.tag_editor = Some(editor);
        cx.notify();
    }

    /// Closes the tag editor; what had the keyboard before has it again (when a window is at hand).
    fn close_tags(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.tag_watch = None;
        if let Some(editor) = self.tag_editor.take()
            && let Some(window) = window
            && let Some(back) = editor.read(cx).back.clone()
        {
            back.focus(window, cx);
        }
        cx.notify();
    }

    /// Opens Rename, Merge into… or Move to new gallery, with the keyboard in its field.
    pub fn open_regroup(&mut self, kind: crate::regroup_dialogs::Regroup, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.is_none() {
            return;
        }
        // every gallery, not only the ones a search or a collection shows: the one to merge into may be elsewhere
        let galleries: Vec<(String, String)> = self.galleries.as_ref().map_or_default(|g| {
            g.read(cx)
                .list
                .iter()
                .map(|s| (s.name.clone(), s.title.clone()))
                .collect()
        });
        let dl = self.downloads.clone();
        let dialog = cx.new(|cx| RegroupDialog::new(kind, &galleries, dl, window, cx));
        let watch = cx.subscribe_in(&dialog, window, |app, dialog, RegroupClosed(done), window, cx| {
            if let Some(back) = dialog.read(cx).back.clone() {
                back.focus(window, cx);
            }
            app.regroup = None;
            if let Some((label, edit)) = done {
                // the grid's picks were what it acted on
                if let Some(grid) = &app.galleries {
                    grid.update(cx, |g, cx| g.set_selecting(false, cx));
                }
                if let Some(grid) = &app.pictures {
                    grid.update(cx, PicturesView::leave_selecting);
                }
                app.apply_edit_as(label.clone(), edit.clone(), cx);
            }
            cx.notify();
        });
        let input = dialog.read(cx).input.clone();
        input.update(cx, |s, cx| s.focus(window, cx));
        self.regroup = Some((dialog, watch));
        cx.notify();
    }

    /// The collections as the file has them now (an undo, a merge's trashed gallery), unless a change of them still
    /// waits: the list in memory already holds it. Only after an edit that can change what they show (a star never
    /// does, and isn't worth a read of the file).
    fn collections_after(&mut self, leaves: &[&Edit], cx: &mut Context<Self>) {
        let regrouped = leaves.iter().any(|e| {
            matches!(
                e,
                Edit::Collections(_)
                    | Edit::Merge { .. }
                    | Edit::Split { .. }
                    | Edit::TrashGalleries(_)
                    | Edit::RestoreGalleries(_)
            )
        });
        let waiting = self
            .queued
            .iter()
            .any(|(_, e)| matches!(e, Some((_, Edit::Collections(_), _))));
        if regrouped && !waiting {
            self.load_collections(cx);
        }
        // an undo of a smart folder or tag group change: the list as the file has it now, unless another waits
        let queued = |f: fn(&Edit) -> bool| {
            self.queued
                .iter()
                .any(|(_, e)| e.as_ref().is_some_and(|(_, e, _)| f(e)))
        };
        let smart = |e: &Edit| matches!(e, Edit::SmartFolders(_));
        let groups = |e: &Edit| matches!(e, Edit::TagGroups(_));
        let rules = |e: &Edit| matches!(e, Edit::Rules(_));
        let (smart_waits, groups_wait, rules_wait) = (queued(smart), queued(groups), queued(rules));
        if leaves.iter().any(|e| smart(e)) && !smart_waits {
            self.load_smart_folders(cx);
        }
        if leaves.iter().any(|e| groups(e)) && !groups_wait {
            self.load_tag_groups(cx);
        }
        if leaves.iter().any(|e| rules(e)) && !rules_wait {
            self.load_rules(cx);
        }
    }

    /// Reads the smart folders off the UI thread; only the newest read lands. One that won't read stays unknown
    /// (never taken for empty: that would replace the file's list).
    pub fn load_smart_folders(&mut self, cx: &mut Context<Self>) {
        self.smart_read += 1;
        let read = self.smart_read;
        let Some(lib) = self.library.clone() else { return };
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { lib.smart_folders() }).await;
            let _ = this.update(cx, |app, cx| {
                if generation != app.generation || app.library.is_none() || read != app.smart_read {
                    return;
                }
                app.smart_folders = got.as_ref().ok().cloned();
                if let Err(e) = got {
                    app.show_toast(
                        format!("Couldn't read the smart folders: {}", edit_problem(&e)),
                        false,
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the tag groups off the UI thread (and gives the chips their colours); only the newest read lands.
    pub fn load_tag_groups(&mut self, cx: &mut Context<Self>) {
        self.tag_groups_read += 1;
        let read = self.tag_groups_read;
        let Some(lib) = self.library.clone() else { return };
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { lib.tag_groups() }).await;
            let _ = this.update(cx, |app, cx| {
                if generation != app.generation || app.library.is_none() || read != app.tag_groups_read {
                    return;
                }
                app.tag_groups = got.as_ref().ok().cloned();
                crate::tag_groups_settings::publish(app.tag_groups.as_deref(), cx);
                if let Err(e) = got {
                    app.show_toast(format!("Couldn't read the tag groups: {}", edit_problem(&e)), false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Replaces the smart folders with `list` through an edit (so it undoes), and shows it at once.
    fn change_smart_folders(&mut self, label: String, list: Vec<SmartFolder>, cx: &mut Context<Self>) {
        self.smart_read += 1;
        self.smart_folders = Some(list.clone());
        self.apply_edit_as(label, Edit::SmartFolders(list), cx);
        cx.notify();
    }

    /// Replaces the tag groups with `list` through an edit (so it undoes), and colours the chips at once.
    pub fn change_tag_groups(&mut self, label: String, list: Vec<TagGroup>, cx: &mut Context<Self>) {
        self.tag_groups_read += 1;
        crate::tag_groups_settings::publish(Some(&list), cx);
        self.tag_groups = Some(list.clone());
        self.apply_edit_as(label, Edit::TagGroups(list), cx);
        cx.notify();
    }

    /// One tag group changed by `change` (nothing when it changes nothing).
    pub fn change_tag_group(
        &mut self,
        id: &str,
        label: &str,
        change: impl FnOnce(&mut TagGroup),
        cx: &mut Context<Self>,
    ) {
        if let Some(next) = self
            .tag_groups
            .as_deref()
            .and_then(|l| crate::tag_groups_settings::with_changed(l, id, change))
        {
            self.change_tag_groups(label.into(), next, cx);
        }
    }

    /// **Add group**: a group named "New group" at the end, its name field open.
    pub fn add_tag_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self
            .tag_groups
            .as_deref()
            .and_then(crate::tag_groups_settings::with_new)
        else {
            return;
        };
        let id = next.last().map_or_default(|g| g.id.clone());
        self.change_tag_groups("Added a tag group".into(), next, cx);
        self.start_tag_group_name(&id, window, cx);
    }

    /// A tag group's name as a field; Enter keeps it, Esc or leaving the field drops a change.
    pub fn start_tag_group_name(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.tag_groups.as_ref().and_then(|l| l.iter().find(|g| g.id == id)) else {
            return;
        };
        let name = g.name.clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Group name")
                .default_value(name)
        });
        let watch = cx.subscribe_in(
            &input,
            window,
            |app, _, e: &gpui_kit::component::input::InputEvent, _, cx| match e {
                gpui_kit::component::input::InputEvent::PressEnter { .. } => app.finish_tag_group_name(true, cx),
                gpui_kit::component::input::InputEvent::Blur => app.finish_tag_group_name(false, cx),
                _ => {}
            },
        );
        input.update(cx, |s, cx| s.focus(window, cx));
        self.tag_group_naming = Some((id.to_string(), input, watch));
        cx.notify();
    }

    /// Ends naming a tag group: kept (`keep`, a name that isn't blank) or dropped.
    pub fn finish_tag_group_name(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some((id, input, _)) = self.tag_group_naming.take() else {
            return;
        };
        cx.notify();
        let name = collections_view::clean_name(input.read(cx).value().as_ref());
        if let (Some(name), true) = (name, keep) {
            self.change_tag_group(&id, "Renamed the tag group", |g| g.name = name, cx);
        }
    }

    /// New smart folder (`id` none), Edit conditions, or Rename (`rename_only`): the rule dialog, its name field focused.
    pub fn open_smart_dialog(
        &mut self,
        id: Option<String>,
        rename_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = self.smart_folders.clone() else { return };
        if id.as_ref().is_some_and(|id| !list.iter().any(|f| &f.id == id)) {
            return;
        }
        let dialog = cx.new(|cx| SmartDialog::new(list, id, rename_only, window, cx));
        let watch = cx.subscribe_in(&dialog, window, |app, d, SmartClosed(done), window, cx| {
            app.smart_dialog_closed(d, done.as_ref(), window, cx);
        });
        let name = dialog.read(cx).name.clone();
        name.update(cx, |s, cx| s.focus(window, cx));
        self.smart_dialog = Some((dialog, watch));
        cx.notify();
    }

    /// The rule dialog's Save (the folder merged into the list as it is now) or close. A list that can't take it
    /// keeps the dialog open, saying why.
    fn smart_dialog_closed(
        &mut self,
        d: &Entity<SmartDialog>,
        done: Option<&(String, SmartFolder)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = None;
        if let Some((label, folder)) = done {
            let (new, rename_only) = d.read_with(cx, |d, _| (d.id.is_none(), d.rename_only));
            let saved = match self.smart_folders.as_deref() {
                Some(list) => smart_view::saved_into(list, folder.clone(), new, rename_only),
                // a read of them failed meanwhile: saving onto nothing would drop the file's list
                None => Err("The smart folders couldn't be read, so this can't be saved now".into()),
            };
            match saved {
                Ok(list) => next = list.map(|l| (label.clone(), l)),
                Err(why) => {
                    d.update(cx, |d, cx| {
                        d.problem = Some(why);
                        cx.notify();
                    });
                    return;
                }
            }
        }
        if let Some(back) = d.read(cx).back.clone() {
            back.focus(window, cx);
        }
        self.smart_dialog = None;
        if let Some((label, list)) = next {
            // a new folder opens: what it holds shows at once
            let new = list
                .iter()
                .find(|f| !self.smart_folders.iter().flatten().any(|o| o.id == f.id))
                .map(|f| f.id.clone());
            self.change_smart_folders(label, list, cx);
            if let Some(id) = new {
                self.go(Screen::SmartFolder(id), cx);
            }
        }
        cx.notify();
    }

    /// `smart.delete`: the folder goes (its galleries stay); it undoes.
    pub fn delete_smart_folder(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(list) = &self.smart_folders else { return };
        if let Some(next) = smart_view::without(list, id) {
            if self.screen == Screen::SmartFolder(id.to_string()) {
                self.go(Screen::Galleries, cx);
            }
            self.change_smart_folders("Deleted the smart folder".into(), next, cx);
        }
    }

    /// Reads the collections off the UI thread; only the newest read lands.
    pub fn load_collections(&mut self, cx: &mut Context<Self>) {
        self.collections_read += 1;
        let read = self.collections_read;
        let Some(lib) = self.library.clone() else { return };
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { lib.collections() }).await;
            let _ = this.update(cx, |app, cx| {
                if generation != app.generation || app.library.is_none() || read != app.collections_read {
                    return;
                }
                match got {
                    Ok(list) => app.collections = Some(list),
                    Err(e) => {
                        // unknown is never taken for empty: that would replace the file's list
                        app.collections = None;
                        app.show_toast(
                            format!("Couldn't read the collections: {}", edit_problem(&e)),
                            false,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Replaces the collections with `list` through an edit (so it undoes), and shows it at once.
    fn change_collections(
        &mut self,
        label: String,
        list: Vec<mezzotint_core::collections::Collection>,
        cx: &mut Context<Self>,
    ) {
        self.collections_read += 1;
        self.collections = Some(list.clone());
        self.apply_edit_as(label, Edit::Collections(list), cx);
        cx.notify();
    }

    /// Add to collection… (the picker) or Remove from collection, for the picked galleries.
    fn collections_ask(&mut self, ask: &CollectionsAsk, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.collections.clone() else { return };
        match ask {
            CollectionsAsk::Add(galleries) => {
                let picker = cx.new(|cx| CollectionPicker::new(galleries.clone(), list, window, cx));
                let watch = cx.subscribe_in(&picker, window, |app, picker, PickerClosed(done), window, cx| {
                    if let Some(back) = picker.read(cx).back.clone() {
                        back.focus(window, cx);
                    }
                    app.collection_picker = None;
                    if let Some((label, list)) = done {
                        if let Some(grid) = &app.galleries {
                            grid.update(cx, |g, cx| g.set_selecting(false, cx));
                        }
                        app.change_collections(label.clone(), list.clone(), cx);
                    }
                    cx.notify();
                });
                // the keyboard is the picker's while it is up: its name field, Up and Down, Enter and Esc
                let input = picker.read(cx).input.clone();
                input.update(cx, |s, cx| s.focus(window, cx));
                self.collection_picker = Some((picker, watch));
                cx.notify();
            }
            CollectionsAsk::Remove(id, galleries) => {
                if let Some(next) = collections_view::with_removed(&list, id, galleries) {
                    let label = format!(
                        "Removed {} from the collection",
                        crate::listing::plural(galleries.len(), "gallery", "galleries")
                    );
                    self.change_collections(label, next, cx);
                }
            }
        }
    }

    /// `collections.new` (the `+` beside Collections) and `collections.rename`: a name field in the sidebar; Enter
    /// keeps the name.
    pub fn start_collection_name(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &self.collections else { return };
        let name = match &id {
            Some(id) => match list.iter().find(|c| &c.id == id) {
                Some(c) => c.name.clone(),
                None => return,
            },
            None => String::new(),
        };
        // the field is drawn in the Collections section: a folded one opens, or the field (and its Esc) is unseen
        if self.prefs.sidebar.is_collapsed("collections") {
            self.toggle_section("collections", cx);
        }
        // over the viewer, the sidebar it hides comes back as its own B brings it, or Esc closes the viewer instead
        if self.viewer_shown() {
            self.sidebar_in_viewer = true;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Collection name")
                .default_value(name)
        });
        // after a menu that asked for it has closed and put the keyboard back, so the field keeps it
        let field = input.downgrade();
        window.defer(cx, move |window, cx| {
            let _ = field.update(cx, |i, cx| i.focus(window, cx));
        });
        let watch = cx.subscribe(
            &input,
            |app, _, e: &gpui_kit::component::input::InputEvent, cx| match e {
                gpui_kit::component::input::InputEvent::PressEnter { .. } => app.finish_collection_name(true, cx),
                gpui_kit::component::input::InputEvent::Blur => app.finish_collection_name(false, cx),
                _ => {}
            },
        );
        self.collection_naming = Some((id, input, watch));
        cx.notify();
    }

    /// Ends naming a collection: kept (`keep`, a name that isn't blank) or dropped.
    pub fn finish_collection_name(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some((id, input, _)) = self.collection_naming.take() else {
            return;
        };
        self.refocus = true;
        cx.notify();
        let name = collections_view::clean_name(input.read(cx).value().as_ref());
        let (Some(list), Some(name), true) = (self.collections.clone(), name, keep) else {
            return;
        };
        let changed = match &id {
            Some(id) => collections_view::with_name(&list, id, &name).map(|l| ("Renamed the collection", l)),
            None => collections_view::with_new(&list, &name, &[]).map(|l| ("Made a collection", l)),
        };
        if let Some((label, next)) = changed {
            self.change_collections(label.into(), next, cx);
        }
    }

    /// `collections.delete`: the collection goes (its galleries stay); it undoes.
    pub fn delete_collection(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(list) = &self.collections else { return };
        if let Some(next) = collections_view::without(list, id) {
            if self.screen == Screen::Collection(id.to_string()) {
                self.go(Screen::Galleries, cx);
            }
            self.change_collections("Deleted the collection".into(), next, cx);
        }
    }

    /// The root's own focus: where a sidebar menu's actions run.
    #[must_use]
    pub fn root_focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// `tag:<tag>` in the search box of the grid on screen (a tag chip was clicked in the viewer).
    pub fn search_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let query = tag_query(tag);
        if let Some(grid) = &self.pictures
            && grid.read(cx).source.scope().is_some()
        {
            grid.update(cx, |g, cx| g.set_search(&query, cx));
        } else if let Some(grid) = self.galleries.clone() {
            self.go(Screen::Galleries, cx);
            grid.update(cx, |g, cx| g.set_search(&query, window, cx));
        }
    }

    /// Galleries, searched by `query` (a Library overview's site or month row).
    pub fn search_galleries(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Screen::Galleries, cx);
        if let Some(grid) = &self.galleries {
            grid.update(cx, |g, cx| g.set_search(query, window, cx));
        }
    }

    /// Closes the palette; what had the keyboard before has it again.
    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(back) = self.palette.take().and_then(|p| p.back) {
            back.focus(window, cx);
        }
        cx.notify();
    }

    /// The palette's typed text changed: ranked again.
    pub fn palette_query(&mut self, query: String, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.palette {
            p.query = query;
            p.rank();
            cx.notify();
        }
    }

    /// Runs the palette's row at (group, row): an action through the registry (from what had the keyboard before,
    /// so a grid's own actions find their grid), a gallery by opening it. The palette closes first.
    pub fn palette_run(&mut self, section: usize, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.palette else { return };
        let Some(i) = p.entry_at(section, row) else { return };
        let entries = p.entries.clone();
        self.close_palette(window, cx);
        match &entries[i] {
            PaletteEntry::Action(d) => {
                crate::diary::from(crate::diary::Source::Palette);
                if !actions::run(d.id, window, cx) {
                    crate::diary::from(crate::diary::Source::Click);
                }
            }
            PaletteEntry::Gallery { name, .. } => self.go(Screen::Gallery(name.clone()), cx),
            PaletteEntry::Smart { id, .. } => {
                let action = actions::OpenSmartFolder { id: id.clone() };
                window.dispatch_action(Box::new(action), cx);
            }
            #[cfg(feature = "plugins")]
            PaletteEntry::Plugin { plugin, action, .. } => {
                self.run_plugin_action(plugin.clone(), action.clone(), cx);
            }
            #[cfg(not(feature = "plugins"))]
            PaletteEntry::Plugin { .. } => {}
        }
    }

    /// The palette over the screen while open; its search field takes the keyboard once drawn.
    fn palette_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let p = self.palette.as_mut()?;
        if std::mem::take(&mut p.focus_pending) {
            let state = p.state.clone();
            window.defer(cx, move |window, cx| state.update(cx, |s, cx| s.focus(window, cx)));
        }
        let app = cx.weak_entity();
        Some(p.render(&app, cx))
    }

    /// Show me: goes to `place` and rings the control named `id` there, opening the collapsed section it is in.
    pub fn show(&mut self, place: Place, id: &'static str, cx: &mut Context<Self>) {
        // a pass with a mark holds the move behind its card, and nothing rings meanwhile
        if self.pass_holds(cx) {
            return;
        }
        // Settings shows one page at a time: the one holding the control first
        if place == Place::Settings {
            self.set_settings_category(settings::category_of(id), cx);
        }
        self.go(place.screen(), cx);
        self.ring_control(id, cx);
    }

    /// Show me on the screen as it stands: rings the control named `id` (a first-time hint's **Show me**).
    pub fn ring_control(&mut self, id: &'static str, cx: &mut Context<Self>) {
        // Safe mode's switch lives in the Privacy popover: Show me opens it to ring the switch
        if id == "safe-mode" {
            self.privacy_open = true;
        }
        if self.notice.as_deref() == Some(NOT_ON_SCREEN) {
            self.notice = None;
        }
        self.ring = Some(Ring {
            id,
            until: cx.background_executor().now() + RING_FOR,
            scrolled: false,
        });
        self.ring_timer = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(RING_FOR).await;
            let _ = this.update(cx, |app, cx| {
                app.ring = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Opens Settings on `category`'s page, at its top.
    pub fn open_settings(&mut self, category: settings::Category, cx: &mut Context<Self>) {
        self.set_settings_category(category, cx);
        self.go(Screen::Settings, cx);
    }

    /// Shows `category`'s page on Settings (when it is up) from its top, and remembers it for the session.
    pub fn set_settings_category(&mut self, category: settings::Category, cx: &mut Context<Self>) {
        if self.settings_category != category
            && let Some(s) = &self.settings
        {
            s.scroll.set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)));
        }
        self.settings_category = category;
        cx.notify();
    }

    /// Any keystroke: input for the idle lock, and it takes a ring away. Only a ring already on screen: the key
    /// that pressed Show me itself mustn't take it away.
    fn key_seen(&mut self, cx: &mut Context<Self>) {
        self.last_input = cx.background_executor().now();
        // a tour's ring stays until the tour moves on
        if self.tour.is_none()
            && self.ring.is_some()
            && cx.try_global::<showme::Anchors>().is_some_and(|a| a.ring.is_some())
        {
            self.ring = None;
            cx.notify();
        }
    }

    /// The ring over Show me's control, if one is up and not timed out; the root's last child, so it paints over
    /// everything it rings.
    fn ring_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        // a gallery's header comes with its listing, off the UI thread: the ring waits for it rather than say "not
        // on screen"
        let listing = matches!(self.screen, Screen::Gallery(_))
            && self
                .pictures
                .as_ref()
                .is_none_or(|p| p.read(cx).gallery.is_none() && p.read(cx).problem.is_none())
            // the numbers too, read off the UI thread when Statistics opens
            || self.stats_shown() && self.stats.as_ref().is_none_or(|s| s.read(cx).stats.is_none());
        showme::ring(
            self.ring
                .filter(|r| r.until > cx.background_executor().now() && !listing),
            // the scrolled list the ring brings its control into: the sidebar's for a row there, else the shown
            // screen's column
            match self.screen {
                _ if self.ring.is_some_and(|r| SIDEBAR_ANCHORS.contains(&r.id)) => Some(self.sidebar_scroll.clone()),
                Screen::Settings => self.settings.as_ref().map(|s| s.scroll.clone()),
                Screen::Downloads => self.downloads_view.as_ref().map(|v| v.read(cx).column_scroll.clone()),
                _ => None,
            },
            move |seen, _: &mut Window, cx: &mut App| {
                let _ = app.update(cx, |app, cx| app.ring_seen(seen, cx));
            },
            cx,
        )
    }

    /// What the ring found this frame: it scrolled the list (look again), the control isn't drawn (say so), or a
    /// click came (it goes).
    fn ring_seen(&mut self, seen: Seen, cx: &mut Context<Self>) {
        // a tour's ring stays through clicks (the scrim takes them); a control not drawn is said on the card
        if let Some(t) = &mut self.tour {
            match seen {
                Seen::Ring(_) => return,
                Seen::Missing => {
                    t.missing = true;
                    self.ring = None;
                }
                Seen::Scroll(_) => {
                    if let Some(r) = &mut self.ring {
                        r.scrolled = true;
                    }
                }
            }
            cx.notify();
            return;
        }
        match seen {
            Seen::Scroll(_) => {
                if let Some(r) = &mut self.ring {
                    r.scrolled = true;
                }
            }
            Seen::Missing => {
                self.ring = None;
                // the key warning stays: it is said once a session, a miss can be tried again
                if self.notice.as_deref().is_none_or(|n| n == NOT_ON_SCREEN) {
                    self.notice = Some(NOT_ON_SCREEN.into());
                }
            }
            Seen::Ring(_) => {
                // the press that takes it away hasn't clicked yet: a folded sidebar stays out until it has
                self.sidebar_held = self.ring.is_some_and(|r| SIDEBAR_ANCHORS.contains(&r.id));
                self.ring = None;
            }
        }
        cx.notify();
    }

    /// Starts the tour called `id` from where the window stands: only with a library open and showing (never on
    /// Choose folder, Key needed, Locked or Converting, nor under the cover), and not over another tour.
    pub fn start_tour(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tour.is_some()
            || self.library.is_none()
            || self.hidden
            || self.busy
            || self.starting_over
            || self.screen == Screen::Converting
        {
            return;
        }
        // a pass with a mark asks first: a tour's steps would be held behind its card, and its end would drop the
        // marks
        if self.pass_holds(cx) {
            return;
        }
        let Some(tour) = crate::tours::tour(id) else { return };
        let steps = tour.steps_for(crate::app_menu::shown(cx));
        if steps.is_empty() {
            return;
        }
        self.app_menu = None;
        self.cheat_sheet = false;
        self.tours_card = false;
        self.tour = Some(crate::tour_view::Touring {
            tour,
            steps,
            at: 0,
            start: self.screen.clone(),
            back: window.focused(cx),
            focus: cx.focus_handle(),
            missing: false,
        });
        self.tour_step(0, cx);
    }

    /// Shows the tour's step `at`: Show me goes to its place and rings its control, and the ring stays until the
    /// tour moves on.
    fn tour_step(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(t) = &mut self.tour else { return };
        let Some(step) = t.steps.get(at).copied() else { return };
        t.at = at;
        t.missing = false;
        // the last step's ring and card are the next frame's guess no more
        cx.set_global(crate::tour_view::TourDrawn::default());
        // Safe mode's step opens the Privacy popover (Show me's way); the others leave it shut
        self.privacy_open = false;
        self.show(step.place, step.anchor, cx);
        self.ring_timer = None;
        if let Some(r) = &mut self.ring {
            r.until = cx.background_executor().now() + TOUR_RING;
        }
        cx.notify();
    }

    /// The tour's next step (Next, Right or Enter); Done on the last ends it.
    pub fn tour_next(&mut self, cx: &mut Context<Self>) {
        let Some(t) = &self.tour else { return };
        if t.last() {
            self.end_tour(true, cx);
        } else {
            let at = t.at + 1;
            self.tour_step(at, cx);
        }
    }

    /// The tour's step before (Back or Left); nothing on the first.
    pub fn tour_back(&mut self, cx: &mut Context<Self>) {
        if let Some(at) = self.tour.as_ref().and_then(|t| t.at.checked_sub(1)) {
            self.tour_step(at, cx);
        }
    }

    /// Ends the tour, if one is on: `back` returns to the screen it began on, with the keyboard where it was (Done,
    /// Skip tour, Esc, the cover, the panic key, a narrowing view, the window's close); a lock or a closing library
    /// leaves it where it stands, since the screen is going anyway. Nothing is saved.
    pub fn end_tour(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(t) = self.tour.take() else { return };
        self.ring = None;
        self.sidebar_held = false;
        self.ring_timer = None;
        self.privacy_open = false;
        cx.set_global(crate::tour_view::TourDrawn::default());
        if back && self.library.is_some() {
            self.stepping = true;
            self.go_unheld(t.start, cx);
            self.stepping = false;
            if let Some(focus) = t.back {
                self.refocus = false;
                self.restore_focus = Some(focus);
            }
        }
        cx.notify();
    }

    /// Applies a library edit off the UI thread, records its undo and says what it did. The one path every edit the
    /// window makes takes (a star's own writer applies it itself and sends `Edited`).
    /// One at a time: asked for while another runs, it waits its turn (an older edit finishing mustn't clear `busy`
    /// under a newer one).
    pub fn apply_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let label = undo::describe(&edit);
        self.apply_edit_as(label, edit, cx);
    }

    /// `apply_edit` with the toast's and the undo entry's words given ("Made a smart folder").
    pub fn apply_edit_as(&mut self, label: String, edit: Edit, cx: &mut Context<Self>) {
        self.apply_edit_with(label, edit, EditExtra::default(), cx);
    }

    /// `apply_edit_as` with what the edit carries beside its words (`EditExtra`).
    pub fn apply_edit_with(&mut self, label: String, edit: Edit, extra: EditExtra, cx: &mut Context<Self>) {
        if self.screen == Screen::Converting {
            return;
        }
        let (undo, redo) = self.undo.depths();
        crate::diary::edit("edit", undo, redo);
        if self.undo.busy {
            self.queued.push((Step::New, Some((label, edit, extra))));
            return;
        }
        self.run_edit(Step::New, label, edit, extra, cx);
    }

    /// Takes back the last edit (`edit.undo`); while one runs, after it.
    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        if self.screen == Screen::Converting || self.pass_refuses_undo(cx) {
            return;
        }
        let (undo, redo) = self.undo.depths();
        crate::diary::edit("undo", undo, redo);
        // Not the same, Keep both and a Settings page's reset aren't edits on the stack: while the toast shows it is
        // the newest change, and Undo takes it back as the toast's own Undo does, never the edit before it
        if let Some(r) = self.toast.as_mut().and_then(|t| t.reset.take()) {
            return self.undo_reset(&r, cx);
        }
        if let Some(settled) = self.toast.as_ref().and_then(|t| t.settled.clone()) {
            return self.clear_settled(settled, cx);
        }
        if self.toast.as_ref().is_some_and(|t| t.folder_undo) {
            return self.undo_folder(cx);
        }
        if self.undo.busy {
            self.queued.push((Step::Undo, None));
        } else if let Some(e) = self.undo.take_undo() {
            self.run_edit(Step::Undo, e.label, e.edit, EditExtra::default(), cx);
        }
    }

    /// Makes the last undone edit again (`edit.redo`); while one runs, after it.
    pub fn redo_last(&mut self, cx: &mut Context<Self>) {
        if self.screen == Screen::Converting || self.pass_refuses_undo(cx) {
            return;
        }
        let (undo, redo) = self.undo.depths();
        crate::diary::edit("redo", undo, redo);
        if self.undo.busy {
            self.queued.push((Step::Redo, None));
        } else if let Some(e) = self.undo.take_redo() {
            self.run_edit(Step::Redo, e.label, e.edit, EditExtra::default(), cx);
        }
    }

    fn run_edit(&mut self, step: Step, label: String, edit: Edit, extra: EditExtra, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        self.undo.busy = true;
        let generation = self.generation;
        let dl = self.downloads.clone();
        let now = undo::now_ms();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (got, edit, busy) = cx
                .background_spawn(async move {
                    // a gallery a download is writing to stays put, whichever way the edit runs (the bars and menus
                    // already leave it out of a new one)
                    // undoing galleries just added (an import's, a restore's, a rebuild's, whose Repairs started at
                    // once): their downloads stop first, so the Undo can set them aside
                    if step == Step::Undo
                        && let Some(dl) = &dl
                    {
                        let added: Vec<String> = undo::leaves(&edit)
                            .into_iter()
                            .filter_map(|e| match e {
                                Edit::TrashGalleries(names) => Some(names.clone()),
                                _ => None,
                            })
                            .flatten()
                            .collect();
                        if !added.is_empty() {
                            dl.stop_galleries(&added, UNDO_STOP_WAIT);
                        }
                    }
                    let in_use = dl.as_ref().map_or_default(|dl| dl.galleries_in_use());
                    let (run, busy) = undo::without_busy(&edit, &in_use);
                    // a merge or split of one is refused whole
                    let got = lib.apply_in(&run, now, &in_use);
                    // galleries moved to the Trash: their downloads stop retrying into a folder that moved
                    if let (Ok(a), Some(dl)) = (&got, dl) {
                        let names: Vec<String> = undo::leaves(&a.undo)
                            .into_iter()
                            .filter_map(|e| match e {
                                Edit::RestoreGalleries(entries) => Some(entries),
                                _ => None,
                            })
                            .flatten()
                            .filter_map(|e| mezzotint_core::trash::parse_trash_dir(e).map(|(_, n)| n.to_string()))
                            .collect();
                        if !names.is_empty() {
                            dl.galleries_set_aside(&names);
                        }
                    }
                    (got, edit, busy)
                })
                .await;
            let done = EditDone {
                step,
                label,
                edit,
                extra,
                got,
                busy,
            };
            let _ = this.update(cx, |app, cx| app.edit_done(done, generation, cx));
        })
        .detach();
    }

    fn edit_done(&mut self, done: EditDone, generation: u64, cx: &mut Context<Self>) {
        // a lock or another library meanwhile: its stacks are gone, and so is what this was about
        if generation != self.generation || self.library.is_none() {
            return;
        }
        self.undo.busy = false;
        if let Some(view) = &self.duplicates {
            view.update(cx, |v, cx| v.settled(&done.edit, cx));
        }
        self.edit_finished(done, cx);
        // the next waiting one, if any: each runs only once the one before has finished
        while !self.undo.busy && !self.queued.is_empty() {
            match self.queued.remove(0) {
                (Step::New, Some((label, edit, extra))) => self.apply_edit_with(label, edit, extra, cx),
                (Step::Undo, _) => self.undo_last(cx),
                (Step::Redo, _) => self.redo_last(cx),
                (Step::New, None) => {}
            }
        }
    }

    /// An edit that didn't run: its undo entry stays to try again, and a list in memory that went ahead of its file
    /// (smart folders, tag groups, rules) is read again, the waiting edits of that kind dropped: they were
    /// built on the failed list, so they would write the failed change after all.
    fn edit_failed(&mut self, step: Step, label: String, edit: Edit, e: &LibraryError, cx: &mut Context<Self>) {
        let leaves = undo::leaves(&edit);
        if leaves.iter().any(|e| matches!(e, Edit::SmartFolders(_))) {
            self.queued
                .retain(|(_, e)| !matches!(e, Some((_, Edit::SmartFolders(_), _))));
            self.load_smart_folders(cx);
        }
        if leaves.iter().any(|e| matches!(e, Edit::TagGroups(_))) {
            self.queued
                .retain(|(_, e)| !matches!(e, Some((_, Edit::TagGroups(_), _))));
            self.load_tag_groups(cx);
        }
        if leaves.iter().any(|e| matches!(e, Edit::Rules(_))) {
            self.queued.retain(|(_, e)| !matches!(e, Some((_, Edit::Rules(_), _))));
            self.load_rules(cx);
        }
        let what = if label == SAVED_AS_SMART {
            "save the search".to_string()
        } else {
            undo::as_failed(&label)
        };
        match step {
            Step::New => {}
            Step::Undo => self.undo.redone(label, edit),
            Step::Redo => self.undo.undone(label, edit),
        }
        self.show_toast(format!("Couldn't {what}: {}", edit_problem(e)), false, cx);
    }

    /// Galleries an edit made (a plugin's, a drop's or a paste's): the rules hear of them, and the sidebar that grows
    /// looks for what they bring, as after an import.
    fn made_galleries(
        &mut self,
        made: &[String],
        how: mezzotint_core::rules::events::How,
        depth: u8,
        cx: &mut Context<Self>,
    ) {
        self.publish_made_galleries(made, how, depth);
        if !made.is_empty() {
            self.probe_growth(cx);
        }
    }

    fn edit_finished(&mut self, done: EditDone, cx: &mut Context<Self>) {
        let EditDone {
            step,
            label,
            edit,
            extra,
            got,
            busy,
        } = done;
        let applied = match got {
            Ok(a) => a,
            Err(e) => {
                self.edit_failed(step, label, edit, &e, cx);
                return;
            }
        };
        let leaves = undo::leaves(&edit);
        // what a toast offers Undo for: a set-aside, and the organising edits (tags, notes, covers)
        let set_aside = leaves.iter().any(|e| offers_undo(e)) && !applied.undo.is_empty();
        // a new edit's toast may say more than its undo entry (what a drop left out); an undo or redo says the entry
        let words = match (&extra.toast, step) {
            (Some(toast), Step::New) => toast.as_str(),
            _ => label.as_str(),
        };
        let mut text = undo::outcome(step, words, &edit, &applied, busy);
        if applied.done == 0 && busy > 0 {
            // left alone only because a download is writing: the entry stays, to try again once it has finished
            match step {
                Step::New => {}
                Step::Undo => self.undo.redone(label.clone(), edit.clone()),
                Step::Redo => self.undo.undone(label.clone(), edit.clone()),
            }
        }
        if let Some(e) = &applied.stopped {
            let _ = write!(text, ". It stopped part way: {}", edit_problem(e));
        }
        let trashed = leaves.iter().any(|e| match e {
            Edit::TrashGalleries(names) => matches!(&self.screen, Screen::Gallery(n) if names.contains(n)),
            // a merge trashes the gallery it takes from
            Edit::Merge { from, .. } => applied.stopped.is_none() && self.screen == Screen::Gallery(from.clone()),
            _ => false,
        });
        if trashed {
            // the gallery on screen went to the Trash (or merged into another): a pass over its pictures goes with
            // the viewer, unwritten, since what it decided about is gone
            self.go_unheld(Screen::Galleries, cx);
        }
        if step == Step::New
            && let Some((how, depth)) = extra.made
        {
            // a plugin, a drop or a paste made galleries: the rules hear of them (their undo trashes them, so it
            // names them)
            let made: Vec<String> = undo::leaves(&applied.undo)
                .into_iter()
                .filter_map(|e| match e {
                    Edit::TrashGalleries(names) => Some(names.clone()),
                    _ => None,
                })
                .flatten()
                .collect();
            self.made_galleries(&made, how, depth, cx);
        }
        // something put in the Trash grows its row into a sidebar that grows
        if applied.done > 0
            && leaves
                .iter()
                .any(|e| matches!(e, Edit::SetAside(_) | Edit::TrashGalleries(_)))
        {
            self.grow("nav.trash", cx);
        }
        let applied_undo = applied.undo.clone();
        if !applied.undo.is_empty() {
            match step {
                Step::New => self.undo.record(label, applied.undo),
                Step::Undo => self.undo.undone(label, applied.undo),
                Step::Redo => self.undo.redone(label, applied.undo),
            }
        }
        self.follow_set_aside(&applied_undo, cx);
        self.collections_after(&leaves, cx);
        if leaves.iter().any(|e| matches!(e, Edit::Hide(_) | Edit::Safe(_))) {
            // what shows changed: every screen that lists galleries (the grids below too) and the engine's rows; a
            // hide or a safe mark taken off (a redo or an undo too) narrows it, closing what showed the gallery
            let shown = self
                .library
                .as_ref()
                .map_or_else(mezzotint_core::shown::Shown::default, |l| l.shown());
            let narrowed = leaves.iter().any(|e| match e {
                Edit::Hide(pairs) => crate::out_of_sight::narrows(shown, pairs.iter().any(|(_, on)| *on), false),
                Edit::Safe(pairs) => crate::out_of_sight::narrows(shown, false, pairs.iter().any(|(_, on)| !*on)),
                _ => false,
            });
            self.sight_changed(narrowed, cx);
        }
        let sync = leaves.iter().any(|e| matches!(e, Edit::RestoreGalleries(_)));
        if let Some(grid) = &self.galleries {
            grid.update(cx, |g, cx| g.refresh(sync, cx));
        }
        self.refresh_shelves(cx);
        // a smart folder's change touches no picture: those grids stay as they are (a Save there keeps its place)
        if !leaves.iter().all(|e| matches!(e, Edit::SmartFolders(_))) {
            if let Some(grid) = &self.pictures {
                grid.update(cx, PicturesView::load);
            }
            if let Some(trash) = &self.trash {
                trash.update(cx, TrashView::refresh);
            }
            if let Some(viewer) = &self.viewer {
                viewer.update(cx, Viewer::reload_tags);
            }
        }
        self.show_toast(text, set_aside && step == Step::New, cx);
    }

    /// Pictures set aside (`undo`, the edit's undo, restores them) leave the viewer; the Duplicates list drops their
    /// pairs, and lists them again when they come back.
    fn follow_set_aside(&self, undo: &Edit, cx: &mut Context<Self>) {
        if let Some(viewer) = &self.viewer {
            for leaf in undo::leaves(undo) {
                if let Edit::Restore(items) = leaf {
                    viewer.update(cx, |v, cx| {
                        for (g, f) in items {
                            v.drop_item(g, f, cx);
                        }
                    });
                }
            }
        }
        let Some(view) = &self.duplicates else { return };
        for leaf in undo::leaves(undo) {
            match leaf {
                Edit::Restore(items) => view.update(cx, |v, cx| v.set_gone(items, true, cx)),
                Edit::SetAside(items) => view.update(cx, |v, cx| v.set_gone(items, false, cx)),
                _ => {}
            }
        }
    }

    /// Save beside a search: a smart folder at the search's place, Match all, at most `MAX_SMART`.
    pub fn save_search(&mut self, save: &SaveSearch, cx: &mut Context<Self>) {
        // unknown (not read yet, or unreadable) is never taken for empty: that would replace the file's list
        let Some(mut list) = self.smart_folders.clone() else {
            return;
        };
        if list.len() >= MAX_SMART {
            return;
        }
        let taken: Vec<&str> = list.iter().map(|f| f.id.as_str()).collect();
        list.push(SmartFolder {
            id: mezzotint_core::smart::new_id(&taken),
            name: smart_view::clean_name(&save.name).unwrap_or_else(|| "Smart folder".into()),
            matches: mezzotint_core::smart::Match::All,
            query: save.query.clone(),
            place: save.place,
        });
        self.change_smart_folders(SAVED_AS_SMART.into(), list, cx);
    }

    /// `smart.open`: a galleries folder's screen; a pictures or Starred one is that grid with its text in the box. A
    /// text that no longer reads shows its error line there.
    pub fn open_smart(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(f) = self.smart_folders.iter().flatten().find(|f| f.id == id).cloned() else {
            return;
        };
        // a held move changes nothing else (no text left waiting for the grid)
        if self.pass_holds(cx) {
            return;
        }
        match f.place {
            SmartPlace::Galleries => self.go(Screen::SmartFolder(f.id), cx),
            // already on its screen: the text goes back in the box (going there again would do nothing)
            SmartPlace::Pictures if self.screen == Screen::Search(f.query.clone()) => {
                if let Some(grid) = &self.pictures {
                    grid.update(cx, |g, cx| g.set_search(&f.query, cx));
                }
            }
            SmartPlace::Pictures => self.go(Screen::Search(f.query), cx),
            SmartPlace::Starred => {
                self.go(Screen::Starred, cx);
                match &self.pictures {
                    Some(grid) if grid.read(cx).source == Source::Starred => {
                        grid.update(cx, |g, cx| g.set_search(&f.query, cx));
                    }
                    // the grid is made on the next frame
                    _ => self.pending_query = Some(f.query),
                }
            }
        }
    }

    /// Writes what was seen off the UI thread (every `SEEN_EVERY`, and when the viewer closes). Nothing pending, or
    /// no library, writes nothing; a write that fails keeps its marks for the next (and says nothing: what was seen
    /// is never in a log or a notice).
    pub fn flush_seen(&self, cx: &mut App) {
        let Some(lib) = self.library.clone() else { return };
        if self.seen.is_empty() && self.places.is_empty() {
            return;
        }
        let (seen, places, retiring) = (self.seen.clone(), self.places.clone(), self.retiring.clone());
        let (me, generation) = (self.me.clone(), self.generation);
        cx.spawn(async move |cx: &mut AsyncApp| {
            let written = cx
                .background_spawn(async move {
                    let _flushing = retiring.flushing();
                    // a place that didn't write waits for the next flush, said nowhere (it is history too)
                    let _ = places.flush(&lib);
                    seen.flush(&lib).is_ok()
                })
                .await;
            if written {
                let _ = me.update(cx, |app, cx| {
                    if app.generation == generation && app.library.is_some() {
                        app.seen_written(cx);
                    }
                });
            }
        })
        .detach();
    }

    /// What was seen is on disk: a galleries grid asking for `unseen` (its search or its smart folder) lists again,
    /// and Statistics read their numbers again.
    fn seen_written(&mut self, cx: &mut Context<Self>) {
        if let Some(grid) = &self.galleries
            && grid.read(cx).asks_unseen()
        {
            grid.update(cx, |g, cx| g.refresh(false, cx));
        }
        if let (Some(stats), Some(lib)) = (&self.stats, &self.library) {
            let lib = lib.clone();
            stats.update(cx, |s, cx| s.read(lib, cx));
        }
        // New since you last looked and Recently added follow what was seen, and New pictures' count
        self.refresh_shelves(cx);
        // what was seen leaves New pictures
        self.reload_new_pictures(cx);
    }

    /// New pictures' grid lists again, when it is the one up (what was seen written, a download that ended).
    fn reload_new_pictures(&self, cx: &mut App) {
        if let Some(grid) = &self.pictures
            && grid.read(cx).source == Source::NewPictures
        {
            grid.update(cx, PicturesView::load);
        }
    }

    /// **Colour label…**: the picker over `galleries`, with the keyboard on it.
    pub fn open_colour_picker(&mut self, galleries: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if galleries.is_empty() || self.library.is_none() {
            return;
        }
        self.colour_picker = Some((galleries, window.focused(cx)));
        self.colour_focus.focus(window, cx);
        cx.notify();
    }

    /// The picker closes: with a colour (or None) it labels its galleries, in one edit.
    pub fn close_colour_picker(&mut self, pick: Option<Option<Colour>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((names, back)) = self.colour_picker.take() else {
            return;
        };
        if let Some(back) = back {
            back.focus(window, cx);
        }
        if let Some(colour) = pick {
            self.apply_edit(Edit::ColourLabels(names.into_iter().map(|n| (n, colour)).collect()), cx);
        }
        cx.notify();
    }

    fn colour_overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let (names, _) = self.colour_picker.as_ref()?;
        // the label the galleries share, ringed
        let labels = self.galleries.as_ref().map_or_default(|g| g.read(cx).labels.clone());
        let mut colours = names.iter().map(|n| labels.get(n).and_then(|l| l.1));
        let first = colours.next().flatten();
        let current = first.filter(|&c| colours.all(|o| o == Some(c)));
        Some(crate::rating::picker(
            names.len(),
            current,
            &self.colour_focus,
            |app: &mut Self, c, window, cx| app.close_colour_picker(Some(c), window, cx),
            |app: &mut Self, window, cx| app.close_colour_picker(None, window, cx),
            cx,
        ))
    }

    /// Each gallery's place read off the UI thread at open (the writer was emptied when the last library closed);
    /// one that won't read leaves none known. A read that ends after a lock is dropped.
    fn read_places(&self, lib: &Arc<OpenLibrary>, cx: &mut Context<Self>) {
        self.places.forget();
        let (lib, generation) = (lib.clone(), self.generation);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let read = cx.background_spawn(async move { lib.places() }).await;
            let _ = this.update(cx, |app, cx| {
                if app.generation == generation
                    && app.library.is_some()
                    && let Ok(read) = read
                {
                    app.places.load(read);
                    // Continue, if Home was built before the places were read
                    app.refresh_shelves(cx);
                }
            });
        })
        .detach();
    }

    /// **Continue where I was** on gallery `name`: its grid, then its viewer at its place in its mode.
    fn continue_gallery(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(place) = self.places.get(name) else { return };
        if self.pass_holds(cx) {
            return;
        }
        self.go_unheld(Screen::Gallery(name.to_string()), cx);
        self.continue_at = Some(place);
    }

    /// The gallery's grid has listed: its viewer opens at `place` (the first picture when it is gone) in its mode.
    fn continue_in(&mut self, grid: &Entity<PicturesView>, place: &Spot, window: &mut Window, cx: &mut Context<Self>) {
        let at = {
            let g = grid.read(cx);
            if g.shown.is_empty() {
                return;
            }
            g.shown
                .iter()
                .position(|&i| g.items[i].1.file == place.file)
                .unwrap_or(0)
        };
        self.show_viewer(grid, at, false, window, cx);
        if let Some(viewer) = &self.viewer {
            viewer.update(cx, |v, cx| v.set_mode(place.mode, cx));
        }
    }

    /// A library is open and its listing, once read, has a gallery (before the first read: yes, Surprise me says so
    /// itself when there's none).
    fn has_galleries(&self, cx: &App) -> bool {
        self.library.is_some() && self.galleries.as_ref().is_none_or(|g| !g.read(cx).list.is_empty())
    }

    /// The switches that are on now, by registry id: the menu bar and the ☰ menu check them.
    fn switches_on(&self) -> Vec<&'static str> {
        let on = [
            ("app.toggle_blur", self.prefs.blur),
            ("app.toggle_sidebar", self.prefs.sidebar.folded),
            ("library.safe_mode", self.prefs.safe_mode),
            (
                "app.pause_everything",
                self.library.is_some() && self.prefs.downloads.pause_all,
            ),
        ];
        on.iter().filter(|(_, on)| *on).map(|(id, _)| *id).collect()
    }

    /// The menu bar's switches show their state: made again only when one changes.
    fn refresh_menus(&mut self, cx: &mut Context<Self>) {
        let checked = self.switches_on();
        if self.menus_checked.as_ref() != Some(&checked) {
            cx.set_menus(actions::menus(&checked));
            self.menus_checked = Some(checked);
        }
    }

    /// **Surprise me**: a gallery's grid, picked at random off the UI thread, unseen galleries four times as likely,
    /// this session's picks last.
    /// The next of `chance`'s draws (splitmix64).
    fn next_chance(&mut self) -> u64 {
        self.chance = self.chance.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.chance;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn surprise(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let recent = self.surprised.clone();
        let (generation, rand) = (self.generation, self.next_chance());
        // picks made under one view never open under another (Hide again, safe mode on: ADR 0019)
        let sight = lib.sight_generation();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let found = cx.background_spawn(async move { lib.surprise_candidates() }).await;
            let _ = this.update(cx, |app, cx| {
                // a pick that lands under quick-hide's cover does nothing there
                if app.generation != generation
                    || app.hidden
                    || app.library.as_ref().map(|l| l.sight_generation()) != Some(sight)
                {
                    return;
                }
                let pick = match found {
                    Ok(c) => surprise::pick(&c, &recent, rand),
                    Err(e) => {
                        app.show_toast(format!("Couldn't pick a gallery: {}", edit_problem(&e)), false, cx);
                        return;
                    }
                };
                let Some(name) = pick else {
                    app.show_toast("Nothing to pick from yet".into(), false, cx);
                    return;
                };
                app.surprised.push(name.clone());
                let over = app.surprised.len().saturating_sub(surprise::RECENT);
                app.surprised.drain(..over);
                app.go(Screen::Gallery(name), cx);
            });
        })
        .detach();
    }

    /// Which install this is (`packaging::detect` over the window's environment and this program's path).
    #[must_use]
    pub fn install(&self) -> mezzotint_core::packaging::Install {
        let exe = std::env::current_exe().unwrap_or_default();
        mezzotint_core::packaging::detect(&|k: &str| (self.env)(k), &exe, &|p: &std::path::Path| p.exists())
    }

    /// The data folder of the library open now.
    #[must_use]
    pub fn data_folder(&self) -> Option<&std::path::Path> {
        self.library.as_ref().and(self.data_dir.as_deref())
    }

    /// **Copy details**: the version, build, target and packaging on the clipboard (`about::details`: no path, no
    /// library id).
    pub fn copy_details(&mut self, cx: &mut Context<Self>) {
        let text = crate::about::details(&self.install());
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
        self.show_toast(crate::about::COPIED.into(), false, cx);
    }

    /// The licence or the third-party list in its dialog, from its top, holding the keyboard until it closes.
    pub fn show_text(&mut self, shown: crate::about::Shown, window: &mut Window, cx: &mut Context<Self>) {
        self.about_text = Some(shown);
        self.about_back = window.focused(cx);
        self.about_scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        self.about_focus.focus(window, cx);
        cx.notify();
    }

    /// Closes the text dialog and gives the keyboard back where it was.
    pub fn close_text(&mut self, cx: &mut Context<Self>) {
        self.about_text = None;
        match self.about_back.take() {
            Some(back) => self.restore_focus = Some(back),
            None => self.refocus = true,
        }
        cx.notify();
    }

    /// Wall time in ms that follows the executor's clock after its first reading, so the daily check runs on the
    /// executor's clock (a test moves it with `advance_clock`).
    fn update_now_ms(&mut self, cx: &App) -> u64 {
        let now = cx.background_executor().now();
        let (wall, at) = *self.update.clock.get_or_insert_with(|| (crate::undo::now_ms(), now));
        let since = u64::try_from(now.saturating_duration_since(at).as_millis()).unwrap_or(u64::MAX);
        wall.saturating_add(since)
    }

    /// **Check for updates**: saved; the timer starts or stops on the next frame (`watch_updates`).
    pub fn set_update_check(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.prefs.updates.check != on {
            self.prefs.updates.check = on;
            self.update_watch = None;
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// One check, on the engine's lanes off the UI thread (**Check now**, or the daily timer). Never under the cover,
    /// while locked or before a library opens; a failure only says so on About.
    pub fn check_updates(&mut self, cx: &mut Context<Self>) {
        if !crate::about::checks_open() || self.update.checking || self.library.is_none() || self.hidden || self.locked
        {
            return;
        }
        let Some(dl) = self.downloads.clone() else {
            self.update.problem = Some("downloading hasn't started yet; try again in a moment".into());
            cx.notify();
            return;
        };
        self.update.checking = true;
        self.update.problem = None;
        cx.notify();
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { dl.update_check() }).await;
            let _ = this.update(cx, |app, cx| {
                // a lock or close meanwhile: nothing lands
                if app.generation != generation {
                    return;
                }
                app.update.checking = false;
                app.prefs.updates.last_checked = Some(app.update_now_ms(cx));
                match got {
                    Ok(mezzotint_core::update::Outcome::Available(r)) => {
                        app.update.up_to_date = false;
                        app.prefs.updates.latest = Some(crate::prefs::LatestRelease {
                            version: r.version.to_string(),
                            url: r.html_url,
                        });
                    }
                    Ok(mezzotint_core::update::Outcome::UpToDate) => {
                        app.update.up_to_date = true;
                        app.prefs.updates.latest = None;
                    }
                    Err(e) => app.update.problem = Some(e),
                }
                app.save_prefs(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// **Release notes**: the newer release's page in the browser, one per click; never a download.
    pub fn release_notes(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = crate::about::newer(&self.prefs.updates) {
            cx.open_url(&r.url);
        }
    }

    /// The banner's **Dismiss**: that version's banner never shows again (a newer one's will).
    pub fn dismiss_update(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = crate::about::newer(&self.prefs.updates) {
            self.prefs.updates.dismissed = Some(r.version.clone());
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// Starts or stops the daily check to match the build, the setting and the library: the first `first_check_in`
    /// after the library opens (60 s at the soonest), then whenever the last is 24 h old, on the executor's clock.
    /// A check due under the cover or while the library syncs waits a minute and looks again.
    fn watch_updates(&mut self, cx: &mut Context<Self>) {
        let wanted = crate::about::checks_open() && self.prefs.updates.check && self.library.is_some() && !self.locked;
        if !wanted {
            self.update_watch = None;
            return;
        }
        if self.update_watch.is_some() {
            return;
        }
        let now = self.update_now_ms(cx);
        let first = mezzotint_core::update::first_check_in(self.prefs.updates.last_checked, now);
        self.update_watch = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut wait = first;
            loop {
                cx.background_executor().timer(wait).await;
                let Ok(next) = this.update(cx, |app, cx| {
                    let now = app.update_now_ms(cx);
                    let last = app.prefs.updates.last_checked;
                    if !mezzotint_core::update::due(last, now) {
                        return mezzotint_core::update::next_check_in(last, now).max(crate::about::RETRY);
                    }
                    if app.hidden || app.busy || app.update.checking || app.downloads.is_none() {
                        return crate::about::RETRY;
                    }
                    app.check_updates(cx);
                    mezzotint_core::update::EVERY
                }) else {
                    return;
                };
                wait = next;
            }
        }));
    }

    /// Starts or stops the rebuild file's daily write to match the library (ADR 0031): the first `FIRST_AFTER` an
    /// open, then every `EVERY`, on the executor's clock; one due under the cover or while the library syncs waits
    /// `RETRY` and looks again. `write_if_changed` itself does nothing until a folder and a passphrase are set.
    fn watch_rebuild(&mut self, cx: &mut Context<Self>) {
        let wanted = self.library.is_some() && !self.locked && self.screen != Screen::Converting;
        if !wanted {
            self.rebuild_watch = None;
            return;
        }
        if self.rebuild_watch.is_some() {
            return;
        }
        self.rebuild_watch = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut wait = crate::rebuild_view::FIRST_AFTER;
            loop {
                cx.background_executor().timer(wait).await;
                let Ok(next) = this.update(cx, |app, cx| {
                    if app.hidden || app.busy || app.rebuild_writes.writing {
                        return crate::rebuild_view::RETRY;
                    }
                    app.write_rebuild(false, cx);
                    crate::rebuild_view::EVERY
                }) else {
                    return;
                };
                wait = next;
            }
        }));
    }

    /// Writes a rebuild file off the UI thread: when the record changed, or always with `force` (**Write now**).
    /// Never under the cover, while locked or converting; a failure is one quiet line on Settings › Backup.
    pub fn write_rebuild(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        if self.rebuild_writes.writing || self.hidden || self.locked || self.screen == Screen::Converting {
            return;
        }
        self.rebuild_writes.writing = true;
        // the daily check redraws nothing until it has something to show; Write now shows it is writing
        if force {
            cx.notify();
        }
        let (generation, now, retiring) = (self.generation, self.update_now_ms(cx), self.retiring.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let _flushing = retiring.flushing();
                    mezzotint_core::rebuild::write_if_changed(&lib, now, force)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                // a lock or close meanwhile: nothing lands
                if app.generation != generation {
                    return;
                }
                let w = &mut app.rebuild_writes;
                w.writing = false;
                w.done += 1;
                let wrote = matches!(got, Ok(mezzotint_core::rebuild::Written::Wrote { .. }));
                let problem = got.err().map(|e| crate::rebuild_view::plain(&e).into());
                // nothing written and nothing wrong, as before: no redraw (the cover's clock test counts them)
                let seen = force || wrote || problem.is_some() || w.problem.is_some();
                w.problem = problem;
                if seen {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reads whether the open library has a passphrase (a plain file, off the UI thread) for the recovery banner.
    fn read_recovery_passphrase(&mut self, cx: &mut Context<Self>) {
        let Some(own) = self
            .library
            .as_ref()
            .filter(|_| self.encrypted())
            .map(|l| l.paths().own_dir.clone())
        else {
            return;
        };
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let has = cx
                .background_spawn(async move { mezzotint_core::passphrase::has_passphrase(&own) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation == generation && app.recovery_passphrase != has {
                    app.recovery_passphrase = has;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Whether Galleries shows the recovery key check's banner (M46 decision 9): an encrypted library open and
    /// uncovered, and the check due.
    #[must_use]
    pub fn recovery_banner_shown(&self) -> bool {
        self.screen == Screen::Galleries
            && !self.busy
            && !self.hidden
            && crate::recovery_check::due(
                self.prefs.security.recovery_check.as_ref(),
                self.encrypted(),
                undo::now_ms(),
            )
    }

    /// **Try the recovery key…** (the Galleries banner, Settings › Security): the dialog, only for an encrypted
    /// library open and unlocked, never under the cover.
    pub fn open_recovery_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::recovery_check::{RecoveryDialog, RecoveryEvent};
        if self.hidden || self.recovery.is_some() || !self.encrypted() {
            return;
        }
        let Some(dir) = self.library.as_ref().map(|l| l.paths().data_dir.clone()) else {
            return;
        };
        let dialog = cx.new(|cx| RecoveryDialog::new(dir, window, cx));
        let focus = dialog.read(cx).field.clone();
        focus.update(cx, |s, cx| s.focus(window, cx));
        let watch = cx.subscribe_in(&dialog, window, |app, dialog, e: &RecoveryEvent, window, cx| {
            match e {
                RecoveryEvent::Close => {
                    if let Some(back) = dialog.read(cx).back.clone() {
                        back.focus(window, cx);
                    } else {
                        app.refocus = true;
                    }
                    app.recovery = None;
                }
                RecoveryEvent::Passed => app.recovery_check_passed(cx),
            }
            cx.notify();
        });
        self.recovery = Some((dialog, watch));
        cx.notify();
    }

    /// A try passed: noted, and the banner goes for good (until the next Encrypt or Rotate).
    fn recovery_check_passed(&mut self, cx: &mut Context<Self>) {
        if !self.encrypted() {
            return;
        }
        let check = self.prefs.security.recovery_check;
        self.prefs.security.recovery_check = Some(crate::recovery_check::passed(check, undo::now_ms()));
        self.save_prefs(cx);
    }

    /// The banner's **Dismiss**: asked again in 30 days.
    pub fn dismiss_recovery_check(&mut self, cx: &mut Context<Self>) {
        if !self.encrypted() {
            return;
        }
        let check = self.prefs.security.recovery_check;
        self.prefs.security.recovery_check = Some(crate::recovery_check::dismissed(check, undo::now_ms()));
        self.save_prefs(cx);
        cx.notify();
    }

    /// `library.open_rebuild` (the ☰ menu, the palette) and Choose folder's **Rebuild from a file…** once the new
    /// library opens: the dialog, only with a library open and unlocked, never under the cover or converting.
    pub fn open_rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::rebuild_view::{RebuildDialog, RebuildEvent};
        if self.library.is_none() || self.hidden || self.locked || self.rebuild.is_some() || self.starting_over {
            return;
        }
        let dialog = cx.new(|cx| RebuildDialog::new(window, cx));
        let focus = dialog.read(cx).pass.clone();
        focus.update(cx, |s, cx| s.focus(window, cx));
        let watch = cx.subscribe_in(&dialog, window, |app, dialog, e: &RebuildEvent, window, cx| {
            match e {
                RebuildEvent::Cancel => {
                    if let Some(back) = dialog.read(cx).back.clone() {
                        back.focus(window, cx);
                    } else {
                        app.refocus = true;
                    }
                    app.rebuild = None;
                }
                RebuildEvent::Download(c) => app.begin_rebuild(c.clone(), cx),
            }
            cx.notify();
        });
        self.rebuild = Some((dialog, watch));
        cx.notify();
    }

    /// **Download**: core's `apply` and each made gallery's Repair off the UI thread, then one Undo for what was
    /// made (as an import's) and a toast. Galleries made before a failure stay, are repaired and undo; the toast
    /// says where it stopped. Nothing lands after a lock or close.
    fn begin_rebuild(&mut self, c: Arc<mezzotint_core::rebuild::Contents>, cx: &mut Context<Self>) {
        let refuse = |app: &mut Self, why: &str, cx: &mut Context<Self>| {
            if let Some((d, _)) = &app.rebuild {
                d.update(cx, |d, cx| d.refuse(why.to_string(), cx));
            }
        };
        let Some(lib) = self.library.clone() else { return };
        if self.hidden || self.locked || self.screen == Screen::Converting {
            return;
        }
        let Some(dl) = self.downloads.clone() else {
            return refuse(self, crate::rebuild_view::NO_ENGINE, cx);
        };
        let (generation, now) = (self.generation, self.update_now_ms(cx));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let applied = mezzotint_core::rebuild::apply(&lib, &dl, &c, now)?;
                    let unqueued = applied.made.iter().filter(|g| dl.repair(g).is_err()).count();
                    Ok::<_, mezzotint_core::rebuild::RebuildError>((applied, unqueued))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation != generation {
                    return;
                }
                match got {
                    Ok((applied, unqueued)) => {
                        app.rebuild = None;
                        app.refocus = true;
                        let text = crate::rebuild_view::done_text(&applied, unqueued);
                        let undo = applied.undo.clone().unwrap_or(Edit::Batch(Vec::new()));
                        app.galleries_added_with("Rebuild", &applied.made, undo, text, cx);
                        if let Some(t) = &mut app.toast {
                            t.show_downloads = !applied.made.is_empty() || applied.downloads > 0;
                        }
                    }
                    Err(e) => refuse(app, &crate::rebuild_view::plain(&e), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **Clear what I've seen** asks first.
    pub fn ask_clear_seen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.is_some() {
            self.clear_seen_ask = true;
            self.clear_seen_back = window.focused(cx);
            self.colour_focus.focus(window, cx);
            cx.notify();
        }
    }

    /// The confirm's answer: Clear forgets everything seen (and what waits to be written), off the UI thread.
    pub fn answer_clear_seen(&mut self, clear: bool, cx: &mut Context<Self>) {
        self.clear_seen_ask = false;
        // the next frame gives the keyboard back (`take_keyboard`), so Esc goes on leaving what it left before
        match self.clear_seen_back.take() {
            Some(back) => self.restore_focus = Some(back),
            None => self.refocus = true,
        }
        cx.notify();
        let Some(lib) = self.library.clone().filter(|_| clear) else {
            return;
        };
        self.seen.drop_pending();
        self.places.forget();
        // Continue goes at once (the writer holds no place now); the rest follows once the files are cleared
        self.refresh_shelves(cx);
        let retiring = self.retiring.clone();
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx
                .background_spawn(async move {
                    let _flushing = retiring.flushing();
                    // where each gallery was left goes too
                    let places = lib.clear_places();
                    lib.clear_seen().and(places)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation != generation {
                    return;
                }
                // New since you last looked fills again
                app.refresh_shelves(cx);
                let text = match done {
                    Ok(()) => "Cleared what you've seen".to_string(),
                    Err(e) => format!("Couldn't clear what you've seen: {}", edit_problem(&e)),
                };
                app.show_toast(text, false, cx);
            });
        })
        .detach();
    }

    /// Delete now… or Empty the Trash… asks first (ADR 0029): only with a library open and nothing covering it.
    pub fn ask_delete_now(
        &mut self,
        pick: mezzotint_core::trash::TrashPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library.is_none() || self.hidden || pick.is_empty() {
            return;
        }
        self.delete_now_ask = Some(pick);
        self.delete_now_back = window.focused(cx);
        self.colour_focus.focus(window, cx);
        cx.notify();
    }

    /// The answer: Delete removes what was asked about for good, off the UI thread, with no undo (nothing to take
    /// back: it is gone), and a toast says what went.
    pub fn answer_delete_now(&mut self, delete: bool, cx: &mut Context<Self>) {
        let pick = self.delete_now_ask.take();
        match self.delete_now_back.take() {
            Some(back) => self.restore_focus = Some(back),
            None => self.refocus = true,
        }
        cx.notify();
        let (Some(pick), Some(lib)) = (pick.filter(|_| delete), self.library.clone()) else {
            return;
        };
        let retiring = self.retiring.clone();
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx
                .background_spawn(async move {
                    // a lock waits for it, so it never runs on with the library let go
                    let _flushing = retiring.flushing();
                    lib.delete_now(&pick, undo::now_ms())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation != generation {
                    return;
                }
                if let Some(trash) = &app.trash {
                    trash.update(cx, TrashView::refresh);
                }
                app.show_toast(
                    crate::trash_screen::deleted_text(&done.map_err(|e| edit_problem(&e))),
                    false,
                    cx,
                );
            });
        })
        .detach();
    }

    /// **Set up sign-in…** (`downloads.sign_in_help`): the card over Downloads. Only on Downloads with the engine up
    /// and nothing covering the window; it names no site.
    pub fn open_sign_in_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden || self.locked || self.downloads.is_none() || self.screen != Screen::Downloads {
            return;
        }
        if self.sign_in_help.is_none() {
            self.sign_in_help = Some(crate::sign_in_help::Card {
                back: window.focused(cx),
                ..Default::default()
            });
            self.colour_focus.focus(window, cx);
        }
        cx.notify();
    }

    /// The card's Close, Esc or a press outside: the keyboard goes back to where it was.
    pub fn close_sign_in_help(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.sign_in_help.take() else { return };
        match card.back {
            Some(back) => self.restore_focus = Some(back),
            None => self.refocus = true,
        }
        cx.notify();
    }

    /// The card's **Import cookies.txt…**: Settings' picker and import; the card closes on a file that came in (a
    /// toast says what), and says a refused file's plain words on itself.
    pub fn import_from_help(&mut self, cx: &mut Context<Self>) {
        if self.downloads.is_none() {
            return;
        }
        let Some(card) = self.sign_in_help.as_mut() else { return };
        if card.busy {
            return;
        }
        card.busy = true;
        card.message = None;
        let generation = self.generation;
        let task = crate::sign_ins_view::pick_and_import(generation, cx);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.generation != generation {
                    return;
                }
                match got {
                    Some(Ok(got)) => {
                        app.close_sign_in_help(cx);
                        app.show_toast(crate::sign_ins_view::imported_text(&got), false, cx);
                    }
                    other => {
                        if let Some(card) = app.sign_in_help.as_mut() {
                            card.busy = false;
                            if let Some(Err(e)) = other {
                                card.message = Some(e.into());
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// **Report this site…** (`downloads.report_site`): the preview over Downloads for download `job`, or with none (the
    /// palette) the newest that offers it (`DownloadsView::report_row`). Only on Downloads with the engine up and
    /// nothing covering the window; never for a gallery out of sight. Its fields are built off the UI thread.
    pub fn open_report(&mut self, job: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden || self.locked || self.screen != Screen::Downloads {
            return;
        }
        let (Some(dl), Some(view)) = (self.downloads.clone(), self.downloads_view.clone()) else {
            return;
        };
        let Some(row) = view.read(cx).report_row(job) else {
            return;
        };
        let report = cx.new(crate::report_site::ReportSiteView::new);
        self.report_watch = Some(
            cx.subscribe(&report, |app, view, e: &crate::report_site::ReportEvent, cx| {
                match e {
                    crate::report_site::ReportEvent::Close => {}
                    crate::report_site::ReportEvent::Open => {
                        let Some(fields) = view.read(cx).fields().cloned() else {
                            return;
                        };
                        // refused under the cover or locked: the dialog is gone by then anyway
                        if !crate::report::open(app, &fields, cx) {
                            return;
                        }
                    }
                }
                app.retire_report();
                cx.notify();
            }),
        );
        if self.report.is_none() {
            self.report_back = window.focused(cx);
        }
        report.read(cx).focus.clone().focus(window, cx);
        self.report = Some(report.clone());
        let install = self.install();
        let failure = mezzotint_core::download::job::Failure::of(&row);
        let weak = report.downgrade();
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let fields = cx
                .background_spawn(async move {
                    let rows = dl.log(Some(&row.id)).ok();
                    crate::report_site::fields(&install, failure, rows.as_deref())
                })
                .await;
            // a dialog closed meanwhile is gone: nothing lands
            let _ = weak.update(cx, |v, cx| v.set_fields(fields, cx));
        })
        .detach();
        cx.notify();
    }

    /// Lets Report this site…'s preview go, nothing opened; the keyboard goes back to where it was.
    pub(crate) fn retire_report(&mut self) {
        self.report_watch = None;
        if self.report.take().is_some() {
            match self.report_back.take() {
                Some(back) => self.restore_focus = Some(back),
                None => self.refocus = true,
            }
        }
    }

    fn sign_in_help_overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        self.sign_in_help
            .as_ref()
            .map(|card| crate::sign_in_help::dialog(&self.colour_focus, card, cx))
    }

    fn delete_now_overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        self.delete_now_ask.as_ref().map(|pick| {
            crate::trash_screen::delete_now_dialog(
                pick,
                &self.colour_focus,
                |app: &mut Self, yes, cx| app.answer_delete_now(yes, cx),
                cx,
            )
        })
    }

    /// **Keep all the bigger ones…** asks first: only on Duplicates with a list, nothing covering it.
    pub fn ask_keep_bigger(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden || self.screen != Screen::Duplicates || self.duplicates.is_none() {
            return;
        }
        self.keep_bigger_at(crate::duplicates_screen::KEEP_BIGGER_AT, cx);
        self.keep_bigger_back = window.focused(cx);
        self.colour_focus.focus(window, cx);
        cx.notify();
    }

    /// Keep all the bigger ones…' likeness chosen: its count starts over the whole library, the dialog says
    /// "Counting…" until it lands.
    pub fn keep_bigger_at(&mut self, at: u32, cx: &mut Context<Self>) {
        self.keep_bigger_ask = Some(at);
        if let Some(view) = &self.duplicates {
            view.update(cx, |v, cx| v.count_bigger(at, cx));
        }
        cx.notify();
    }

    /// The answer: Move to Trash sets aside the counted batch at the chosen likeness, as one edit.
    pub fn answer_keep_bigger(&mut self, yes: bool, cx: &mut Context<Self>) {
        let at = self.keep_bigger_ask.take();
        match self.keep_bigger_back.take() {
            Some(back) => self.restore_focus = Some(back),
            None => self.refocus = true,
        }
        cx.notify();
        if let Some(view) = &self.duplicates {
            view.update(cx, |v, cx| {
                if let (Some(at), true) = (at, yes) {
                    v.keep_bigger(at, cx);
                }
                v.stop_counting();
            });
        }
    }

    fn keep_bigger_overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let at = self.keep_bigger_ask?;
        let view = self.duplicates.as_ref()?.read(cx);
        Some(crate::duplicates_screen::keep_bigger_dialog(
            &self.colour_focus,
            at,
            view.bigger_count(at),
            |app: &mut Self, at, cx| app.keep_bigger_at(at, cx),
            |app: &mut Self, yes, cx| app.answer_keep_bigger(yes, cx),
            cx,
        ))
    }

    fn clear_seen_overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        self.clear_seen_ask.then(|| {
            crate::rating::clear_seen_dialog(
                &self.colour_focus,
                |app: &mut Self, yes, cx| app.answer_clear_seen(yes, cx),
                cx,
            )
        })
    }

    /// `app.start_over` (Settings › About's **Start over…**, the palette): the dialog, only with a library open and
    /// unlocked, never under the cover (ADR 0028). It acts on nothing until confirmed.
    pub fn open_start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::start_over_view::StartOverDialog;
        let Some(lib) = self.library.clone() else { return };
        if self.hidden || self.start_over.is_some() || self.starting_over {
            return;
        }
        let encrypted = self.encrypted();
        let dialog = cx.new(|cx| StartOverDialog::new(&lib, encrypted, window, cx));
        self.show_start_over(dialog, window, cx);
    }

    /// Key needed's **Lost the key?**, opened or closed. Opening it looks whether this library's own keychain entry
    /// exists (it didn't open the library), to say so; never after a lock, where the Locked card shows instead.
    pub fn toggle_key_lost(&mut self, cx: &mut Context<Self>) {
        self.key_lost_shown = !self.key_lost_shown;
        cx.notify();
        let Screen::KeyNeeded {
            data_dir,
            after_lock: false,
            ..
        } = &self.screen
        else {
            return;
        };
        if !self.key_lost_shown || self.after_lock() {
            return;
        }
        let (dir, generation) = (data_dir.clone(), self.generation);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let found = match chain_url(KEYCHAIN_URL, &dir, false, cx).await {
                Some(url) => read_keychain_at(&url, cx).await.is_some(),
                None => false,
            };
            let _ = this.update(cx, |app, cx| {
                if app.generation == generation && !app.after_lock() {
                    app.key_lost_keychain = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Key needed's **Delete this library…** (ADR 0028 amended 2026-12-22): Start over's dialog with the key lost,
    /// only on Key needed when nothing opened the library at start (never after a lock), never under the cover.
    pub fn open_key_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::start_over_view::StartOverDialog;
        let Screen::KeyNeeded {
            data_dir,
            after_lock: false,
            ..
        } = &self.screen
        else {
            return;
        };
        if self.after_lock()
            || self.library.is_some()
            || self.hidden
            || self.busy
            || self.start_over.is_some()
            || self.starting_over
        {
            return;
        }
        let (dir, env) = (data_dir.clone(), self.env.clone());
        let dialog = cx.new(|cx| StartOverDialog::key_lost(dir, env, window, cx));
        self.show_start_over(dialog, window, cx);
    }

    /// Start over's dialog up, either kind, and what its answers do.
    fn show_start_over(
        &mut self,
        dialog: Entity<crate::start_over_view::StartOverDialog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::start_over_view::StartOverEvent;
        let watch = cx.subscribe_in(&dialog, window, |app, dialog, e: &StartOverEvent, window, cx| {
            match e {
                StartOverEvent::Cancel | StartOverEvent::BackUp => {
                    if let Some(back) = dialog.read(cx).back.clone() {
                        back.focus(window, cx);
                    } else {
                        app.refocus = true;
                    }
                    app.start_over = None;
                    if matches!(e, StartOverEvent::BackUp) {
                        app.open_settings(settings::Category::Backup, cx);
                    }
                }
                StartOverEvent::Confirm(plan) => {
                    if app.plugin_running() {
                        dialog.update(cx, |d, cx| d.refuse(crate::start_over_view::PLUGIN_RUNS, cx));
                        return;
                    }
                    app.start_over = None;
                    let lost = dialog.read(cx).is_key_lost();
                    app.begin_start_over((**plan).clone(), lost, cx);
                }
            }
            cx.notify();
        });
        self.start_over = Some((dialog, watch));
        cx.notify();
    }

    /// A plugin call runs now: Start over waits for it (ADR 0028, step 1).
    fn plugin_running(&self) -> bool {
        #[cfg(feature = "plugins")]
        return self.plugin_run.is_some();
        #[cfg(not(feature = "plugins"))]
        false
    }

    /// Start over, confirmed: the library closes as a lock closes it (its instance lock let go too, so `carry_out`
    /// can take it), then, once every handle to it is gone, the steps outside the data folder (this library's keychain
    /// entries when the key is forgotten, `desktop.json`, start at login), core's `carry_out`, and the remembered
    /// folder last. Choose folder shows after, with this folder suggested; a failure opens the library again (which
    /// finishes a cut already made) and says why. Under the cover it runs on, unseen.
    /// With the key lost (`lost`) no library is open: there is nothing to close, and the steps start at once, unless a
    /// lock came since the dialog opened.
    fn begin_start_over(&mut self, plan: mezzotint_core::start_over::Plan, lost: bool, cx: &mut Context<Self>) {
        let Some(data_dir) = self.data_dir.clone() else { return };
        let weak = match (&self.library, lost) {
            (Some(lib), false) => Arc::downgrade(lib),
            (None, true) if !self.after_lock() => std::sync::Weak::new(),
            _ => return,
        };
        self.close_library(cx);
        self.key_lost_shown = false;
        self.library_lock = None;
        self.locked = false;
        self.starting_over = true;
        self.screen = self.start(None, true, data_dir.clone());
        self.refocus = true;
        self.refresh_tray(cx);
        let (env, retiring) = (self.env.clone(), self.retiring.clone());
        let executor = cx.background_executor().clone();
        let now = crate::undo::now_ms();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let released = cx
                .background_spawn(async move {
                    drop(retiring.settle());
                    // a grid's thumbnail load may hold the library a moment longer: nothing goes until it lets go
                    for _ in 0..250 {
                        if weak.strong_count() == 0 {
                            return true;
                        }
                        executor.timer(Duration::from_millis(20)).await;
                    }
                    weak.strong_count() == 0
                })
                .await;
            let done = if released {
                if plan.forgets_key() {
                    crate::start_over_view::forget_keychain(plan.library_id.clone(), cx).await;
                }
                let (dir, env) = (data_dir.clone(), env.clone());
                cx.background_spawn(async move {
                    let env = |k: &str| env(k);
                    if crate::start_over_view::forget_desktop(&env).is_err() {
                        eprintln!("mezzotint: the desktop settings or start at login couldn't be removed");
                    }
                    mezzotint_core::start_over::carry_out(&plan, now).map_err(|e| e.to_string())?;
                    mezzotint_core::paths::forget_data_dir(&env, &dir)
                        .map(drop)
                        .map_err(|e| mezzotint_core::paths::io_words(&e))
                })
                .await
            } else {
                Err("the library was still in use".to_string())
            };
            let _ = this.update(cx, |app, cx| app.start_over_ended(data_dir, done, cx));
        })
        .detach();
        cx.notify();
    }

    /// Start over's steps ended: Choose folder, as on a first start, or the library again with why it stopped.
    fn start_over_ended(&mut self, data_dir: PathBuf, done: Result<(), String>, cx: &mut Context<Self>) {
        self.starting_over = false;
        match done {
            Ok(()) => {
                self.data_dir = None;
                self.desktop = crate::background::DesktopPrefs::default();
                self.start_at_login = false;
                self.prefs = Prefs::default();
                look::apply(self.look(), self.system, cx);
                self.screen = self.start(None, true, data_dir);
            }
            Err(why) => {
                self.open(data_dir, cx);
                self.pending_notice =
                    Some(format!("Start over stopped: {why}. Nothing it didn't list was removed.").into());
            }
        }
        self.refresh_tray(cx);
        cx.notify();
    }

    /// What the open library shows changed (a reveal, safe mode, a hide or safe mark): every screen that lists lists
    /// again, and the engine's rows look again. `narrowed` (less shows now): the viewer closes and a screen of one
    /// gallery's or a mix's pictures goes back to Galleries, so nothing it held stays drawn.
    pub(crate) fn sight_changed(&mut self, narrowed: bool, cx: &mut Context<Self>) {
        if narrowed {
            // a tour began under the wider view: it ends, back where it began (the narrowing may move on from there)
            self.end_tour(true, cx);
            // a plugin call started under the wider view may hold a gallery now out of sight: it stops
            self.plugins_stop_for_sight();
            self.retire_viewer(cx);
            self.retire_survey(cx);
            if crate::out_of_sight::leaves_on_narrowing(&self.screen) {
                self.go(Screen::Galleries, cx);
            }
            // a step back or forward may name a gallery now out of sight
            self.drop_trail();
            // what was opened under the wider view may name a gallery now out of sight: it goes (an export stops)
            self.regroup = None;
            self.upscale.drop_work();
            self.collage.drop_work();
            self.tag_editor = None;
            self.tag_watch = None;
            self.collection_picker = None;
            // Report this site…'s preview may hold the steps of a gallery now out of sight: it goes, nothing opened
            self.retire_report();
            if let Some(p) = self.palette.take() {
                self.restore_focus = p.back;
            }
            if let Some(e) = self.export.take() {
                e.read(cx).stop();
                self.export_watch = None;
            }
            self.stop_look_search();
            // suggestions' words may hold a tag only galleries now out of sight use: made again under this view
            if let Some(s) = self.looks.as_ref().and_then(|h| h.suggest.as_ref()) {
                s.reset();
            }
            // a Play all or Continue still waiting for its grid opens nothing
            self.open_first = None;
            self.continue_at = None;
            // a Copy picture still being made never lands, and one made during the reveal leaves the clipboard
            self.copying = None;
            if let Some(c) = self.copied.take_if(|c| c.revealed) {
                self.clear_drawn = Some(c.ours);
            }
            // and Settings' Restore and Verify lists are made anew
            self.narrowings += 1;
        }
        if let Some(grid) = &self.galleries {
            grid.update(cx, |g, cx| g.refresh(false, cx));
        }
        if let Some(grid) = &self.pictures {
            grid.update(cx, PicturesView::load);
        }
        if let Some(trash) = &self.trash {
            trash.update(cx, TrashView::refresh);
        }
        if let (Some(stats), Some(lib)) = (&self.stats, &self.library) {
            let lib = lib.clone();
            stats.update(cx, |s, cx| s.read(lib, cx));
        }
        self.refresh_shelves(cx);
        // its pairs are memory only: found again when it next shows
        self.retire_duplicates(cx);
        if let Some(view) = &self.downloads_view {
            view.update(cx, DownloadsView::sight_changed);
        }
        if let Some((view, _)) = &self.history {
            view.update(cx, crate::history_view::HistoryView::refresh);
        }
        if let Some((view, _)) = &self.log {
            view.update(cx, crate::log_view::LogView::refresh);
        }
        cx.notify();
    }

    /// A gallery's title when the grid doesn't list it (a stale route): never a name out of sight.
    fn unlisted_title(&self, name: &str, cx: &App) -> String {
        let Some(lib) = &self.library else {
            return crate::out_of_sight::HIDDEN_GALLERY.into();
        };
        let marks = self.galleries.as_ref().map_or_default(|g| g.read(cx).marks.clone());
        crate::out_of_sight::unlisted_title(name, lib.shown(), lib.marks_unknown(), &marks)
    }

    /// Shows the toast, replacing any other; it goes after `TOAST_FOR`.
    /// `undo`: its Undo button takes back the entry on top now (the edit just recorded).
    pub fn show_toast(&mut self, text: String, undo: bool, cx: &mut Context<Self>) {
        // under the cover nothing says what happened: an edit landing there leaves no toast for after
        if self.hidden {
            self.toast = None;
            return;
        }
        let timer = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(TOAST_FOR).await;
            let fades = this
                .update(cx, |app, cx| {
                    let fades = crate::warmth::transitions(cx);
                    match &mut app.toast {
                        Some(t) if fades => t.leaving = true,
                        _ => app.toast = None,
                    }
                    cx.notify();
                    fades
                })
                .unwrap_or(false);
            if fades {
                cx.background_executor().timer(crate::warmth::TOAST_OUT).await;
                let _ = this.update(cx, |app, cx| {
                    app.toast = None;
                    cx.notify();
                });
            }
        });
        self.toast = Some(Toast {
            text: text.into(),
            undo: self.undo.top().filter(|_| undo),
            settled: None,
            show_downloads: false,
            copy_anyway: None,
            folder_undo: false,
            reset: None,
            leaving: false,
            _timer: timer,
        });
        cx.notify();
    }

    /// Repairs a gallery from its source (the engine reads its files off the UI thread), then says how it went: the
    /// downloads started, with **Show in Downloads**, or why not.
    pub fn repair(&mut self, gallery: String, cx: &mut Context<Self>) {
        let Some(dl) = self.downloads.clone() else { return };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { dl.repair(&gallery) }).await;
            let _ = this.update(cx, |app, cx| match got {
                Ok(r) => {
                    app.show_toast(repair_notice(r), false, cx);
                    if let Some(t) = &mut app.toast {
                        t.show_downloads = true;
                    }
                }
                Err(e) => app.show_toast(e, false, cx),
            });
        })
        .detach();
    }

    /// Copy picture: the picture read and made a PNG off the UI thread, then put on the clipboard. From an encrypted
    /// library it leaves after `CLEAR_AFTER` (on the executor's clock), if it is still there. One that lands under
    /// the cover, or after the library was let go, is dropped.
    pub fn copy_picture(&mut self, ask: CopyAsk, cx: &mut Context<Self>) {
        // a blurred gallery's picture leaves whole only once the owner says so (ADR 0038)
        if self
            .library
            .as_ref()
            .is_some_and(|l| crate::face_blur::key(l, &ask.gallery, &ask.file) != 0)
        {
            self.show_toast(crate::face_blur::COPY_WHOLE.into(), false, cx);
            if let Some(t) = &mut self.toast {
                t.copy_anyway = Some(ask);
            }
            return;
        }
        self.copy_whole(ask, cx);
    }

    /// Copy picture without asking: the picture as it is on disk, faces and all.
    pub fn copy_whole(&mut self, ask: CopyAsk, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        self.copying = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let png = cx
                .background_spawn(async move {
                    let bytes = lib
                        .picture_bytes(&ask.gallery, &ask.file)
                        .map_err(|_| clipboard::CopyError::Unreadable)?;
                    clipboard::png_of(&bytes)
                })
                .await;
            let _ = this.update(cx, |app, cx| app.copy_landed(png, cx));
        }));
    }

    fn copy_landed(&mut self, png: Result<Vec<u8>, clipboard::CopyError>, cx: &mut Context<Self>) {
        if self.hidden || self.library.is_none() {
            return;
        }
        let png = match png {
            Ok(png) => png,
            Err(e) => return self.show_toast(e.to_string(), false, cx),
        };
        let keyed = self.encrypted();
        let revealed = self.library.as_ref().is_some_and(|l| l.shown().reveal);
        self.copies += 1;
        let count = self.copies;
        let ours = clipboard::write(cx, png);
        self.copied = Some(Copied {
            ours,
            count,
            keyed,
            revealed,
        });
        if keyed {
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(clipboard::CLEAR_AFTER).await;
                let _ = this.update(cx, |app, cx| {
                    if app.copied.is_some_and(|c| c.count == count) {
                        app.clear_copied(cx);
                    }
                });
            })
            .detach();
        }
        let text = if keyed {
            clipboard::COPIED_KEYED
        } else {
            clipboard::COPIED
        };
        self.show_toast(text.into(), false, cx);
    }

    /// The picture Copy picture put on the clipboard leaves it, if it is still there (and one a narrowing took, not
    /// yet read).
    fn clear_copied(&mut self, cx: &mut App) {
        for ours in self
            .copied
            .take()
            .map(|c| c.ours)
            .into_iter()
            .chain(self.clear_drawn.take())
        {
            clipboard::clear_if_ours(cx, &ours);
        }
    }

    /// Quick-hide on or off. Everything on screen stays as it was underneath; only the cover shows meanwhile.
    pub fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        self.hidden = !self.hidden;
        if self.hidden {
            crate::diary::set_paused(true);
            // a tour never shows under the cover: it ends in the cover's own update, back where it began
            self.end_tour(true, cx);
            // the press holding a folded sidebar out may come up over the cover: it goes now
            self.sidebar_held = false;
        }
        // a plugin call stops under the cover, and none starts until it comes down
        self.plugins_covered(self.hidden);
        if !self.hidden {
            // a picture a decoder plugin reads, refused under the cover, is decoded now
            self.retry_plugin_pictures(cx);
            // the face pass carries on where it stopped
            self.run_face_pass(cx);
            // and the sidebar's look asked for under the cover runs now
            if std::mem::take(&mut self.probe_again) {
                self.probe_growth(cx);
            }
            // New pictures' count, let go by the panic key, counts again
            if self.new_count.is_none()
                && !self.busy
                && let Some(lib) = self.library.clone()
            {
                self.start_new_count(lib, cx);
            }
        }
        // the tray's counts go with the cover at once, not at its next tick
        self.refresh_tray(cx);
        if self.hidden {
            // quick-hide drops what was seen since the last write, as a lock does, and the places set
            self.seen.drop_pending();
            self.places.drop_pending();
            // Home showed the places just dropped: it goes, built again when the cover comes down
            self.retire_home(cx);
            // a Play all or Continue still waiting for its grid doesn't open under the cover
            self.open_first = None;
            self.continue_at = None;
            self.stop_face_pass();
            self.upscale.drop_work();
            self.collage.drop_work();
            self.colour_picker = None;
            self.clear_seen_ask = false;
            self.sign_in_help = None;
            // Report this site…'s preview goes, nothing opened
            self.retire_report();
            // Delete now's dialog closes with nothing deleted, and the Trash's ticks go
            self.delete_now_ask = None;
            self.keep_bigger_ask = None;
            if let Some(trash) = &self.trash {
                trash.update(cx, TrashView::clear_picks);
            }
            // Start over's dialog closes unfinished, nothing removed and what was typed gone (its steps, once begun,
            // run on behind the cover)
            self.start_over = None;
            // the rebuild dialog too: nothing downloaded, the typed passphrase gone with its field
            self.rebuild = None;
            // and Try the recovery key's, whatever was typed gone with its field
            self.recovery = None;
            self.about_text = None;
            // a toast names what was just done: it goes with the cover, never waiting behind it to show again
            self.toast = None;
            // and the reveal: lowering the cover shows hidden galleries hidden again
            self.reveal_prompt = None;
            self.set_reveal(false, cx);
            // the survey goes with the cover, its decodes with it, nothing written
            self.retire_survey(cx);
            // the compare view's full-size pictures go with the cover, as the screen's pair would off the screen
            if let Some(view) = &self.duplicates {
                view.update(cx, |v, cx| {
                    v.close_compare();
                    cx.notify();
                });
            }
        }
        if self.hidden
            && let Some(p) = self.palette.take()
        {
            // the palette closes under the cover; what had the keyboard before it has it again after
            self.restore_focus = p.back;
        }
        if self.hidden
            && let Some(viewer) = &self.viewer
        {
            // nothing advances under the cover, and coming back doesn't resume; its menu closes
            viewer.update(cx, |v, cx| {
                v.pause(cx);
                v.close_menu(cx);
            });
        }
        self.clock = self.hidden.then(|| {
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(CLOCK_TICK).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            })
        });
        cx.notify();
    }

    /// Binds quick-hide to `key` unless the keymap has it already.
    fn bind_hide_key(&mut self, key: HideKey, cx: &mut App) {
        if key != self.bound_key {
            self.bound_key = key;
            cx.bind_keys(actions::hide_bindings(key));
        }
    }

    /// Saves `prefs.json` off the UI thread, one write at a time, each of the latest state; a locked library never
    /// gets here (no sidebar, no library).
    pub(crate) fn save_prefs(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            self.save_again = true;
            return;
        }
        let Some(lib) = self.library.clone() else { return };
        self.saving = true;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                let Ok(prefs) = this.read_with(cx, |app, _| app.prefs.clone()) else {
                    return;
                };
                let lib = lib.clone();
                let saved = cx.background_spawn(async move { prefs.save(&lib).is_ok() }).await;
                if !saved {
                    eprintln!("mezzotint: couldn't save prefs.json");
                }
                let again = this.update(cx, |app, _| {
                    let again = std::mem::take(&mut app.save_again);
                    app.saving = again;
                    again
                });
                if !matches!(again, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    pub fn toggle_blur(&mut self, cx: &mut Context<Self>) {
        self.prefs.blur = !self.prefs.blur;
        let blur = self.prefs.blur;
        if let Some(grid) = &self.galleries {
            grid.update(cx, |g, cx| {
                g.reveal.blur = blur;
                cx.notify();
            });
        }
        if let Some(grid) = &self.pictures {
            grid.update(cx, |g, cx| {
                g.reveal.blur = blur;
                cx.notify();
            });
        }
        if let Some(viewer) = &self.viewer {
            viewer.update(cx, |v, cx| {
                v.reveal.blur = blur;
                cx.notify();
            });
        }
        if let Some(view) = &self.duplicates {
            view.update(cx, |v, cx| {
                v.reveal.blur = blur;
                cx.notify();
            });
        }
        if let Some(view) = &self.home {
            view.update(cx, |v, cx| {
                v.reveal.blur = blur;
                cx.notify();
            });
        }
        self.save_prefs(cx);
        cx.notify();
    }

    /// The window's zoom: drawn at once, saved, and said in a toast ("Zoom 120%").
    pub fn set_zoom(&mut self, zoom: look::Zoom, cx: &mut Context<Self>) {
        let mut look = self.prefs.appearance.clone();
        look.zoom = zoom;
        self.set_look(look, cx);
        self.zoom_said = Some(zoom);
        cx.notify();
    }

    /// Draws the asked zoom as far as the window's width allows (`Zoom::fitted`): the look in force carries the
    /// fitted zoom, the saved one stays as asked, and a wider window gives it back.
    fn fit_zoom(&mut self, window: &Window, cx: &mut Context<Self>) {
        let mut look = self.look();
        let base = Look {
            zoom: look::Zoom::default(),
            ..look.clone()
        };
        look.zoom = look
            .zoom
            .fitted(f32::from(base.rem()), f32::from(window.viewport_size().width));
        // the toast says what is drawn when the width holds the asked zoom back, so 200% never reads as a lie
        if let Some(asked) = self.zoom_said.take() {
            let text = if look.zoom < asked {
                format!("Zoom {}% (fits as {}% at this width)", asked.get(), look.zoom.get())
            } else {
                format!("Zoom {}%", asked.get())
            };
            self.show_toast(text, false, cx);
        }
        if look::current(cx).zoom != look.zoom {
            look::apply(look, self.system, cx);
        }
    }

    /// Blur on or off, as the Settings switch asks.
    pub fn set_blur(&mut self, on: bool, cx: &mut Context<Self>) {
        if on != self.prefs.blur {
            self.toggle_blur(cx);
        }
    }

    pub fn cycle_hide_key(&mut self, cx: &mut Context<Self>) {
        let next = match self.prefs.hide_key {
            HideKey::Backquote => HideKey::F9,
            HideKey::F9 => HideKey::Backquote,
        };
        self.set_hide_key(next, cx);
    }

    pub fn set_hide_key(&mut self, key: HideKey, cx: &mut Context<Self>) {
        self.prefs.hide_key = key;
        self.bind_hide_key(key, cx);
        self.save_prefs(cx);
        cx.notify();
    }

    /// The viewer's wheel, double-click and swipe, from Settings: kept, saved and handed to a viewer that is open.
    pub fn set_gestures(&mut self, gestures: GesturePrefs, cx: &mut Context<Self>) {
        if gestures != self.prefs.gestures {
            self.prefs.gestures = gestures;
            if let Some(v) = &self.viewer {
                v.update(cx, |v, _| v.gestures = gestures);
            }
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// Settings › Keys: these are the changed keys now, bound at once and saved. Nothing without a library.
    pub fn set_keys(&mut self, keys: actions::Overrides, cx: &mut Context<Self>) {
        if self.library.is_some() && keys != self.prefs.keys {
            self.prefs.keys = keys;
            actions::rebind(&self.prefs.keys, cx);
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// Settings › Toolbars: these are the buttons on each bar now; drawn at once and saved.
    pub fn set_toolbars(&mut self, toolbars: Toolbars, cx: &mut Context<Self>) {
        if self.library.is_some() && toolbars != self.prefs.toolbars {
            self.prefs.toolbars = toolbars;
            cx.set_global(self.prefs.toolbars.clone());
            cx.refresh_windows();
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// A row grows into a sidebar that grows (`SidebarPrefs::grow`, M46): saved only when that changed anything, and
    /// never for a sidebar that doesn't grow.
    pub fn grow(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.library.is_some() && self.prefs.sidebar.grow(id) {
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// What the open library already holds that grows a row not grown yet: a gallery (Overview), something in the
    /// Trash, a rule, an installed plugin, a near-copy pair (Duplicates). Asked off the UI thread at open and after an
    /// import or a download ends, and only while one of them hasn't grown.
    /// One at a time: asked while one runs (or under the cover) it runs once more after (`probe_again`), so a stream
    /// of downloads never restarts the hashing.
    pub fn probe_growth(&mut self, cx: &mut Context<Self>) {
        let side = &self.prefs.sidebar;
        if side.grown.is_none() {
            return;
        }
        if self.hidden || self.growth_probe.is_some() {
            self.probe_again = true;
            return;
        }
        let want = |id: &str| !side.is_grown(id);
        let rows = [
            "nav.overview",
            "nav.trash",
            "nav.rules",
            "nav.plugins",
            "nav.duplicates",
        ];
        let wanted: Vec<&'static str> = rows
            .into_iter()
            .filter(|id| cfg!(feature = "plugins") || *id != "nav.plugins")
            .filter(|id| want(id))
            .collect();
        let Some(lib) = self.library.clone().filter(|_| !wanted.is_empty()) else {
            return;
        };
        let stop = Stop::new();
        self.growth_probe = Some(stop.clone());
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let found = cx
                .background_spawn(async move {
                    wanted
                        .into_iter()
                        .filter(|id| match *id {
                            "nav.overview" => lib.galleries().is_ok_and(|g| !g.is_empty()),
                            "nav.trash" => lib
                                .trash()
                                .is_ok_and(|t| !t.galleries.is_empty() || !t.pictures.is_empty()),
                            "nav.rules" => lib.rules().is_ok_and(|r| !r.is_empty()),
                            #[cfg(feature = "plugins")]
                            "nav.plugins" => {
                                mezzotint_plugins::grants::Installed::read(&lib).is_ok_and(|i| !i.plugins.is_empty())
                            }
                            // the near index hashes every picture not hashed yet first (kept for the next ask);
                            // only the pairing stops at one. A lock or close stops the hashing
                            "nav.duplicates" => lib
                                .duplicate_pairs_capped(1, &stop)
                                .is_ok_and(|p| p.is_some_and(|(pairs, _)| !pairs.is_empty())),
                            _ => false,
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                // a probe of a library let go lands nowhere (the next open's own may be running)
                if app.generation != generation {
                    return;
                }
                app.growth_probe = None;
                app.probes_landed += 1;
                for id in found {
                    app.grow(id, cx);
                }
                if std::mem::take(&mut app.probe_again) {
                    app.probe_growth(cx);
                }
            });
        })
        .detach();
    }

    /// The running probe stops (the library goes): it holds the library while it hashes.
    fn stop_growth_probe(&mut self) {
        self.probe_again = false;
        if let Some(stop) = self.growth_probe.take() {
            stop.stop(mezzotint_core::download::StopWhy::Stop);
        }
    }

    /// The sidebar probe's state, for the tests: (one running, one more asked, how many have landed).
    #[doc(hidden)]
    #[must_use]
    pub fn growth_probing(&self) -> (bool, bool, usize) {
        (self.growth_probe.is_some(), self.probe_again, self.probes_landed)
    }

    /// Settings › Sidebar (and a fold or a resize): the sidebar as it is now, drawn at once and saved.
    pub fn set_sidebar(&mut self, sidebar: SidebarPrefs, cx: &mut Context<Self>) {
        let sidebar = sidebar.clamped();
        if self.library.is_some() && sidebar != self.prefs.sidebar {
            self.prefs.sidebar = sidebar;
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// Folds a sidebar section, or opens it again (remembered).
    pub fn toggle_section(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut sidebar = self.prefs.sidebar.clone();
        if let Some(i) = sidebar.collapsed.iter().position(|c| c == id) {
            sidebar.collapsed.remove(i);
        } else {
            sidebar.collapsed.push(id.into());
        }
        self.set_sidebar(sidebar, cx);
    }

    pub fn set_sidebar_width(&mut self, rem: f32, cx: &mut Context<Self>) {
        let sidebar = SidebarPrefs {
            width_rem: rem,
            ..self.prefs.sidebar.clone()
        };
        self.set_sidebar(sidebar, cx);
    }

    /// A pointer move while the sidebar's edge is held: the width follows (saved when the button comes up).
    fn sidebar_dragged(&mut self, e: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some((x0, w0)) = self.sidebar_drag else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.sidebar_drag_end(cx);
            return;
        }
        let rem = f32::from(window.rem_size());
        let moved = (f32::from(e.position.x) - x0) / rem;
        let width = SidebarPrefs {
            width_rem: w0 + moved,
            ..self.prefs.sidebar.clone()
        }
        .clamped()
        .width_rem;
        if (width - self.prefs.sidebar.width_rem).abs() > f32::EPSILON {
            self.prefs.sidebar.width_rem = width;
            cx.notify();
        }
    }

    fn sidebar_drag_end(&mut self, cx: &mut Context<Self>) {
        if self.sidebar_drag.take().is_some() {
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// Settings › Start screen.
    pub fn set_start_screen(&mut self, start: StartScreen, cx: &mut Context<Self>) {
        if self.library.is_some() && start != self.prefs.start_screen {
            self.prefs.start_screen = start;
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// The top-level screen `screen` is, for "The last screen I used" (never a gallery: no folder name is saved).
    fn start_of(screen: &Screen) -> Option<StartScreen> {
        match screen {
            Screen::Galleries => Some(StartScreen::Galleries),
            Screen::Home => Some(StartScreen::Home),
            Screen::Starred => Some(StartScreen::Starred),
            Screen::Downloads => Some(StartScreen::Downloads),
            Screen::Collection(id) => Some(StartScreen::Collection { id: id.clone() }),
            Screen::SmartFolder(id) => Some(StartScreen::Smart { id: id.clone() }),
            _ => None,
        }
    }

    /// After a library opens and syncs: the screen the owner chose to open on (`start_screen`, read with the sync).
    /// Only while nothing else has taken the window since the open (an arrival, a click).
    fn apply_start(&mut self, start: Option<Screen>, cx: &mut Context<Self>) {
        if let Some(screen) = start
            && self.screen == Screen::Galleries
            && self.viewer.is_none()
        {
            // the open's own landing, not a move the owner made: nothing goes on the trails
            self.stepping = true;
            self.go_unheld(screen, cx);
            self.stepping = false;
        }
    }

    /// The slideshow settings, from the viewer's keys or the Settings screen alike: kept on a speed step and saved.
    pub fn set_slide_prefs(&mut self, prefs: SlidePrefs, cx: &mut Context<Self>) {
        let prefs = prefs.snapped();
        if prefs != self.prefs.viewer {
            self.prefs.viewer = prefs;
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// The welcome is drawn: a library is open (so never on Choose folder, Key needed or Locked) and it wasn't
    /// dismissed, and the viewer isn't up. The cover takes it away with everything else.
    #[must_use]
    pub fn welcome_shown(&self) -> bool {
        // not over the viewer: it would take a third of the picture, and the viewer has its own tip
        self.library.is_some() && !self.busy && !self.prefs.welcomed && self.viewer.is_none()
    }

    /// The welcome's Start or Take the tour: either way it shows no more.
    pub fn welcome_done(&mut self, cx: &mut Context<Self>) {
        self.prefs.welcomed = true;
        self.save_prefs(cx);
        cx.notify();
    }

    /// The first-time hint drawn now: the screen's own, not put away yet, and only with a library open and showing
    /// (never under the cover, locked, converting, starting over, during a tour, or while the welcome is up).
    #[must_use]
    pub fn hint_shown(&self) -> Option<&'static crate::hints::Hint> {
        if self.library.is_none()
            || self.busy
            || self.hidden
            || self.locked
            || self.starting_over
            || self.tour.is_some()
            || self.screen == Screen::Converting
            || self.welcome_shown()
        {
            return None;
        }
        crate::hints::for_screen(&self.screen, self.viewer.is_some())
            .filter(|h| !self.prefs.hints_seen.iter().any(|s| s == h.id))
    }

    /// A hint's **Got it**: it shows no more.
    pub fn hint_seen(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.prefs.hints_seen.iter().any(|s| s == id) {
            self.prefs.hints_seen.push(id.to_string());
            self.save_prefs(cx);
        }
        cx.notify();
    }

    /// Settings › About's **Show tips again**: every first-time hint shows again on its screen.
    pub fn show_tips_again(&mut self, cx: &mut Context<Self>) {
        self.prefs.hints_seen.clear();
        self.save_prefs(cx);
        self.show_toast(
            "Each screen's tip shows again the next time you open it.".into(),
            false,
            cx,
        );
        cx.notify();
    }

    /// **Encrypt this library…** (the empty Galleries', the welcome's): Settings' Security, its Encrypt dialog open,
    /// the one Encrypt flow (passphrase first, ADR 0016).
    pub fn open_encrypt_dialog(&mut self, cx: &mut Context<Self>) {
        if self.encrypted() {
            return;
        }
        // Settings' Security draws the dialog: it opens it on its next paint
        self.open_encrypt.set(true);
        self.open_settings(settings::Category::Security, cx);
    }

    /// The update card's **What's new** (`open`: this version's notes on the site, in the browser) or **Dismiss**:
    /// either way this version counts as seen.
    pub fn whats_new_done(&mut self, open: bool, cx: &mut Context<Self>) {
        self.whats_new = false;
        self.prefs.last_version = Some(mezzotint_core::update::CURRENT.into());
        self.save_prefs(cx);
        if open {
            crate::site::open(self, &format!("whats-new#{}", mezzotint_core::update::CURRENT), cx);
        }
        cx.notify();
    }

    pub fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        cx.notify();
    }

    /// The typed key or passphrase, held zeroized and untrimmed (spaces may be part of a passphrase; a key's are
    /// trimmed when it is parsed). The field is made anew, so no text or undo history of it lingers.
    fn take_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Zeroizing<String> {
        let typed = Zeroizing::new(
            self.key_input
                .as_ref()
                .map_or_else(String::new, |i| i.read(cx).value().to_string()),
        );
        self.new_key_field(window, cx);
        typed
    }

    /// Key needed's **Open**: with the typed key, or (field empty) looking again in env, `.env` and the keychain.
    pub fn try_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.interrupted = None;
        if self.after_lock() {
            return self.unlock(window, cx);
        }
        let Some(dir) = self.data_dir.clone() else { return };
        let typed = self.take_typed(window, cx);
        if typed.trim().is_empty() {
            self.open(dir, cx);
            return;
        }
        self.submit_typed(dir, typed, self.remember_key, cx);
    }

    /// The typed key or passphrase, worked out off the UI thread (a passphrase runs Argon2), then the library opens
    /// with the key as a typed source; with `save`, the key (never the passphrase) is saved in the keychain first.
    fn submit_typed(&mut self, dir: PathBuf, typed: Zeroizing<String>, save: bool, cx: &mut Context<Self>) {
        if self.unlocking {
            return;
        }
        self.unlocking = true;
        self.key_message = None;
        let generation = self.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let check = dir.clone();
            let (found, opens) = cx
                .background_spawn(async move {
                    let found = startup::typed_key(&check, &typed);
                    let opens = matches!(&found, startup::Typed::Key(k) if startup::may_save_in_keychain(&check, k));
                    (found, opens)
                })
                .await;
            // a lock or another folder since: the answer belongs to a screen that's gone
            let current = this
                .update(cx, |app, cx| {
                    app.unlocking = false;
                    cx.notify();
                    app.generation == generation
                })
                .unwrap_or(false);
            let key = match found {
                startup::Typed::Key(k) if current => k,
                _ if !current => return,
                startup::Typed::NotAKey => return drop(this.update(cx, |app, cx| app.say(NOT_A_KEY, cx))),
                startup::Typed::Damaged => return drop(this.update(cx, |app, cx| app.say(PASSPHRASE_DAMAGED, cx))),
                _ => return drop(this.update(cx, |app, cx| app.say(WRONG_KEY_OR_PASSPHRASE, cx))),
            };
            if save {
                if !opens {
                    let _ = this.update(cx, |app, cx| app.say(WRONG_KEY, cx));
                    return;
                }
                let _ = save_key_in_keychain(&dir, &key, cx).await;
            }
            let _ = this.update(cx, |app, cx| app.open_with(dir, Some(key), cx));
        })
        .detach();
        cx.notify();
    }

    /// **Remember on this computer**, ticked or not.
    pub fn toggle_remember_key(&mut self, cx: &mut Context<Self>) {
        self.remember_key = !self.remember_key;
        cx.notify();
    }

    /// Open with **Remember on this computer** ticked: only a key that opens this library is written (the key a passphrase unwraps, never the
    /// passphrase), then the library opens with it.
    pub fn save_in_keychain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.interrupted = None;
        let Some(dir) = self.data_dir.clone() else { return };
        let typed = self.take_typed(window, cx);
        self.submit_typed(dir, typed, true, cx);
    }

    fn say(&mut self, text: &'static str, cx: &mut Context<Self>) {
        self.key_message = Some(text.into());
        cx.notify();
    }

    /// The Key needed screen is up because the library locked itself.
    #[must_use]
    pub fn after_lock(&self) -> bool {
        self.locked
    }

    /// The engines being let go: `settle` on it returns once each has shut down, so has let the library go (the
    /// lock tests wait on it before they look for leftover handles).
    #[doc(hidden)]
    #[must_use]
    pub fn retiring(&self) -> Arc<Retiring> {
        self.retiring.clone()
    }

    /// An encrypted library is open: the only kind a lock means anything for.
    #[must_use]
    pub fn encrypted(&self) -> bool {
        self.library.as_ref().is_some_and(|l| l.key_state() == KeyState::Ok)
    }

    /// Locks the library: every handle to it is let go, so the key is zeroized and the index closes once the engine
    /// has shut down off the UI thread. Nothing for no library, a plain one, or one already locked. The cover, if
    /// up, stays up: lowering it shows the Locked screen.
    pub fn lock(&mut self, cx: &mut Context<Self>) {
        self.lock_by(lock::LockCause::Manual, cx);
    }

    /// `lock`, remembering why for the Locked card.
    pub fn lock_by(&mut self, cause: lock::LockCause, cx: &mut Context<Self>) {
        if !self.encrypted() {
            return;
        }
        self.lock_cause = cause;
        let Some(data_dir) = self.data_dir.clone() else { return };
        self.close_library(cx);
        // a recovery key copied from Encrypt's or Security's Copy leaves with the library (only while still ours)
        crate::converting::clear_copied_key(cx);
        self.key_needed_for(&data_dir);
        self.rules_carried.clear();
        self.library_lock = None;
        self.locked = true;
        crate::diary::set_paused(true);
        self.screen = Screen::KeyNeeded {
            data_dir,
            state: KeyState::Missing,
            after_lock: true,
        };
        self.refresh_tray(cx);
        cx.notify();
    }

    /// Closes the open library exactly as a lock does: every view of it, the engine (shut down off the UI thread) and
    /// the app's handle let go, the key field made anew. The instance lock is the caller's to keep or let go. With or
    /// without a window: a slideshow's full screen goes on the next frame (`fullscreen_without_library`).
    fn close_library(&mut self, cx: &mut Context<Self>) {
        // the plain viewer holds no library, but a lock or close takes it (and a picture waiting for it) too, and
        // Report this site…'s preview
        self.retire_loose(cx);
        self.retire_report();
        // locking writes nothing new: what was seen since the last write goes, before the viewer's close would write
        // it (a write already under way ends, and `settle` waits for it)
        self.seen.drop_pending();
        self.seen_timer = None;
        // every place held goes, written or not, and this session's surprise picks
        self.places.forget();
        self.surprised.clear();
        self.continue_at = None;
        self.drop_trail();
        // a finished conversion's ask for the recovery key check belongs to the open it asked of
        self.recovery_after_convert = false;
        // a picture of the library let go leaves the clipboard (if it is still ours), and one on its way never lands
        self.copying = None;
        self.stop_face_pass();
        self.upscale.retire();
        self.collage.drop_work();
        if let Some((_, stop)) = self.face_fetch.take() {
            stop.stop(mezzotint_core::download::StopWhy::Stop);
        }
        self.clear_copied(cx);
        if let Some(grid) = &self.pictures {
            grid.read(cx).drop_pending_view();
        }
        self.colour_picker = None;
        self.clear_seen_ask = false;
        self.sign_in_help = None;
        self.delete_now_ask = None;
        self.keep_bigger_ask = None;
        self.start_over = None;
        // a tour looks round the library's screens: it ends where it stands (Locked or Converting comes next)
        self.end_tour(false, cx);
        self.about_text = None;
        self.reveal_prompt = None;
        self.idle_watch = None;
        // the update check waits for the next open; one on its way lands nowhere (`generation`)
        self.update_watch = None;
        self.update.checking = false;
        // the rebuild file's timer waits for the next open; a write on its way lands nowhere (`generation`), and its
        // dialog closes with nothing done, the typed passphrase gone with it
        self.rebuild_watch = None;
        self.rebuild_writes = crate::rebuild_view::Writes::default();
        self.rebuild = None;
        // an open, sync or engine start still running belongs to the library let go: its result is ignored
        self.generation += 1;
        self.busy = false;
        self.open_first = None;
        // arrivals still waiting in the panel go back to the inbox (memory only), to show again after unlock
        self.panel_to_inbox(cx);
        // the viewer, the picture grid and the galleries grid; their thumbnails leave the atlas on the next frame
        self.retire_grid(cx);
        // the Downloads and Find views, and the engine (shut down off the UI thread, running jobs saved as queued)
        self.retire_downloads(cx);
        self.stop_looks(cx);
        self.stop_growth_probe();
        self.retire_new_count();
        self.retire_plugins(cx);
        // the bus and what waits on it go (a conversion carries them: `begin_conversion`)
        let carried = std::mem::take(&mut self.rules_carried);
        self.stop_rules(false);
        self.rules_carried = carried;
        self.library = None;
        // the keys and toolbars go back to the defaults until a library's own are read again
        actions::rebind(&actions::Overrides::new(), cx);
        cx.set_global(Toolbars::default());
        self.notice = None;
        self.undo.clear();
        self.queued.clear();
        self.toast = None;
        // what Verify found names galleries: it goes with the library (a run still going stops)
        self.verify = None;
        self.verify_banner_off = false;
        self.retire_views(cx);
        self.stop_purge();
        self.retire_transfers();
        self.key_message = None;
        // made anew on the next frame that shows it
        self.key_input = None;
    }

    /// The screens' views, menus and dialogs a lock and a closing window both let go of (a ring points into them).
    fn retire_views(&mut self, cx: &mut Context<Self>) {
        self.retire_survey(cx);
        self.settings = None;
        self.palette = None;
        self.tag_editor = None;
        self.tag_watch = None;
        self.regroup = None;
        self.start_over = None;
        self.rebuild = None;
        self.recovery = None;
        self.collection_picker = None;
        self.retire_duplicates(cx);
        self.retire_trash(cx);
        self.retire_home(cx);
        self.stats = None;
        self.stats_watch.clear();
        self.rules_view = None;
        self.ring = None;
        self.sidebar_held = false;
        self.ring_timer = None;
    }

    /// Arrivals waiting in the panel go back to the inbox (memory only), to show again with the next panel.
    fn panel_to_inbox(&mut self, cx: &App) {
        if let Some(view) = &self.downloads_view {
            let arrivals = view.read(cx).arrivals.clone();
            let waiting = arrivals.read(cx);
            self.inbox.merge(Arrival {
                addresses: waiting.rows.iter().map(|r| r.url.clone()).collect(),
                ignored: waiting.ignored,
                open: None,
            });
        }
    }

    /// Start, from Settings › Security, once the new key is in its chosen places: the library closes as a lock closes
    /// it (the instance lock kept, so no second Mezzotint opens it meanwhile), then the Converting screen begins.
    pub(crate) fn begin_conversion(
        &mut self,
        kind: mezzotint_core::convert::Kind,
        old: Option<Key>,
        new: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(data_dir), Some(lib)) = (self.data_dir.clone(), self.library.as_ref()) else {
            return;
        };
        let weak = Arc::downgrade(lib);
        let lock = self.library_lock.take();
        // events waiting for rules wait out the conversion in memory, for the bus the reopened library gets
        self.stop_rules(true);
        self.close_library(cx);
        self.screen = Screen::Converting;
        let start = crate::converting::Start::Begin {
            kind,
            old,
            new,
            weak,
            lock,
            retiring: self.retiring.clone(),
        };
        let (env, app) = (self.env.clone(), cx.weak_entity());
        self.converting = Some(cx.new(|cx| crate::converting::Conversion::new(app, data_dir, env, start, window, cx)));
        cx.notify();
    }

    /// A finished Encrypt or Rotate: the library opens with the new key, and the recovery key check is due a week
    /// after (M46 decision 9).
    pub(crate) fn conversion_finished(&mut self, key: Key, notice: Option<SharedString>, cx: &mut Context<Self>) {
        self.conversion_ended(Some(key), notice, cx);
        // after the call: nothing in it lands before its open does
        self.recovery_after_convert = true;
    }

    /// The conversion ended (finished, or never began): the Converting screen and its instance lock go, then the
    /// library opens with `key` (the new one, or the old one again), with `notice` on top.
    pub(crate) fn conversion_ended(&mut self, key: Option<Key>, notice: Option<SharedString>, cx: &mut Context<Self>) {
        let Some(dir) = self.data_dir.clone() else { return };
        // the instance lock goes now, whatever still holds the screen (a frame's view), so the open can take it
        if let Some(c) = self.converting.take() {
            c.update(cx, |c, _| c.release_lock());
        }
        self.open_with(dir, key, cx);
        self.pending_notice = notice;
    }

    /// The computer is going to sleep (GPUI's observer calls this): locks when the setting says so.
    pub fn system_sleep(&mut self, cx: &mut Context<Self>) {
        if self.prefs.auto_lock.on_sleep {
            self.lock_by(lock::LockCause::Sleep, cx);
        }
    }

    /// Quick-hide's cover up (never down): the panic key's first step and a plain library's screen lock.
    pub fn cover(&mut self, cx: &mut Context<Self>) {
        if !self.hidden {
            self.toggle_hidden(cx);
        }
    }

    /// The panic key's steps (`panic::steps`), in order. The key's handler has already raised the cover in its own
    /// update; `Cover` here is for a call from anywhere else. With or without a window: the steps that need one (the
    /// clipboard's wait for the cover to be drawn, the minimise) use the window open now, if any.
    pub fn panic(&mut self, cx: &mut Context<Self>) {
        self.interrupt(true);
        // a pass is memory only: it goes with nothing written (lock and close let the viewer go anyway)
        if self.pass_up(cx) {
            self.retire_viewer(cx);
        }
        // where the window has been is memory only, and goes with the rest, as does New pictures' count (made again
        // when the cover comes down, for a plain library that stays open)
        self.drop_trail();
        self.retire_new_count();
        let encrypted = self.encrypted();
        let window = self.window;
        for step in panic::steps(encrypted) {
            match step {
                panic::Step::Cover => {
                    self.cover(cx);
                    // the plain viewer and a picture waiting behind the cover go, never shown again
                    self.retire_loose(cx);
                }
                panic::Step::StopPlugins => self.plugins_stop_for_sight(),
                panic::Step::DropReveal => {
                    self.reveal_prompt = None;
                    self.set_reveal(false, cx);
                }
                panic::Step::ClearClipboard => {
                    self.copying = None;
                    // taken now (the lock's close finds nothing to read), read only after the cover is drawn; with
                    // no window there is no cover to wait for
                    for ours in self
                        .copied
                        .take()
                        .map(|c| c.ours)
                        .into_iter()
                        .chain(self.clear_drawn.take())
                    {
                        let waits =
                            window.and_then(|w| w.update(cx, |_, window, cx| clear_after_cover(ours, window, cx)).ok());
                        if waits.is_none() {
                            clipboard::clear_if_ours(cx, &ours);
                        }
                    }
                }
                panic::Step::PauseDownloads => {
                    // Pause everything first, while the library is still open (it is saved per library): watched
                    // checks, night retries and Find reads stay paused after an unlock too
                    self.set_pause_everything(true, cx);
                    self.pause_downloads(encrypted, cx);
                }
                panic::Step::Lock => self.lock_by(lock::LockCause::Panic, cx),
                panic::Step::Minimise => {
                    if let Some(w) = window {
                        let _ = w.update(cx, |_, window, _| minimise(window));
                    }
                }
            }
        }
        cx.notify();
    }

    /// Stops every job that runs or waits (stopped, so an unlock doesn't start them again) and the Find screen's
    /// reads. When the lock follows, the engine is let go here, to be stopped and then shut down in one background
    /// run: a shutdown first would save its running jobs as queued.
    fn pause_downloads(&mut self, lock_follows: bool, cx: &mut Context<Self>) {
        if let Some(view) = &self.downloads_view {
            let find = view.read(cx).find_screen.clone();
            find.update(cx, crate::find_screen::FindScreen::stop_all);
        }
        let Some(dl) = self.downloads.clone() else { return };
        if lock_follows {
            self.downloads = None;
            self.unhook_engine(&dl);
            self.retiring.push_paused(dl);
            let retiring = self.retiring.clone();
            cx.background_spawn(async move { drop(retiring.settle()) }).detach();
        } else {
            cx.background_spawn(async move { crate::downloads::pause_all(&dl) })
                .detach();
        }
    }

    /// What the screen-lock watch said: with Lock when the screen locks on, an encrypted library locks and a plain
    /// one is covered. Without a library open there is nothing to hide.
    /// With or without a window.
    pub fn screen_event(&mut self, event: ScreenEvent, cx: &mut Context<Self>) {
        let ScreenEvent::Locked = event;
        if self.prefs.auto_lock.on_screen_lock {
            self.interrupt(false);
        }
        let on = self.prefs.auto_lock.on_screen_lock && self.library.is_some();
        match screen_watch::on_screen_lock(self.encrypted(), on) {
            Some(Reaction::Lock) => self.lock_by(lock::LockCause::ScreenLock, cx),
            Some(Reaction::Cover) => self.cover(cx),
            None => {}
        }
    }

    /// A panic (`pause`) or a screen lock while no engine runs yet: a typed unlock still being checked is dropped, and
    /// an open, or its engine's start, may still be on its way, and owes it a lock, a pause or the cover when it
    /// lands. An open carries a record for the screen it replaces (`open_with`); the owner's Unlock, Open, Save in
    /// keychain and folder picks clear it.
    fn interrupt(&mut self, pause: bool) {
        if self.unlocking {
            // a typed key or passphrase still being checked is for a keyed library: its open never starts, so the
            // library stays locked (the field is empty again, as after any try)
            self.unlocking = false;
            self.generation += 1;
        }
        if self.downloads.is_none() {
            if pause {
                self.engine_pause.store(true, Ordering::SeqCst);
            }
            let pause = pause
                || self
                    .interrupted
                    .is_some_and(|i| i.generation == self.generation && i.pause);
            self.interrupted = Some(Interrupted {
                generation: self.generation,
                pause,
            });
        }
    }

    /// Starts or ends the screen-lock watch to match the setting.
    fn watch_screen(&mut self) {
        let wanted = screen_watch::AVAILABLE && self.prefs.auto_lock.on_screen_lock;
        if !wanted {
            self.screen_watch = None;
        } else if self.screen_watch.is_none() {
            self.screen_watch = screen_watch::start(&self.screen_events);
        }
    }

    /// Whether the screen-lock watch runs and still listens (tests).
    #[must_use]
    pub fn screen_watching(&self) -> bool {
        self.screen_watch.as_ref().is_some_and(screen_watch::Watch::running)
    }

    /// Settings › Downloads: saved, and given to the running engine at once.
    pub fn set_download_prefs(&mut self, d: crate::prefs::DownloadPrefs, cx: &mut Context<Self>) {
        if d != self.prefs.downloads {
            if let Some(dl) = &self.downloads {
                dl.apply_prefs(&d);
            }
            self.prefs.downloads = d;
            if let Some(view) = &self.downloads_view {
                // the paused banner and the cards' lines at once, not at the next poll
                view.update(cx, DownloadsView::refresh);
            }
            self.save_prefs(cx);
            self.refresh_tray(cx);
            cx.notify();
        }
    }

    /// Settings › Privacy › Hide from screen sharing (macOS): saved with the library's prefs, applied at once.
    pub fn set_hide_sharing(&mut self, on: bool, cx: &mut Context<Self>) {
        if on != self.prefs.privacy.hide_from_sharing {
            self.prefs.privacy.hide_from_sharing = on;
            crate::sharing::apply(on);
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// Pause everything on or off (the sidebar's switch, the palette, the tray; the panic key may call it too): saved
    /// in prefs.json and given to the running engine at once. A no-op when it is already so.
    /// With no library open (Key needed, locked) it is refused: it is saved per library, so there is nowhere to keep
    /// it, and the next open would put the library's own back.
    pub fn set_pause_everything(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.library.is_none() {
            return;
        }
        let d = crate::prefs::DownloadPrefs {
            pause_all: on,
            ..self.prefs.downloads.clone()
        };
        self.set_download_prefs(d, cx);
    }

    /// The download hours the two selects show now (the switch turns them on as they stand).
    pub fn settings_hours(&self, cx: &App) -> [u32; 2] {
        let at =
            |s: &Entity<crate::settings::Labels>| s.read(cx).selected_index(cx).and_then(|i| u32::try_from(i.row).ok());
        match &self.settings {
            Some(st) => match (at(&st.from_hour), at(&st.to_hour)) {
                (Some(f), Some(t)) => [f, t],
                _ => crate::settings::DEFAULT_HOURS,
            },
            None => crate::settings::DEFAULT_HOURS,
        }
    }

    /// The auto-lock settings, from Settings: saved, and the idle watcher made again on the next frame.
    pub fn set_auto_lock(&mut self, auto_lock: AutoLock, cx: &mut Context<Self>) {
        if auto_lock != self.prefs.auto_lock {
            self.prefs.auto_lock = auto_lock;
            self.idle_watch = None;
            self.save_prefs(cx);
            cx.notify();
        }
    }

    /// "Unlock" after a lock: the typed key, or (field empty) the presence-checked keychain item where there is one.
    /// Never the environment, `.env` or the plain keychain entry: they would open it for whoever sits at the desk.
    pub fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.interrupted = None;
        let Some(dir) = self.data_dir.clone() else { return };
        let typed = self.take_typed(window, cx);
        if typed.trim().is_empty() {
            if lock::unlock_sources(self.locked).presence_keychain {
                self.unlock_presence(cx);
            } else {
                self.say(TYPE_THE_KEY, cx);
            }
            return;
        }
        // a passphrase is a typed source too (ADR 0016): still no environment, `.env` or plain keychain entry (saving
        // the key there, ticked, is the owner's choice for the next start; nothing reads it until then)
        self.submit_typed(dir, typed, self.remember_key, cx);
    }

    /// "Unlock with Touch ID or password": the OS asks the person, then hands over the key (off the UI thread).
    pub fn unlock_presence(&mut self, cx: &mut Context<Self>) {
        // the owner's own click, as Unlock is: nothing a panic recorded before it is owed to this open
        self.interrupted = None;
        let Some(dir) = self.data_dir.clone() else { return };
        #[cfg(feature = "test-support")]
        let item = cx.try_global::<PresenceItem>().map(|p| p.0.clone());
        #[cfg(not(feature = "test-support"))]
        let item: Option<Zeroizing<String>> = None;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let read = cx
                .background_spawn(async move { item.map_or_else(crate::unlock::read, |k| Ok(Some(k))) })
                .await;
            let _ = this.update(cx, |app, cx| match read {
                Ok(Some(b64)) => match Key::parse(&b64) {
                    Ok(k) => app.open_with(dir, Some(k), cx),
                    Err(_) => app.say(NOT_A_KEY, cx),
                },
                // cancelled at the prompt, or nothing saved: the field is still there
                Ok(None) | Err(_) => app.say(TYPE_THE_KEY, cx),
            });
        })
        .detach();
    }

    /// The idle watcher wanted now: an encrypted, synced library with the idle lock on.
    fn idle_min(&self) -> Option<u32> {
        let on = !self.busy && lock::applies(self.encrypted(), &self.prefs.auto_lock);
        self.prefs.auto_lock.idle_min.filter(|_| on)
    }

    /// Starts or stops the idle watcher to match the library and the setting. One loop sleeps out the time left on
    /// the executor's clock, looks again (input may have come meanwhile) and locks when none is left.
    fn watch_idle(&mut self, cx: &mut Context<Self>) {
        let Some(min) = self.idle_min() else {
            self.idle_watch = None;
            return;
        };
        if self.idle_watch.is_some() {
            return;
        }
        self.last_input = cx.background_executor().now();
        // not tied to the window: with it closed nothing is typed, so the idle time runs out and the library locks
        self.idle_watch = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                let window = this.read_with(cx, |app, _| app.window).ok().flatten();
                let active = window
                    .and_then(|w| w.update(cx, |_, window, _| window.is_window_active()).ok())
                    .unwrap_or(false);
                let left = this.update(cx, |app, cx| {
                    let now = cx.background_executor().now();
                    // a slideshow playing in the window in front holds it off, as a player holds off the screen saver
                    let holding = active && app.viewer.as_ref().is_some_and(|v| v.read(cx).playing);
                    if holding {
                        app.last_input = now;
                    }
                    let left = lock::idle_left(
                        Duration::ZERO,
                        now.saturating_duration_since(app.last_input),
                        min,
                        holding,
                    );
                    if left == Some(Duration::ZERO) {
                        app.lock_by(lock::LockCause::Idle, cx);
                    }
                    left
                });
                match left {
                    Ok(Some(Duration::ZERO)) | Err(_) => return,
                    Ok(Some(wait)) => cx.background_executor().timer(wait).await,
                    Ok(None) => cx.background_executor().timer(HOLD_CHECK).await,
                }
            }
        }));
    }

    #[allow(clippy::too_many_lines)] // one row per screen, in order
    fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (hover, bg, edge, ring) = (theme.sidebar_accent, theme.sidebar, theme.sidebar_border, theme.ring);
        let height = look::current(cx).metrics().nav_row;
        // the libadwaita navigation row: icon and label, the current one filled (`warmth::nav_row`), a tint on hover
        // each row is a tab stop that Enter and Space click, ringed in the accent while it has the keyboard
        // a click runs the row's registry action, the same path as its key
        let entry = |id: &'static str,
                     action: &'static str,
                     label: &'static str,
                     screen: Screen,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
            let def = actions::find(action).expect("a registry id");
            // a sub-screen keeps its parent's row current (`here`)
            let current = std::mem::discriminant(self.here()) == std::mem::discriminant(&screen);
            let focus = chrome::keyed_focus(id, window, cx);
            crate::qa::note(&gpui_kit::ElementId::from(id), crate::qa::Kind::Navigates, Some(action));
            div()
                .id(id)
                // observed before the focus binding, so tests can ask whether the row has the keyboard
                .test_support()
                .track_focus(&focus)
                .tab_index(0)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus_visible(move |s| s.border_color(ring))
                .role(Role::Button)
                .aria_label(label)
                .aria_selected(current)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .h(height)
                .rounded(chrome::NAV_RADIUS)
                .map(|d| crate::warmth::nav_row(d, current, bg, cx))
                .on_click(move |_, window, cx| window.dispatch_action((def.make)(), cx))
                .children(def.icon.map(Icon::from))
                .child(div().flex_1().child(label))
        };
        // the busy count as a badge, from the same number as the label that names the row
        let busy = self.downloads_busy(cx);
        let problems = self.downloads_problems(cx);
        let downloads = entry(
            "nav-downloads",
            "app.go_downloads",
            "Downloads",
            Screen::Downloads,
            window,
            cx,
        )
        .aria_label(self.downloads_label(cx))
        .when(busy > 0, |d| {
            d.child(
                div()
                    .id("downloads-badge")
                    .child(crate::warmth::count_tag(cx).child(busy.to_string()))
                    .test_support(),
            )
        })
        // what needs the owner (Needs attention's count): the warning colour and its sign, never the colour alone
        .when(problems > 0, |d| {
            d.child(
                div().id("downloads-problems-badge").test_support().child(
                    Tag::warning().small().rounded_full().child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(Icon::new(IconName::TriangleAlert).xsmall())
                            .child(problems.to_string()),
                    ),
                ),
            )
        });
        let mut footer = self.sidebar_footer(window, cx);
        let mut downloads = Some(downloads);
        // a row not grown yet that a Show me ring or the tour's step stands on is drawn for that span, saving nothing
        let held = [
            self.ring.map(|r| r.id),
            self.tour.as_ref().and_then(|t| t.steps.get(t.at)).map(|s| s.anchor),
        ]
        .into_iter()
        .flatten()
        .filter_map(customise::row_of_anchor)
        .collect::<Vec<_>>();
        let side = &self.prefs.sidebar;
        let shown: Vec<&'static str> = customise::all_sections(side)
            .into_iter()
            .filter(|id| side.shows(id) || (held.contains(id) && !side.hidden.iter().any(|h| h == id)))
            .collect();
        // the group labels, unless the owner's order mixes the groups (then none: see `group_labels`)
        let labels = customise::group_labels(&shown);
        let mut items: Vec<gpui_kit::AnyElement> = Vec::new();
        for (i, id) in shown.into_iter().enumerate() {
            let row = match id {
                "nav.home" => Some(
                    crate::showme::anchor(
                        "nav-home",
                        entry("nav-home", "app.go_home", "Home", Screen::Home, window, cx),
                    )
                    .into_any_element(),
                ),
                "nav.new" => {
                    let new = self.new_pictures_count(cx).filter(|n| *n > 0);
                    let row = entry("nav-new", "app.go_new", "New pictures", Screen::NewPictures, window, cx)
                        .when_some(new, |d, n| {
                            d.aria_label(format!("New pictures, {n}")).child(
                                div()
                                    .id("new-pictures-badge")
                                    .child(crate::warmth::count_tag(cx).child(n.to_string()))
                                    .test_support(),
                            )
                        });
                    Some(crate::showme::anchor("nav-new", row).into_any_element())
                }
                "nav.starred" => Some(
                    entry("nav-starred", "app.go_starred", "Starred", Screen::Starred, window, cx).into_any_element(),
                ),
                "nav.overview" => Some(
                    entry(
                        "nav-overview",
                        "library.statistics",
                        "Overview",
                        Screen::Overview,
                        window,
                        cx,
                    )
                    .into_any_element(),
                ),
                "nav.downloads" => downloads.take().map(IntoElement::into_any_element),
                "nav.sites" => Some(
                    crate::showme::anchor(
                        "nav-sites",
                        entry("nav-sites", "app.go_sites", "Sites", Screen::Sites, window, cx),
                    )
                    .into_any_element(),
                ),
                // Import under Get: the welcome and the empty Galleries name it, so a newcomer looks for it here
                "nav.import" => Some(
                    crate::showme::anchor(
                        "nav-import",
                        entry("nav-import", "galleries.import", "Import", Screen::Import, window, cx),
                    )
                    .into_any_element(),
                ),
                "nav.trash" => Some(
                    crate::showme::anchor(
                        "nav-trash",
                        entry("nav-trash", "app.go_trash", "Trash", Screen::Trash, window, cx),
                    )
                    .into_any_element(),
                ),
                "nav.duplicates" => Some(
                    crate::showme::anchor(
                        "nav-duplicates",
                        entry(
                            "nav-duplicates",
                            "app.go_duplicates",
                            "Duplicates",
                            Screen::Duplicates,
                            window,
                            cx,
                        ),
                    )
                    .into_any_element(),
                ),
                "nav.rules" => {
                    Some(entry("nav-rules", "rules.open", "Rules", Screen::Rules, window, cx).into_any_element())
                }
                #[cfg(feature = "plugins")]
                "nav.plugins" => {
                    Some(entry("nav-plugins", "app.plugins", "Plugins", Screen::Plugins, window, cx).into_any_element())
                }
                "collections" => collections_view::section(self, window, cx),
                "smart" => smart_view::section(self, window, cx),
                _ => None,
            };
            if let Some(label) = labels.as_ref().and_then(|l| l[i]) {
                items.push(chrome::sidebar_group(label, cx));
            }
            items.extend(row);
        }
        // Downloads hidden from the list: a running download still shows its count, at the foot
        if downloads.is_some() && busy > 0 {
            footer = footer.child(
                div()
                    .id("footer-downloads")
                    .role(Role::Button)
                    .aria_label(self.downloads_label(cx))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .rounded(chrome::NAV_RADIUS)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(GoDownloads), cx))
                    .child(Icon::new(IconName::Download))
                    .child(crate::warmth::count_tag(cx).child(busy.to_string()))
                    .test_support(),
            );
        }
        let rem = f32::from(window.rem_size());
        let width = customise::drawn_width(
            self.prefs.sidebar.width_rem,
            f32::from(window.viewport_size().width) / rem,
        );
        let dragging = self.sidebar_drag.is_some();
        div()
            .id("sidebar")
            // found by the tests that check where it folds away (the viewer, the cover, a lock)
            .test_support()
            // its counts tick as pictures arrive (`chrome::tabular`)
            .font_features(chrome::tabular())
            .relative()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .p_2()
            .w(rems(width))
            .h_full()
            .bg(crate::warmth::sidebar_fill(bg, crate::warmth::flat(cx)))
            .border_r_1()
            .border_color(edge)
            // the top row: Library's title and, at the edge it folds towards, the fold button, where a folded
            // sidebar's unfold button sits in the toolbar (the foot's icon row is full).
            // Its real state, so while Show me or a tour holds a folded sidebar out it reads on and a press unfolds
            // it for good; none in the viewer, whose sidebar is `B`'s and where the key does nothing
            // unified (macOS), the row is the title bar's band: the traffic lights at its start, the fold button
            // level with the toolbar's buttons, its empty space dragging the window; Library's title goes under it
            .when(chrome::UNIFIED, gpui_kit::Styled::pt_0)
            .child(
                div()
                    .flex()
                    .items_center()
                    .when(chrome::UNIFIED, |r| r.h(look::current(cx).metrics().toolbar))
                    .child(
                        chrome::drag_area(div().flex_1().h_full().flex().items_center())
                            .when(!chrome::UNIFIED && labels.is_some(), |d| {
                                d.child(chrome::sidebar_group("Library", cx))
                            }),
                    )
                    .when(!self.viewer_shown(), |row| {
                        row.child(fold_button(self.prefs.sidebar.folded, true, &self.fold_focus))
                    }),
            )
            .when(chrome::UNIFIED && labels.is_some(), |d| {
                d.child(chrome::sidebar_group("Library", cx))
            })
            .child(crate::showme::anchor(
                "nav-galleries",
                entry(
                    "nav-galleries",
                    "app.go_galleries",
                    "Galleries",
                    Screen::Galleries,
                    window,
                    cx,
                ),
            ))
            // the rows and the collections and smart folders, in the owner's order, scrolling
            // inside the room above the footer
            .child(
                div()
                    .id("sidebar-lists")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .children(items),
            )
            // the right edge drags to resize; a double click puts the width back
            .child(
                div()
                    .id("sidebar-edge")
                    .test_support()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(gpui_kit::px(-3.))
                    .w(gpui_kit::px(6.))
                    .cursor_col_resize()
                    .when(dragging, |d| d.bg(ring))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, e: &MouseDownEvent, window, cx| {
                            if e.click_count >= 2 {
                                app.sidebar_drag = None;
                                app.set_sidebar_width(customise::SIDEBAR_DEFAULT_REM, cx);
                            } else {
                                // from the width drawn, which a narrow window caps below the saved one
                                let rem = f32::from(window.rem_size());
                                let drawn = customise::drawn_width(
                                    app.prefs.sidebar.width_rem,
                                    f32::from(window.viewport_size().width) / rem,
                                );
                                app.sidebar_drag = Some((f32::from(e.position.x), drawn));
                            }
                            cx.stop_propagation();
                        }),
                    ),
            )
            .children(self.pause_row(cx))
            .children(crate::out_of_sight::section(self, cx))
            .child(footer)
            .into_any_element()
    }
}

impl MezzotintApp {
    /// More's Find this colour on Galleries: the colour picked beside its search.
    fn colour_actions(
        root: Stateful<gpui_kit::Div>,
        controls: Option<Entity<LookControls>>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        // only while they can act (Search by look on, a colour picked), as More shows them: a handler drawn
        // otherwise would list them in the palette
        if crate::looks_view::colour_picked(controls.as_ref(), cx) != Some(true) {
            return root;
        }
        let Some(c) = controls else { return root };
        root.on_action(Self::held(cx, move |_, _: &SimilarColour, _, cx| {
            c.update(cx, LookControls::search_colour);
        }))
    }

    /// `grid.filter` for the grid on screen, while its toolbar offers the Filter toggle (a picture grid: while it has
    /// something to filter or a search to change; never a Play mix).
    fn filter_action(&self, root: Stateful<gpui_kit::Div>, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        match &self.screen {
            Screen::Galleries | Screen::Collection(_) | Screen::SmartFolder(_)
                if let Some(grid) = self.galleries.clone() =>
            {
                root.on_action(Self::held(cx, move |_, _: &ToggleFilter, _, cx| {
                    grid.update(cx, GalleriesView::toggle_filter);
                }))
            }
            // not over the viewer or the survey, which are overlays on a picture grid's screen
            Screen::Gallery(_) | Screen::Starred | Screen::Search(_)
                if self.viewer.is_none() && self.survey.is_none() =>
            {
                let Some(grid) = self.pictures.clone() else { return root };
                let g = grid.read(cx);
                if !g.search_shown() {
                    return root;
                }
                root.on_action(Self::held(cx, move |_, _: &ToggleFilter, _, cx| {
                    grid.update(cx, PicturesView::toggle_filter);
                }))
            }
            _ => root,
        }
    }

    /// Open in browser and Copy address, from the right-click menu of a row showing a web address (`addresses`), while
    /// a library is open.
    fn address_actions(&self, root: Stateful<gpui_kit::Div>, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        root.when(self.library.is_some(), |r| {
            r.on_action(Self::held(cx, |app, a: &actions::OpenAddress, _, cx| {
                app.open_address(a, cx);
            }))
            .on_action(Self::held(cx, |app, a: &actions::CopyAddress, _, cx| {
                if app.copy_address(a, cx) {
                    app.show_toast(crate::addresses::COPIED.into(), false, cx);
                }
            }))
        })
    }

    /// The collections' sidebar actions (open, rename, delete, and New collection once they are read).
    fn collection_actions(&self, root: Stateful<gpui_kit::Div>, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        root.on_action(Self::held(cx, |app, a: &actions::OpenCollection, _, cx| {
            app.go(Screen::Collection(a.id.clone()), cx);
        }))
        .on_action(Self::held(cx, |app, a: &actions::RenameCollection, window, cx| {
            app.start_collection_name(Some(a.id.clone()), window, cx);
        }))
        .on_action(Self::held(cx, |app, a: &actions::DeleteCollection, _, cx| {
            app.delete_collection(&a.id, cx);
        }))
        .when(self.smart_folders.is_some(), |r| {
            r.on_action(Self::held(cx, |app, a: &actions::OpenSmartFolder, _, cx| {
                app.open_smart(&a.id, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::NewSmartFolder, window, cx| {
                app.open_smart_dialog(None, false, window, cx);
            }))
            .on_action(Self::held(cx, |app, a: &actions::RenameSmartFolder, window, cx| {
                app.open_smart_dialog(Some(a.id.clone()), true, window, cx);
            }))
            .on_action(Self::held(cx, |app, a: &actions::EditSmartFolder, window, cx| {
                app.open_smart_dialog(Some(a.id.clone()), false, window, cx);
            }))
            .on_action(Self::held(cx, |app, a: &actions::DeleteSmartFolder, _, cx| {
                app.delete_smart_folder(&a.id, cx);
            }))
        })
        .when(self.collections.is_some(), |r| {
            r.on_action(Self::held(cx, |app, _: &actions::NewCollection, window, cx| {
                app.start_collection_name(None, window, cx);
            }))
        })
    }

    /// The Plugins screen's actions (ADR 0023); none in a build without the plugin host.
    #[cfg_attr(not(feature = "plugins"), allow(unused_variables))]
    fn plugin_actions(root: Stateful<gpui_kit::Div>, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        #[cfg(feature = "plugins")]
        let root = root
            .on_action(Self::held(cx, |app, _: &actions::OpenPlugins, _, cx| {
                app.go(Screen::Plugins, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::InstallPlugin, _, cx| {
                app.install_plugin(cx);
            }))
            .on_action(Self::held(cx, |app, a: &actions::RemovePlugin, _, cx| {
                app.go(Screen::Plugins, cx);
                if let Some(view) = app.plugins_screen(cx) {
                    view.update(cx, |v, cx| v.ask_remove(&a.id, cx));
                }
            }))
            .on_action(Self::held(cx, |app, a: &actions::TogglePlugin, _, cx| {
                if let Some(view) = app.plugins_screen(cx) {
                    view.update(cx, |v, cx| v.toggle_on(&a.id, cx));
                }
            }))
            .on_action(Self::held(cx, |app, a: &actions::RevokeHost, _, cx| {
                if let Some(view) = app.plugins_screen(cx) {
                    view.update(cx, |v, cx| v.grant_host(&a.id, &a.host, false, cx));
                }
            }))
            // the directory's actions only where it may be asked (`directory::ENABLED`, or a test's list): while it is
            // off its tab isn't drawn and the palette doesn't offer them
            .when(crate::directory_view::open(), |r| {
                r.on_action(Self::held(cx, |app, _: &actions::OpenDirectory, _, cx| {
                    app.open_directory(cx);
                }))
                .on_action(Self::held(cx, |app, _: &actions::DirectoryRefresh, _, cx| {
                    if let Some(view) = app.open_directory(cx) {
                        if !app.prefs.directory.on {
                            app.prefs.directory.on = true;
                            app.save_prefs(cx);
                        }
                        let dl = app.downloads.clone();
                        view.update(cx, |v, cx| v.refresh_directory(dl, cx));
                    }
                }))
                .on_action(Self::held(cx, |app, a: &actions::InstallFromDirectory, _, cx| {
                    if let Some(view) = app.plugins_screen(cx) {
                        let dl = app.downloads.clone();
                        view.update(cx, |v, cx| v.install_from_directory(&a.id, dl, cx));
                    }
                }))
            })
            .on_action(Self::held(cx, |app, _: &actions::CancelPlugin, _, cx| {
                app.cancel_plugin(cx);
            }))
            .on_action(Self::held(
                cx,
                |app, a: &crate::plugin_menus::RunPluginAction, _, cx| {
                    app.run_plugin_action(a.plugin.clone(), a.action.clone(), cx);
                },
            ))
            .on_action(Self::held(cx, |app, _: &actions::ImportFrom, _, cx| {
                app.choosing = Some(crate::plugin_menus::Choosing::Import);
                cx.notify();
            }))
            .on_action(Self::held(cx, |app, _: &actions::ExportTo, _, cx| {
                app.choosing = Some(crate::plugin_menus::Choosing::Export);
                cx.notify();
            }));
        root
    }

    /// The registry actions this view handles for what is on screen. GPUI's dispatch tree is then what says which
    /// are available: Help and the cheat-sheet always (static text), the library's only while one is open, a screen's
    /// only on that screen. Under the cover the root draws none of them (`render` returns before this).
    #[allow(clippy::too_many_lines)] // one listener per line, the registry's order
    fn on_actions(&self, root: Stateful<gpui_kit::Div>, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        let root = root
            .track_focus(&self.focus)
            .key_context(actions::ROOT)
            // the guide is on the site, opened in the browser (ADR 0036)
            .on_action(Self::held(cx, |app, _: &Help, _, cx| {
                crate::site::open(app, "index", cx);
            }))
            .on_action(Self::held(cx, |app, a: &OpenHelp, _, cx| {
                crate::site::open(app, &a.page, cx);
            }))
            .on_action(Self::held(cx, |app, _: &ShowKeys, _, cx| {
                app.cheat_sheet = !app.cheat_sheet;
                app.tours_card = false;
                cx.notify();
            }))
            .on_action(cx.listener(|app, _: &PaletteAction, window, cx| app.toggle_palette(window, cx)))
            // the start screen's recent rows: Up and Down move through them, Enter opens one
            .when(matches!(self.screen, Screen::Start(_)), |root| {
                root.capture_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, window, cx| {
                    let down = match e.keystroke.key.as_str() {
                        "down" => true,
                        "up" => false,
                        _ => return,
                    };
                    if matches!(app.screen, Screen::Start(_))
                        && !e.keystroke.modifiers.modified()
                        && !app.dialog_open()
                        && !app.sheet_shown()
                        && app.palette.is_none()
                    {
                        crate::start_screen::step(&app.start_rows, down, window, cx);
                        cx.stop_propagation();
                    }
                }))
            })
            .when(self.sheet_shown() || self.tour.is_some(), |root| {
                root.on_action(cx.listener(|app, _: &Back, _, cx| {
                    // a dialog over the sheet takes its own Esc (its key handler, after the action passes)
                    if app.tour.is_none() && !app.sheet_shown() && app.dialog_open() {
                        cx.propagate();
                    } else {
                        app.back(cx);
                    }
                }))
            });
        // Switch library… with no library open too (Key needed, a problem, a first start), but never while locked
        // (another folder would end the lock's hold on where a key may come from), converting or starting over
        let root = root.when(self.may_switch(), |r| {
            r.on_action(Self::held(cx, |app, _: &actions::SwitchLibrary, _, cx| {
                app.switch_library(cx);
            }))
        });
        if self.library.is_none() {
            return root;
        }
        let root = root
            // guided tours (ADR 0028): Take a tour… lists them on a card; a tour starts only with a library open
            .on_action(Self::held(cx, |app, _: &actions::Tours, _, cx| {
                app.tours_card = true;
                app.cheat_sheet = false;
                cx.notify();
            }))
            .on_action(Self::held(cx, |app, a: &actions::StartTour, window, cx| {
                app.start_tour(&a.id, window, cx);
            }))
            // the ☰ menu: none on macOS, whose menu bar holds the same commands
            .when(crate::app_menu::shown(cx), |root| {
                root.on_action(cx.listener(|app, _: &actions::AppMenu, window, cx| {
                    app.toggle_app_menu(false, window, cx);
                }))
            })
            // the viewer keeps its own `B` (`viewer.sidebar`): there this is greyed out, and its key does nothing
            .when(!self.viewer_shown(), |root| {
                root.on_action(Self::held(cx, |app, _: &actions::FoldSidebar, _, cx| {
                    app.toggle_sidebar(cx);
                }))
            })
            .on_action(Self::held(cx, |app, _: &actions::OpenAbout, _, cx| {
                app.open_settings(settings::Category::About, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::ShowTips, _, cx| {
                app.show_tips_again(cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::CopyDetails, _, cx| {
                app.copy_details(cx);
            }))
            .when(crate::about::checks_open(), |root| {
                root.on_action(Self::held(cx, |app, _: &actions::CheckUpdates, _, cx| {
                    app.check_updates(cx);
                }))
            })
            .when(crate::about::newer(&self.prefs.updates).is_some(), |root| {
                root.on_action(Self::held(cx, |app, _: &actions::ReleaseNotes, _, cx| {
                    app.release_notes(cx);
                }))
            })
            // Go back and Go forward (M46 decision 6): the keys in the root's context, so a text field keeps its own
            .on_action(Self::held(cx, |app, _: &actions::GoBack, window, cx| {
                app.step_trail(true, window, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::GoForward, window, cx| {
                app.step_trail(false, window, cx);
            }))
            // the mouse's side buttons do the same outside the viewer (whose stage keeps them for its pictures)
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|app, _: &MouseDownEvent, window, cx| {
                    if !app.viewer_shown() {
                        window.dispatch_action(Box::new(actions::GoBack), cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|app, _: &MouseDownEvent, window, cx| {
                    if !app.viewer_shown() {
                        window.dispatch_action(Box::new(actions::GoForward), cx);
                    }
                }),
            )
            .on_action(Self::held(cx, |app, _: &GoGalleries, _, cx| {
                app.go(Screen::Galleries, cx);
            }))
            .on_action(Self::held(cx, |app, _: &GoStarred, _, cx| app.go(Screen::Starred, cx)))
            .on_action(Self::held(cx, |app, _: &actions::GoHome, _, cx| {
                app.go(Screen::Home, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::GoNew, _, cx| {
                app.go(Screen::NewPictures, cx);
            }))
            .on_action(Self::held(cx, |app, _: &GoDownloads, _, cx| {
                app.go(Screen::Downloads, cx);
            }))
            .on_action(Self::held(cx, |app, _: &GoTrash, _, cx| app.go(Screen::Trash, cx)))
            .on_action(Self::held(cx, |app, _: &actions::GoSites, _, cx| {
                app.go(Screen::Sites, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::GoHistory, _, cx| {
                app.go(Screen::History, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::GoLog, _, cx| app.show_log(None, cx)))
            .on_action(Self::held(cx, |app, _: &actions::OpenFind, window, cx| {
                app.show_find(window, cx);
            }))
            // only on the Trash screen, and Empty the Trash only while it lists something, so the palette offers it
            // only there
            .when(self.screen == Screen::Trash && self.library.is_some(), |r| {
                r.on_action(Self::held(cx, |app, a: &actions::DeleteNow, window, cx| {
                    app.ask_delete_now(a.pick.clone(), window, cx);
                }))
            })
            .when(self.trash_listed(cx).is_some(), |r| {
                r.on_action(Self::held(cx, |app, _: &actions::EmptyTrash, window, cx| {
                    let pick = app.trash_listed(cx).map(mezzotint_core::trash::TrashList::pick_all);
                    if let Some(pick) = pick {
                        app.ask_delete_now(pick, window, cx);
                    }
                }))
            })
            .on_action(Self::held(cx, |app, _: &actions::GoDuplicates, _, cx| {
                app.go(Screen::Duplicates, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::ShowStatistics, _, cx| {
                app.go(Screen::Overview, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::OpenRules, _, cx| {
                app.go(Screen::Rules, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::NewRule, window, cx| {
                app.new_rule(window, cx);
            }))
            .on_action(Self::held(cx, |app, a: &actions::RunRuleNow, _, cx| {
                app.run_rule_now(&a.id, cx);
            }))
            .on_action(Self::held(cx, |app, a: &actions::ToggleRule, _, cx| {
                app.toggle_rule(&a.id, cx);
            }))
            .on_action(Self::held(cx, |app, a: &actions::DeleteRule, _, cx| {
                app.delete_rule(&a.id, cx);
            }))
            .on_action(Self::held(cx, |app, _: &ImportFolder, _, cx| {
                app.go(Screen::Import, cx);
            }))
            // Paste on a grid (its key is the grids' context, so a text field's own Paste comes first); not over the
            // viewer, whose screen is a grid's
            .when(
                self.library.is_some()
                    && self.viewer.is_none()
                    && self.survey.is_none()
                    && matches!(
                        self.screen,
                        Screen::Galleries
                            | Screen::Collection(_)
                            | Screen::SmartFolder(_)
                            | Screen::Gallery(_)
                            | Screen::Starred
                            | Screen::Search(_)
                            | Screen::Looks(_)
                    ),
                |r| {
                    r.on_action(Self::held(cx, |app, _: &actions::PasteIn, window, cx| {
                        app.paste_in(window, cx);
                    }))
                },
            )
            .on_action(Self::held(cx, |app, _: &OpenSettings, _, cx| {
                app.go(Screen::Settings, cx);
            }))
            .on_action(Self::held(cx, |app, _: &ToggleBlur, _, cx| app.toggle_blur(cx)))
            .on_action(Self::held(cx, |app, _: &ZoomIn, _, cx| {
                app.set_zoom(app.prefs.appearance.zoom.zoomed_in(), cx);
            }))
            .on_action(Self::held(cx, |app, _: &ZoomOut, _, cx| {
                app.set_zoom(app.prefs.appearance.zoom.zoomed_out(), cx);
            }))
            .on_action(Self::held(cx, |app, _: &ZoomReset, _, cx| {
                app.set_zoom(look::Zoom::default(), cx);
            }))
            // macOS only (`sharing::AVAILABLE`): elsewhere nothing could keep the window out, so nothing offers it
            .when(crate::sharing::AVAILABLE, |r| {
                r.on_action(Self::held(cx, |app, _: &actions::ToggleHideSharing, _, cx| {
                    app.set_hide_sharing(!app.prefs.privacy.hide_from_sharing, cx);
                }))
            })
            // only with a library open, so the palette doesn't offer it on Key needed
            .when(self.library.is_some(), |r| {
                r.on_action(Self::held(cx, |app, _: &actions::PauseEverything, _, cx| {
                    app.set_pause_everything(!app.prefs.downloads.pause_all, cx);
                }))
            })
            .on_action(Self::held(cx, |app, _: &actions::ClearSeen, window, cx| {
                app.ask_clear_seen(window, cx);
            }))
            // only for an encrypted library, so the menus grey it out and the palette leaves it out for a plain one
            .when(self.encrypted(), |r| {
                r.on_action(Self::held(cx, |app, _: &actions::LockNow, _, cx| app.lock(cx)))
            })
            .on_action(Self::held(cx, |app, _: &actions::StartOver, window, cx| {
                app.open_start_over(window, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::OpenRebuild, window, cx| {
                app.open_rebuild(window, cx);
            }))
            // only with galleries to pick from, so the menu bar and the palette grey them out otherwise
            .when(self.has_galleries(cx), |r| {
                r.on_action(Self::held(cx, |app, _: &actions::Surprise, _, cx| {
                    app.surprise(cx);
                }))
            })
            .on_action(Self::held(cx, |app, _: &actions::RevealHidden, window, cx| {
                app.reveal_hidden(window, cx);
            }))
            .on_action(Self::held(cx, |app, _: &actions::ToggleSafeMode, _, cx| {
                app.toggle_safe_mode(cx);
            }))
            .when(self.library.as_ref().is_some_and(|l| l.shown().reveal), |r| {
                // never held: it only narrows what shows, and closes the dialogs opened under the reveal
                r.on_action(cx.listener(|app, _: &actions::HideAgain, _, cx| {
                    app.set_reveal(false, cx);
                }))
            })
            // a settled pair's toast and a Settings page's reset are an undo too, with nothing on the stack
            .when(
                self.undo.can_undo()
                    || self
                        .toast
                        .as_ref()
                        .is_some_and(|t| t.settled.is_some() || t.folder_undo || t.reset.is_some()),
                |r| r.on_action(Self::held(cx, |app, _: &actions::Undo, _, cx| app.undo_last(cx))),
            )
            .when(self.undo.can_redo(), |r| {
                r.on_action(Self::held(cx, |app, _: &Redo, _, cx| app.redo_last(cx)))
            });
        let root = self.collection_actions(root, cx);
        let root = self.address_actions(root, cx);
        // the screen's own actions wait while the cheat-sheet is over it
        if self.sheet_shown() {
            return root;
        }
        let root = self.site_actions(root, cx);
        let root = self.filter_action(root, cx);
        match &self.screen {
            Screen::Galleries | Screen::Collection(_) | Screen::SmartFolder(_) if let Some(grid) = &self.galleries => {
                let any = !grid.read(cx).list.is_empty();
                let grid = grid.clone();
                let root = root.on_action(Self::held(cx, {
                    let grid = grid.clone();
                    move |_, _: &FocusSearch, window, cx| grid.update(cx, |g, cx| g.focus_search(window, cx))
                }));
                let root = Self::colour_actions(root, grid.read(cx).look_controls.clone(), cx);
                let root = root.when(grid.read(cx).can_show_pictures(), |r| {
                    let grid = grid.clone();
                    r.on_action(Self::held(cx, move |_, _: &ShowPictures, _, cx| {
                        grid.update(cx, GalleriesView::show_pictures);
                    }))
                });
                // with no galleries there is nothing to play or pick
                if !any {
                    return root;
                }
                let picks = grid.clone();
                root.on_action(Self::held(cx, move |_, _: &PlayAll, _, cx| {
                    grid.update(cx, GalleriesView::play_all);
                }))
                .on_action(Self::held(cx, move |_, _: &StartSelect, window, cx| {
                    picks.update(cx, |g, cx| g.start_selecting(window, cx));
                }))
            }
            // not over the viewer or the survey: the grid's picks and filters wait under them
            Screen::Gallery(_) | Screen::Starred | Screen::NewPictures | Screen::Play(_) | Screen::Search(_)
                if self.viewer.is_none()
                    && self.survey.is_none()
                    && let Some(grid) = &self.pictures =>
            {
                // picking (and Starred only) when there are pictures to filter
                if grid.read(cx).items.is_empty() {
                    return root;
                }
                let picks = grid.clone();
                let root = root.on_action(Self::held(cx, move |_, _: &SelectPictures, window, cx| {
                    picks.update(cx, |g, cx| g.start_selecting(window, cx));
                }));
                if !matches!(self.screen, Screen::Gallery(_)) {
                    return root;
                }
                let grid = grid.clone();
                root.on_action(Self::held(cx, move |_, _: &StarredOnly, _, cx| {
                    grid.update(cx, |g, cx| g.set_starred_only(!g.starred_only(), cx));
                }))
            }
            Screen::Downloads if let Some(view) = &self.downloads_view => {
                let input = view.read(cx).input.clone();
                root.on_action(Self::held(cx, move |_, _: &FocusAddresses, window, cx| {
                    input.update(cx, |s, cx| s.focus(window, cx));
                }))
            }
            _ => root,
        }
    }

    /// New definition and Import…, wherever the engine runs, except over the editor itself; Open a list of addresses…,
    /// Watch, Clear finished and (with something to try again) Retry all on Downloads.
    fn site_actions(&self, root: Stateful<gpui_kit::Div>, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        root.when(
            self.downloads.is_some() && !matches!(self.screen, Screen::SiteEditor(_)),
            |r| {
                r.on_action(Self::held(cx, |app, _: &actions::NewSite, _, cx| {
                    app.open_site_editor(crate::site_editor::TEMPLATE.into(), None, cx);
                }))
                .on_action(Self::held(cx, |app, _: &actions::ImportSite, _, cx| {
                    app.import_site(cx);
                }))
            },
        )
        .when_some(
            self.downloads_view.clone().filter(|_| self.screen == Screen::Downloads),
            |r, view| {
                let (watch, clear, forget) = (view.clone(), view.clone(), view.clone());
                let can_retry = view.read(cx).can_retry();
                r.on_action(Self::held(cx, move |_, _: &actions::OpenAddressList, _, cx| {
                    view.update(cx, DownloadsView::open_list);
                }))
                .on_action(Self::held(cx, |app, _: &actions::SignInHelp, window, cx| {
                    app.open_sign_in_help(window, cx);
                }))
                .on_action(Self::held(cx, |app, _: &actions::ReportSite, window, cx| {
                    app.open_report(None, window, cx);
                }))
                .on_action(Self::held(cx, move |_, a: &actions::WatchGallery, _, cx| {
                    let url = a.url.clone();
                    watch.update(cx, |v, cx| v.watch(url, cx));
                }))
                .on_action(Self::held(cx, move |_, a: &actions::ForgetFolder, _, cx| {
                    let url = a.url.clone();
                    forget.update(cx, |v, cx| v.forget_read_before(url, cx));
                }))
                .on_action(Self::held(cx, move |_, _: &actions::ClearFinished, _, cx| {
                    clear.update(cx, DownloadsView::clear_finished);
                }))
                // only with something to try again: the palette leaves it out otherwise, as Needs attention does
                .when(can_retry, |r| {
                    r.on_action(Self::held(cx, |app, _: &actions::RetryAll, _, cx| app.retry_all(cx)))
                })
            },
        )
    }

    /// Whether the sidebar shows Pause everything: while downloads are paused (a held state stays in sight), while a
    /// download waits, runs or is stopped, a Find read runs or a site is watched, and while Show me rings it.
    #[must_use]
    pub fn pause_relevant(&self, cx: &App) -> bool {
        if self.library.is_none() {
            return false;
        }
        let ringed = self.ring.as_ref().is_some_and(|r| r.id == "pause-everything");
        let busy = self.downloads_view.as_ref().is_some_and(|v| {
            let v = v.read(cx);
            v.finding
                || v.rows
                    .iter()
                    .any(|r| matches!(r.status, JobStatus::Running | JobStatus::Queued | JobStatus::Stopped))
                || !v.watching.read(cx).subs.is_empty()
        });
        self.prefs.downloads.pause_all || ringed || busy
    }

    /// The sidebar's Pause everything switch, above its foot, only while it matters (`pause_relevant`); while paused,
    /// "Everything paused" with **Resume** instead, so a held state is never missed. On Downloads, whose banner says
    /// so with its own Resume, the switch stays, on: one Resume per screen (review 2026-12-11 R2).
    fn pause_row(&self, cx: &App) -> Option<gpui_kit::AnyElement> {
        if !self.pause_relevant(cx) {
            return None;
        }
        let paused = self.prefs.downloads.pause_all;
        let banner = paused && self.screen == Screen::Downloads && self.downloads_view.is_some();
        let body = if paused && !banner {
            div()
                .id("downloads-paused")
                .test_support()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(chrome::NAV_RADIUS)
                .bg(cx.theme().sidebar_accent)
                .child(Icon::new(IconName::Pause).small())
                // the label wraps before Resume runs past a narrow sidebar's edge
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(rems(0.8125))
                        .child(chrome::text(PAUSED_LABEL)),
                )
                .child(
                    Button::new("pause-everything")
                        .label("Resume")
                        .xsmall()
                        .ghost()
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(actions::PauseEverything), cx)),
                )
                .into_any_element()
        } else {
            div()
                .px_2()
                .py_1()
                .child(
                    Switch::new("pause-everything")
                        .checked(paused)
                        .label(PAUSE_LABEL)
                        .small()
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(actions::PauseEverything), cx)),
                )
                .into_any_element()
        };
        Some(crate::showme::anchor("pause-everything", body).into_any_element())
    }

    /// The sidebar's foot: **Find anything** on its own row over a row of icon buttons spread across the width: the ☰
    /// menu (not on macOS), Privacy (its popover above it), Hide now, Help and Settings, each `Metrics::nav_row`
    /// square, so the row fits the narrowest sidebar at Larger text. Safe mode's and a reveal's rows sit above it
    /// (`out_of_sight::section`).
    fn sidebar_footer(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let open = self.privacy_open;
        let hint = palette_hint(window, cx);
        let side = look::current(cx).metrics().nav_row;
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .when(crate::app_menu::shown(cx) && !self.title_bar, |row| {
                row.child(self.app_menu_button(cx))
            })
            .child(crate::showme::anchor(
                "privacy",
                chrome::foot_icon(
                    chrome::button("privacy", crate::qa::Kind::Menu)
                        .ghost()
                        .selected(open)
                        .tooltip("Privacy")
                        .accessibility_label("Privacy")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.privacy_open = !app.privacy_open;
                            cx.notify();
                        })),
                    IconName::ShieldCheck,
                    side,
                ),
            ))
            .child(
                // Hide now stays out here as well as in the popover: a panic button must never wait on a second
                // click. It fires on the press, not the release a click waits for, and in the capture phase,
                // because an open menu elsewhere dismisses itself on a press outside and swallows it
                div()
                    .capture_any_mouse_down(|e, window, cx| {
                        if e.button == MouseButton::Left {
                            window.dispatch_action(Box::new(QuickHide), cx);
                        }
                    })
                    .child(crate::showme::anchor(
                        "hide-now",
                        chrome::foot_action("hide-now", "app.quick_hide", side)
                            // the pointer hid above already; this is Enter or Space with the button focused
                            .on_click(|e, window, cx| {
                                if e.is_keyboard() {
                                    window.dispatch_action(Box::new(QuickHide), cx);
                                }
                            }),
                    )),
            )
            .child(crate::showme::anchor(
                "nav-help",
                chrome::foot_action("nav-help", "app.help", side)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Help), cx)),
            ))
            .child(
                chrome::foot_action("nav-settings", "app.settings", side)
                    .selected(self.screen == Screen::Settings)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
            );
        let top = showme::anchor("palette-hint", hint);
        div()
            .relative()
            .flex()
            .flex_col()
            .gap_1()
            .child(top)
            .child(row)
            // deferred over everything: wider than the sidebar, so drawn in place it went under the main area beside
            // it (the sidebar's edge ran through its switches); Show me's ring and a tour are drawn over it
            .when(open, |d| {
                d.child(deferred(self.privacy_popover(window, cx)).with_priority(POPUP_LAYER))
            })
    }

    /// The registry rows the Privacy popover lists now, in order: blur, quick-hide, screen sharing (macOS), Safe
    /// mode, and Reveal hidden galleries or Hide again, whichever applies. There is no lock action to list: the
    /// panic key and auto-lock lock.
    #[must_use]
    pub fn privacy_rows(&self) -> Vec<&'static str> {
        let revealed = self.library.as_ref().is_some_and(|l| l.shown().reveal);
        let mut rows = vec!["app.toggle_blur", "app.quick_hide"];
        if crate::sharing::AVAILABLE {
            rows.push("app.hide_from_sharing");
        }
        if self.library.is_some() {
            rows.push("library.safe_mode");
            rows.push(if revealed {
                "library.hide_again"
            } else {
                "library.reveal_hidden"
            });
        }
        rows
    }

    /// The Privacy popover over the foot: each row a registry action with its label and bound keys; the switches
    /// show their state and leave it open, the rest close it as they run.
    fn privacy_popover(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = cx.theme().clone();
        let switch_on = |id: &str| match id {
            "app.toggle_blur" => Some(self.prefs.blur),
            "app.hide_from_sharing" => Some(self.prefs.privacy.hide_from_sharing),
            "library.safe_mode" => Some(self.prefs.safe_mode),
            _ => None,
        };
        let rows = self.privacy_rows().into_iter().filter_map(|id| {
            let def = actions::find(id)?;
            let row_id = SharedString::from(format!("privacy-{id}"));
            let row = div()
                .id(row_id.clone())
                .test_support()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(chrome::NAV_RADIUS)
                .hover(|s| s.bg(theme.sidebar_accent))
                .children(def.icon.map(|i| Icon::from(i).small()))
                // a long label ("Hide from screen sharing") gives way before the switch beside it does
                .child(div().flex_1().min_w_0().truncate().child(chrome::text(def.label)))
                .children(
                    actions::keystrokes_now(def, window)
                        .into_iter()
                        .take(1)
                        .map(gpui_kit::component::kbd::Kbd::new),
                );
            Some(match switch_on(id) {
                Some(on) => {
                    // Safe mode and blur keep the ids their switches had in the foot (Safe mode's is its Show me target)
                    let switch_id = match id {
                        "library.safe_mode" => SharedString::from("safe-mode"),
                        "app.toggle_blur" => SharedString::from("blur-toggle-quick"),
                        _ => SharedString::from(format!("{row_id}-switch")),
                    };
                    let switch = Switch::new(switch_id)
                        .checked(on)
                        .small()
                        .accessibility_label(def.label)
                        .on_click(move |_, window, cx| window.dispatch_action((def.make)(), cx));
                    if id == "library.safe_mode" {
                        row.child(crate::showme::anchor("safe-mode", switch)).into_any_element()
                    } else {
                        row.child(switch).into_any_element()
                    }
                }
                None if id == "app.quick_hide" => {
                    // a panic button, as the foot's was: it fires on the press, in the capture phase, so an open
                    // menu elsewhere can't swallow it and it never takes a second click
                    row.role(Role::Button)
                        .aria_label(def.label)
                        .cursor_pointer()
                        .capture_any_mouse_down(cx.listener(|app, e: &MouseDownEvent, window, cx| {
                            if e.button == MouseButton::Left {
                                app.privacy_open = false;
                                window.dispatch_action(Box::new(QuickHide), cx);
                            }
                        }))
                        .into_any_element()
                }
                None => row
                    .role(Role::Button)
                    .aria_label(def.label)
                    .cursor_pointer()
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.privacy_open = false;
                        window.dispatch_action((def.make)(), cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            })
        });
        div()
            .id("privacy-popover")
            .test_support()
            .absolute()
            .left_0()
            // as wide as the sidebar, and never so narrow that a label and its switch can't share a row
            .min_w(rems(16.))
            .right_0()
            .bottom(rems(2.5))
            .occlude()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_lg()
            .children(rows)
            .into_any_element()
    }

    /// What the tray shows now: counts and flags only. The counts are the Downloads badge's, from the same snapshot.
    #[must_use]
    pub fn tray_state(&self, cx: &App) -> TrayState {
        // the Downloads badge's rows while the window shows them, else the engine's own (the window closed)
        let statuses: Vec<JobStatus> = match (&self.downloads_view, &self.downloads) {
            (Some(v), _) => v.read(cx).rows.iter().map(|r| r.status).collect(),
            (None, Some(dl)) => dl.snapshot().iter().map(|j| j.status).collect(),
            (None, None) => Vec::new(),
        };
        let count = |status: JobStatus| statuses.iter().filter(|s| **s == status).count();
        TrayState {
            library_open: self.library.is_some(),
            encrypted: self.encrypted(),
            locked: self.locked,
            covered: self.hidden,
            window_open: self.window.is_some(),
            running: count(JobStatus::Running),
            waiting: count(JobStatus::Queued),
            paused_all: self.library.is_some() && self.prefs.downloads.pause_all,
            plain_icon: self.desktop.plain_tray_icon,
        }
    }

    /// The tray is up: kept, and shown the app's state now and then by the once-a-second tick (an unchanged menu
    /// sends nothing).
    pub fn set_tray(&mut self, tray: Tray, cx: &mut Context<Self>) {
        tray.update(&self.tray_state(cx));
        self.tray = Some(tray);
    }

    fn refresh_tray(&self, cx: &App) {
        if let Some(tray) = &self.tray {
            tray.update(&self.tray_state(cx));
        }
        crate::dock::show(self.dock_fraction(cx));
    }

    /// The Dock's percentage: from the Downloads rows while the window shows them, else the engine's own.
    fn dock_fraction(&self, cx: &App) -> Option<f32> {
        let jobs = match (&self.downloads_view, &self.downloads) {
            (Some(v), _) => v.read(cx).rows.clone(),
            (None, Some(dl)) => dl.snapshot(),
            (None, None) => Vec::new(),
        };
        crate::dock::fraction(
            &jobs,
            self.library.is_some() && self.prefs.downloads.pause_all,
            self.locked,
            self.hidden,
        )
    }

    /// Whether a panel shows the tray now.
    #[must_use]
    pub fn tray_shown(&self) -> bool {
        self.tray.as_ref().is_some_and(Tray::shown)
    }

    /// A click in the tray. Open brings the window to the front, opening it if it was closed (a cover that is up
    /// stays up); Quick-hide only ever raises the cover, and only over an open window; Quit is the app's Quit.
    pub fn tray_command(&mut self, command: tray::Command, cx: &mut Context<Self>) {
        match command {
            tray::Command::Open => {
                let app = cx.entity();
                cx.defer(move |cx| {
                    if let Some(opening) = show_window(&app, cx) {
                        opening.detach();
                    }
                });
            }
            tray::Command::PauseAll(on) => self.set_pause_everything(on, cx),
            tray::Command::QuickHide => {
                if !self.hidden && self.window.is_some() {
                    self.toggle_hidden(cx);
                }
            }
            tray::Command::Lock => self.lock(cx),
            // outside this update, so it reaches the window's handlers when there is one and the app's when not
            tray::Command::Quit => cx.defer(|cx| cx.dispatch_action(&Quit)),
        }
    }

    /// Settings › Desktop: saved to `desktop.json` (off the UI thread) and shown in the tray at once.
    pub fn set_desktop(&mut self, desktop: crate::background::DesktopPrefs, cx: &mut Context<Self>) {
        if desktop == self.desktop {
            return;
        }
        self.desktop = desktop;
        self.desktop_dirty = true;
        self.refresh_tray(cx);
        self.flush_desktop(cx);
        cx.notify();
    }

    /// Settings › Desktop › Start at login: our autostart entry (Linux) or launch agent (macOS) written or removed,
    /// off the UI thread; a refusal (a file there that isn't ours) puts the switch back to what is on disk and says
    /// why.
    pub fn set_start_at_login(&mut self, on: bool, cx: &mut Context<Self>) {
        if on == self.start_at_login {
            return;
        }
        self.start_at_login = on;
        self.login_pending = Some(on);
        self.flush_desktop(cx);
        cx.notify();
    }

    /// A Settings › Desktop write is under way.
    #[must_use]
    pub fn desktop_writing(&self) -> bool {
        self.desktop_saving
    }

    /// Writes what the Desktop switches want, one write at a time and newest last (two clicks can't finish out of
    /// order, and the files' shared temporary name is never written by two at once).
    fn flush_desktop(&mut self, cx: &mut Context<Self>) {
        if self.desktop_saving || (!self.desktop_dirty && self.login_pending.is_none()) {
            return;
        }
        self.desktop_saving = true;
        let desktop = self.desktop;
        let dirty = std::mem::take(&mut self.desktop_dirty);
        let login = self.login_pending.take();
        let env = self.env.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let env2 = env.clone();
            let (saved, done) = cx
                .background_spawn(async move {
                    let saved = !dirty || crate::background::save(&|k: &str| env(k), desktop).is_ok();
                    let done = login.map(|on| {
                        let exe = std::env::current_exe()?;
                        crate::background::set_start_at_login(&|k: &str| env2(k), &exe, on)
                    });
                    (saved, done)
                })
                .await;
            let env = this.update(cx, |app, _| app.env.clone());
            let _ = this.update(cx, |app, cx| {
                app.desktop_saving = false;
                if !saved {
                    eprintln!("mezzotint: the desktop settings weren't saved");
                }
                if let Some(Err(e)) = done {
                    // the switch shows what is on disk
                    app.start_at_login = env.is_ok_and(|env| crate::background::starts_at_login(&|k: &str| env(k)));
                    app.show_toast(format!("Start at login didn't change: {e}"), false, cx);
                }
                app.flush_desktop(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// **Retry all** (`downloads.retry_all`): the engine's Retry for every download with something to try again,
    /// off the UI thread, then a toast saying how many went and how many wait on their site's check. Never under the
    /// cover or while locked.
    pub fn retry_all(&mut self, cx: &mut Context<Self>) {
        if self.hidden || self.locked {
            return;
        }
        let (Some(dl), Some(view)) = (self.downloads.clone(), self.downloads_view.clone()) else {
            return;
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { dl.retry_all() }).await;
            let _ = this.update(cx, |app, cx| {
                view.update(cx, |v, cx| {
                    v.refresh(cx);
                    v.recount(true, cx);
                });
                app.show_toast(crate::downloads::retried_words(got), false, cx);
            });
        })
        .detach();
    }

    /// How many downloads and watched addresses need the owner (Needs attention's), for the sidebar's badge: none
    /// under the cover or while locked.
    #[must_use]
    pub fn downloads_problems(&self, cx: &App) -> usize {
        if self.hidden || self.locked {
            return 0;
        }
        self.downloads_view.as_ref().map_or(0, |v| v.read(cx).problems.count)
    }

    /// How many downloads are running or queued in the last snapshot.
    fn downloads_busy(&self, cx: &App) -> usize {
        self.downloads_view.as_ref().map_or(0, |v| {
            v.read(cx)
                .rows
                .iter()
                .filter(|r| matches!(r.status, JobStatus::Running | JobStatus::Queued))
                .count()
        })
    }

    /// "Downloads", with how many are running or queued in the last snapshot: the row's accessible name.
    #[must_use]
    pub fn downloads_label(&self, cx: &App) -> SharedString {
        let label = match self.downloads_busy(cx) {
            0 => "Downloads".to_string(),
            busy => format!("Downloads · {busy}"),
        };
        match self.downloads_problems(cx) {
            0 => label.into(),
            n => format!("{label}, {n} need attention").into(),
        }
    }
}

/// env and `.env` first (off the UI thread), the keychain only when they give nothing and the library is encrypted.
/// The key field: masked, named for screen readers by its placeholder.
fn key_field(label: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(label))
}

async fn resolve_key(env: &Env, data_dir: &Path, cx: &mut AsyncApp) -> Option<Key> {
    // the app folder is the data folder's parent (DATA_DIR defaults to `<app>/.data`), as in the CLI
    let app_dir = data_dir.parent().map(Path::to_path_buf);
    let look = |chain: Option<Zeroizing<String>>| {
        let (env, app_dir) = (env.clone(), app_dir.clone());
        async move { startup::key(&|k: &str| env(k), app_dir.as_deref(), chain) }
    };
    let first = cx.background_spawn(look(None)).await;
    let dir = data_dir.to_path_buf();
    let opens = |k: &Key| startup::may_save_in_keychain(&dir, k);
    if first.as_ref().is_some_and(opens) {
        return first;
    }
    let d = dir.clone();
    if !cx.background_spawn(async move { startup::wants_keychain(&d) }).await {
        return first;
    }
    // a key in the shell that no longer opens the library (the owner changed the key, and the shell can't be
    // rewritten) doesn't hide the keychain's, which does; a shell key that opens it always wins
    let Some(chain) = read_keychain(data_dir, cx).await else {
        return first;
    };
    let from_chain = Key::parse(&chain).ok().filter(opens);
    from_chain.or(first)
}

/// What an edit's toast says went wrong: the drive, else the error itself (names only, never a source address).
/// Whether a toast after `e` offers Undo: a set-aside and the organising edits (not a star, which shows on its tile).
fn offers_undo(e: &Edit) -> bool {
    matches!(
        e,
        Edit::SetAside(_)
            | Edit::Ratings(_)
            | Edit::ColourLabels(_)
            | Edit::TrashGalleries(_)
            | Edit::Tags(_)
            | Edit::PictureTags(_)
            | Edit::Note(..)
            | Edit::Cover(..)
            | Edit::Order(..)
            | Edit::Title(..)
            | Edit::Merge { .. }
            | Edit::Split { .. }
            | Edit::Collections(_)
            | Edit::TagGroups(_)
            | Edit::SmartFolders(_)
            | Edit::Rules(_)
            | Edit::Hide(_)
            | Edit::Safe(_)
    )
}

fn edit_problem(e: &LibraryError) -> String {
    match e {
        LibraryError::NotFound(_) | LibraryError::Unplugged(_) => screens::problem_text(e),
        e => e.to_string(),
    }
}

/// Notes any pointer move, click or scroll in the window as input for the idle lock, seen before anything handles it.
fn input_watch(app: WeakEntity<MezzotintApp>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            let seen = move |app: &WeakEntity<MezzotintApp>, phase: DispatchPhase, cx: &mut App| {
                if phase == DispatchPhase::Capture {
                    let _ = app.update(cx, |a, cx| a.last_input = cx.background_executor().now());
                }
            };
            let a = app.clone();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| seen(&a, phase, cx));
            let a = app.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| seen(&a, phase, cx));
            let a = app.clone();
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| seen(&a, phase, cx));
        },
    )
    .absolute()
    .size_0()
}

impl MezzotintApp {
    fn drop_retired(&mut self, window: &mut Window) {
        for image in self.retired.drain(..) {
            // the atlas only forgets the image; there is nothing to recover from
            let _ = window.drop_image(image);
        }
    }

    /// With the cover down: what had the keyboard before it has it again, and the root takes it when nothing has
    /// it or the screen just changed.
    fn take_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.restore_focus.take() {
            focus.focus(window, cx);
        }
        // a tour's card holds the keyboard (Tab goes round its buttons)
        if let Some(t) = &self.tour {
            if !t.focus.contains_focused(window, cx) {
                t.focus.focus(window, cx);
            }
            return;
        }
        // the cheat-sheet and the palette keep the keyboard while they show: a grid under them must not take it back
        if self.sheet_shown() || self.palette.is_some() {
            return;
        }
        // and the ☰ menu: its rows run where the keyboard was, which it gives back as it closes
        if self.app_menu.is_some() {
            return;
        }
        // and Start over's dialog, so its Esc still closes it after the screen under it is drawn again (Key
        // needed's, for Delete this library…); Cancel gives the keyboard back as it closes
        if self.start_over.is_some() {
            return;
        }
        // so does Import from… or Export to…'s chooser, for its Esc (it may open as the menu it came from closes)
        #[cfg(feature = "plugins")]
        if self.choosing.is_some() {
            if !self.chooser_focus.contains_focused(window, cx) {
                self.chooser_focus.focus(window, cx);
            }
            return;
        } else if self.chooser_focus.contains_focused(window, cx) {
            // closed (Esc, Cancel or a row): the screen has the keyboard again
            self.refocus = true;
        }
        // the root holds it only until the screen's grid is made
        if std::mem::take(&mut self.refocus) || window.focused(cx).is_none() || self.focus.is_focused(window) {
            self.screen_focus(cx).focus(window, cx);
        }
    }

    /// Where the keyboard goes on this screen: a grid's own focus (so its keys work at once), else the root's.
    fn screen_focus(&self, cx: &App) -> FocusHandle {
        if let Some(survey) = &self.survey {
            return survey.read(cx).focus.clone();
        }
        let grid = match &self.screen {
            Screen::Galleries | Screen::Collection(_) | Screen::SmartFolder(_) => {
                self.galleries.as_ref().map(|g| g.read(cx).focus.clone())
            }
            Screen::Gallery(_)
            | Screen::Starred
            | Screen::NewPictures
            | Screen::Play(_)
            | Screen::Search(_)
            | Screen::Looks(_)
                if self.viewer.is_none() =>
            {
                self.pictures.as_ref().map(|g| g.read(cx).focus.clone())
            }
            Screen::Duplicates => self.duplicates.as_ref().map(|d| d.read(cx).focus.clone()),
            Screen::Trash => self.trash.as_ref().map(|t| t.read(cx).focus.clone()),
            Screen::History => self.history.as_ref().map(|(h, _)| h.read(cx).focus.clone()),
            Screen::Log => self.log.as_ref().map(|(l, _)| l.read(cx).focus.clone()),
            Screen::Find => self
                .downloads_view
                .as_ref()
                .map(|v| v.read(cx).find_screen.read(cx).focus.clone()),
            Screen::SiteEditor(_) => self.site_editor.as_ref().map(|e| e.read(cx).text_focus(cx)),
            _ => None,
        };
        grid.unwrap_or_else(|| self.focus.clone())
    }

    /// An open or sync failed under a slideshow: the full screen it entered goes with it.
    fn fullscreen_without_library(&mut self, window: &mut Window) {
        if self.entered_fullscreen && self.library.is_none() {
            if window.is_fullscreen() {
                window.toggle_fullscreen();
            }
            self.entered_fullscreen = false;
            self.seen_fullscreen = false;
        }
    }

    /// The cheat-sheet or the Tours card over the screen while one shows. Opening, it takes the keyboard; closing, it
    /// lets its search go and hands the keyboard back to what had it, unless the keyboard has moved on (a new screen
    /// took it).
    fn sheet_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        if !self.cheat_sheet && !self.tours_card {
            self.cheat = None;
            if std::mem::take(&mut self.sheet_up) {
                let back = self.sheet_return.take();
                if self.sheet_focus.contains_focused(window, cx) {
                    back.unwrap_or_else(|| self.focus.clone()).focus(window, cx);
                }
            }
            return None;
        }
        // the viewer keeps its own list of keys
        if self.viewer.is_some() {
            return None;
        }
        if !std::mem::replace(&mut self.sheet_up, true) {
            self.sheet_return = window.focused(cx);
            self.sheet_focus.focus(window, cx);
        }
        if self.tours_card {
            self.cheat = None;
            return Some(crate::tour_view::tours_card(
                &self.sheet_focus,
                cx.weak_entity(),
                window,
                cx,
            ));
        }
        let (group, unlocked) = (self.screen_group(), self.library.is_some());
        // a grid with no search box drawn (a mix to play, an empty gallery) has no key for it
        let no_search =
            group == Some(Group::Pictures) && !self.pictures.as_ref().is_some_and(|g| g.read(cx).search_shown());
        let search = self.cheat.get_or_insert_with(|| Search::new("Search keys", window, cx));
        let sheet = cheat_sheet::Sheet {
            search,
            focus: &self.sheet_focus,
            group,
            unlocked,
            hidden: if no_search { &["pictures.search"] } else { &[] },
            app: cx.weak_entity(),
        };
        Some(cheat_sheet::cheat_sheet(sheet, window, cx))
    }

    /// The content column beside the sidebar: the notice slot (the welcome, else the update card: the welcome wins; then
    /// any notice) over the screen, and the toast floating over its foot.
    fn column(&self, body: gpui_kit::AnyElement, window: &Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let mut notices = Vec::new();
        if self.welcome_shown() {
            let hide = actions::find("app.quick_hide").map_or_default(|d| actions::keystrokes_now(d, window));
            notices.push(screens::welcome(self, &hide, cx));
        } else if self.whats_new && !self.busy {
            notices.push(screens::updated_card(cx));
        }
        notices.extend(self.hint_shown().map(|h| crate::hints::bar(h, window, cx)));
        notices.extend(self.notice.clone().map(|text| screens::notice(text, cx)));
        notices.extend(self.verify_banner(cx));
        notices.extend(self.update_banner(cx));
        let passphrase = self.recovery_passphrase;
        notices.extend(
            self.recovery_banner_shown()
                .then(|| crate::recovery_check::banner(passphrase, cx)),
        );
        notices.extend(self.searching_row(cx));
        notices.extend(crate::upscale_view::banner(self, cx));
        notices.extend(crate::faces_view::banner(self, cx));
        #[cfg(feature = "plugins")]
        notices.extend(self.plugin_banner(cx));
        // the toast floats over the screen, bottom centre, so it never moves the layout (the tile under the pointer
        // stays put as it comes and goes: M31 decision 1, the owner's note)
        let toast = self.toast_slot(cx).map(|t| self.toast_at_foot(t, cx));
        let pill = crate::upscale_view::viewer_pill(self, cx);
        // files dragged from another program (M46 decision 5): ringed while over the main area, brought in on the
        // drop. The ring is its own layer over the column, so it moves nothing; the drop is the column's, under
        // every control's own (the search box's search by picture stops it there)
        let takes = self.takes_drops();
        let ring = takes.then(|| {
            div()
                .absolute()
                .inset_0()
                .border_2()
                .border_color(gpui_kit::transparent_black())
                .drag_over::<ExternalPaths>(|s, _, _, cx| s.border_color(cx.theme().ring))
        });
        // min_w_0: the column takes the width left by the sidebar, never its content's, so a toolbar too wide for it
        // shrinks instead of pushing its buttons out of the window; and the screen takes the height the notices
        // leave (min_h_0), so a short window still scrolls its list into view rather than out of the window
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .bg(cx.theme().background)
            .when(takes, |d| {
                d.on_drop(cx.listener(|app, paths: &ExternalPaths, window, cx| app.dropped(paths, window, cx)))
            })
            .children(notices)
            .child(div().flex().flex_col().flex_1().min_h_0().child(body))
            .children(pill)
            .children(toast)
            .children(ring)
    }

    /// The toast floating at the foot of what it is drawn over, centred; a new one rises into place and fades in
    /// (`warmth::transitions`).
    fn toast_at_foot(&self, t: gpui_kit::AnyElement, cx: &App) -> gpui_kit::AnyElement {
        let at = div()
            .absolute()
            .bottom(rems(1.5))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .px_4()
            .child(t);
        if !crate::warmth::transitions(cx) {
            return at.into_any_element();
        }
        // keyed by the toast's text: a new message rises, the same one staying up holds still
        let key = self.toast.as_ref().map_or(0, |t| {
            use std::hash::{Hash as _, Hasher as _};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            t.text.hash(&mut h);
            h.finish()
        });
        // its time up, it fades where it stands: shorter and quieter than its arrival
        if self.toast.as_ref().is_some_and(|t| t.leaving) {
            return at
                .with_animation(
                    ("toast-out", key),
                    gpui_kit::Animation::new(crate::warmth::TOAST_OUT),
                    |d, t| d.opacity(1. - t),
                )
                .into_any_element();
        }
        at.with_animation(
            ("toast-in", key),
            gpui_kit::Animation::new(crate::warmth::TOAST_IN).with_easing(gpui_kit::ease_out_quint()),
            |d, t| d.bottom(rems(0.75 + 0.75 * t)).opacity(t),
        )
        .into_any_element()
    }

    /// Whether the viewer is what the screen shows now.
    #[must_use]
    pub fn viewer_shown(&self) -> bool {
        self.viewer.is_some()
            && matches!(
                self.screen,
                Screen::Gallery(_)
                    | Screen::Starred
                    | Screen::NewPictures
                    | Screen::Play(_)
                    | Screen::Search(_)
                    | Screen::Looks(_)
            )
    }

    /// The library's `Verify`, made while a library is open (anew for another library), so a run outlives Settings.
    fn verify_state(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else {
            self.verify = None;
            return;
        };
        if self.verify.as_ref().is_some_and(|v| v.read(cx).of(&lib)) {
            return;
        }
        let (app, narrowings) = (cx.weak_entity(), self.narrowings);
        let verify = cx.new(|_| crate::security_settings::Verify::new(app, Arc::downgrade(&lib), narrowings));
        // its findings land while another screen shows: the banner comes with the next frame
        cx.observe(&verify, |_, _, cx| cx.notify()).detach();
        self.verify = Some(verify);
    }

    /// On Galleries, once a check found a newer release the owner hasn't dismissed (`about::banner_release`).
    fn update_banner(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        if self.screen != Screen::Galleries || self.busy {
            return None;
        }
        let release = crate::about::banner_release(&self.prefs.updates)?.clone();
        Some(crate::about::banner(&release, cx))
    }

    /// On Galleries, while Verify's last run left damaged files listed: their count and **Review**, which goes to the
    /// list in Settings. Counts only, never a gallery's name.
    fn verify_banner(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        if self.screen != Screen::Galleries || self.verify_banner_off {
            return None;
        }
        let n = self.verify.as_ref()?.read(cx).needs_attention();
        (n > 0).then(|| screens::verify_banner(n, cx))
    }

    /// The toast, floating over the content column's foot, while one shows.
    fn toast_slot(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        type OnClick = Box<dyn Fn(&gpui_kit::ClickEvent, &mut Window, &mut App)>;
        let t = self.toast.as_ref()?;
        let id = t.undo.filter(|id| self.undo.top() == Some(*id));
        let (settled, folder) = (t.settled.clone(), t.folder_undo);
        let reset = t.reset.is_some();
        let on_undo = (id.is_some() || settled.is_some() || folder || reset).then(|| {
            cx.listener(move |app, _, _, cx| match (&settled, id) {
                _ if folder => app.undo_folder(cx),
                _ if reset => {
                    if let Some(r) = app.toast.as_mut().and_then(|t| t.reset.take()) {
                        app.undo_reset(&r, cx);
                    }
                }
                (Some(settled), _) => app.clear_settled(settled.clone(), cx),
                (None, Some(id)) if app.undo.top() == Some(id) => app.undo_last(cx),
                _ => {}
            })
        });
        let action: Option<(_, _, OnClick)> = if let Some(ask) = t.copy_anyway.clone() {
            let go = cx.listener(move |app, _, _, cx| {
                app.toast = None;
                app.copy_whole(ask.clone(), cx);
            });
            Some(("toast-copy-anyway", "Copy anyway", Box::new(go)))
        } else {
            let go = cx.listener(|app, _, _, cx| app.go(Screen::Downloads, cx));
            t.show_downloads
                .then(|| ("toast-downloads", "Show in Downloads", Box::new(go) as OnClick))
        };
        Some(chrome::toast(
            t.text.clone(),
            on_undo,
            action,
            cx.listener(|app, _, _, cx| {
                app.toast = None;
                cx.notify();
            }),
            cx,
        ))
    }

    /// A journal found on open: the Converting screen is made here, where a window is at hand for its key field (not
    /// while an open runs: the one after a finished conversion still shows this screen under Opening…).
    fn converting_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen == Screen::Converting
            && !self.busy
            && self.converting.is_none()
            && let Some(dir) = self.data_dir.clone()
        {
            let (env, app) = (self.env.clone(), cx.weak_entity());
            let start = crate::converting::Start::Resume;
            self.converting = Some(cx.new(|cx| crate::converting::Conversion::new(app, dir, env, start, window, cx)));
        }
    }

    /// Thumbnails waiting to leave the GPU atlas (for tests: none should outlive the frame that let them go).
    #[must_use]
    pub fn retired_count(&self) -> usize {
        self.retired.len()
    }
}

impl Render for MezzotintApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Key needed came up (`fail` has no window): the field asks for what this library has, the same field
        if matches!(self.screen, Screen::KeyNeeded { .. })
            && self.key_field_label != self.key_label()
            && let Some(input) = self.key_input.clone()
        {
            self.key_field_label = self.key_label();
            let label = self.key_field_label;
            input.update(cx, |i, cx| i.set_placeholder(label, window, cx));
        }
        // the usage diary (dev builds): paused under the cover and with no library open (a lock closes it)
        if crate::diary::on() {
            let screen = crate::qa::frame_name(&self.screen, self.viewer.is_some());
            crate::diary::frame(self.hidden || self.library.is_none(), screen, self.diary_dialog());
        }
        self.title_bar = crate::app_menu::title_bar(window, cx);
        let root = self.render_root(window, cx);
        let root = if self.title_bar {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.title_bar_row(cx))
                .child(div().flex_1().min_h_0().relative().child(root))
                .into_any_element()
        } else {
            root
        };
        crate::diary::wrap(root)
    }
}

impl MezzotintApp {
    /// The kind of dialog open over the window, for the usage diary: a fixed word, never what it shows.
    fn diary_dialog(&self) -> Option<&'static str> {
        let open = [
            (self.palette.is_some(), "palette"),
            (self.tag_editor.is_some(), "tag-editor"),
            (self.collection_naming.is_some(), "collection-name"),
            (self.collection_picker.is_some(), "collection-picker"),
            (self.smart_dialog.is_some(), "smart-folder"),
            (self.regroup.is_some(), "regroup"),
            (self.upscale.dialog_open(), "upscale"),
            (self.collage.dialog_open(), "collages"),
            (self.tag_group_naming.is_some(), "tag-group-name"),
            (self.export.is_some(), "export"),
            (self.colour_picker.is_some(), "colour-picker"),
            (self.reveal_prompt.is_some(), "reveal-prompt"),
            (self.start_over.is_some(), "start-over"),
            (self.rebuild.is_some(), "rebuild"),
            (self.recovery.is_some(), "recovery-check"),
            (self.sign_in_help.is_some(), "sign-in-help"),
            (self.report.is_some(), "report-site"),
            (self.delete_now_ask.is_some(), "delete-now"),
            (self.keep_bigger_ask.is_some(), "keep-bigger"),
        ];
        open.into_iter().find(|(on, _)| *on).map(|(_, kind)| kind)
    }

    #[allow(clippy::too_many_lines)] // one frame, in drawing order: the screen's parts are made before the root
    fn render_root(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        // where the ☰ button was drawn last frame, read before this frame's anchors start afresh
        self.menu_at = cx
            .try_global::<showme::Anchors>()
            .and_then(|a| a.placed.get(crate::app_menu::BUTTON))
            .map(|p| p.bounds);
        showme::clear(cx);
        // the toolbars' unfold button, set before the screens draw: none while the sidebar shows (or nothing does)
        // and Back on a sub-screen (review 2026-12-11 N2), whatever the sidebar does
        let lead = (self.library.is_some() && !self.hidden && !self.viewer_shown())
            .then(|| self.toolbar_lead(cx))
            .flatten();
        cx.set_global(chrome::ToolbarLead(lead));
        cx.set_global(chrome::WelcomeUp(self.welcome_shown()));
        cx.set_global(chrome::LightsInset(
            chrome::UNIFIED && !self.sidebar_shown() && !window.is_fullscreen(),
        ));
        // the traffic lights stay centred on the toolbar as its height follows Compact or a zoom
        // (the setter is macOS's alone)
        #[cfg(target_os = "macos")]
        {
            let at = chrome::lights_at(look::current(cx).metrics().toolbar);
            if self.lights_at != Some(at) {
                self.lights_at = Some(at);
                window.set_traffic_light_position(gpui_kit::point(at.0, at.1));
            }
        }
        // the Privacy popover lives in the sidebar: folded away, it closes with it
        if !self.sidebar_shown() {
            self.privacy_open = false;
        }
        crate::qa::begin_frame(crate::qa::frame_name(&self.screen, self.viewer.is_some()));
        #[cfg(feature = "test-support")]
        crate::qa::socket::watch(window);
        self.refresh_menus(cx);
        self.drop_retired(window);
        self.fit_zoom(window, cx);
        // text size is the rem: every rem size in the window follows it
        window.set_rem_size(look::current(cx).rem());
        self.fullscreen_without_library(window);
        self.watch_idle(cx);
        self.watch_updates(cx);
        self.watch_rebuild(cx);
        if self.rebuild_after_open && self.downloads.is_some() && !self.busy && !self.hidden && !self.locked {
            self.rebuild_after_open = false;
            self.open_rebuild(window, cx);
        }
        self.watch_screen();
        if let Some(ours) = self.clear_drawn.take() {
            clear_after_cover(ours, window, cx);
        }
        if self.key_input.is_none() {
            self.new_key_field(window, cx);
        }
        let watch = self.idle_watch.is_some().then(|| input_watch(cx.weak_entity()));
        // the ☰ menu never shows under the cover or with no library open (a lock closes it)
        if self.hidden || self.library.is_none() {
            self.app_menu = None;
        }
        // grids move only on screen with nothing over them: never under the cover, locked, with the viewer or a
        // slideshow up, or off the grids (`moving::Still`)
        let on_grid = matches!(
            self.screen,
            Screen::Galleries
                | Screen::Collection(_)
                | Screen::SmartFolder(_)
                | Screen::Gallery(_)
                | Screen::Starred
                | Screen::NewPictures
                | Screen::Play(_)
                | Screen::Search(_)
                | Screen::Looks(_)
        );
        cx.set_global(crate::moving::Still(
            self.hidden || self.locked || self.viewer.is_some() || self.loose.is_some() || !on_grid,
        ));
        if self.hidden {
            if self.restore_focus.is_none() {
                self.restore_focus = window.focused(cx);
                // taking the keyboard away closes an open select's menu (it closes on blur), so it doesn't come back
                // over the screen with the cover down
                window.blur(cx);
            }
            return div()
                .size_full()
                .child(privacy::cover(cx))
                .children(watch)
                .into_any_element();
        }
        // the Privacy popover is drawn over everything: a dialog or the cheat-sheet coming up over it closes it (a
        // tour's Safe mode step keeps it open, under the tour)
        if self.privacy_open && self.tour.is_none() && (self.dialog_open() || self.sheet_shown()) {
            self.privacy_open = false;
        }
        // the library has just opened, its engine started or the cover come down: what arrived meanwhile shows
        self.deliver(window, cx);
        // the plain viewer is drawn alone over everything, the screen and its dialogs waiting underneath as they were
        // a pass's card that came up for Import this folder shows first: the plain viewer waits under it
        let card = self.viewer.as_ref().is_some_and(|v| v.read(cx).pass_card);
        if let Some(loose) = self.loose.clone().filter(|_| !card) {
            let can = self.loose_imports();
            loose.update(cx, |l, cx| l.set_can_import(can, cx));
            let focus = loose.read(cx).focus.clone();
            if !focus.contains_focused(window, cx) {
                focus.focus(window, cx);
            }
            // it has the keyboard: what had it before the cover gets it back from the screen once it closes
            self.restore_focus = None;
            return div()
                .id("mezzotint")
                .size_full()
                .relative()
                .track_focus(&self.focus)
                .key_context(actions::ROOT)
                .font_family(cx.theme().font_family.clone())
                // a Lock key the owner bound works over it too (an encrypted library only, as elsewhere)
                .when(self.encrypted(), |r| {
                    r.on_action(cx.listener(|app, _: &actions::LockNow, _, cx| app.lock(cx)))
                })
                .children(watch)
                .child(loose)
                .into_any_element();
        }
        let grid = self.grid(window, cx);
        if let Some(grid) = &grid
            && !matches!(
                self.screen,
                Screen::Galleries | Screen::Collection(_) | Screen::SmartFolder(_)
            )
        {
            // off the grid its thumbnails leave the atlas; coming back loads them again from the saved files
            let thumbs = grid.read(cx).thumbs.clone();
            thumbs.update(cx, |t, _| t.release(window));
        }
        let pictures = self.pictures_grid(window, cx);
        let downloads = self.downloads_screen(window, cx);
        let history = self.history_screen(window, cx);
        let log = self.log_screen(window, cx);
        let trash = self.trash_screen(cx);
        let home = self.home_screen(window, cx);
        self.stats_screen(window, cx);
        let rules = self.rules_screen(cx);
        let duplicates = self.duplicates_screen(window, cx);
        let import = self.import_screen(cx);
        let site_editor = self.site_editor_screen(window, cx);
        #[cfg(feature = "plugins")]
        self.plugins_screen(cx);
        // after the grids are made, so a grid can take it
        self.take_keyboard(window, cx);
        // Settings' controls read the prefs when it opens; nothing else changes them while it is up
        if self.screen != Screen::Settings {
            self.settings = None;
        } else if self.settings.is_none() || self.settings_stale {
            // made again after a reset: the page keeps its scroll and what Search settings holds
            let old = self.settings.take();
            let mut state = SettingsState::new(self, window, cx);
            if let Some(old) = old {
                state.keep_place(old, window, cx);
            }
            self.settings = Some(state);
        }
        self.settings_stale = false;
        self.converting_state(window, cx);
        self.verify_state(cx);
        if let Some(view) = &downloads {
            let shown = self.screen == Screen::Downloads;
            view.update(cx, |v, cx| v.set_shown(shown, cx));
        }
        // a grid let go just now (another screen) leaves the atlas on this frame, not whenever the next one comes
        self.drop_retired(window);
        if let Some(pictures) = &pictures
            && self.viewer.is_some()
        {
            // under the viewer the grid's thumbnails leave the atlas too
            let thumbs = pictures.read(cx).thumbs.clone();
            thumbs.update(cx, |t, _| t.release(window));
        }
        let theme = cx.theme();
        let background = theme.background;
        let root = div()
            .id("mezzotint")
            .size_full()
            .flex()
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .children(watch);
        let root = self.on_actions(root, cx);
        // a library's plugins: only while one is open
        let root = if self.library.is_some() {
            Self::plugin_actions(root, cx)
        } else {
            root
        };
        let root = root
            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, window, cx| app.sidebar_dragged(e, window, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|app, _, _, cx| app.sidebar_drag_end(cx)))
            // any button's release, seen before a control's own handler can stop it
            .capture_any_mouse_up(cx.listener(|app, _, _, cx| app.release_sidebar(cx)));
        // the start screen's folders, looked at off the UI thread once per screen
        self.check_start(cx);
        let body = match &self.screen {
            _ if self.starting_over => screens::message("Starting over…"),
            // first, so Opening… shows whichever screen started it
            _ if self.busy => screens::opening(),
            Screen::Start(state) => {
                self.start_rows = crate::start_screen::row_focus(state, window, cx);
                crate::start_screen::render(state, window, cx)
            }
            Screen::KeyNeeded {
                data_dir,
                state,
                after_lock,
            } => screens::key_needed(
                data_dir,
                *state,
                after_lock.then_some(self.lock_cause),
                self.key_input(),
                self.key_label(),
                self.key_passphrase,
                self.key_message.clone(),
                self.unlocking,
                self.key_places_shown,
                self.key_lost_shown.then_some(self.key_lost_keychain),
                self.remember_key,
                cx,
            ),
            Screen::Problem(text) => screens::problem(text, cx),
            Screen::Galleries | Screen::Collection(_) | Screen::SmartFolder(_) => {
                grid.map_or_else(screens::opening, IntoElement::into_any_element)
            }
            Screen::Gallery(_)
            | Screen::Starred
            | Screen::NewPictures
            | Screen::Play(_)
            | Screen::Search(_)
            | Screen::Looks(_)
                if let Some(viewer) = &self.viewer =>
            {
                viewer.clone().into_any_element()
            }
            Screen::Gallery(_)
            | Screen::Starred
            | Screen::NewPictures
            | Screen::Play(_)
            | Screen::Search(_)
            | Screen::Looks(_)
                if let Some(survey) = &self.survey =>
            {
                survey.clone().into_any_element()
            }
            Screen::Gallery(_)
            | Screen::Starred
            | Screen::NewPictures
            | Screen::Play(_)
            | Screen::Search(_)
            | Screen::Looks(_) => pictures.map_or_else(screens::opening, IntoElement::into_any_element),
            Screen::Downloads => match (downloads, &self.downloads_problem) {
                (Some(view), _) => view.into_any_element(),
                (None, Some(problem)) => match stranded_note(self.inbox.addresses.len()) {
                    Some(note) => screens::message(format!("{problem}\n\n{note}")),
                    None => screens::message(problem.clone()),
                },
                (None, None) => screens::opening(),
            },
            Screen::Sites => match (&downloads, &self.downloads_problem) {
                (Some(view), _) => sites_page(view, cx),
                (None, Some(problem)) => screens::message(problem.clone()),
                (None, None) => screens::opening(),
            },
            Screen::Settings => settings::render(self, window, cx),
            Screen::Trash => trash.map_or_else(screens::opening, IntoElement::into_any_element),
            Screen::Home => home.map_or_else(screens::opening, IntoElement::into_any_element),
            Screen::Overview => self
                .stats
                .clone()
                .map_or_else(screens::opening, IntoElement::into_any_element),
            Screen::History => match (history, &self.downloads_problem) {
                (Some(view), _) => view.into_any_element(),
                (None, Some(problem)) => screens::message(problem.clone()),
                (None, None) => screens::opening(),
            },
            Screen::Log => match (log, &self.downloads_problem) {
                (Some(view), _) => view.into_any_element(),
                (None, Some(problem)) => screens::message(problem.clone()),
                (None, None) => screens::opening(),
            },
            Screen::Find => match (&downloads, &self.downloads_problem) {
                (Some(view), _) => view.read(cx).find_screen.clone().into_any_element(),
                (None, Some(problem)) => screens::message(problem.clone()),
                (None, None) => screens::opening(),
            },
            Screen::Rules => rules.map_or_else(screens::opening, IntoElement::into_any_element),
            #[cfg(feature = "plugins")]
            Screen::Plugins => self
                .plugins
                .clone()
                .map_or_else(screens::opening, IntoElement::into_any_element),
            Screen::Duplicates => duplicates.map_or_else(screens::opening, IntoElement::into_any_element),
            Screen::Import => import.map_or_else(screens::opening, IntoElement::into_any_element),
            Screen::SiteEditor(_) => site_editor.map_or_else(screens::opening, IntoElement::into_any_element),
            Screen::Converting => self
                .converting
                .clone()
                .map_or_else(screens::opening, IntoElement::into_any_element),
        };
        let sheet = self
            .sheet_overlay(window, cx)
            .into_iter()
            .chain(self.export.clone().map(IntoElement::into_any_element))
            .chain(self.plugin_chooser(window, cx))
            .chain(self.palette_overlay(window, cx))
            .chain(self.tag_editor.clone().map(IntoElement::into_any_element))
            .chain(self.regroup.as_ref().map(|(d, _)| d.clone().into_any_element()))
            .chain(crate::upscale_view::dialog(self, cx))
            .chain(crate::collage_view::dialog(self, cx))
            .chain(self.smart_dialog.as_ref().map(|(d, _)| d.clone().into_any_element()))
            .chain(self.colour_overlay(cx))
            .chain(self.clear_seen_overlay(cx))
            .chain(self.sign_in_help_overlay(cx))
            .chain(self.report.clone().map(IntoElement::into_any_element))
            .chain(self.delete_now_overlay(cx))
            .chain(self.keep_bigger_overlay(cx))
            .chain(self.start_over.as_ref().map(|(d, _)| d.clone().into_any_element()))
            .chain(self.rebuild.as_ref().map(|(d, _)| d.clone().into_any_element()))
            .chain(
                self.recovery
                    .as_ref()
                    .filter(|_| !self.hidden && self.library.is_some())
                    .map(|(d, _)| d.clone().into_any_element()),
            )
            .chain(
                self.about_text
                    .map(|t| crate::about::dialog(t, &self.about_focus, &self.about_scroll, cx)),
            )
            .chain(crate::out_of_sight::prompt(self, cx))
            .chain(self.app_menu_overlay(cx))
            .chain(
                self.collection_picker
                    .as_ref()
                    .map(|(p, _)| p.clone().into_any_element()),
            );
        // a full-screen viewer is drawn alone
        if self.library.is_none() || (self.viewer.is_some() && window.is_fullscreen()) {
            // a full-screen viewer still shows an upscale's progress and the toast its result leaves
            let pill = crate::upscale_view::viewer_pill(self, cx);
            let toast = self.toast_slot(cx).map(|t| self.toast_at_foot(t, cx));
            return root
                .relative()
                .bg(background)
                .child(body)
                .children(pill)
                .children(toast)
                .children(sheet)
                .into_any_element();
        }
        // a move to another screen fades it in (`warmth::transitions`: not under reduce motion or in a test build)
        let body = if crate::warmth::transitions(cx) {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(body)
                .with_animation(
                    ("screen-in", self.screen_moves),
                    gpui_kit::Animation::new(crate::warmth::SCREEN_IN).with_easing(gpui_kit::ease_out_quint()),
                    |d, t| d.opacity(crate::warmth::screen_in(t)),
                )
                .into_any_element()
        } else {
            body
        };
        let column = self.column(body, window, cx);
        // the viewer is immersive: the light sidebar folds away while it shows, unless the owner brought it back
        let tour = crate::tour_view::overlay(self, window, cx);
        // frosted, the root lets the window's blur through under the sidebar; the column paints its own background
        let frosted = crate::warmth::FROSTED && !crate::warmth::flat(cx);
        let sidebar = self.sidebar_shown().then(|| self.sidebar(window, cx));
        root.when(!frosted, |r| r.bg(background))
            .children(sidebar)
            .child(column)
            .children(self.zoom_overlay(window))
            .children(sheet)
            // deferred over the Privacy popover (drawn deferred itself), whose Safe mode switch a ring or a tour step
            // may point at
            .child(deferred(self.ring_overlay(cx)).with_priority(RING_LAYER))
            // over the ring: the scrim leaves its box clear, so the ring shows through
            .children(tour.map(|t| deferred(t).with_priority(TOUR_LAYER)))
            .into_any_element()
    }
}

/// The Sites screen: its toolbar (the count once read, and the guide's page), then the section's body, read the first
/// time it shows. The section stays the Downloads view's, so a Test or an import keeps going while the screen is left.
fn sites_page(view: &Entity<DownloadsView>, cx: &mut App) -> gpui_kit::AnyElement {
    let sites = view.read(cx).sites.clone();
    sites.update(cx, crate::sites::SitesSection::show);
    let meta = sites
        .read(cx)
        .count()
        .map(|n| SharedString::from(crate::listing::plural(n, "definition", "definitions")));
    let gutter = if look::current(cx).density == look::Density::Compact {
        px(12.)
    } else {
        px(16.)
    };
    div()
        .id("sites-screen")
        .size_full()
        .flex()
        .flex_col()
        .child(chrome::toolbar(
            "Sites",
            meta,
            [chrome::help_link("sites", "sites").into_any_element()],
            cx,
        ))
        .child(
            div()
                .id("sites-column")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(gutter)
                .child(sites),
        )
        .into_any_element()
}

/// Show me's anchors drawn in the sidebar (or its Privacy popover): a ring on one, or a tour's step, unfolds a folded
/// sidebar for its span (`sidebar_shown`), saving nothing. `sidebar_anchors_listed` finds every anchor drawn there
/// and holds this list to it. Not the ☰ (`app-menu`): folded, it sits in the toolbar, where the ring finds it.
pub const SIDEBAR_ANCHORS: &[&str] = &[
    "nav-galleries",
    "nav-home",
    "nav-new",
    "nav-sites",
    "nav-import",
    "nav-trash",
    "nav-duplicates",
    "collection-new",
    "smart-new",
    "pause-everything",
    "privacy",
    "hide-now",
    "safe-mode",
    "nav-help",
    "palette-hint",
];

/// The sidebar's fold button (at its foot) or, folded, the unfold button at the left end of every toolbar: one
/// switch with one id and one keyboard focus, so a press keeps the keyboard on it as it moves. Its icon says which
/// way it goes (`folded`: the real state, also in the sidebar while Show me holds a folded sidebar out); its tooltip is
/// the registry's label with the state ("Fold the sidebar (on)") and it is announced pressed or not, as every switch.
/// `in_sidebar`: small, beside the sidebar's group title.
fn fold_button(folded: bool, in_sidebar: bool, focus: &FocusHandle) -> Button {
    chrome::action_toggle("sidebar-fold", "app.toggle_sidebar", folded)
        // the icon carries the state: a filled button at a toolbar's start would read as a current place
        .selected(false)
        .when(folded, |b| b.icon(IconName::PanelLeftOpen))
        // small beside the sidebar's group title; a toolbar's size in a toolbar
        .when(in_sidebar, gpui_kit::component::Sizable::small)
        .track_focus(focus)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(actions::FoldSidebar), cx))
}

/// The ☰ button: its click opens or closes the menu. A press while the menu is open closes it on its own (a press
/// outside a menu dismisses it), so that press's click doesn't open it again. `app` is the window's root: the button
/// is drawn by the sidebar or, folded, by each screen's toolbar.
fn menu_button(
    app: WeakEntity<MezzotintApp>,
    open: bool,
    focus: &FocusHandle,
    side: Option<gpui_kit::Pixels>,
) -> impl IntoElement + use<> {
    let press = app.clone();
    div()
        .flex_shrink_0()
        .capture_any_mouse_down(move |_: &MouseDownEvent, _, cx| {
            let _ = press.update(cx, |app, _| app.menu_press = app.app_menu.is_some());
        })
        .child(showme::anchor(
            crate::app_menu::BUTTON,
            crate::app_menu::button(open, focus, side).on_click(move |_, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    if std::mem::take(&mut app.menu_press) {
                        return;
                    }
                    app.toggle_app_menu(true, window, cx);
                });
            }),
        ))
}

/// The deferred layers over the window, lowest first: the ☰ menu and the Privacy popover, then Show me's ring, then a
/// tour's scrim and card over both.
const POPUP_LAYER: usize = 1;
const RING_LAYER: usize = 2;
const TOUR_LAYER: usize = 3;

/// **Find anything** at the sidebar's foot: opens the palette; its key beside it.
fn palette_hint(window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let hover = cx.theme().sidebar_accent;
    let muted = cx.theme().muted_foreground;
    let palette = actions::find("app.palette").expect("a registry id");
    crate::qa::note(
        &gpui_kit::ElementId::from("palette-hint"),
        crate::qa::Kind::Button,
        Some("app.palette"),
    );
    let ring = cx.theme().ring;
    let focus = chrome::keyed_focus("palette-hint", window, cx);
    div()
        .id("palette-hint")
        // observed before the focus binding; a tab stop that Enter and Space press, like the nav rows
        .test_support()
        .track_focus(&focus)
        .tab_index(0)
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(move |s| s.border_color(ring))
        .role(Role::Button)
        .aria_label(PALETTE_HINT)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .rounded(chrome::NAV_RADIUS)
        .text_size(rems(0.8125))
        .text_color(muted)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(PaletteAction), cx))
        .child(Icon::new(IconName::Search).small())
        .child(div().flex_1().child(chrome::text(PALETTE_HINT)))
        .children(
            actions::keystrokes_now(palette, window)
                .into_iter()
                .take(1)
                .map(gpui_kit::component::kbd::Kbd::new),
        )
        .min_w_0()
}

/// Repair's notice: its downloads, and how many lost pictures they fetch again (a picture purged by a build from
/// before tombstones looks lost too, so the count is said, never implied).
fn repair_notice(r: mezzotint_core::download::queue::Repaired) -> String {
    use mezzotint_core::text::plural;
    let started = format!("Repair started: {}", plural(r.downloads, "download", "downloads"));
    if r.lost == 0 {
        started
    } else {
        format!(
            "{started}, fetching {} lost from disk",
            plural(r.lost, "picture", "pictures")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{fullscreen_seen, repair_notice};
    use mezzotint_core::download::queue::Repaired;

    #[test]
    fn repair_notice_counts_lost() {
        assert_eq!(
            repair_notice(Repaired { downloads: 1, lost: 0 }),
            "Repair started: 1 download"
        );
        assert_eq!(
            repair_notice(Repaired { downloads: 2, lost: 3 }),
            "Repair started: 2 downloads, fetching 3 pictures lost from disk"
        );
    }

    #[test]
    fn fullscreen_left_only_once_seen() {
        // X11: the slideshow asked, the size came first, the window manager's state after
        assert_eq!(
            fullscreen_seen(true, false, false),
            (true, false),
            "not yet full screen isn't leaving"
        );
        assert_eq!(fullscreen_seen(true, false, true), (true, true));
        assert_eq!(fullscreen_seen(true, true, true), (true, true));
        assert_eq!(
            fullscreen_seen(true, true, false),
            (false, false),
            "left after being seen"
        );
        // nothing entered: nothing to remember
        assert_eq!(fullscreen_seen(false, false, true), (false, false));
        assert_eq!(fullscreen_seen(false, false, false), (false, false));
    }
}
