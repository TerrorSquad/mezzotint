//! The action registry (ADR 0012): every user action with a stable id, a label, a sentence, its default keys and the
//! GPUI action that runs it. Key bindings, buttons and (later) the cheat-sheet and the palette read this one table.
//! Whether an action is available is GPUI's dispatch tree: some element on the focus path handles it.

// the `Action` derive names `gpui::…`; the Kit answers to that name
extern crate gpui_kit as gpui;

use crate::panic::Panic;
use crate::prefs::HideKey;
use crate::privacy::QuickHide;
use gpui_kit::assets::IconName;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    Action, App, FocusHandle, Global, KeyBinding, KeyBindingContextPredicate, KeyContext, Keystroke, Menu, MenuItem,
    NoAction, OperatingSystem, SystemMenuType, Unbind, Window, actions,
};
use std::collections::BTreeMap;
use std::rc::Rc;

actions!(
    app,
    [
        Quit,
        GoGalleries,
        GoStarred,
        GoDownloads,
        OpenSettings,
        Help,
        ShowKeys,
        Back,
        ToggleBlur,
        ZoomIn,
        ZoomOut,
        ZoomReset
    ]
);

actions!(galleries, [FocusSearch, PlayAll, StartSelect, LeaveSelect]);

actions!(pictures, [StarredOnly, SearchPictures]);

actions!(galleries, [ShowPictures]);

actions!(
    downloads,
    [
        FocusAddresses,
        OpenAddressList,
        ClearFinished,
        RetryAll,
        SignInHelp,
        ReportSite
    ]
);

/// Watches a finished download's gallery (by its address) for new pictures.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = downloads, no_json)]
pub struct WatchGallery {
    pub url: String,
}

/// Opens an address a row shows in the browser (`addresses`): its right-click menu's **Open in browser**.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = address, no_json)]
pub struct OpenAddress {
    pub url: String,
}

/// Copies an address a row shows as text: its right-click menu's **Copy address**.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = address, no_json)]
pub struct CopyAddress {
    pub url: String,
}

/// Forgets one folder read before, from its "Read before" row's remove button (Undo brings it back).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = downloads, no_json)]
pub struct ForgetFolder {
    pub url: String,
}

actions!(app, [Palette, GoTrash, GoHistory, GoLog]);
// Sites, its own screen since the review of 2026-12-11 (L1)
actions!(app, [GoSites]);
// Go back and Go forward through the screens visited (M46 decision 6)
actions!(app, [GoBack, GoForward, GoHome]);
// New pictures (M47 D2): its screen, and Mark all as seen on it
actions!(app, [GoNew]);
actions!(pictures, [MarkAllSeen]);

actions!(history, [ClearHistory]);

actions!(log, [CopyLog, ClearLog]);

// The Find screen: open it; tick the keyboard's row, every shown row, none of them; download the ticked.
actions!(downloads, [OpenFind]);
actions!(find, [FindTick, FindTickShown, FindUntickShown, FindDownload]);

/// Deletes the chosen Trash entries for good (ADR 0029), after asking: a Trash row's **Delete now…**.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = trash, no_json)]
pub struct DeleteNow {
    pub pick: mezzotint_core::trash::TrashPick,
}

// **Empty the Trash…**: everything the Trash lists, for good, after asking (ADR 0029).
actions!(trash, [EmptyTrash]);

// Ticking Trash rows: tick everything, Restore or Delete now… the ticked entries, untick them all.
actions!(trash, [SelectAllTrash, RestorePicked, DeletePicked, ClearTrashPicks]);

/// Adds a tag suggested from what the picture shows (the details panel at once, the tag editor on Done).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = tags, no_json)]
pub struct AcceptSuggestion {
    pub word: String,
}

/// Hides a suggested tag for the picture until the session ends.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = tags, no_json)]
pub struct DismissSuggestion {
    pub word: String,
}

actions!(edit, [Undo, Redo]);

actions!(galleries, [SelectAllGalleries, PlaySelected]);

actions!(pictures, [SelectPictures, SelectAllPictures, LeavePictureSelect]);

actions!(
    selection,
    [
        StarSelected,
        UnstarSelected,
        ToggleStarSelected,
        SetAsideSelected,
        OpenSourceSelected
    ]
);

actions!(viewer, [SetAsideShown, OpenSourceShown, OpenMenu]);

actions!(pictures, [LikeThisSelected, GoGallerySelected]);

// Go through one by one (M47 D1): the pass over a grid's pictures, and its Keep in the viewer
actions!(pictures, [GoThrough]);
actions!(viewer, [KeepShown]);

actions!(viewer, [LikeThisShown, ShowLocation, GoGalleryShown]);

actions!(app, [GoDuplicates]);
actions!(library, [ShowStatistics, SwitchLibrary, OpenRebuild]);

// Automation rules (ADR 0025): the Rules screen and a new rule; the others act on one rule by its id, from its row.
actions!(rules, [OpenRules, NewRule]);

/// Runs a rule (by its id) over every gallery it matches now, as one undo step.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = rules, no_json)]
pub struct RunRuleNow {
    pub id: String,
}

/// Turns a rule (by its id) on or off.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = rules, no_json)]
pub struct ToggleRule {
    pub id: String,
}

/// Deletes a rule (by its id); it undoes.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = rules, no_json)]
pub struct DeleteRule {
    pub id: String,
}

// Plugins (ADR 0023): the screen, Install from file… and Cancel. Their registry rows and handlers exist only with the
// `plugins` feature; the menus skip an id with no row.
actions!(app, [OpenPlugins]);
actions!(plugins, [InstallPlugin, CancelPlugin]);
// The plugin directory (ADR 0025): its tab, and fetching its list (only ever on this click).
actions!(plugins, [OpenDirectory, DirectoryRefresh]);
// Settings › About (ADR 0026): the page, Copy details, Check now (handled only while the check is open in this
// build) and Release notes (only while a newer release is known).
actions!(about, [OpenAbout, CopyDetails, CheckUpdates, ReleaseNotes, ShowTips]);

/// Installs (or updates) a plugin the directory lists (by its id), through the install card.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = plugins, no_json)]
pub struct InstallFromDirectory {
    pub id: String,
}
// **Import from** and **Export to**: the built-in "A folder…" beside each plugin importer or exporter.
actions!(library, [ImportFrom, ExportTo]);

/// Removes an installed plugin (by its id), after asking.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = plugins, no_json)]
pub struct RemovePlugin {
    pub id: String,
}

/// Turns an installed plugin (by its id) on or off.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = plugins, no_json)]
pub struct TogglePlugin {
    pub id: String,
}

/// Takes back one host a plugin (by its id) may read pages from (ADR 0025).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = plugins, no_json)]
pub struct RevokeHost {
    pub id: String,
    pub host: String,
}

actions!(
    duplicates,
    [
        KeepLeft,
        KeepRight,
        KeepBoth,
        NotSame,
        Compare,
        PrevPair,
        NextPair,
        KeepBigger,
        ShowSettled,
        UndoChoice
    ]
);
// The compare view over a pair (ADR 0024 decision 5).
actions!(
    compare,
    [
        CompareMode,
        CompareSplit,
        CompareFade,
        FadeLess,
        FadeMore,
        Blink,
        CompareBack
    ]
);
// Compare what you picked (M47 C3): the survey of 2 to 6 picked pictures.
actions!(pictures, [ComparePicked]);
actions!(survey, [SurveyDone, SurveyTrashOthers]);
// The plain viewer (M48): a picture opened from the file manager, outside the library.
actions!(
    loose,
    [
        LoosePrev,
        LooseNext,
        LooseFirst,
        LooseLast,
        LooseZoom,
        LooseImport,
        LooseClose
    ]
);

/// Takes the survey's picture `at` (0-based) out of the comparison: keys 1 to 6.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = survey, no_json)]
pub struct SurveyRemove {
    pub at: usize,
}
actions!(looks, [SimilarColour]);
actions!(galleries, [ImportFolder, ExportSelected]);
actions!(gallery, [RepairGallery]);
actions!(sites, [NewSite, ImportSite]);
actions!(editor, [TestSite, SaveSite, CloseEditor]);
actions!(app, [PauseEverything, ToggleHideSharing]);

actions!(
    viewer,
    [
        Prev,
        Next,
        First,
        Last,
        PrevGallery,
        NextGallery,
        CycleFit,
        Star,
        Details,
        Fullscreen,
        HideControls,
        ToggleSidebar,
        Escape,
        PlayPause,
        Faster,
        Slower,
        NextTransition,
        ToggleLoop,
        ToggleShuffle
    ]
);

actions!(viewer, [AnimToggle, AnimPrev, AnimNext]);

actions!(viewer, [RotateCw, RotateCcw, FlipView]);

actions!(viewer, [NextMode, StripDown, StripUp]);

actions!(gallery, [ContinueGallery]);
actions!(library, [Surprise]);
// Paste on a grid (M46 decision 5): the addresses on the clipboard to the arrivals panel, or a copied picture in.
actions!(library, [PasteIn]);
actions!(pictures, [OpenPicture]);

/// Opens one page of the guide in the browser (by its name, `site::GUIDE`).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = app, no_json)]
pub struct OpenHelp {
    pub page: String,
}

/// Starts one guided tour (by its id, `tours::TOURS`).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = help, no_json)]
pub struct StartTour {
    pub id: String,
}

// Take a tour… (ADR 0028): the Tours card.
actions!(app, [Tours]);

actions!(grid, [ToggleFilter]);

actions!(selection, [TagSelected]);
actions!(viewer, [TagShown, SetCoverShown]);
actions!(
    pictures,
    [EditNote, SetCoverSelected, ExportGallery, AutoCover, ResetOrder]
);

actions!(galleries, [RenameGallery, MergeGalleries]);
actions!(pictures, [SplitPictures]);
actions!(collections, [NewCollection, AddToCollection, RemoveFromCollection]);

/// Opens a collection's screen (by its id).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = collections, no_json)]
pub struct OpenCollection {
    pub id: String,
}

/// Renames a collection in place, in the sidebar.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = collections, no_json)]
pub struct RenameCollection {
    pub id: String,
}

/// Deletes a collection (its galleries stay; it undoes).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = collections, no_json)]
pub struct DeleteCollection {
    pub id: String,
}

/// Rates the picked galleries or pictures (0 clears).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = selection, no_json)]
pub struct RateSelected {
    pub stars: u8,
}

/// Rates the picture shown (0 clears).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = viewer, no_json)]
pub struct RateShown {
    pub stars: u8,
}

actions!(selection, [ColourLabelSelected]);
actions!(settings, [ClearSeen]);
// Start over (ADR 0028): opens its dialog, never acts alone.
actions!(app, [StartOver]);
// Lock now (first five minutes, finding 4): an encrypted library only, so it is greyed out for a plain one
actions!(app, [LockNow]);
// The ☰ menu (ADR 0028): `MENU_BAR` in a popup, on every system but macOS, which has its menu bar.
actions!(app, [AppMenu]);
// Fold the sidebar away (M33): `viewer::ToggleSidebar` is the viewer's own `B`, memory only.
actions!(app, [FoldSidebar]);
actions!(smart, [NewSmartFolder]);

actions!(
    selection,
    [HideSelected, UnhideSelected, MarkSafeSelected, UnmarkSafeSelected]
);
actions!(library, [RevealHidden, HideAgain, ToggleSafeMode]);
actions!(viewer, [CopyShown, UpscaleShown, AddBlur, RemoveBlur]);
actions!(selection, [CopySelected]);
actions!(pictures, [UpscaleSelected]);
actions!(gallery, [BlurGalleryFaces, UnblurGalleryFaces]);
actions!(gallery, [StarGallery, UnstarGallery]);
actions!(gallery, [MakeCollages]);

/// Opens a smart folder's screen (by its id).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = smart, no_json)]
pub struct OpenSmartFolder {
    pub id: String,
}

/// Renames a smart folder (its name only, in the rule dialog).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = smart, no_json)]
pub struct RenameSmartFolder {
    pub id: String,
}

/// Opens a smart folder's rules in the rule dialog.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = smart, no_json)]
pub struct EditSmartFolder {
    pub id: String,
}

/// Deletes a smart folder (its galleries stay; it undoes).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = smart, no_json)]
pub struct DeleteSmartFolder {
    pub id: String,
}

/// The key context the root view sets: always on the focus path, and shallower than any text field, so a key bound
/// here never takes a field's own key (Go back's Alt+Left).
pub const ROOT: &str = "Mezzotint";

/// The key context the galleries grid sets while it has focus.
pub const GALLERIES: &str = "Galleries";

/// The key context both grids set on their focusable area.
pub const GRID: &str = "Grid";

/// The key context the picture grid sets while it has focus.
pub const PICTURES: &str = "Pictures";

/// The key context the viewer sets while it has focus.
pub const VIEWER: &str = "Viewer";

/// The key context the viewer adds while it shows the vertical strip: its scrolling keys.
pub const VIEWER_STRIP: &str = "ViewerStrip";

/// A smart folder's row in the sidebar, while it has the keyboard: its Rename and Delete keys.
pub const SMART_FOLDER: &str = "SmartFolder";
/// The key context the Duplicates screen sets while it has the keyboard.
pub const DUPLICATES: &str = "Duplicates";
/// The key context the compare view adds inside Duplicates' while it shows.
pub const COMPARE: &str = "Compare";
/// The key context the survey (Compare what you picked) sets while it has the keyboard.
pub const SURVEY: &str = "Survey";
/// The key context the plain viewer (a picture opened from the file manager, M48) sets while it has the keyboard.
pub const LOOSE: &str = "LooseViewer";
/// The key context the Trash screen sets while it has the keyboard.
pub const TRASH: &str = "Trash";
/// The key context the History screen sets while it has the keyboard.
pub const HISTORY: &str = "History";
/// The key context the Log screen sets while it has the keyboard.
pub const LOG: &str = "Log";
/// The key context the Find screen's list of galleries sets while it has the keyboard: its ticking keys (never
/// where a text field takes them).
pub const FIND_LIST: &str = "FindList";

/// The key context the cheat-sheet sets while it has the keyboard, so the screen under it doesn't.
pub const CHEAT_SHEET: &str = "CheatSheet";

/// Text fields' key context (gpui-component's input).
const TEXT_FIELD: &str = "Input";

/// The registry actions the root handles before a library opens (Help opens the site, the keys are static text; Esc
/// closes them; the palette lists only static entries); the cheat-sheet lists only these then.
/// `library_actions_need_a_library` holds it to the dispatch tree.
pub const BEFORE_UNLOCK: &[&str] = &[
    "app.quit",
    "app.quick_hide",
    "app.panic",
    "app.help",
    "app.keys",
    "app.back",
    "app.palette",
];

/// Where an action belongs: its cheat-sheet group, and the screen the palette (M13) says it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Everywhere,
    Galleries,
    Pictures,
    Viewer,
    Downloads,
    /// "Selected items": what acts on the picked galleries or pictures.
    Selection,
    Duplicates,
}

impl Group {
    /// Every group, in the order the keys topic lists them.
    pub const ALL: [Group; 7] = [
        Group::Everywhere,
        Group::Galleries,
        Group::Pictures,
        Group::Selection,
        Group::Viewer,
        Group::Downloads,
        Group::Duplicates,
    ];

    /// Its heading in the cheat-sheet and the keys topic.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Group::Everywhere => "Everywhere",
            Group::Galleries => "Galleries",
            Group::Pictures => "In a gallery",
            Group::Viewer => "The viewer",
            Group::Downloads => "Downloads",
            Group::Selection => "Selected items",
            Group::Duplicates => "Duplicates",
        }
    }

    /// The screens an action of this group is for, unless its row names its own (`in [..]` in the table).
    #[must_use]
    pub const fn applies(self) -> &'static [ScreenKind] {
        match self {
            Group::Everywhere => &[ScreenKind::Library],
            Group::Galleries => &[ScreenKind::Galleries],
            Group::Pictures => &[ScreenKind::Gallery],
            Group::Viewer => &[ScreenKind::Viewer],
            Group::Downloads => &[ScreenKind::Downloads],
            Group::Selection => &[ScreenKind::Picking],
            Group::Duplicates => &[ScreenKind::Duplicates],
        }
    }
}

/// The screens where an action is relevant (M32 decision 8): `nothing_buried` measures how many clicks it takes to
/// reach it from each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenKind {
    /// Every screen with the sidebar: Galleries, a gallery, Downloads, Settings.
    Library,
    /// The galleries grid (Galleries, a collection, a smart folder).
    Galleries,
    /// The galleries grid with a search typed.
    Search,
    /// A gallery's pictures.
    Gallery,
    /// Either grid with something picked.
    Picking,
    /// The viewer over a gallery.
    Viewer,
    Downloads,
    /// The site definition editor.
    SiteEditor,
    Duplicates,
    /// Duplicates' compare view over one pair.
    Compare,
    Rules,
    /// The Plugins screen.
    Plugins,
    Trash,
    History,
    Log,
    /// The Find screen.
    Find,
    /// New pictures (M47 D2).
    NewPictures,
    /// The survey over 2 to 6 picked pictures (M47 C3).
    Survey,
    /// The plain viewer over a picture opened from the file manager (M48).
    Loose,
}

pub struct ActionDef {
    /// "viewer.next": the stable contract (saved keybindings and plugins name it); a rename needs a migration.
    pub id: &'static str,
    /// "Next picture": menus, tooltips, the palette.
    pub label: &'static str,
    /// One plain sentence: the cheat-sheet and the palette.
    pub description: &'static str,
    /// Default keystrokes in GPUI syntax ("right", "secondary-1").
    pub keys: &'static [&'static str],
    /// The key context the keys are bound in; `None` is everywhere.
    pub context: Option<&'static str>,
    pub group: Group,
    pub icon: Option<IconName>,
    /// It opens a dialog or a picker before anything happens (`Group + dialog` in the table): its label ends in
    /// `…` (the copy lint, `copy_ellipsis_for_dialogs`).
    pub opens_dialog: bool,
    /// Where it is relevant: its group's screens (`Group::applies`), or its row's own `in [..]`.
    pub applies: &'static [ScreenKind],
    /// The dispatch path: `window.dispatch_action((def.make)(), cx)`.
    pub make: fn() -> Box<dyn Action>,
}

/// One row per action.
macro_rules! table {
    ($($(#[$attr:meta])* $id:literal => $action:expr, $group:ident $(+ $dialog:ident)? $(in [$($at:ident),+])?, $context:expr, [$($key:literal),*], $icon:expr,
       $label:literal, $description:literal;)*) => {
        pub static ACTIONS: &[ActionDef] = &[$($(#[$attr])* ActionDef {
            id: $id,
            label: $label,
            description: $description,
            keys: &[$($key),*],
            context: $context,
            group: Group::$group,
            icon: $icon,
            opens_dialog: table!(@dialog $($dialog)?),
            applies: table!(@applies $group $([$($at),+])?),
            make: || Box::new($action),
        }),*];
    };
    (@dialog dialog) => { true };
    (@dialog) => { false };
    (@applies $group:ident [$($at:ident),+]) => { &[$(ScreenKind::$at),+] };
    (@applies $group:ident) => { Group::$group.applies() };
}

const V: Option<&str> = Some(VIEWER);
const G: Option<&str> = Some(GRID);
const P: Option<&str> = Some(PICTURES);
const S: Option<&str> = Some(SMART_FOLDER);
const D: Option<&str> = Some(DUPLICATES);
const C: Option<&str> = Some(COMPARE);
const SV: Option<&str> = Some(SURVEY);
const E: Option<&str> = Some(crate::site_editor::SITE_EDITOR);
const VS: Option<&str> = Some(VIEWER_STRIP);
const T: Option<&str> = Some(TRASH);
const FL: Option<&str> = Some(FIND_LIST);
const L: Option<&str> = Some(LOOSE);

table! {
    "app.quit" => Quit, Everywhere, None, ["secondary-q"], None,
        "Quit", "Closes Mezzotint.";
    // its key is the owner's choice in Settings, bound by `hide_bindings`
    "app.quick_hide" => QuickHide, Everywhere, None, [], Some(IconName::MonitorOff),
        "Hide now", "Covers the window at once, until the same key brings it back.";
    "app.go_galleries" => GoGalleries, Everywhere, None, ["secondary-1"], Some(IconName::Images),
        "Galleries", "Shows every gallery in the library.";
    "app.go_home" => GoHome, Everywhere, None, [], Some(IconName::House),
        "Home", "Shows what to look at next: where you left off, what's new and a surprise.";
    "app.go_new" => GoNew, Everywhere, None, [], Some(IconName::Inbox),
        "New pictures", "Shows the pictures you haven't opened yet from the last 30 days.";
    "app.go_starred" => GoStarred, Everywhere, None, ["secondary-2"], Some(IconName::Star),
        "Starred", "Shows every starred picture.";
    "app.go_downloads" => GoDownloads, Everywhere, None, ["secondary-3"], Some(IconName::Download),
        "Downloads", "Shows the downloads and the box for gallery addresses.";
    "app.settings" => OpenSettings, Everywhere, None, ["secondary-,"], Some(IconName::Settings),
        "Settings", "Opens Settings.";
    // in the root's context: Alt+Left and Cmd+[ are a text field's own keys too, and the field is deeper, so it keeps them
    "app.go_back" => GoBack, Everywhere, Some(ROOT), ["alt-left", "secondary-["], Some(IconName::ArrowLeft),
        "Go back", "Goes back to the screen you were on before.";
    "app.go_forward" => GoForward, Everywhere, Some(ROOT), ["alt-right", "secondary-]"], Some(IconName::ArrowRight),
        "Go forward", "Goes forward again after Go back.";
    "app.help" => Help, Everywhere, None, ["f1"], Some(IconName::CircleQuestionMark),
        "Help", "Opens the guide on Mezzotint's website, in your browser.";
    "app.keys" => ShowKeys, Everywhere, None, ["?", "shift-/"], None,
        "Keyboard shortcuts", "Shows the keys and what they do.";
    // its handler is drawn only while there is something to close (the cheat-sheet, the Tours card, a tour), so
    // elsewhere Esc goes on to the screen's own use of it
    "app.back" => Back, Everywhere, None, ["escape"], None,
        "Close or go back", "Closes the list of keys, the tours or a tour.";
    "app.toggle_blur" => ToggleBlur, Everywhere, None, [], Some(IconName::Eye),
        "Blur thumbnails", "Blurs thumbnails until you point at one, or stops blurring them.";
    // secondary only: plain `+`, `-` and `0` are the viewer's (slideshow speed, ratings); `+` is shift-= on most
    // layouts, so both spellings are bound
    "app.zoom_in" => ZoomIn, Everywhere, None, ["secondary-=", "secondary-+", "secondary-shift-="], None,
        "Zoom in", "Makes everything in the window bigger.";
    "app.zoom_out" => ZoomOut, Everywhere, None, ["secondary--"], None,
        "Zoom out", "Makes everything in the window smaller.";
    "app.zoom_reset" => ZoomReset, Everywhere, None, ["secondary-0"], None,
        "Actual size", "Sets the window's zoom back to 100%.";
    "app.open_help" => OpenHelp::default(), Everywhere, None, [], None,
        "Open a guide page", "Opens one page of the guide in your browser.";
    "app.tours" => Tours, Everywhere + dialog, None, [], None,
        "Take a tour…", "Lists the tours, which walk you through Mezzotint a control at a time.";
    "help.start_tour" => StartTour::default(), Everywhere, None, [], None,
        "Take the tour", "Walks you through one part of Mezzotint, a control at a time.";

    "galleries.search" => FocusSearch, Galleries, None, ["secondary-f"], Some(IconName::Search),
        "Search galleries", "Puts the cursor in the galleries search.";
    "galleries.play_all" => PlayAll, Galleries, None, [], Some(IconName::Play),
        "Play all", "Plays a slideshow of every gallery.";
    "galleries.select" => StartSelect, Galleries, None, [], Some(IconName::SquareCheck),
        "Select galleries", "Starts picking galleries to play.";
    "galleries.leave_select" => LeaveSelect, Galleries, Some(GALLERIES), ["escape"], None,
        "Stop selecting", "Stops picking galleries.";

    "pictures.starred_only" => StarredOnly, Pictures, None, [], Some(IconName::Star),
        "Starred only", "Shows only the starred pictures of the grid on screen, or all of them again.";
    "pictures.search" => SearchPictures, Pictures, P, ["secondary-f"], Some(IconName::Search),
        "Search pictures", "Puts the cursor in the pictures search.";
    "galleries.show_pictures" => ShowPictures, Galleries in [Search], None, [], Some(IconName::Images),
        "Show pictures", "Shows every picture in the library that the galleries search matches.";

    "downloads.paste" => FocusAddresses, Downloads, None, ["secondary-l"], None,
        "Paste addresses", "Puts the cursor in the box for gallery addresses.";

    "viewer.prev" => Prev, Viewer, V, ["left"], None,
        "Previous picture", "Shows the previous picture.";
    "viewer.next" => Next, Viewer, V, ["right"], None,
        "Next picture", "Shows the next picture.";
    "viewer.first" => First, Viewer, V, ["home"], None,
        "First picture", "Goes to the first picture.";
    "viewer.last" => Last, Viewer, V, ["end"], None,
        "Last picture", "Goes to the last picture.";
    "viewer.prev_gallery" => PrevGallery, Viewer, V, ["shift-left"], None,
        "Previous gallery", "Goes to the previous gallery's first picture, in a gallery's viewer.";
    "viewer.next_gallery" => NextGallery, Viewer, V, ["shift-right"], None,
        "Next gallery", "Goes to the next gallery's first picture, in a gallery's viewer.";
    "viewer.cycle_fit" => CycleFit, Viewer, V, ["f"], None,
        "Fit, fill or 1:1", "Fits the picture in the window, fills the window, or shows it at its own size.";
    "viewer.star" => Star, Viewer, V, ["p"], Some(IconName::Star),
        "Star", "Stars the picture, or unstars it.";
    "viewer.details" => Details, Viewer, V, ["i"], Some(IconName::Info),
        "Picture details", "Shows or hides the picture's details.";
    "viewer.fullscreen" => Fullscreen, Viewer, V, ["shift-f"], Some(IconName::Maximize),
        "Full screen", "Turns full screen on or off.";
    "viewer.hide_controls" => HideControls, Viewer, V, ["h"], None,
        "Hide controls", "Hides or shows the controls, and moving with the keys leaves them hidden.";
    "viewer.sidebar" => ToggleSidebar, Viewer, V, ["b"], None,
        "Sidebar", "Shows or hides the sidebar beside the viewer.";
    "viewer.escape" => Escape, Viewer, V, ["escape"], None,
        "Back", "Closes a panel or the list of keys, zooms out, or closes the viewer.";
    "viewer.play_pause" => PlayPause, Viewer, V, ["space"], Some(IconName::Play),
        "Play or pause", "Plays or pauses the slideshow.";
    "viewer.faster" => Faster, Viewer, V, ["]", "+", "shift-="], None,
        "Faster", "Makes the slideshow faster.";
    "viewer.slower" => Slower, Viewer, V, ["[", "-"], None,
        "Slower", "Makes the slideshow slower.";
    "viewer.next_transition" => NextTransition, Viewer, V, ["t"], None,
        "Next transition", "Switches to the slideshow's next transition.";
    "viewer.toggle_loop" => ToggleLoop, Viewer, V, ["l"], Some(IconName::Repeat),
        "Loop", "Turns looping on or off.";
    "viewer.toggle_shuffle" => ToggleShuffle, Viewer, V, ["s"], Some(IconName::Shuffle),
        "Shuffle", "Shuffles the pictures, or puts them back in gallery order.";

    "about.open" => OpenAbout, Everywhere, None, [], Some(IconName::Info),
        "Show version and licences", "Shows the version, the build and the licences, in Settings.";
    "about.copy_details" => CopyDetails, Everywhere, None, [], Some(IconName::Copy),
        "Copy details", "Copies the version, build, target and packaging for a bug report; never a path.";
    "about.show_tips" => ShowTips, Everywhere, None, [], None,
        "Show tips again", "Shows each screen's first-time tip again the next time you open it.";
    "about.check_updates" => CheckUpdates, Everywhere, None, [], None,
        "Check for updates now", "Asks GitHub for the latest release now; nothing is downloaded.";
    "about.release_notes" => ReleaseNotes, Everywhere, None, [], Some(IconName::ExternalLink),
        "Open release notes", "Opens the newer release's page in your browser.";
    "app.palette" => Palette, Everywhere, None, ["secondary-k"], Some(IconName::Search),
        "Find anything", "Finds an action, a gallery or a smart folder by typing.";
    "app.go_trash" => GoTrash, Everywhere, None, ["secondary-4"], Some(IconName::Trash),
        "Trash", "Shows what was moved to the Trash, to get it back within 30 days.";
    "app.go_sites" => GoSites, Everywhere, None, [], Some(IconName::Link),
        "Sites", "Shows the site definitions, a Test of an address, and how each site's downloads went.";
    "app.go_history" => GoHistory, Everywhere, None, [], Some(IconName::Clock),
        "History", "Shows every address you downloaded, found galleries on or watched, newest first, with how it went.";
    "history.clear" => ClearHistory, Everywhere + dialog in [History], None, [], Some(IconName::Trash),
        "Clear history…", "Removes the addresses History lists from the disk, every site's or one site's, after asking.";
    "app.go_log" => GoLog, Everywhere, None, [], Some(IconName::ScrollText),
        "Log", "Shows what each download and Find read did, a step at a time, newest first.";
    "log.copy" => CopyLog, Everywhere in [Log], None, [], Some(IconName::Copy),
        "Copy for a bug report", "Copies the steps the Log shows, every address replaced by a placeholder.";
    "log.clear" => ClearLog, Everywhere in [Log], None, [], Some(IconName::Trash),
        "Clear log", "Removes the steps the Log lists, every download's or the one shown; downloads stay.";
    "downloads.find_screen" => OpenFind, Everywhere, None, [], Some(IconName::Search),
        "Find galleries", "Shows the galleries your favourites folders and organizers point at, to tick and download.";
    "find.tick" => FindTick, Everywhere in [Find], FL, ["space"], None,
        "Tick or untick", "Ticks the gallery the keyboard is on in Find, or unticks it.";
    "find.tick_shown" => FindTickShown, Everywhere in [Find], FL, ["secondary-a"], None,
        "Tick all shown", "Ticks every gallery Find shows now; the filters hide nothing from Download.";
    "find.untick_shown" => FindUntickShown, Everywhere in [Find], FL, ["secondary-shift-a"], None,
        "Untick all shown", "Unticks every gallery Find shows now.";
    "find.download" => FindDownload, Everywhere in [Find], FL, ["secondary-enter"], Some(IconName::Download),
        "Download ticked", "Queues every ticked gallery in Find, shown or not; the reads still going carry on.";
    "edit.undo" => Undo, Everywhere, None, ["secondary-z"], Some(IconName::Undo),
        "Undo", "Takes back the last change.";
    "edit.redo" => Redo, Everywhere, None, ["secondary-shift-z"], Some(IconName::Redo),
        "Redo", "Makes the change you took back again.";
    "galleries.select_all" => SelectAllGalleries, Galleries, Some(GALLERIES), ["secondary-a"], None,
        "Select all galleries", "Picks every gallery shown, or none when all were picked.";
    "galleries.play_selected" => PlaySelected, Galleries in [Picking], None, [], Some(IconName::Play),
        "Play selected", "Plays a slideshow of the picked galleries.";
    "pictures.select" => SelectPictures, Pictures, None, [], Some(IconName::SquareCheck),
        "Select pictures", "Starts picking pictures.";
    "pictures.select_all" => SelectAllPictures, Pictures, P, ["secondary-a"], None,
        "Select all pictures", "Picks every picture shown, or none when all were picked.";
    "pictures.leave_select" => LeavePictureSelect, Pictures, P, ["escape"], None,
        "Stop selecting", "Stops picking pictures.";
    "selection.star" => StarSelected, Selection, None, [], Some(IconName::Star),
        "Star", "Stars the picked pictures or galleries.";
    "selection.unstar" => UnstarSelected, Selection, None, [], None,
        "Unstar", "Unstars the picked pictures or galleries.";
    "selection.toggle_star" => ToggleStarSelected, Selection, G, ["s"], None,
        "Star or unstar", "Stars the picked pictures or galleries, or unstars them when every one is starred.";
    "selection.set_aside" => SetAsideSelected, Selection, G, ["delete", "backspace"], Some(IconName::Trash),
        "Move to Trash", "Moves the picked items to the Trash, where they wait 30 days.";
    "selection.open_source" => OpenSourceSelected, Selection, None, [], Some(IconName::ExternalLink),
        "Open the source page", "Opens the web page the picked item came from in your browser.";
    "viewer.set_aside" => SetAsideShown, Viewer, V, ["delete", "backspace"], Some(IconName::Trash),
        "Move to Trash", "Moves the picture to the Trash, where it waits 30 days.";
    "viewer.open_source" => OpenSourceShown, Viewer, V, [], Some(IconName::ExternalLink),
        "Open the source page", "Opens the web page the picture came from in your browser.";
    "viewer.menu" => OpenMenu, Viewer, V, ["shift-f10"], None,
        "Picture menu", "Opens the picture's menu, to choose from it with the arrow keys and Enter.";
    "grid.filter" => ToggleFilter, Galleries, None, [], Some(IconName::Funnel),
        "Filter", "Shows or hides the filter bar under the search, on Galleries and on a grid of pictures.";
    "pictures.like_this" => LikeThisSelected, Pictures in [Picking], None, [], Some(IconName::Images),
        "More like this", "Shows the pictures that look most like the picked one.";
    "viewer.like_this" => LikeThisShown, Viewer, V, ["m"], Some(IconName::Images),
        "More like this", "Shows the pictures that look most like this one.";
    "pictures.go_gallery" => GoGallerySelected, Pictures in [Picking], None, [], Some(IconName::FolderOpen),
        "Go to gallery", "Opens the picked picture's gallery with the picture in view, from a list of many galleries.";
    "viewer.go_gallery" => GoGalleryShown, Viewer, V, [], Some(IconName::FolderOpen),
        "Go to gallery", "Closes the viewer and opens the picture's gallery with the picture in view.";
    "viewer.show_location" => ShowLocation, Viewer, V, [], None,
        "Show location", "Shows where the picture was taken, as text, until the next picture.";
    "app.go_duplicates" => GoDuplicates, Everywhere, None, [], Some(IconName::Copy),
        "Duplicates", "Shows near copies side by side, to keep the better one.";
    "duplicates.keep_left" => KeepLeft, Duplicates, D, ["1"], None,
        "Keep left", "Keeps the left picture and sets the right one aside.";
    "duplicates.keep_right" => KeepRight, Duplicates, D, ["2"], None,
        "Keep right", "Keeps the right picture and sets the left one aside.";
    "duplicates.keep_both" => KeepBoth, Duplicates, D, ["3"], None,
        "Keep both", "Keeps both pictures and goes to the next pair; no later find lists them.";
    "duplicates.keep_bigger" => KeepBigger, Duplicates + dialog, D, [], None,
        "Keep all the bigger ones…",
        "Moves the smaller picture of every pair at least so alike to the Trash, after asking how alike.";
    "duplicates.not_same" => NotSame, Duplicates, D, ["n"], None,
        "Not the same", "Marks the pair as different pictures, so it isn't shown again.";
    "duplicates.show_settled" => ShowSettled, Duplicates, D, [], None,
        "Show pairs settled before", "Lists the pairs you marked as not the same or kept both, to look at again.";
    "duplicates.undo_choice" => UndoChoice, Duplicates, D, [], None,
        "Undo this choice", "Takes back Keep both or Not the same for the pair shown, whenever it was made.";
    "duplicates.compare" => Compare, Duplicates, D, ["c"], None,
        "Compare", "Opens the pair at full size to compare side by side or one over the other.";
    // in the screen's own context, never a field's: the strip and the pair hold no text field
    "duplicates.prev" => PrevPair, Duplicates, D, ["up"], None,
        "Previous pair", "Shows the pair above it in the strip.";
    "duplicates.next" => NextPair, Duplicates, D, ["down"], None,
        "Next pair", "Shows the pair below it in the strip.";
    "compare.mode" => CompareMode, Duplicates in [Compare], C, ["o"], None,
        "Side by side or overlay", "Switches the compare view between side by side and one over the other.";
    "compare.split" => CompareSplit, Duplicates in [Compare], C, [], None,
        "Split", "Shows the two pictures one over the other with a split line to drag.";
    "compare.fade" => CompareFade, Duplicates in [Compare], C, [], None,
        "Fade", "Shows the right picture faded over the left one.";
    "compare.fade_less" => FadeLess, Duplicates in [Compare], C, ["["], None,
        "Fade less", "Shows less of the right picture in Fade.";
    "compare.fade_more" => FadeMore, Duplicates in [Compare], C, ["]"], None,
        "Fade more", "Shows more of the right picture in Fade.";
    "compare.blink" => Blink, Duplicates in [Compare], C, ["space"], None,
        "Flip while held", "Shows the other picture whole for as long as the key is held.";
    "compare.back" => CompareBack, Duplicates in [Compare], C, ["escape"], None,
        "Back to the pairs", "Closes the compare view and goes back to the pair.";
    "looks.similar_colour" => SimilarColour, Galleries, None, [], Some(IconName::Blend),
        "Find this colour",
        "Shows the pictures mostly the colour picked beside the search or one close to it, the colour itself first.";
    "galleries.import" => ImportFolder, Galleries, None, [], Some(IconName::FolderInput),
        "Import a folder", "Copies a folder of pictures into the library as new galleries.";
    "galleries.export" => ExportSelected, Selection + dialog, None, [], Some(IconName::FolderOutput),
        "Export…", "Copies the picked galleries out of the library as a folder, a ZIP or a CBZ.";
    "tags.accept_suggestion" => AcceptSuggestion::default(), Selection, None, [], Some(IconName::Plus),
        "Add suggested tag", "Adds a tag Search by look suggests from what is in the picture.";
    "tags.dismiss_suggestion" => DismissSuggestion::default(), Selection, None, [], Some(IconName::Close),
        "Dismiss suggestion", "Hides a suggested tag for the picture until Mezzotint closes or locks.";
    "selection.tag" => TagSelected, Selection + dialog, G, ["t"], Some(IconName::Tag),
        "Tag…", "Adds tags to the picked galleries or pictures, or takes them off.";
    // `t` is the slideshow's next transition in the viewer
    "viewer.tag" => TagShown, Viewer + dialog, V, ["shift-t"], Some(IconName::Tag),
        "Tag…", "Adds tags to the picture, or takes them off.";
    "gallery.edit_note" => EditNote, Pictures, P, ["n"], Some(IconName::StickyNote),
        "Edit note", "Writes the gallery's note, or changes it.";
    "gallery.export" => ExportGallery, Pictures + dialog, P, [], Some(IconName::FolderOutput),
        "Export gallery…", "Copies this gallery out of the library as a folder, a ZIP or a CBZ.";
    "gallery.make_collages" => MakeCollages, Pictures + dialog in [Gallery, Picking], None, [], Some(IconName::LayoutDashboard),
        "Make collages…", "Lays this gallery's pictures out as new pictures, in a new gallery beside it.";
    "pictures.set_cover" => SetCoverSelected, Pictures in [Picking], None, [], Some(IconName::Image),
        "Use as cover", "Shows the picked picture on its gallery's card.";
    "gallery.auto_cover" => AutoCover, Pictures in [Gallery], None, [], Some(IconName::Image),
        "Use the automatic cover", "Takes back the cover you chose: the gallery's card shows its first picture.";
    "gallery.reset_order" => ResetOrder, Pictures in [Gallery], None, [], Some(IconName::Undo),
        "Reset the picture order", "Takes back the order you arranged by hand: Gallery order is the site's again.";
    "viewer.set_cover" => SetCoverShown, Viewer, V, [], Some(IconName::Image),
        "Use as cover", "Shows this picture on its gallery's card.";
    "galleries.rename" => RenameGallery, Selection + dialog, Some(GALLERIES), ["f2"], Some(IconName::Pencil),
        "Rename…", "Changes the picked gallery's title (its folder keeps its name).";
    "galleries.merge" => MergeGalleries, Selection + dialog, None, [], Some(IconName::Merge),
        "Merge into…", "Moves every picture of the picked galleries into another gallery, as one.";
    "gallery.repair" => RepairGallery, Selection, None, [], Some(IconName::RefreshCw),
        "Repair", "Downloads what the picked gallery is missing from its source: pictures that failed or were lost \
        on disk, never ones in the Trash.";
    "pictures.go_through" => GoThrough, Pictures in [Gallery, Picking, NewPictures], None, [], Some(IconName::ListChecks),
        "Go through one by one",
        "Shows the pictures one at a time to keep, star, rate, tag or move to the Trash, then makes every change at \
        once, with one undo.";
    "pictures.compare" => ComparePicked, Pictures in [Picking], None, [], Some(IconName::LayoutGrid),
        "Compare", "Shows the picked pictures side by side, zoomed together, to choose between them.";
    "survey.remove_1" => SurveyRemove { at: 0 }, Pictures in [Survey], SV, ["1"], Some(IconName::Close),
        "Remove picture 1", "Takes the picture out of the comparison (it stays in the library).";
    "survey.remove_2" => SurveyRemove { at: 1 }, Pictures in [Survey], SV, ["2"], Some(IconName::Close),
        "Remove picture 2", "Takes the picture out of the comparison (it stays in the library).";
    "survey.remove_3" => SurveyRemove { at: 2 }, Pictures in [Survey], SV, ["3"], Some(IconName::Close),
        "Remove picture 3", "Takes the picture out of the comparison (it stays in the library).";
    "survey.remove_4" => SurveyRemove { at: 3 }, Pictures in [Survey], SV, ["4"], Some(IconName::Close),
        "Remove picture 4", "Takes the picture out of the comparison (it stays in the library).";
    "survey.remove_5" => SurveyRemove { at: 4 }, Pictures in [Survey], SV, ["5"], Some(IconName::Close),
        "Remove picture 5", "Takes the picture out of the comparison (it stays in the library).";
    "survey.remove_6" => SurveyRemove { at: 5 }, Pictures in [Survey], SV, ["6"], Some(IconName::Close),
        "Remove picture 6", "Takes the picture out of the comparison (it stays in the library).";
    // in the survey's own context: Enter is a text field's key too
    "survey.done" => SurveyDone, Pictures in [Survey], SV, ["escape", "enter"], None,
        "Done", "Closes the comparison; the pictures still in it stay picked.";
    "survey.trash_others" => SurveyTrashOthers, Pictures in [Survey], SV, [], Some(IconName::Trash),
        "Move the others to the Trash", "Moves the pictures taken out of the comparison to the Trash.";
    // the plain viewer's own keys, in its context: it holds no library, so the viewer's rows don't reach it
    "loose.prev" => LoosePrev, Viewer in [Loose], L, ["left"], Some(IconName::ChevronLeft),
        "Previous picture in the folder", "Shows the previous picture in this folder.";
    "loose.next" => LooseNext, Viewer in [Loose], L, ["right"], Some(IconName::ChevronRight),
        "Next picture in the folder", "Shows the next picture in this folder.";
    "loose.first" => LooseFirst, Viewer in [Loose], L, ["home"], None,
        "First picture in the folder", "Shows the first picture in this folder.";
    "loose.last" => LooseLast, Viewer in [Loose], L, ["end"], None,
        "Last picture in the folder", "Shows the last picture in this folder.";
    "loose.zoom" => LooseZoom, Viewer in [Loose], L, ["f"], Some(IconName::Maximize2),
        "Fit or actual size", "Switches between fitting the window and the picture's own size.";
    "loose.import" => LooseImport, Viewer in [Loose], L, [], Some(IconName::FolderInput),
        "Import this folder", "Opens Import with this picture's folder; nothing is copied until you press Import.";
    "loose.close" => LooseClose, Viewer in [Loose], L, ["escape"], Some(IconName::Close),
        "Close the picture", "Closes the picture and goes back to where you were.";
    // in the viewer's own context: Enter is a text field's key too
    "viewer.keep" => KeepShown, Viewer, V, ["enter"], Some(IconName::Check),
        "Keep", "Keeps the picture and shows the next, while going through one by one.";
    // not an Edit: seen marks are history (ADR 0017), so it has no undo
    "pictures.mark_seen" => MarkAllSeen, Pictures in [NewPictures], None, [], Some(IconName::CheckCheck),
        "Mark all as seen", "Marks every picture on New pictures as seen, so they leave the list.";
    "pictures.split" => SplitPictures, Selection + dialog, None, [], Some(IconName::Split),
        "Move to new gallery…", "Moves the picked pictures into a new gallery of their own.";
    "collections.new" => NewCollection, Everywhere, None, [], Some(IconName::Plus),
        "New collection", "Makes a new collection in the sidebar, to keep galleries together.";
    "collections.add" => AddToCollection, Selection + dialog, None, [], Some(IconName::FolderPlus),
        "Add to collection…", "Adds the picked galleries to a collection, or to a new one.";
    "collections.remove" => RemoveFromCollection, Selection, None, [], Some(IconName::FolderMinus),
        "Remove from collection", "Takes the picked galleries out of the collection on screen.";
    "collections.open" => OpenCollection::default(), Everywhere, None, [], Some(IconName::Folder),
        "Open collection", "Shows the galleries of a collection.";
    "collections.rename" => RenameCollection::default(), Everywhere, None, [], None,
        "Rename", "Renames a collection in the sidebar.";
    "collections.delete" => DeleteCollection::default(), Everywhere, None, [], Some(IconName::Trash),
        "Delete", "Deletes a collection, not its galleries (it undoes).";
    "selection.rate_0" => RateSelected { stars: 0 }, Selection, G, ["0"], None,
        "Clear rating", "Takes the rating off the picked galleries or pictures.";
    "selection.rate_1" => RateSelected { stars: 1 }, Selection, G, ["1"], None,
        "Rate 1 star", "Rates the picked galleries or pictures 1 star.";
    "selection.rate_2" => RateSelected { stars: 2 }, Selection, G, ["2"], None,
        "Rate 2 stars", "Rates the picked galleries or pictures 2 stars.";
    "selection.rate_3" => RateSelected { stars: 3 }, Selection, G, ["3"], None,
        "Rate 3 stars", "Rates the picked galleries or pictures 3 stars.";
    "selection.rate_4" => RateSelected { stars: 4 }, Selection, G, ["4"], None,
        "Rate 4 stars", "Rates the picked galleries or pictures 4 stars.";
    "selection.rate_5" => RateSelected { stars: 5 }, Selection, G, ["5"], None,
        "Rate 5 stars", "Rates the picked galleries or pictures 5 stars.";
    "viewer.rate_0" => RateShown { stars: 0 }, Viewer, V, ["0"], None,
        "Clear rating", "Takes the picture's rating off.";
    "viewer.rate_1" => RateShown { stars: 1 }, Viewer, V, ["1"], None,
        "Rate 1 star", "Rates the picture 1 star.";
    "viewer.rate_2" => RateShown { stars: 2 }, Viewer, V, ["2"], None,
        "Rate 2 stars", "Rates the picture 2 stars.";
    "viewer.rate_3" => RateShown { stars: 3 }, Viewer, V, ["3"], None,
        "Rate 3 stars", "Rates the picture 3 stars.";
    "viewer.rate_4" => RateShown { stars: 4 }, Viewer, V, ["4"], None,
        "Rate 4 stars", "Rates the picture 4 stars.";
    "viewer.rate_5" => RateShown { stars: 5 }, Viewer, V, ["5"], None,
        "Rate 5 stars", "Rates the picture 5 stars.";
    "selection.colour_label" => ColourLabelSelected, Selection + dialog, G, ["l"], Some(IconName::Palette),
        "Set colour label…", "Gives the picked galleries a colour label, or takes it off.";
    "settings.clear_seen" => ClearSeen, Everywhere, None, [], None,
        "Clear what I've seen",
        "Forgets which galleries and pictures you have opened, and where you were in each, after asking.";
    "app.start_over" => StartOver, Everywhere + dialog, None, [], None,
        "Start over…", "Removes what Mezzotint made for this library and starts afresh.";
    // Zed's and VS Code's key; everywhere but the viewer, whose `B` (`viewer.sidebar`) brings it back for one viewing
    "app.toggle_sidebar" => FoldSidebar, Everywhere, None, ["secondary-b"], Some(IconName::PanelLeftClose),
        "Fold the sidebar", "Folds the sidebar away so the screen takes the whole window, or brings it back.";
    "app.menu" => AppMenu, Everywhere, None, ["f10"], Some(IconName::Menu),
        "Menu", "Opens every command by menu, as a Mac's menu bar has them (a Mac has its menu bar instead).";
    "smart.new" => NewSmartFolder, Everywhere + dialog, None, [], Some(IconName::Plus),
        "New smart folder…", "Makes a smart folder in the sidebar, which fills itself from conditions.";
    "smart.open" => OpenSmartFolder::default(), Everywhere, None, [], Some(IconName::Funnel),
        "Open smart folder", "Shows what a smart folder's conditions match now, where it was made.";
    "smart.rename" => RenameSmartFolder::default(), Everywhere + dialog, S, ["f2"], None,
        "Rename…", "Renames a smart folder (the one the keyboard is on in the sidebar).";
    "smart.edit" => EditSmartFolder::default(), Everywhere + dialog, None, [], None,
        "Edit conditions…", "Changes the conditions a smart folder fills itself from.";
    "smart.delete" => DeleteSmartFolder::default(), Everywhere, S, ["delete"], Some(IconName::Trash),
        "Delete", "Deletes a smart folder (the one the keyboard is on in the sidebar), not its galleries (it undoes).";
    "library.statistics" => ShowStatistics, Everywhere, None, [], Some(IconName::ChartPie),
        "Library overview",
        "Shows where the library came from, site by site, with its numbers, largest galleries and growth.";
    "rules.open" => OpenRules, Everywhere, None, [], Some(IconName::Repeat),
        "Rules", "Shows the rules that tag, rate, label or file galleries as they arrive.";
    "rules.new" => NewRule, Everywhere + dialog, None, [], Some(IconName::Plus),
        "New rule…", "Makes a rule: when galleries arrive, what they must match, and what to do to them.";
    "rules.run_now" => RunRuleNow::default(), Everywhere in [Rules], None, [], Some(IconName::Play),
        "Run now", "Runs a rule over every gallery it matches now, as one step Undo takes back.";
    "rules.toggle" => ToggleRule::default(), Everywhere in [Rules], None, [], None,
        "Turn on or off", "Turns a rule on or off; an off rule does nothing to arriving galleries.";
    "rules.delete" => DeleteRule::default(), Everywhere in [Rules], None, [], Some(IconName::Trash),
        "Delete", "Deletes a rule, not what it did (it undoes).";
    "trash.delete_now" => DeleteNow::default(), Everywhere + dialog in [Trash], None, [], Some(IconName::Trash),
        "Delete now…", "Deletes a gallery or picture in the Trash for good, after asking, without waiting 30 days.";
    "trash.empty" => EmptyTrash, Everywhere + dialog in [Trash], None, [], Some(IconName::Trash),
        "Empty the Trash…", "Deletes everything the Trash lists for good, after asking, without waiting 30 days.";
    "trash.select_all" => SelectAllTrash, Everywhere in [Trash], T, ["secondary-a"], None,
        "Select all in the Trash", "Ticks everything the Trash lists, or nothing when all were ticked.";
    "trash.restore_picked" => RestorePicked, Everywhere in [Trash], T, [], Some(IconName::Undo),
        "Restore selected", "Puts the ticked galleries and pictures back where they were, as one step to undo.";
    "trash.delete_picked" => DeletePicked, Everywhere + dialog in [Trash], T, [], Some(IconName::Trash),
        "Delete selected for good…", "Deletes the ticked galleries and pictures for good, after asking, without waiting 30 days.";
    "trash.clear_picks" => ClearTrashPicks, Everywhere in [Trash], T, ["escape"], None,
        "Clear selection", "Unticks everything in the Trash.";
    #[cfg(feature = "plugins")]
    "app.plugins" => OpenPlugins, Everywhere, None, [], Some(IconName::Puzzle),
        "Plugins", "Shows the installed plugins and what each may do, and installs one from a file.";
    #[cfg(feature = "plugins")]
    "plugins.install" => InstallPlugin, Everywhere + dialog, None, [], Some(IconName::Plus),
        "Install from file…", "Picks a plugin file (.wasm) and shows what it asks for before anything is installed.";
    #[cfg(feature = "plugins")]
    "plugins.remove" => RemovePlugin::default(), Everywhere in [Plugins], None, [], Some(IconName::Trash),
        "Remove", "Removes an installed plugin and its grants, after asking; your galleries stay as they are.";
    #[cfg(feature = "plugins")]
    "plugins.toggle" => TogglePlugin::default(), Everywhere in [Plugins], None, [], None,
        "Turn on or off", "Turns an installed plugin on or off; an off plugin never runs.";
    #[cfg(feature = "plugins")]
    "plugins.revoke_host" => RevokeHost::default(), Everywhere in [Plugins], None, [], None,
        "Revoke a site", "Takes back one site a plugin may read pages from; it is asked again only by an update.";
    #[cfg(feature = "plugins")]
    "plugins.directory" => OpenDirectory, Everywhere, None, [], Some(IconName::Puzzle),
        "Plugin directory", "Shows the plugins the Mezzotint plugin directory lists; nothing is fetched until you ask.";
    #[cfg(feature = "plugins")]
    "plugins.directory_refresh" => DirectoryRefresh, Everywhere in [Plugins], None, [], None,
        "Check the plugin directory", "Fetches the plugin directory's signed list now; it is never fetched by itself.";
    #[cfg(feature = "plugins")]
    "plugins.install_from_directory" => InstallFromDirectory::default(), Everywhere in [Plugins], None, [], Some(IconName::Plus),
        "Install from the directory", "Fetches a listed plugin, checks it against the signed list and shows the install card.";
    #[cfg(feature = "plugins")]
    "plugins.cancel" => CancelPlugin, Everywhere in [Plugins], None, [], None,
        "Stop the plugin", "Stops the plugin running now; nothing it did is kept.";
    // the slot the right-click menus expand to each on plugin's actions (granted `ui.menu`); never a row itself
    #[cfg(feature = "plugins")]
    "plugins.actions" => crate::plugin_menus::RunPluginAction::default(), Everywhere, None, [], Some(IconName::Puzzle),
        "Plugin actions", "Runs a plugin's action on the picked pictures or galleries.";
    #[cfg(feature = "plugins")]
    "library.import_from" => ImportFrom, Everywhere + dialog, None, [], Some(IconName::FolderOpen),
        "Import from…", "Imports from a folder, or with a plugin's importer, from a folder or file you pick.";
    #[cfg(feature = "plugins")]
    "library.export_to" => ExportTo, Everywhere + dialog, None, [], None,
        "Export to…", "Exports the picked galleries (or all of them) as a folder, or with a plugin's exporter.";
    "library.switch" => SwitchLibrary, Everywhere + dialog, None, [], Some(IconName::FolderOpen),
        "Switch library…", "Closes this library and opens another folder you pick (Cancel keeps this one open).";
    "library.open_rebuild" => OpenRebuild, Everywhere + dialog, None, [], Some(IconName::FolderInput),
        "Open rebuild file…", "Reads a rebuild file, shows what it holds, then downloads its galleries again.";
    "sites.new" => NewSite, Downloads, None, [], Some(IconName::Plus),
        "New definition", "Opens the definition editor on a new site definition.";
    "sites.import" => ImportSite, Downloads + dialog, None, [], None,
        "Import a definition…", "Picks a definition file someone shared and shows what it reads before adding it.";
    "editor.test" => TestSite, Downloads in [SiteEditor], E, ["secondary-enter"], None,
        "Test the definition", "Reads up to three pages of the address with the definition being edited.";
    "editor.save" => SaveSite, Downloads in [SiteEditor], E, ["secondary-s"], None,
        "Save the definition", "Saves the definition being edited in your sites folder.";
    "editor.close" => CloseEditor, Downloads in [SiteEditor], E, ["escape"], None,
        "Close the editor", "Leaves the definition editor, asking first when its text isn't saved.";
    "downloads.open_list" => OpenAddressList, Downloads + dialog, None, [], Some(IconName::FileText),
        "Open a list of addresses…", "Reads a text file's web addresses into the list to pick from; nothing \
        downloads until you press Download.";
    "downloads.sign_in_help" => SignInHelp, Downloads + dialog, None, [], Some(IconName::KeyRound),
        "Set up sign-in…", "Shows how to bring your browser's sign-in to Mezzotint with a cookies.txt file.";
    "downloads.report_site" => ReportSite, Downloads + dialog, None, [], Some(IconName::Flag),
        "Report this site…", "Opens a GitHub issue filled in with what went wrong, every address replaced; nothing is \
        sent until you submit it there.";
    "downloads.watch" => WatchGallery::default(), Downloads, None, [], Some(IconName::Bell),
        "Watch", "Checks a downloaded gallery every day and downloads the pictures added to it.";
    "downloads.forget_folder" => ForgetFolder::default(), Downloads, None, [], Some(IconName::Close),
        "Remove from Read before", "Forgets a folder read before and what was read of it; Undo brings it back.";
    "address.open" => OpenAddress::default(), Everywhere in [Downloads, History, Log, Viewer], None, [],
        Some(IconName::ExternalLink),
        "Open in browser", "Opens the web address a row shows in your browser.";
    "address.copy" => CopyAddress::default(), Everywhere in [Downloads, History, Log, Viewer], None, [],
        Some(IconName::Copy),
        "Copy address", "Copies the web address a row shows, as text.";
    "downloads.clear_finished" => ClearFinished, Downloads, None, [], None,
        "Clear finished", "Takes finished downloads off the Recent list; their galleries and pictures stay.";
    "downloads.retry_all" => RetryAll, Downloads, None, [], Some(IconName::RefreshCw),
        "Retry all", "Tries every failed download and picture again at the usual pace; downloads waiting on a \
        site's check are left.";
    "viewer.anim_toggle" => AnimToggle, Viewer, V, ["k"], Some(IconName::CirclePause),
        "Pause or play the animation", "Pauses an animated picture, or plays it again.";
    "viewer.anim_prev" => AnimPrev, Viewer, V, [","], Some(IconName::StepBack),
        "Previous frame", "Pauses an animated picture and shows its previous frame.";
    "viewer.anim_next" => AnimNext, Viewer, V, ["."], Some(IconName::StepForward),
        "Next frame", "Pauses an animated picture and shows its next frame.";
    "viewer.rotate_cw" => RotateCw, Viewer, V, ["r"], Some(IconName::RotateCw),
        "Rotate right", "Turns the picture on screen a quarter turn clockwise, for now: the file is never changed.";
    "viewer.rotate_ccw" => RotateCcw, Viewer, V, ["shift-r"], Some(IconName::RotateCcw),
        "Rotate left", "Turns the picture on screen a quarter turn anticlockwise, for now: the file is never changed.";
    "viewer.flip" => FlipView, Viewer, V, ["x"], Some(IconName::FlipHorizontal2),
        "Flip", "Mirrors the picture on screen left to right, for now: the file is never changed.";
    "viewer.next_mode" => NextMode, Viewer, V, ["v"], Some(IconName::BookOpen),
        "Next view", "Shows one picture, two pages side by side, or every picture in one long strip, in turn.";
    "viewer.strip_down" => StripDown, Viewer, VS, ["down", "pagedown"], None,
        "Scroll down", "Scrolls the strip down most of a screen.";
    "viewer.strip_up" => StripUp, Viewer, VS, ["up", "pageup"], None,
        "Scroll up", "Scrolls the strip up most of a screen.";
    "gallery.continue" => ContinueGallery, Selection, None, [], None,
        "Continue where I was",
        "Opens the picked gallery's viewer at the picture you last looked at there, the way you looked at it.";
    "library.surprise" => Surprise, Everywhere, None, [], Some(IconName::Shuffle),
        "Surprise me", "Opens a gallery picked at random, more likely one you haven't seen yet.";
    // on a grid only: a text field's own Paste is deeper and wins there
    "library.paste" => PasteIn, Galleries in [Galleries, Gallery], G, ["secondary-v"], None,
        "Paste", "Adds the addresses on the clipboard to the arrivals panel, or a copied picture as a gallery.";
    "pictures.open" => OpenPicture, Pictures, P, ["enter"], None,
        "Open picture", "Opens the picture the keyboard is on in the viewer.";
    "selection.hide" => HideSelected, Selection, None, [], Some(IconName::EyeOff),
        "Hide", "Hides the picked galleries from every screen until you reveal them.";
    "selection.unhide" => UnhideSelected, Selection, None, [], Some(IconName::Eye),
        "Unhide", "Shows the picked hidden galleries for good, while hidden galleries are revealed.";
    "selection.mark_safe" => MarkSafeSelected, Selection, None, [], Some(IconName::ShieldCheck),
        "Mark as safe", "Marks the picked galleries safe, so they show in safe mode.";
    "selection.unmark_safe" => UnmarkSafeSelected, Selection, None, [], None,
        "Unmark as safe", "Takes the safe mark off the picked galleries.";
    // free in every context (`reveal_key_free`): it works from every screen, as quick-hide's does
    "library.reveal_hidden" => RevealHidden, Everywhere, None, ["secondary-shift-h"], Some(IconName::Eye),
        "Reveal hidden galleries",
        "Shows the hidden galleries until you hide them again or the library locks, after the passphrase if there is one.";
    "library.hide_again" => HideAgain, Everywhere, None, [], Some(IconName::EyeOff),
        "Hide again", "Hides the hidden galleries again.";
    "library.safe_mode" => ToggleSafeMode, Everywhere, None, [], Some(IconName::ShieldCheck),
        "Safe mode", "Shows only the galleries marked safe, or every gallery again.";
    // free in every context (`panic_and_reveal_keys_free`), app-level like quick-hide: from every screen and dialog
    "app.panic" => Panic, Everywhere, None, ["secondary-shift-l"], None,
        "Panic",
        "Covers the window, pauses downloads, locks an encrypted library and minimises the window, all at once.";
    "app.lock" => LockNow, Everywhere, None, [], Some(IconName::Lock),
        "Lock now", "Locks an encrypted library at once: its passphrase or recovery key opens it again.";
    "viewer.copy" => CopyShown, Viewer, V, ["secondary-c"], Some(IconName::Copy),
        "Copy picture", "Puts the picture on the clipboard; from an encrypted library it leaves again after a minute.";
    "selection.copy" => CopySelected, Selection, G, ["secondary-c"], Some(IconName::Copy),
        "Copy picture",
        "Puts the one picked picture on the clipboard; from an encrypted library it leaves again after a minute.";
    "app.pause_everything" => PauseEverything, Everywhere, None, [], Some(IconName::Pause),
        "Pause everything", "Pauses every download, site read and subscription check until you resume them, or \
        resumes them.";
    // macOS only: elsewhere the root never handles it, so the palette and the Privacy popover leave it out
    "app.hide_from_sharing" => ToggleHideSharing, Everywhere, None, [], Some(IconName::ScreenShareOff),
        "Hide from screen sharing", "Keeps the window out of screen shares, recordings and screenshots, or lets it show again.";
    "gallery.blur_faces" => BlurGalleryFaces, Pictures in [Gallery, Picking], None, [], Some(IconName::EyeOff),
        "Blur faces in this gallery",
        "Hides every face in the gallery's pictures, in thumbnails and the viewer, until you stop it; the pictures never change.";
    "gallery.unblur_faces" => UnblurGalleryFaces, Pictures in [Gallery, Picking], None, [], Some(IconName::Eye),
        "Stop blurring faces", "Shows the gallery's faces again and forgets where they are.";
    "gallery.star" => StarGallery, Pictures in [Gallery, Picking], None, [], Some(IconName::Star),
        "Star gallery", "Stars the gallery on screen, so it shows first on Starred.";
    "gallery.unstar" => UnstarGallery, Pictures in [Gallery, Picking], None, [], Some(IconName::StarFill),
        "Unstar gallery", "Takes the star off the gallery on screen.";
    "viewer.add_blur" => AddBlur, Viewer, V, [], None,
        "Add a blur", "Hides a face Mezzotint missed: drag a box round it.";
    "viewer.remove_blur" => RemoveBlur, Viewer, V, [], None,
        "Remove a blur", "Shows a face hidden by mistake again: click its blur.";
    "viewer.upscale" => UpscaleShown, Viewer + dialog, V, [], Some(IconName::ImageUpscale),
        "Upscale…", "Adds a copy of the picture 2 or 4 times as big, its detail filled in by a model; the original stays.";
    "pictures.upscale" => UpscaleSelected, Pictures + dialog in [Picking], None, [], Some(IconName::ImageUpscale),
        "Upscale…", "Adds a copy of the picked picture 2 or 4 times as big, its detail filled in by a model; the original stays.";
}

/// A collection row's right-click menu in the sidebar.
pub const COLLECTION_MENU: &[&str] = &["collections.rename", "collections.delete"];

/// `COLLECTION_MENU` for collection `id`: each row's action carries the id, run from the root (`target`).
#[must_use]
pub fn collection_menu(menu: PopupMenu, id: &str, target: &FocusHandle) -> PopupMenu {
    COLLECTION_MENU
        .iter()
        .filter_map(|d| find(d))
        .fold(menu.action_context(target.clone()), |m, d| {
            let id = id.to_string();
            let action: Box<dyn Action> = match d.id {
                "collections.rename" => Box::new(RenameCollection { id }),
                _ => Box::new(DeleteCollection { id }),
            };
            m.menu(d.label, action)
        })
}

/// The right-click menu of a row that shows a web address (`addresses::menu`).
pub const ADDRESS_MENU: &[&str] = &["address.open", "address.copy"];

/// `ADDRESS_MENU` for `url`: each row's action carries it, run from the root (`target`) when there is one.
#[must_use]
pub fn address_menu(menu: PopupMenu, url: &str, target: Option<&FocusHandle>, _cx: &App) -> PopupMenu {
    let defs: Vec<&'static ActionDef> = ADDRESS_MENU.iter().filter_map(|d| find(d)).collect();
    #[cfg(feature = "test-support")]
    crate::qa::note_menu(&defs.iter().map(|d| (d.label, Some(d.id))).collect::<Vec<_>>());
    let menu = match target {
        Some(t) => menu.action_context(t.clone()),
        None => menu,
    };
    defs.into_iter().fold(menu, |m, d| {
        let url = url.to_string();
        let action: Box<dyn Action> = match d.id {
            "address.open" => Box::new(OpenAddress { url }),
            _ => Box::new(CopyAddress { url }),
        };
        m.menu(d.label, action)
    })
}

/// A smart folder row's right-click menu in the sidebar.
pub const SMART_MENU: &[&str] = &["smart.rename", "smart.edit", "smart.delete"];

/// `SMART_MENU` for smart folder `id`: each row's action carries the id, run from the root (`target`).
#[must_use]
pub fn smart_menu(menu: PopupMenu, id: &str, target: &FocusHandle) -> PopupMenu {
    SMART_MENU
        .iter()
        .filter_map(|d| find(d))
        .fold(menu.action_context(target.clone()), |m, d| {
            let id = id.to_string();
            let action: Box<dyn Action> = match d.id {
                "smart.rename" => Box::new(RenameSmartFolder { id }),
                "smart.edit" => Box::new(EditSmartFolder { id }),
                _ => Box::new(DeleteSmartFolder { id }),
            };
            m.menu(d.label, action)
        })
}

/// The Galleries toolbar's More menu (the … button), as registry ids: actions used now and then, and any new one,
/// so the toolbar keeps its room (CLAUDE.md, "Toolbars").
pub const GALLERIES_MORE: &[&str] = &[
    "galleries.play_all",
    "galleries.show_pictures",
    "looks.similar_colour",
    "galleries.import",
    "library.import_from",
    "library.export_to",
    "library.surprise",
    "library.switch",
];

/// The galleries grid's right-click menu, as registry ids (labels and keys from the table), `"-"` a separator: view,
/// organise, privacy, source, then the Trash. Each on/off pair (Star and Unstar, Hide and Unhide, Mark and Unmark as
/// safe) shows only the half that applies (`GalleriesView::menu_ids`). Repair stays last: why it is greyed out is
/// written under it.
pub const GALLERY_MENU: &[&str] = &[
    "galleries.play_selected",
    "gallery.continue",
    "-",
    "selection.star",
    "selection.unstar",
    "selection.tag",
    "selection.colour_label",
    "collections.add",
    "collections.remove",
    "galleries.rename",
    "galleries.merge",
    "galleries.export",
    "gallery.make_collages",
    "-",
    "plugins.actions",
    "-",
    "selection.hide",
    "selection.unhide",
    "selection.mark_safe",
    "selection.unmark_safe",
    "gallery.blur_faces",
    "gallery.unblur_faces",
    "-",
    "selection.set_aside",
    "-",
    "selection.open_source",
    "gallery.repair",
];

/// The picture grid's right-click menu, grouped as the gallery's.
pub const PICTURE_MENU: &[&str] = &[
    "selection.star",
    "selection.unstar",
    "pictures.like_this",
    "-",
    "selection.tag",
    "pictures.set_cover",
    "pictures.split",
    "selection.copy",
    "pictures.upscale",
    "-",
    "plugins.actions",
    "-",
    "selection.open_source",
    "pictures.go_gallery",
    "-",
    "selection.set_aside",
];

/// The viewer's right-click menu, grouped as the gallery's; the last row is Copy picture.
pub const VIEWER_MENU: &[&str] = &[
    "viewer.star",
    "viewer.details",
    "viewer.like_this",
    "-",
    "viewer.tag",
    "viewer.set_cover",
    "viewer.add_blur",
    "viewer.remove_blur",
    "viewer.upscale",
    "viewer.anim_toggle",
    "-",
    "viewer.rotate_cw",
    "viewer.rotate_ccw",
    "viewer.flip",
    "-",
    "plugins.actions",
    "-",
    "viewer.open_source",
    "viewer.go_gallery",
    "viewer.set_aside",
    "-",
    "viewer.copy",
];

/// The Duplicates bar's More menu (the … beside Find again): Compare, and what acts on the whole list; the bar holds
/// the pair's four choices, the count and Find again at 1024 px with Larger text.
pub const DUPLICATES_MORE: &[&str] = &[
    "duplicates.compare",
    "duplicates.undo_choice",
    "-",
    "duplicates.show_settled",
    "duplicates.keep_bigger",
];

/// The Galleries bar's More menu while picking (the … beside Play, Tag and Move to Trash): what acts on the picks
/// less often. Remove from collection only on a collection's screen.
pub const GALLERY_BULK_MORE: &[&str] = &[
    "selection.star",
    "selection.unstar",
    "-",
    "selection.open_source",
    "galleries.export",
    "-",
    "galleries.rename",
    "galleries.merge",
    "collections.add",
    "collections.remove",
];

/// The picture bar's More menu while picking (the … beside Star, Tag and Move to Trash).
pub const PICTURE_BULK_MORE: &[&str] = &[
    "pictures.compare",
    "pictures.go_through",
    "-",
    "selection.unstar",
    "selection.open_source",
    "-",
    "pictures.split",
];

/// A menu's rows from registry ids: `None` is a separator (`"-"`), never first, last or twice in a row, so a list
/// with rows filtered out still reads; an id not in the registry is left out.
#[must_use]
pub fn menu_rows(ids: &[&str]) -> Vec<Option<&'static ActionDef>> {
    let mut rows: Vec<Option<&'static ActionDef>> = Vec::new();
    for id in ids {
        if *id == "-" {
            if rows.last().is_some_and(Option::is_some) {
                rows.push(None);
            }
        } else if let Some(d) = find(id) {
            rows.push(Some(d));
        }
    }
    if rows.last().is_some_and(Option::is_none) {
        rows.pop();
    }
    rows
}

/// A right-click menu of registry ids (`"-"` a separator): each row runs its action on `target` (the grid's focus),
/// greyed out when `enabled` says it can't act now. The `plugins.actions` slot stands for the on plugins' actions
/// (`plugin_menus::slot_rows`), none when no plugin offers one.
pub fn menu(
    menu: PopupMenu,
    ids: &[&str],
    target: &FocusHandle,
    enabled: impl Fn(&str) -> bool,
    cx: &App,
) -> PopupMenu {
    rows_into(menu, ids, target, enabled, |_| false, |_| None, cx)
}

/// `menu` with why a greyed row can't act now right under it (`why`, asked only for a greyed row): Repair, Rename,
/// Merge into… and Move to new gallery over a gallery a download is writing to.
pub fn menu_why(
    menu: PopupMenu,
    ids: &[&str],
    target: &FocusHandle,
    enabled: impl Fn(&str) -> bool,
    why: impl Fn(&str) -> Option<&'static str>,
    cx: &App,
) -> PopupMenu {
    rows_into(menu, ids, target, enabled, |_| false, why, cx)
}

/// `menu` with a checkmark on the switches `checked` says are on: the ☰ menu's rows (`app_menu`), as the menu bar
/// shows them.
pub fn menu_checked(
    menu: PopupMenu,
    ids: &[&str],
    target: &FocusHandle,
    enabled: impl Fn(&str) -> bool,
    checked: impl Fn(&str) -> bool,
    cx: &App,
) -> PopupMenu {
    rows_into(menu, ids, target, enabled, checked, |_| None, cx)
}

fn rows_into(
    menu: PopupMenu,
    ids: &[&str],
    target: &FocusHandle,
    enabled: impl Fn(&str) -> bool,
    checked: impl Fn(&str) -> bool,
    why: impl Fn(&str) -> Option<&'static str>,
    cx: &App,
) -> PopupMenu {
    enum Row {
        Def(&'static ActionDef),
        Plugin(String, Box<dyn Action>),
        Sep,
    }
    let mut rows: Vec<Row> = Vec::new();
    for row in menu_rows(ids) {
        match row {
            #[cfg(feature = "plugins")]
            Some(d) if d.id == "plugins.actions" => rows.extend(
                crate::plugin_menus::slot_rows(ids, cx)
                    .into_iter()
                    .map(|(label, action)| Row::Plugin(label, action)),
            ),
            Some(d) => rows.push(Row::Def(d)),
            None => rows.push(Row::Sep),
        }
    }
    #[cfg(not(feature = "plugins"))]
    let _ = cx;
    // an empty slot leaves two separators side by side, or one at an end: they go
    let mut kept: Vec<Row> = Vec::new();
    for row in rows {
        if matches!(row, Row::Sep) && kept.last().is_none_or(|r| matches!(r, Row::Sep)) {
            continue;
        }
        kept.push(row);
    }
    if matches!(kept.last(), Some(Row::Sep)) {
        kept.pop();
    }
    #[cfg(feature = "test-support")]
    crate::qa::note_menu(
        &kept
            .iter()
            .filter_map(|r| match r {
                Row::Def(d) => Some((d.label, Some(d.id))),
                Row::Plugin(label, _) => Some((label.as_str(), None)),
                Row::Sep => None,
            })
            .collect::<Vec<_>>(),
    );
    kept.into_iter().fold(menu.action_context(target.clone()), |m, row| {
        let reason = match &row {
            Row::Def(d) if !enabled(d.id) => why(d.id),
            _ => None,
        };
        let m = match row {
            // with a usage diary recording, the row says it came from a menu, then dispatches as the menu would
            Row::Def(d) if crate::diary::on() => {
                let target = target.clone();
                m.item(
                    gpui_kit::component::menu::PopupMenuItem::new(d.label)
                        .disabled(!enabled(d.id))
                        .checked(checked(d.id))
                        .action((d.make)())
                        .on_click(move |_, window, cx| {
                            crate::diary::from(crate::diary::Source::Menu);
                            target.focus(window, cx);
                            window.dispatch_action((d.make)(), cx);
                        }),
                )
            }
            Row::Def(d) if checked(d.id) => m.menu_with_check_and_disabled(d.label, true, (d.make)(), !enabled(d.id)),
            Row::Def(d) => m.menu_with_disabled(d.label, (d.make)(), !enabled(d.id)),
            Row::Plugin(label, action) => m.menu(label, action),
            Row::Sep => m.separator(),
        };
        match reason {
            Some(why) => m.label(why),
            None => m,
        }
    })
}

/// The menu bar (macOS draws it; GPUI has none elsewhere): registry ids by menu, `"-"` a separator. Each item is
/// labelled from its registry row and shows its bound keys; one that can't run in the focused view is greyed out.
/// Every action someone looks for in a Mac's menus is here, so Help › search finds it too.
pub const MENU_BAR: &[(&str, &[&str])] = &[
    (
        "Mezzotint",
        &[
            "app.settings",
            "-",
            "app.quick_hide",
            "app.panic",
            "app.lock",
            "-",
            "app.start_over",
            "-",
            "app.quit",
        ],
    ),
    (
        "File",
        &[
            "downloads.paste",
            "downloads.open_list",
            "-",
            "galleries.import",
            "galleries.export",
            "library.import_from",
            "library.export_to",
            "library.open_rebuild",
            "-",
            "collections.new",
            "smart.new",
            "-",
            "library.switch",
        ],
    ),
    (
        "Edit",
        &[
            "edit.undo",
            "edit.redo",
            "-",
            "viewer.copy",
            "selection.copy",
            "-",
            "galleries.select",
            "galleries.select_all",
            "-",
            "selection.tag",
            "selection.set_aside",
            "-",
            "galleries.search",
            "grid.filter",
            "-",
            "app.palette",
        ],
    ),
    (
        "View",
        &[
            "app.toggle_sidebar",
            "-",
            "app.toggle_blur",
            "library.safe_mode",
            "library.reveal_hidden",
            "library.hide_again",
            "-",
            "viewer.next_mode",
            "viewer.details",
            "viewer.fullscreen",
            "-",
            "app.zoom_in",
            "app.zoom_out",
            "app.zoom_reset",
        ],
    ),
    (
        "Go",
        &[
            "app.go_galleries",
            "app.go_home",
            "app.go_new",
            "app.go_starred",
            "library.statistics",
            "app.go_downloads",
            "app.go_sites",
            "app.go_trash",
            "app.go_duplicates",
            "rules.open",
            "app.plugins",
            "-",
            "app.go_back",
            "app.go_forward",
            "app.back",
            "-",
            "gallery.continue",
            "library.surprise",
        ],
    ),
    (
        "Picture",
        &[
            "viewer.play_pause",
            "-",
            "viewer.prev",
            "viewer.next",
            "-",
            "viewer.star",
            "viewer.rotate_cw",
            "viewer.rotate_ccw",
            "viewer.flip",
            "-",
            "viewer.like_this",
            "viewer.open_source",
        ],
    ),
    ("Downloads", &["app.pause_everything", "-", "sites.new", "sites.import"]),
    ("Help", &["app.help", "app.tours", "app.keys"]),
];

/// `MENU_BAR` as GPUI menus, with macOS's Services in the app menu; the switches in `checked` (registry ids) show a
/// checkmark.
#[must_use]
pub fn menus(checked: &[&str]) -> Vec<Menu> {
    MENU_BAR
        .iter()
        .map(|(name, ids)| {
            let mut items: Vec<MenuItem> = ids
                .iter()
                .map(|id| match find(id) {
                    Some(d) => MenuItem::Action {
                        name: d.label.into(),
                        action: (d.make)(),
                        os_action: None,
                        checked: checked.contains(id),
                        disabled: false,
                    },
                    None => MenuItem::separator(),
                })
                .collect();
            if *name == "Mezzotint" {
                items.splice(
                    1..1,
                    [
                        MenuItem::separator(),
                        MenuItem::os_submenu("Services", SystemMenuType::Services),
                    ],
                );
            }
            Menu::new(*name).items(items)
        })
        .collect()
}

#[must_use]
pub fn find(id: &str) -> Option<&'static ActionDef> {
    ACTIONS.iter().find(|d| d.id == id)
}

/// Every default key in the table, plus the text-field masks (quick-hide's key is `hide_bindings`'). Through
/// `KeyBinding::load`, which resolves `secondary-` (Cmd on macOS, Ctrl elsewhere) for the host.
#[must_use]
pub fn bindings(cx: &App) -> Vec<KeyBinding> {
    let mut all: Vec<KeyBinding> = ACTIONS
        .iter()
        .flat_map(|d| d.keys.iter().map(move |k| (d, *k)))
        .map(|(d, key)| {
            let context = d
                .context
                .map(|c| Rc::new(KeyBindingContextPredicate::parse(c).expect("a context name")));
            KeyBinding::load(key, (d.make)(), context, false, None, cx).expect("the table's keys parse")
        })
        .collect();
    all.extend(
        typed_in_fields()
            .into_iter()
            .map(|k| KeyBinding::new(k, NoAction, Some(TEXT_FIELD))),
    );
    // Alt+Left and Alt+Right move a field's cursor a word on macOS; elsewhere the fields bind neither, so Go back's
    // keys would reach the root from a field: there they are bound to nothing, and the field keeps them
    if host_os() != OperatingSystem::Mac {
        all.extend(["alt-left", "alt-right"].map(|k| KeyBinding::new(k, NoAction, Some(TEXT_FIELD))));
    }
    // Cmd/Ctrl+[ and ] are a field's outdent and indent (gpui-kit's): a multi-line field uses them, a single-line one
    // passes them on, and from there they would reach Go back's keys. Taken from Go back and Go forward only (never
    // `NoAction`, which would take the indent from the multi-line fields too), so every field keeps them.
    let field = Rc::new(KeyBindingContextPredicate::parse(TEXT_FIELD).expect("a context name"));
    for (key, make) in [
        (
            "secondary-[",
            (|| Box::new(GoBack) as Box<dyn Action>) as fn() -> Box<dyn Action>,
        ),
        ("secondary-]", || Box::new(GoForward)),
    ] {
        let unbind = Box::new(Unbind(make().name().into()));
        all.extend(KeyBinding::load(key, unbind, Some(field.clone()), false, None, cx).ok());
    }
    all
}

/// Actions whose keys are letters typed in a text field inside their context (the grids' search boxes), and Rename's
/// F2, which in a field (the Galleries search) acts on nothing: F2 renames what has the keyboard, a pick or a saved
/// search, never the gallery picked behind a field.
/// The rating keys and the colour label's `l` type digits and a letter there.
const TYPED: &[&str] = &[
    "app.keys",
    "selection.tag",
    "selection.toggle_star",
    "gallery.edit_note",
    "galleries.rename",
    "selection.rate_0",
    "selection.rate_1",
    "selection.rate_2",
    "selection.rate_3",
    "selection.rate_4",
    "selection.rate_5",
    "selection.colour_label",
    "viewer.rate_0",
    "viewer.rate_1",
    "viewer.rate_2",
    "viewer.rate_3",
    "viewer.rate_4",
    "viewer.rate_5",
];

/// Keys that type in a text field rather than run their action there: the cheat-sheet's (`?`), Tag's (`t`), Note's
/// (`n`) and Rename's (F2), read from their entries so a changed key stays masked.
fn typed_in_fields() -> Vec<&'static str> {
    TYPED
        .iter()
        .filter_map(|id| find(id))
        .flat_map(|d| d.keys.iter().copied())
        .collect()
}

/// Action id -> its keys in GPUI syntax, from `prefs.json` `keys`. An id that isn't here keeps its defaults; an empty
/// list means no key. An id no action has, or a key that doesn't parse, is ignored (and stays on disk).
pub type Overrides = BTreeMap<String, Vec<String>>;

/// Quick-hide's own id: its key is the owner's choice in Settings › Privacy, never an override.
const QUICK_HIDE: &str = "app.quick_hide";

/// Entries whose keys are never overridden (a read-only row in Settings › Keys): quick-hide's, and the panic and
/// reveal keys, which work the same on every screen and in every library (ADR 0019). Each holds an `APP_KEYS` key, so
/// one let through a capture always reaches its own action.
const FIXED: [&str; 3] = [QUICK_HIDE, "app.panic", "library.reveal_hidden"];

/// Whether entry `id`'s keys are fixed: `FIXED`.
#[must_use]
pub fn is_fixed(id: &str) -> bool {
    FIXED.contains(&id)
}

fn host_os() -> OperatingSystem {
    if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    }
}

/// A key that parses the same on every platform: what an override may hold.
fn parses(key: &str) -> bool {
    !is_app_key(key)
        && [OperatingSystem::Mac, OperatingSystem::Linux]
            .into_iter()
            .all(|os| Keystroke::parse_with_os(key, os).is_ok())
}

/// The app's own keys, working on every screen: quick-hide's two, bare, then the panic key and Reveal hidden
/// galleries' (ADR 0019). No override may hold one, and Settings › Keys' capture ends and lets one through untouched,
/// so the window can always be hidden, panicked or revealed on the first press. This is the one list: an app-level key
/// added later joins it here.
const APP_KEYS: [&str; 4] = ["`", "f9", "secondary-shift-l", "secondary-shift-h"];

/// Whether `key` is one of `APP_KEYS`.
#[must_use]
pub fn is_app_key(key: &str) -> bool {
    APP_KEYS.iter().any(|k| same_key(k, key))
}

/// Every keystroke the text fields bind (gpui-kit's `Input` context, Esc and Select all included), as the keymap had
/// them before Mezzotint's own were added (`learn_field_keys`).
static FIELD_KEYS: std::sync::OnceLock<Vec<(gpui_kit::Modifiers, String)>> = std::sync::OnceLock::new();

/// Reads the text fields' own keys from the keymap: called once, after gpui-kit binds its fields and before
/// Mezzotint binds anything (whose masks in the field context would count otherwise).
pub fn learn_field_keys(cx: &App) {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let keys = keymap
        .bindings()
        .filter(|b| {
            b.predicate().is_some_and(|p| {
                p.to_string()
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == TEXT_FIELD)
            })
        })
        .filter_map(|b| match b.keystrokes() {
            [k] => Some((*k.modifiers(), k.key().to_string())),
            _ => None,
        })
        .collect();
    let _ = FIELD_KEYS.set(keys);
}

/// A text field's own keys: Backspace, Delete, Enter, Tab, the arrows, Home, End, Page Up and Down (with or without
/// Shift), and whatever else the fields bind (`learn_field_keys`: Ctrl-A, Ctrl-C, Ctrl-Z, Ctrl-Left, Esc, ...). An
/// action with no context is bound as deep as the field is and later, so it would take them from every field: such
/// an action may not hold one. (A key in a context never reaches a field: the field is deeper.)
#[must_use]
pub fn is_field_key(key: &str) -> bool {
    let Some((m, k)) = canon(key) else { return false };
    let learned = FIELD_KEYS
        .get()
        .is_some_and(|all| all.iter().any(|(fm, fk)| *fm == m && *fk == k));
    learned
        || (!m.control
            && !m.alt
            && !m.platform
            && matches!(
                k.as_str(),
                "backspace"
                    | "delete"
                    | "enter"
                    | "tab"
                    | "left"
                    | "right"
                    | "up"
                    | "down"
                    | "home"
                    | "end"
                    | "pageup"
                    | "pagedown"
            ))
}

/// A key as the host reads it, so two spellings of one key compare equal ("secondary-q" and "ctrl-q" on Linux).
fn canon(key: &str) -> Option<(gpui_kit::Modifiers, String)> {
    Keystroke::parse_with_os(key, host_os())
        .ok()
        .map(|k| (k.modifiers, k.key))
}

/// Whether two keys in GPUI syntax are one key on this platform.
#[must_use]
pub fn same_key(a: &str, b: &str) -> bool {
    canon(a).is_some_and(|a| Some(a) == canon(b))
}

/// A pressed keystroke in the syntax an override is saved in: the platform's own modifier is `secondary-`, so a
/// library used on another system keeps its meaning.
#[must_use]
pub fn saved_key(k: &Keystroke) -> String {
    let mac = host_os() == OperatingSystem::Mac;
    let m = &k.modifiers;
    let mut out = String::new();
    for (on, name) in [
        (m.control && !mac, "secondary-"),
        (m.platform && mac, "secondary-"),
        (m.control && mac, "ctrl-"),
        (m.platform && !mac, "cmd-"),
        (m.alt, "alt-"),
        (m.shift, "shift-"),
        (m.function, "fn-"),
    ] {
        if on {
            out.push_str(name);
        }
    }
    out + &k.key
}

/// The keys `def` has under `o`: its overrides that parse (none for an empty list), else its defaults.
#[must_use]
pub fn keys_of<'a>(def: &'a ActionDef, o: &'a Overrides) -> Vec<&'a str> {
    let Some(list) = o.get(def.id).filter(|_| !is_fixed(def.id)) else {
        return def.keys.to_vec();
    };
    let ok: Vec<&str> = list
        .iter()
        .map(String::as_str)
        .filter(|k| parses(k) && !(def.context.is_none() && is_field_key(k)))
        .collect();
    if ok.is_empty() && !list.is_empty() {
        def.keys.to_vec()
    } else {
        ok
    }
}

/// Two actions with one key in the same context.
#[derive(Debug, PartialEq)]
pub struct Clash {
    pub key: String,
    pub first: &'static str,
    pub second: &'static str,
}

/// Every pair of actions with one key in the same context under `o`. (A key in a narrower context than an everywhere
/// action's is not a clash: the narrower one wins there by design.)
#[must_use]
pub fn clashes(o: &Overrides) -> Vec<Clash> {
    let held: Vec<_> = ACTIONS
        .iter()
        .flat_map(|d| keys_of(d, o).into_iter().filter_map(move |k| Some((d, k, canon(k)?))))
        .collect();
    let mut out = Vec::new();
    for (i, (a, key, ca)) in held.iter().enumerate() {
        for (b, _, cb) in &held[i + 1..] {
            if a.id != b.id && co_active(a.context, b.context) && ca == cb {
                out.push(Clash {
                    key: (*key).to_string(),
                    first: a.id,
                    second: b.id,
                });
            }
        }
    }
    out
}

/// Whether two key contexts can be active at once: the same one, the picture grid's (`Pictures Grid`) and the
/// galleries grid's (`Galleries Grid`) shared `Grid`, or the strip (`ViewerStrip`) inside the viewer.
fn co_active(a: Option<&str>, b: Option<&str>) -> bool {
    let both = |x, y| (a == Some(x) && b == Some(y)) || (a == Some(y) && b == Some(x));
    a == b || both(GRID, PICTURES) || both(GRID, GALLERIES) || both(VIEWER, VIEWER_STRIP)
}

/// The overrides in force, so the next `rebind` can take their keys back.
struct Applied(Overrides);
impl Global for Applied {}

/// Whether `key` inserts text in a field (a single character, or space, with no Ctrl, Alt or Cmd): such a key is
/// masked in text fields, so typing there is never taken. Backspace, Enter, the arrows and the rest are the field's
/// own and never masked.
fn types_text(key: &str) -> bool {
    canon(key).is_some_and(|(m, k)| !m.control && !m.alt && !m.platform && (k == "space" || k.chars().count() == 1))
}

/// Binds the table with `o` applied, after what is there: the keys of the overrides before are masked with `Unbind`
/// for their action, in their context, the defaults come back, each replaced default is masked, each new key is bound, and the keys
/// that type in text fields are masked there again from `keys_of` (so a changed Tag key still types).
/// ponytail: bindings pile up (about 150 per call, one per change or open); a keymap reset would also drop the
/// fields' own keys.
pub fn rebind(o: &Overrides, cx: &mut App) {
    let before = cx.try_global::<Applied>().map_or_default(|a| a.0.clone());
    if before.is_empty() && o.is_empty() {
        return;
    }
    let context = |d: &ActionDef| {
        d.context
            .map(|c| Rc::new(KeyBindingContextPredicate::parse(c).expect("a context name")))
    };
    // a mask takes the key from that action only (`Unbind`), never from the window: a `NoAction` in a nested
    // context (the strip inside the viewer) would also hide the outer context's own binding of that key
    let unbind = |d: &ActionDef| -> Box<dyn Action> {
        let name = (d.make)().name();
        Box::new(Unbind(name.into()))
    };
    let mut all: Vec<KeyBinding> = Vec::new();
    for d in ACTIONS.iter().filter(|d| before.contains_key(d.id)) {
        all.extend(
            keys_of(d, &before)
                .into_iter()
                .filter_map(|k| KeyBinding::load(k, unbind(d), context(d), false, None, cx).ok()),
        );
    }
    all.extend(bindings(cx));
    let mut typed: Vec<String> = Vec::new();
    for d in TYPED.iter().filter_map(|id| find(id)) {
        typed.extend(keys_of(d, o).into_iter().map(String::from));
    }
    // every replaced default masked first, so a key moved from one action to another ends up on the other
    let changed = || ACTIONS.iter().filter(|d| o.contains_key(d.id) && !is_fixed(d.id));
    for d in changed() {
        for k in d.keys {
            all.extend(KeyBinding::load(k, unbind(d), context(d), false, None, cx).ok());
        }
    }
    for d in changed() {
        for k in keys_of(d, o) {
            all.extend(KeyBinding::load(k, (d.make)(), context(d), false, None, cx).ok());
            typed.push(k.into());
        }
    }
    let field = Rc::new(KeyBindingContextPredicate::parse(TEXT_FIELD).expect("a context name"));
    for k in typed.iter().filter(|k| types_text(k)) {
        all.extend(KeyBinding::load(k, Box::new(NoAction), Some(field.clone()), false, None, cx).ok());
    }
    cx.bind_keys(all);
    cx.set_global(Applied(o.clone()));
}

/// Quick-hide's two possible keys, no context so they work on every screen. The key not chosen is bound to nothing,
/// which masks an earlier binding: changing the key is a later `bind_keys` of this, and (unlike clearing every
/// binding) leaves the text field's own keys alone. In a text field the backtick is bound to nothing too, deeper
/// than the window-wide binding, so there it types; F9 still hides from a field. Under the cover no field is drawn,
/// so the backtick always brings the window back.
#[must_use]
pub fn hide_bindings(key: HideKey) -> Vec<KeyBinding> {
    let (on, off) = match key {
        HideKey::Backquote => ("`", "f9"),
        HideKey::F9 => ("f9", "`"),
    };
    vec![
        KeyBinding::new(off, NoAction, None),
        KeyBinding::new(on, QuickHide, None),
        KeyBinding::new("`", NoAction, Some(TEXT_FIELD)),
    ]
}

/// Whether something on the focus path handles `action`, or the app does (Quit, quick-hide). Inside a window's
/// update `App::is_action_available` can't look at that window again, so it answers for the app-level handlers only.
fn is_available(action: &dyn Action, window: &Window, cx: &mut App) -> bool {
    window.is_action_available(action, cx) || cx.is_action_available(action)
}

/// Runs the action `id` names; false when no entry has that id or nothing on screen handles it now.
pub fn run(id: &str, window: &mut Window, cx: &mut App) -> bool {
    let Some(def) = find(id) else { return false };
    let action = (def.make)();
    if !is_available(action.as_ref(), window, cx) {
        return false;
    }
    window.dispatch_action(action, cx);
    true
}

/// The entries something on screen handles now, in table order.
pub fn available(window: &Window, cx: &mut App) -> Vec<&'static ActionDef> {
    ACTIONS
        .iter()
        .filter(|d| is_available((d.make)().as_ref(), window, cx))
        .collect()
}

/// The keys bound to `def` now, read from the live keymap, so a changed quick-hide key (and, later, the owner's own
/// keys) shows as it is. Bindings masked by a later one (quick-hide's other key) are left out by GPUI.
#[must_use]
pub fn keystrokes_now(def: &ActionDef, window: &Window) -> Vec<Keystroke> {
    let context = def.context.and_then(|c| KeyContext::parse(c).ok()).unwrap_or_default();
    let mut keys: Vec<Keystroke> = Vec::new();
    for binding in window.bindings_for_action_in_context((def.make)().as_ref(), context) {
        let [stroke] = binding.keystrokes() else { continue };
        let modifiers = *stroke.modifiers();
        // `shift-/` and `shift-=` are how some platforms report `?` and `+`, already listed: not a second key
        let alias = modifiers == gpui_kit::Modifiers::shift()
            && stroke.key().chars().count() == 1
            && stroke.key().chars().all(|c| c.is_ascii_punctuation());
        let key = Keystroke {
            modifiers,
            key: stroke.key().into(),
            key_char: None,
        };
        if !alias && !keys.iter().any(|k| Kbd::format(k) == Kbd::format(&key)) {
            keys.push(key);
        }
    }
    keys
}

/// `keystrokes_now` as the platform writes them ("Ctrl+F" here, "⌘F" on a Mac), space-separated; empty when none is.
fn keys_now(def: &ActionDef, window: &Window) -> String {
    keystrokes_now(def, window)
        .iter()
        .map(Kbd::format)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The keys bound now to the action `id` (`keys_now`), empty for an unknown id: what the welcome says for quick-hide.
#[must_use]
pub fn keys_for(id: &str, window: &Window) -> String {
    find(id).map_or_else(String::new, |d| keys_now(d, window))
}

/// Punctuation keys drawn as a speck on their own (a backtick is a 2 px tick), with the name people know them by.
const ODD_KEYS: &[(char, &str)] = &[
    ('`', "Backtick"),
    ('\'', "Apostrophe"),
    (',', "Comma"),
    ('.', "Full stop"),
    (';', "Semicolon"),
    (':', "Colon"),
];

/// One key as the platform writes it (`Kbd::format`, with or without modifiers), with a punctuation key named and
/// shown beside its name (a backtick reads "Backtick" then the key in brackets, "Ctrl+Backtick" with a modifier), so
/// a key in a sentence or on a cap reads as a key. Any other key is as it was (`odd_keys_named` lists both).
#[must_use]
pub fn key_name(key: &str) -> String {
    let Some(last) = key.chars().last() else {
        return String::new();
    };
    let Some((_, name)) = ODD_KEYS.iter().find(|(c, _)| *c == last) else {
        return key.to_string();
    };
    let mods = &key[..key.len() - last.len_utf8()];
    // on a Mac the modifiers are symbols with no joint between them and the key
    let joint = if mods.is_empty() || mods.ends_with('+') {
        ""
    } else {
        " "
    };
    format!("{mods}{joint}{name} ({last})")
}

/// `text` with each `{key:<action id>}` replaced by the keys `keys_of(id)` gives (space-separated, as `keys_for`
/// writes them), each named (`key_name`) as inline code: a tour's
/// steps name keys this way, so they follow the registry.
#[must_use]
pub fn fill_keys(text: &str, keys_of: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{key:") {
        let Some(end) = rest[at..].find('}') else { break };
        out.push_str(&rest[..at]);
        let keys: Vec<String> = keys_of(&rest[at + 5..at + end])
            .split_whitespace()
            .map(key_name)
            // a backtick inside inline code needs the doubled fence
            .map(|k| {
                if k.contains('`') {
                    format!("`` {k} ``")
                } else {
                    format!("`{k}`")
                }
            })
            .collect();
        out.push_str(&keys.join(" or "));
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out
}

/// The cheat-sheet's rows for `group`: (keys bound now, label, description), table order, only actions with a key,
/// and only those whose label or description holds every word of `query` (any case, any accent).
#[must_use]
pub fn cheat_rows(group: Group, query: &str, window: &Window) -> Vec<(String, &'static str, &'static str)> {
    let words: Vec<String> = crate::palette::fold(query)
        .split_whitespace()
        .map(String::from)
        .collect();
    ACTIONS
        .iter()
        .filter(|d| d.group == group)
        // the plain viewer's rows are its own: no sheet opens over it, and the library viewer's isn't the place for
        // them (the guide's keyboard page lists them)
        .filter(|d| !d.applies.contains(&ScreenKind::Loose))
        .filter(|d| {
            let text = crate::palette::fold(&format!("{} {}", d.label, d.description));
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .filter_map(|d| {
            let keys = keys_now(d, window);
            (!keys.is_empty()).then_some((keys, d.label, d.description))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        ACTIONS, ActionDef, GALLERY_MENU, GoBack, GoForward, Group, NoAction, PICTURE_MENU, ScreenKind, TEXT_FIELD,
        Unbind, VIEWER_MENU, bindings, cheat_rows, fill_keys, find, hide_bindings,
    };
    use crate::prefs::HideKey;
    use gpui_kit::{Action as _, Keystroke, OperatingSystem, TestAppContext};

    /// The entry `action` comes from. A payload action matches only with the payload its entry makes.
    fn of(action: &dyn gpui_kit::Action) -> Option<&'static ActionDef> {
        ACTIONS.iter().find(|d| (d.make)().partial_eq(action))
    }

    #[test]
    fn ids_unique_and_stable() {
        let ids: Vec<&str> = ACTIONS.iter().map(|d| d.id).collect();
        let shape = regex::Regex::new(r"^[a-z]+\.[a-z0-9_]+$").unwrap();
        for (i, id) in ids.iter().enumerate() {
            assert!(shape.is_match(id), "{id} isn't group.name");
            assert!(!ids[..i].contains(id), "{id} twice");
            assert_eq!(find(id).map(|d| d.id), Some(*id));
            assert_eq!(of((find(id).unwrap().make)().as_ref()).map(|d| d.id), Some(*id));
        }
        // ids are a stable contract: change this snapshot only together with a migration of saved ids
        // kept with the other snapshots: tests read `src/` as files only
        insta::with_settings!({ snapshot_path => "../tests/snapshots" }, {
            insta::assert_snapshot!(ids.join("\n"));
        });
    }

    #[test]
    fn repair_is_the_last_gallery_row() {
        // the gallery menu writes why Repair is greyed out right under the last row
        assert_eq!(GALLERY_MENU.last(), Some(&"gallery.repair"));
    }

    #[test]
    fn separators_never_lead_trail_or_double() {
        use super::menu_rows;
        let rows = menu_rows(&[
            "-",
            "selection.tag",
            "-",
            "-",
            "nothing.here",
            "-",
            "selection.star",
            "-",
        ]);
        let ids: Vec<Option<&str>> = rows.iter().map(|r| r.map(|d| d.id)).collect();
        assert_eq!(ids, [Some("selection.tag"), None, Some("selection.star")]);
        // a group whose rows are all filtered out leaves one separator, not two
        let rows = menu_rows(&["selection.tag", "-", "-", "selection.star"]);
        assert_eq!(rows.iter().filter(|r| r.is_none()).count(), 1);
        assert!(menu_rows(&["-"]).is_empty());
    }

    #[test]
    fn separators_are_no_action() {
        // the palette lists the registry, so a menu's separator never becomes a row there
        assert!(find("-").is_none());
        assert!(ACTIONS.iter().all(|d| d.id != "-" && !d.label.is_empty()));
    }

    #[test]
    fn menu_bar_names_registry_actions() {
        for (menu, ids) in super::MENU_BAR {
            for id in *ids {
                assert!(
                    *id == "-" || super::find(id).is_some(),
                    "{menu} names {id}, which isn't an action"
                );
            }
        }
        // the folder switch is findable where a Mac owner looks for it
        assert!(
            super::MENU_BAR
                .iter()
                .any(|(m, ids)| *m == "File" && ids.contains(&"library.switch"))
        );
    }

    #[test]
    fn menu_ids_in_registry() {
        for id in GALLERY_MENU
            .iter()
            .chain(PICTURE_MENU)
            .chain(super::GALLERY_BULK_MORE)
            .chain(super::PICTURE_BULK_MORE)
            .chain(VIEWER_MENU)
            .chain(super::COLLECTION_MENU)
            .chain(super::SMART_MENU)
        {
            assert!(*id == "-" || find(id).is_some(), "{id} is in ACTIONS");
        }
    }

    #[gpui_kit::test]
    fn bindings_match_table(cx: &mut TestAppContext) {
        let all = cx.update(|cx| bindings(cx));
        let os = cx.update(|cx| cx.platform_info().os);
        let context = |b: &gpui_kit::KeyBinding| b.predicate().map(|p| p.to_string());
        let mut named = 0;
        for def in ACTIONS {
            for key in def.keys {
                let typed = Keystroke::parse_with_os(key, os).unwrap();
                let matching: Vec<_> = all
                    .iter()
                    .filter(|b| b.match_keystrokes(std::slice::from_ref(&typed)) == Some(false))
                    .filter(|b| context(b).as_deref() == def.context)
                    .collect();
                assert_eq!(matching.len(), 1, "{key} in {:?} makes one binding", def.context);
                assert!((def.make)().partial_eq(matching[0].action()), "{key} runs {}", def.id);
                named += 1;
            }
        }
        // the fields' masks: the typed keys (and Alt+Left/Right off the Mac) bound to nothing there, and Cmd/Ctrl+[
        // and ] taken from Go back and Go forward only, so a multi-line field keeps its outdent and indent
        let (unbinds, masks): (Vec<_>, Vec<_>) =
            all.iter().skip(named).partition(|b| b.action().as_any().is::<Unbind>());
        let alt = if os == OperatingSystem::Mac { 0 } else { 2 };
        assert_eq!(
            masks.len(),
            super::TYPED
                .iter()
                .map(|id| find(id).unwrap().keys.len())
                .sum::<usize>()
                + alt,
            "the letter keys typed in fields, nothing else"
        );
        for mask in masks {
            assert!(mask.action().partial_eq(&NoAction));
            assert_eq!(context(mask).as_deref(), Some(TEXT_FIELD));
        }
        assert_eq!(unbinds.len(), 2, "Go back's and Go forward's bracket keys");
        for (b, key, action) in [
            (unbinds[0], "secondary-[", GoBack.name()),
            (unbinds[1], "secondary-]", GoForward.name()),
        ] {
            let typed = Keystroke::parse_with_os(key, os).unwrap();
            assert_eq!(b.match_keystrokes(std::slice::from_ref(&typed)), Some(false), "{key}");
            assert_eq!(context(b).as_deref(), Some(TEXT_FIELD));
            assert!(b.action().partial_eq(&Unbind(action.into())), "{key} unbinds {action}");
        }
    }

    /// Reveal's and the panic key's keys are free in every context: no other entry, quick-hide's keys or a text
    /// field's mask uses them, so they work from every screen and never type or act on anything else.
    #[test]
    fn panic_and_reveal_keys_free() {
        for id in ["library.reveal_hidden", "app.panic"] {
            key_free(find(id).unwrap());
        }
    }

    fn key_free(def: &ActionDef) {
        assert!(!def.keys.is_empty() && def.context.is_none());
        let quick: Vec<_> = hide_bindings(HideKey::Backquote)
            .into_iter()
            .chain(hide_bindings(HideKey::F9))
            .collect();
        for os in [OperatingSystem::Mac, OperatingSystem::Linux] {
            let parse = |k: &str| Keystroke::parse_with_os(k, os).unwrap();
            for key in def.keys {
                let mine = parse(key);
                for d in ACTIONS.iter().filter(|d| d.id != def.id) {
                    assert!(d.keys.iter().all(|k| parse(k) != mine), "{key} is {}'s too", d.id);
                }
                assert!(
                    super::typed_in_fields().iter().all(|k| parse(k) != mine),
                    "{key} masked in fields"
                );
                assert!(
                    quick
                        .iter()
                        .all(|b| b.match_keystrokes(std::slice::from_ref(&mine)) != Some(false)),
                    "{key} is quick-hide's"
                );
            }
        }
    }

    #[test]
    fn fill_keys_table() {
        let keys = |id: &str| match id {
            "a" => "F1".to_string(),
            "b" => "] +".to_string(),
            "c" => "`".to_string(),
            _ => String::new(),
        };
        assert_eq!(fill_keys("Press {key:a} now.", keys), "Press `F1` now.");
        assert_eq!(
            fill_keys("{key:b} and {key:c}", keys),
            "`]` or `+` and `` Backtick (`) ``"
        );
        assert_eq!(fill_keys("no keys", keys), "no keys");
        assert_eq!(
            fill_keys("open {key:a", keys),
            "open {key:a",
            "an unclosed placeholder stays"
        );
    }

    /// A punctuation key that is a speck on its own is named beside itself, with or without modifiers; a key that
    /// reads (a letter, F9, `]`, `?`) is left as it is.
    #[test]
    fn odd_keys_named() {
        use super::key_name;
        assert_eq!(key_name("`"), "Backtick (`)");
        assert_eq!(key_name("Ctrl+`"), "Ctrl+Backtick (`)");
        assert_eq!(key_name("⌘."), "⌘ Full stop (.)");
        assert_eq!(key_name("Ctrl+Shift+,"), "Ctrl+Shift+Comma (,)");
        assert_eq!(key_name("'"), "Apostrophe (')");
        assert_eq!(key_name(";"), "Semicolon (;)");
        for plain in ["F9", "Ctrl+K", "]", "?", "Page Down", "+", ""] {
            assert_eq!(key_name(plain), plain);
        }
    }

    #[test]
    fn labels_and_descriptions_plain() {
        for def in ACTIONS {
            assert!(
                !def.label.is_empty() && def.label.chars().count() < 40,
                "{}'s label",
                def.id
            );
            let d = def.description;
            assert!(d.ends_with('.'), "{}: a full stop", def.id);
            let body = &d[..d.len() - 1];
            assert!(
                !body.contains(". ") && !body.contains('?') && !body.contains('!'),
                "{}: one sentence",
                def.id
            );
            assert!(d.starts_with(char::is_uppercase), "{}: a sentence", def.id);
            for key in def.keys {
                for os in [OperatingSystem::Mac, OperatingSystem::Linux] {
                    assert!(Keystroke::parse_with_os(key, os).is_ok(), "{key} parses");
                }
            }
        }
    }

    #[gpui_kit::test]
    fn cheat_rows_table(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.bind_keys(bindings(cx));
            cx.bind_keys(hide_bindings(HideKey::default()));
        });
        let cx = cx.add_empty_window();
        let text = cx.update(|window, _| {
            [Group::Galleries, Group::Viewer]
                .into_iter()
                .map(|g| {
                    let rows: Vec<String> = cheat_rows(g, "", window)
                        .into_iter()
                        .map(|(keys, label, description)| format!("{keys:<16} {label}: {description}"))
                        .collect();
                    format!("{g:?}\n{}", rows.join("\n"))
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        });
        let viewer_keyed = ACTIONS
            .iter()
            .filter(|d| d.group == Group::Viewer && !d.keys.is_empty() && !d.applies.contains(&ScreenKind::Loose))
            .count();
        assert_eq!(
            cx.update(|window, _| cheat_rows(Group::Viewer, "", window).len()),
            viewer_keyed
        );
        let starred = cx.update(|window, _| cheat_rows(Group::Everywhere, "STAR", window));
        assert_eq!(starred.iter().map(|r| r.1).collect::<Vec<_>>(), ["Starred"]);
        // the keys read as each platform writes them (Kbd::format), so the snapshot is Linux's (CI's Linux leg)
        #[cfg(not(target_os = "macos"))]
        insta::with_settings!({ snapshot_path => "../tests/snapshots" }, {
            insta::assert_snapshot!(text);
        });
        #[cfg(target_os = "macos")]
        let _ = text;
    }
}
