//! The Settings screen: a list of pages on the left (`Category`, one page shown at a time, the last one opened kept
//! for the session) under **Search settings**, which finds rows on every page by their labels (`ENTRIES`). Every
//! control applies at once and saves through the app's one save path; there is no OK or Cancel.

use crate::app::MezzotintApp;
use crate::background::DesktopPrefs;
use crate::chrome::{boxed_list, help_link, list_row, open_help, section_title_help, toolbar};
use crate::gestures::{DoubleClick, GesturePrefs, Wheel};
use crate::grid_layout::Layout;
use crate::look::{self, Accent, Density, Look, TextSize, ThemePref, ThumbSize};
use crate::prefs::{AutoLock, DownloadPrefs, HideKey, IDLE_CHOICES};
use crate::screens;
use crate::showme::anchor;
use crate::slideshow::{Bars, OpensAt, Order, SPEEDS, SlidePrefs, Transition, speed_label};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle, ToggleGroup, ToggleVariants as _};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, IndexPath, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, Keystroke,
    ParentElement as _, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, TextSystem, Window, div, px, rems, transparent_black,
};
use mezzotint_core::download::own_prefs::{PAGES_PER_MINUTE, PICTURES_PER_MINUTE, SMALLEST_PX, Smallest};
use mezzotint_core::download::settings::{DownloadSettings, RetryMode};
use std::ops::RangeInclusive;
use std::sync::OnceLock;

/// One page of Settings, chosen in the list on the screen's left. Only one shows at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Category {
    #[default]
    Appearance,
    Browsing,
    Viewer,
    Privacy,
    Security,
    Backup,
    Downloads,
    SignIns,
    Looks,
    Desktop,
    Keyboard,
    Customise,
    About,
}

impl Category {
    pub const ALL: [Category; 13] = [
        Category::Appearance,
        Category::Browsing,
        Category::Viewer,
        Category::Privacy,
        Category::Security,
        Category::Backup,
        Category::Downloads,
        Category::SignIns,
        Category::Looks,
        Category::Desktop,
        Category::Keyboard,
        Category::Customise,
        Category::About,
    ];

    /// Its name in the list (a screen label Help may name).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Category::Appearance => "Appearance",
            Category::Browsing => "Browsing",
            Category::Viewer => "Viewer & Slideshow",
            Category::Privacy => "Privacy",
            Category::Security => "Security",
            Category::Backup => "Backup",
            Category::Downloads => "Downloads",
            Category::SignIns => "Sign-ins",
            Category::Looks => "Search by look",
            Category::Desktop => "Desktop",
            Category::Keyboard => "Keyboard",
            Category::Customise => "Customise",
            Category::About => "About",
        }
    }

    /// The list row's element id, `settings-cat-<key>`: tests and the keyboard reach it by this.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Category::Appearance => "settings-cat-appearance",
            Category::Browsing => "settings-cat-browsing",
            Category::Viewer => "settings-cat-viewer",
            Category::Privacy => "settings-cat-privacy",
            Category::Security => "settings-cat-security",
            Category::Backup => "settings-cat-backup",
            Category::Downloads => "settings-cat-downloads",
            Category::SignIns => "settings-cat-sign-ins",
            Category::Looks => "settings-cat-looks",
            Category::Desktop => "settings-cat-desktop",
            Category::Keyboard => "settings-cat-keyboard",
            Category::Customise => "settings-cat-customise",
            Category::About => "settings-cat-about",
        }
    }
}

/// When a searchable row is drawn at all: some rows show only on one system, with the engine or for one kind of
/// library, and search must never offer a row its page won't draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Always,
    Encrypted,
    Plain,
    /// Lock when the screen locks: where the desktop announces it (Linux).
    ScreenLock,
    /// Hide from screen sharing: where the system lets an app ask (macOS).
    Sharing,
    /// The download engine is running.
    Engine,
    /// A panel shows the tray.
    Tray,
    /// There is a login item to write.
    LoginItem,
    /// The update check is open in this build (`about::checks_open`).
    Updates,
}

/// One row Search settings can find: its label as drawn, its page, and the Show me name it is ringed by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub label: &'static str,
    pub category: Category,
    pub target: &'static str,
    pub only: Only,
}

const fn entry(label: &'static str, category: Category, target: &'static str, only: Only) -> Entry {
    Entry {
        label,
        category,
        target,
        only,
    }
}

/// Every row Search settings finds, in page order. A row drawn by `row` is named by its label; the others by the
/// anchor already on them. `entries_drawn_on_their_page` (tests/settings.rs) holds each one to its page.
pub const ENTRIES: &[Entry] = &[
    entry("Theme", Category::Appearance, "theme-import", Only::Always),
    entry("Light or dark", Category::Appearance, "Light or dark", Only::Always),
    entry("Accent", Category::Appearance, "Accent", Only::Always),
    entry("Text size", Category::Appearance, "Text size", Only::Always),
    entry("Font", Category::Appearance, "Font", Only::Always),
    entry("Flat look", Category::Appearance, "Flat look", Only::Always),
    entry("Density", Category::Browsing, "Density", Only::Always),
    entry("Thumbnail size", Category::Browsing, "Thumbnail size", Only::Always),
    entry("Layout", Category::Browsing, "Layout", Only::Always),
    entry(
        "Play animations in grids",
        Category::Browsing,
        "Play animations in grids",
        Only::Always,
    ),
    entry("Rotate covers", Category::Browsing, "Rotate covers", Only::Always),
    entry("Tag groups", Category::Browsing, "tag-groups", Only::Always),
    entry(
        "Rename or delete a tag",
        Category::Browsing,
        "tag-everywhere",
        Only::Always,
    ),
    entry("Filmstrip and bars", Category::Viewer, "viewer-bars", Only::Always),
    entry("At the last picture", Category::Viewer, "viewer-wrap", Only::Always),
    entry("Opens at", Category::Viewer, "Opens at", Only::Always),
    entry(
        "Zoom when you move on",
        Category::Viewer,
        "Zoom when you move on",
        Only::Always,
    ),
    entry(
        "After a star or rating",
        Category::Viewer,
        "After a star or rating",
        Only::Always,
    ),
    entry("Mouse wheel", Category::Viewer, "Mouse wheel", Only::Always),
    entry("Double-click", Category::Viewer, "Double-click", Only::Always),
    entry(
        "Swipe to change pictures",
        Category::Viewer,
        "Swipe to change pictures",
        Only::Always,
    ),
    entry("Speed", Category::Viewer, "Speed", Only::Always),
    entry("Order", Category::Viewer, "Order", Only::Always),
    entry("Transition", Category::Viewer, "Transition", Only::Always),
    entry("Loop", Category::Viewer, "Loop", Only::Always),
    entry("Blur thumbnails", Category::Privacy, "blur", Only::Always),
    entry("Quick-hide key", Category::Privacy, "quick-hide-key", Only::Always),
    entry(
        "Hide from screen sharing",
        Category::Privacy,
        "hide-sharing",
        Only::Sharing,
    ),
    entry("Clear what I've seen", Category::Privacy, "clear-seen", Only::Always),
    // a plain library's row says it comes with encrypting (first five minutes, finding 3)
    entry("Passphrase", Category::Security, "passphrase-set", Only::Always),
    entry("Recovery key", Category::Security, "security", Only::Encrypted),
    entry("Encryption", Category::Security, "security", Only::Plain),
    entry("Verify the library", Category::Security, "verify-run", Only::Always),
    entry("Lock after", Category::Security, "Lock after", Only::Encrypted),
    entry(
        "Lock when the computer sleeps",
        Category::Security,
        "Lock when the computer sleeps",
        Only::Encrypted,
    ),
    entry(
        "Lock when the screen locks",
        Category::Security,
        "lock-screen",
        Only::ScreenLock,
    ),
    entry("Backup folder", Category::Backup, "backup", Only::Always),
    entry("Back up now", Category::Backup, "backup-run", Only::Always),
    entry("Check the backup", Category::Backup, "backup", Only::Always),
    entry("Restore from a backup…", Category::Backup, "backup", Only::Always),
    entry("Rebuild file folder", Category::Backup, "rebuild", Only::Always),
    entry("Rebuild passphrase", Category::Backup, "rebuild", Only::Always),
    entry("Write now", Category::Backup, "rebuild-write", Only::Always),
    entry("Speed limit", Category::Downloads, "speed-limit", Only::Engine),
    entry("Pages a minute", Category::Downloads, "pages-per-minute", Only::Engine),
    entry(
        "Pictures a minute",
        Category::Downloads,
        "pictures-per-minute",
        Only::Engine,
    ),
    entry(
        "Download only between",
        Category::Downloads,
        "download-hours",
        Only::Engine,
    ),
    entry(
        "Galleries at once",
        Category::Downloads,
        "galleries-at-once",
        Only::Engine,
    ),
    entry(
        "From one site at once",
        Category::Downloads,
        "galleries-per-site",
        Only::Engine,
    ),
    entry(
        "Slow down when a site refuses",
        Category::Downloads,
        "slow-down",
        Only::Engine,
    ),
    entry("Convert to WebP", Category::Downloads, "webp", Only::Engine),
    entry(
        "Remove camera and location data",
        Category::Downloads,
        "strip-exif",
        Only::Engine,
    ),
    entry(
        "Skip similar pictures",
        Category::Downloads,
        "skip-similar",
        Only::Engine,
    ),
    entry("Largest video", Category::Downloads, "largest-video", Only::Engine),
    entry("Keep free on the disk", Category::Downloads, "keep-free", Only::Engine),
    entry(
        "Smallest picture",
        Category::Downloads,
        "smallest-long-side",
        Only::Engine,
    ),
    entry("Long side", Category::Downloads, "smallest-long-side", Only::Engine),
    entry("Width", Category::Downloads, "smallest-width", Only::Engine),
    entry("Height", Category::Downloads, "smallest-height", Only::Engine),
    entry("More pictures than", Category::Downloads, "ask-pictures", Only::Engine),
    entry("Bigger than", Category::Downloads, "ask-size", Only::Engine),
    entry(
        "Try failed downloads again",
        Category::Downloads,
        "retry-mode",
        Only::Engine,
    ),
    entry("At night between", Category::Downloads, "retry-hours", Only::Engine),
    entry("Every", Category::Downloads, "retry-every", Only::Engine),
    entry("At most", Category::Downloads, "retry-tries", Only::Engine),
    entry("Skip titles with", Category::Downloads, "skip-words", Only::Engine),
    entry("Only titles with", Category::Downloads, "only-words", Only::Engine),
    entry(
        "Pictures saved before",
        Category::Downloads,
        "pictures-saved-before",
        Only::Engine,
    ),
    entry("Search by look", Category::Looks, "looks-on", Only::Always),
    entry("Face model", Category::Privacy, "blur-faces", Only::Always),
    entry("Upscale model", Category::Viewer, "upscale", Only::Always),
    entry("Sign-ins", Category::SignIns, "sign-ins", Only::Engine),
    entry("Import cookies.txt", Category::SignIns, "sign-ins-import", Only::Engine),
    entry(KEEP_RUNNING, Category::Desktop, "keep-running", Only::Tray),
    entry(START_AT_LOGIN, Category::Desktop, "start-at-login", Only::LoginItem),
    entry(PLAIN_TRAY_ICON, Category::Desktop, "plain-tray-icon", Only::Tray),
    entry(BROWSER_EXTENSION, Category::Desktop, "browser-extension", Only::Always),
    entry("Keyboard shortcuts", Category::Keyboard, "keys-section", Only::Always),
    entry("Toolbars", Category::Customise, "toolbars-section", Only::Always),
    entry("Sidebar", Category::Customise, "sidebar-section", Only::Always),
    entry("Start screen", Category::Customise, "start-screen", Only::Always),
    entry("Version", Category::About, "Version", Only::Always),
    entry("Data folder", Category::About, "Data folder", Only::Always),
    entry("Third-party licences", Category::About, "about-section", Only::Always),
    entry("Copy details", Category::About, "about-section", Only::Always),
    entry("Check for updates", Category::About, "Check for updates", Only::Updates),
    entry("Start over", Category::About, "start-over-section", Only::Always),
];

/// The page a Show me name sits on, so Show me (Search settings, a tour) opens it first. Section anchors not in `ENTRIES` are listed
/// here; a name on no page is Appearance's (the page Settings opens on).
#[must_use]
pub fn category_of(target: &str) -> Category {
    if let Some(e) = ENTRIES.iter().find(|e| e.target == target) {
        return e.category;
    }
    match target {
        "lock-help" | "locking" => Category::Security,
        "search-by-look" => Category::Looks,
        "desktop-section" => Category::Desktop,
        "updates-section" => Category::About,
        _ => Category::Appearance,
    }
}

/// The rows whose label holds every word of `query` (any case), in page order; none for an empty query.
#[must_use]
pub fn matching(query: &str, shown: impl Fn(Only) -> bool) -> Vec<&'static Entry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    ENTRIES
        .iter()
        .filter(|e| shown(e.only))
        .filter(|e| {
            let label = e.label.to_lowercase();
            words.iter().all(|w| label.contains(w.as_str()))
        })
        .collect()
}

/// The search field's placeholder, and its accessible name.
pub const SEARCH_SETTINGS: &str = "Search settings";
/// Under the search field when no row's label holds what is typed.
pub const NO_SETTING: &str = "No setting has that name";

/// The font list's first entry: the system's own UI font.
pub const SYSTEM_FONT: &str = "System";
/// Under the accent when a custom colour reads poorly on the window's background (under 3:1).
pub const HARD_TO_SEE: &str = "This colour may be hard to see";
pub const ORDERS: [Order; 2] = [Order::Gallery, Order::Shuffle];
pub const TRANSITIONS: [Transition; 3] = [Transition::Fade, Transition::KenBurns, Transition::None];

pub type Labels = SelectState<Vec<&'static str>>;
/// One **Smallest picture** row: its select and its **Custom** field.
pub type SideControls = (Entity<Labels>, Entity<InputState>);
type Fonts = SelectState<SearchableVec<SharedString>>;

/// The controls that keep their own state (the slider and the selects), made when Settings opens.
pub struct SettingsState {
    pub speed: Entity<SliderState>,
    pub order: Entity<Labels>,
    pub transition: Entity<Labels>,
    pub font: Entity<Fonts>,
    /// **Custom**: any accent colour.
    pub accent_picker: Entity<ColorPickerState>,
    /// Settings › Downloads: the speed limit's field and the download hours' two selects.
    pub speed_limit: Entity<InputState>,
    /// **Pages a minute** and **Pictures a minute**: empty for no limit.
    pub pages_per_minute: Entity<InputState>,
    pub pictures_per_minute: Entity<InputState>,
    pub from_hour: Entity<Labels>,
    pub to_hour: Entity<Labels>,
    /// **Smallest picture**: each side's select and its **Custom** field, in `SMALLEST_SIDES`' order.
    pub smallest: Vec<SideControls>,
    /// **Retries**' night window: its two selects.
    pub retry_from: Entity<Labels>,
    pub retry_to: Entity<Labels>,
    /// **Skip titles with** and **Only titles with**: words separated by commas.
    pub skip_words: Entity<InputState>,
    pub only_words: Entity<InputState>,
    /// **Search settings**: finds rows on every page by their labels.
    pub search: Entity<InputState>,
    /// The page's scroll, so Show me can bring a row below the fold into the window.
    pub scroll: ScrollHandle,
    _watch: Vec<Subscription>,
}

/// The download hours' choices, whole hours by the local clock.
pub const HOURS: [&str; 24] = [
    "00:00", "01:00", "02:00", "03:00", "04:00", "05:00", "06:00", "07:00", "08:00", "09:00", "10:00", "11:00",
    "12:00", "13:00", "14:00", "15:00", "16:00", "17:00", "18:00", "19:00", "20:00", "21:00", "22:00", "23:00",
];
/// The hours the switch turns on with: the night, as automatic retries' night window.
pub const DEFAULT_HOURS: [u32; 2] = [1, 7];
/// The speed limit's field when what's typed isn't a whole number.
pub const NOT_A_SPEED: &str = "A whole number of KB/s, or empty for no limit";

/// The speed limit as typed: `Ok(None)` empty (no limit), `Ok(Some(k))` a whole number of KB/s above 0.
pub fn parse_speed(text: &str) -> Result<Option<u32>, &'static str> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.parse::<u32>().ok().filter(|k| *k > 0).map(Some).ok_or(NOT_A_SPEED)
}

/// A requests-a-minute field as typed: `Ok(None)` empty (no limit), `Ok(Some(n))` a whole number within `bounds`;
/// anything else is the field's note, and the last good value stays.
pub fn parse_per_minute(text: &str, bounds: &RangeInclusive<u32>) -> Result<Option<u32>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.parse::<u32>()
        .ok()
        .filter(|n| bounds.contains(n))
        .map(Some)
        .ok_or_else(|| {
            format!(
                "A whole number from {} to {}, or empty for no limit",
                bounds.start(),
                bounds.end()
            )
        })
}

/// The slider's step for an interval: faster to the right, as a speed slider reads.
#[must_use]
pub fn speed_step(interval: u32) -> f32 {
    let at = SPEEDS.iter().position(|&s| s >= interval).unwrap_or(SPEEDS.len() - 1);
    f32::from(u8::try_from(SPEEDS.len() - 1 - at).unwrap_or(0))
}

/// The interval at a slider step.
#[must_use]
pub fn step_interval(step: f32) -> u32 {
    let last = SPEEDS.len() - 1;
    // clamped into 0..=last first, so the cast neither truncates nor wraps
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let at = step.round().clamp(0., f32::from(u8::try_from(last).unwrap_or(0))) as usize;
    SPEEDS[last - at]
}

/// The font list: System first, then the installed families that draw Latin text. Names starting with a dot are
/// GPUI's virtual families, and symbol and emoji families would make the interface unreadable.
pub fn font_choices(text: &TextSystem) -> Vec<SharedString> {
    let mut fonts: Vec<SharedString> = vec![SYSTEM_FONT.into()];
    fonts.extend(
        text.all_font_names()
            .into_iter()
            .filter(|f| !f.starts_with('.') && f != SYSTEM_FONT && look::draws_latin(text, f))
            .map(SharedString::from),
    );
    fonts
}

/// The font list, made once per process (see `SettingsState::new`).
static FONTS: OnceLock<Vec<SharedString>> = OnceLock::new();

/// The font list once it has been made, if it has.
#[must_use]
pub fn listed_fonts() -> Option<&'static [SharedString]> {
    FONTS.get().map(Vec::as_slice)
}

/// The list as the select shows it, and where the chosen family is in it: System first; a chosen family the list
/// doesn't have (chosen on another machine, since removed, or the list not made yet) is still listed, so the select
/// says what is set.
fn with_chosen(listed: Vec<SharedString>, chosen: Option<&str>, first: &'static str) -> (Vec<SharedString>, usize) {
    let mut fonts = listed;
    if fonts.first().is_some_and(|f| f == SYSTEM_FONT) {
        fonts.remove(0);
    }
    fonts.insert(0, first.into());
    let at = match chosen {
        None => 0,
        Some(f) => fonts.iter().position(|n| n == f).unwrap_or_else(|| {
            fonts.insert(1, f.to_string().into());
            1
        }),
    };
    (fonts, at)
}

impl SettingsState {
    #[allow(clippy::too_many_lines)] // one control after another, each with its subscription
    pub fn new(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Self {
        let p = app.prefs.viewer;
        let last = f32::from(u8::try_from(SPEEDS.len() - 1).unwrap_or(0));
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
        let transition =
            cx.new(|cx| SelectState::new(TRANSITIONS.map(Transition::label).to_vec(), transition_at, window, cx));
        let chosen = app.prefs.appearance.font.clone();
        let font = {
            let (fonts, at) = with_chosen(FONTS.get().cloned().unwrap_or_default(), chosen.as_deref(), SYSTEM_FONT);
            cx.new(|cx| {
                SelectState::new(SearchableVec::new(fonts), Some(IndexPath::new(at)), window, cx).searchable(true)
            })
        };
        let accent_picker = cx.new(|cx| {
            let state = ColorPickerState::new(window, cx);
            match app.prefs.appearance.accent_custom.as_deref().and_then(look::parse_hex) {
                Some(c) => state.default_value(c),
                None => state,
            }
        });
        if FONTS.get().is_none() {
            // asking every family whether it draws Latin text takes a noticeable moment (~140 ms on a desktop with
            // many fonts), so it runs off the UI thread once per process; the select says System until it is done
            let text = cx.text_system().clone();
            let listed = cx.background_spawn(async move { FONTS.get_or_init(|| font_choices(&text)).clone() });
            let state = font.downgrade();
            cx.spawn_in(window, async move |_, cx| {
                let listed = listed.await;
                let _ = state.update_in(cx, |s, window, cx| {
                    let (fonts, _) = with_chosen(listed, chosen.as_deref(), SYSTEM_FONT);
                    s.set_items(SearchableVec::new(fonts), window, cx);
                });
            })
            .detach();
        }
        let (speed_limit, from_hour, to_hour, mut watch) = download_controls(app, window, cx);
        let (pages_per_minute, pages_watch) = per_minute_field(
            app.prefs.downloads.pages_per_minute,
            PAGES_PER_MINUTE,
            |d, n| DownloadPrefs {
                pages_per_minute: n,
                ..d
            },
            window,
            cx,
        );
        let (pictures_per_minute, pictures_watch) = per_minute_field(
            app.prefs.downloads.pictures_per_minute,
            PICTURES_PER_MINUTE,
            |d, n| DownloadPrefs {
                pictures_per_minute: n,
                ..d
            },
            window,
            cx,
        );
        watch.extend([pages_watch, pictures_watch]);
        let (smallest, smallest_watch) = smallest_controls(app, window, cx);
        watch.extend(smallest_watch);
        let (retry_from, retry_to, skip_words, only_words, more_watch) = more_download_controls(app, window, cx);
        watch.extend(more_watch);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(SEARCH_SETTINGS));
        watch.push(
            cx.subscribe_in(&search, window, |app, input, e: &InputEvent, window, cx| match e {
                // Enter opens the first row found, as a click on it does
                InputEvent::PressEnter { .. } => {
                    let query = input.read(cx).value();
                    if let Some(&first) = matching(&query, |o| app.settings_row_shown(o)).first() {
                        app.open_settings_row(first, window, cx);
                    }
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
        );
        watch.extend([
            cx.subscribe(&speed, |app, _, event: &SliderEvent, cx| {
                let (SliderEvent::Change(v) | SliderEvent::Release(v)) = event;
                let interval = step_interval(v.start());
                app.set_slide_prefs(
                    SlidePrefs {
                        interval,
                        ..app.prefs.viewer
                    },
                    cx,
                );
            }),
            cx.subscribe(&order, |app, _, event: &SelectEvent<Vec<&'static str>>, cx| {
                if let SelectEvent::Confirm(Some(label)) = event
                    && let Some(&order) = ORDERS.iter().find(|o| o.label() == *label)
                {
                    app.set_slide_prefs(
                        SlidePrefs {
                            order,
                            ..app.prefs.viewer
                        },
                        cx,
                    );
                }
            }),
            cx.subscribe(&transition, |app, _, event: &SelectEvent<Vec<&'static str>>, cx| {
                if let SelectEvent::Confirm(Some(label)) = event
                    && let Some(&transition) = TRANSITIONS.iter().find(|t| t.label() == *label)
                {
                    app.set_slide_prefs(
                        SlidePrefs {
                            transition,
                            ..app.prefs.viewer
                        },
                        cx,
                    );
                }
            }),
            cx.subscribe(&font, |app, _, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    let font = (name != SYSTEM_FONT).then(|| name.to_string());
                    app.set_look(
                        Look {
                            font,
                            ..app.prefs.appearance.clone()
                        },
                        cx,
                    );
                }
            }),
            cx.subscribe(&accent_picker, |app, _, event: &ColorPickerEvent, cx| {
                if let ColorPickerEvent::Change(Some(c)) = event {
                    let hex = look::to_hex(gpui_kit::Hsla { a: 1., ..*c });
                    app.set_look(with_look(app, |l| l.accent_custom = Some(hex)), cx);
                }
            }),
        ]);
        SettingsState {
            speed_limit,
            pages_per_minute,
            pictures_per_minute,
            from_hour,
            to_hour,
            smallest,
            retry_from,
            retry_to,
            skip_words,
            only_words,
            speed,
            order,
            transition,
            font,
            accent_picker,
            search,
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }

    /// After the controls are made again (a reset): the page stays where it was scrolled, with what Search settings
    /// holds.
    pub fn keep_place(&mut self, old: SettingsState, window: &mut Window, cx: &mut Context<MezzotintApp>) {
        self.scroll = old.scroll;
        let query = old.search.read(cx).value();
        if !query.is_empty() {
            self.search.update(cx, |s, cx| s.set_value(query, window, cx));
        }
    }
}

/// Settings › Downloads' controls: the speed limit's field and the hours' two selects, each saving as it changes.
fn download_controls(
    app: &MezzotintApp,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> (Entity<InputState>, Entity<Labels>, Entity<Labels>, Vec<Subscription>) {
    let d = &app.prefs.downloads;
    let speed_limit = cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder("No limit");
        if let Some(k) = d.max_kbps {
            state.set_value(k.to_string(), window, cx);
        }
        state
    });
    let [from, to] = d.hours.unwrap_or(DEFAULT_HOURS);
    let hour = |h: u32, window: &mut Window, cx: &mut Context<MezzotintApp>| {
        let at = usize::try_from(h).ok().filter(|h| *h < 24).map(IndexPath::new);
        cx.new(|cx| SelectState::new(HOURS.to_vec(), at, window, cx))
    };
    let (from_hour, to_hour) = (hour(from, window, cx), hour(to, window, cx));
    let picked_hour = |label: &str| {
        HOURS
            .iter()
            .position(|h| *h == label)
            .and_then(|h| u32::try_from(h).ok())
    };
    let watch = vec![
        cx.subscribe(&speed_limit, |app, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change)
                && let Ok(max_kbps) = parse_speed(&input.read(cx).value())
            {
                let d = DownloadPrefs {
                    max_kbps,
                    ..app.prefs.downloads.clone()
                };
                app.set_download_prefs(d, cx);
            }
            cx.notify();
        }),
        cx.subscribe(&from_hour, move |app, _, e: &SelectEvent<Vec<&'static str>>, cx| {
            if let SelectEvent::Confirm(Some(label)) = e
                && let (Some(h), Some([_, to])) = (picked_hour(label), app.prefs.downloads.hours)
            {
                let d = DownloadPrefs {
                    hours: Some([h, to]),
                    ..app.prefs.downloads.clone()
                };
                app.set_download_prefs(d, cx);
            }
        }),
        cx.subscribe(&to_hour, move |app, _, e: &SelectEvent<Vec<&'static str>>, cx| {
            if let SelectEvent::Confirm(Some(label)) = e
                && let (Some(h), Some([from, _])) = (picked_hour(label), app.prefs.downloads.hours)
            {
                let d = DownloadPrefs {
                    hours: Some([from, h]),
                    ..app.prefs.downloads.clone()
                };
                app.set_download_prefs(d, cx);
            }
        }),
    ];
    (speed_limit, from_hour, to_hour, watch)
}

/// A requests-a-minute field (**Pages a minute**, **Pictures a minute**): saved as it is typed when it reads, so the
/// engine takes the new limit at once, as the speed limit does.
fn per_minute_field(
    now: Option<u32>,
    bounds: RangeInclusive<u32>,
    with: fn(DownloadPrefs, Option<u32>) -> DownloadPrefs,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> (Entity<InputState>, Subscription) {
    let field = cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder("No limit");
        if let Some(n) = now {
            state.set_value(n.to_string(), window, cx);
        }
        state
    });
    let watch = cx.subscribe(&field, move |app, input, e: &InputEvent, cx| {
        if matches!(e, InputEvent::Change)
            && let Ok(n) = parse_per_minute(&input.read(cx).value(), &bounds)
        {
            app.set_download_prefs(with(app.prefs.downloads.clone(), n), cx);
        }
        cx.notify();
    });
    (field, watch)
}

/// **Smallest picture**'s choices: off, the common sizes, then `CUSTOM_SIZE`, which shows a field for any number.
pub const SMALLEST_CHOICES: [&str; 8] = [
    "Off",
    "800 px",
    "1080 px",
    "1280 px",
    "1920 px",
    "2560 px",
    "3840 px",
    CUSTOM_SIZE,
];
pub const CUSTOM_SIZE: &str = "Custom";
/// **Smallest picture**'s rows: their labels and ids (`settings-<id>`, its field `settings-<id>-custom`, its note
/// `<id>-bad`), in `Smallest`'s order.
pub const SMALLEST_SIDES: [(&str, &str); 3] = [
    ("Long side", "smallest-long-side"),
    ("Width", "smallest-width"),
    ("Height", "smallest-height"),
];
/// A **Custom** field's note when what's typed isn't a size.
pub const NOT_PIXELS: &str = "A whole number of pixels, from 1 to 100000";

/// One side of `Smallest` (`SMALLEST_SIDES`' order); 0 is off.
#[must_use]
pub fn smallest_side(s: Smallest, side: usize) -> Option<u32> {
    [s.long_side, s.width, s.height]
        .get(side)
        .copied()
        .flatten()
        .filter(|n| *n > 0)
}

fn with_side(mut s: Smallest, side: usize, v: Option<u32>) -> Smallest {
    match side {
        0 => s.long_side = v,
        1 => s.width = v,
        _ => s.height = v,
    }
    s
}

/// The choice a saved side shows: off, its common size, or **Custom**.
#[must_use]
pub fn smallest_choice(v: Option<u32>) -> usize {
    v.map_or(0, |n| {
        SMALLEST_CHOICES
            .iter()
            .position(|c| c.strip_suffix(" px").and_then(|c| c.parse().ok()) == Some(n))
            .unwrap_or(SMALLEST_CHOICES.len() - 1)
    })
}

/// A **Custom** field as typed: `Ok(None)` empty (nothing saved yet), `Ok(Some(n))` a size within `SMALLEST_PX`;
/// anything else is the field's note, and the last good value stays.
pub fn parse_pixels(text: &str) -> Result<Option<u32>, &'static str> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.parse::<u32>()
        .ok()
        .filter(|n| SMALLEST_PX.contains(n))
        .map(Some)
        .ok_or(NOT_PIXELS)
}

fn custom_chosen(select: &Entity<Labels>, cx: &gpui_kit::App) -> bool {
    select.read(cx).selected_index(cx).map(|ix| ix.row) == Some(SMALLEST_CHOICES.len() - 1)
}

/// **Smallest picture**'s three selects and their **Custom** fields. A common size or Off saves at once; Custom shows
/// the field (holding the size saved, when it is one) and saves what is typed there once it reads.
fn smallest_controls(
    app: &MezzotintApp,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> (Vec<SideControls>, Vec<Subscription>) {
    let mut controls = Vec::new();
    let mut watch = Vec::new();
    for side in 0..SMALLEST_SIDES.len() {
        let now = smallest_side(app.prefs.downloads.smallest, side);
        let at = smallest_choice(now);
        let select = cx.new(|cx| SelectState::new(SMALLEST_CHOICES.to_vec(), Some(IndexPath::new(at)), window, cx));
        let field = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Pixels");
            if let Some(n) = now.filter(|_| at == SMALLEST_CHOICES.len() - 1) {
                state.set_value(n.to_string(), window, cx);
            }
            state
        });
        let typed = field.clone();
        watch.push(cx.subscribe_in(
            &select,
            window,
            move |app, _, e: &SelectEvent<Vec<&'static str>>, window, cx| {
                let SelectEvent::Confirm(Some(label)) = e else { return };
                if *label == CUSTOM_SIZE {
                    let saved = smallest_side(app.prefs.downloads.smallest, side);
                    typed.update(cx, |f, cx| {
                        if f.value().trim().is_empty()
                            && let Some(n) = saved
                        {
                            f.set_value(n.to_string(), window, cx);
                        }
                        f.focus(window, cx);
                    });
                } else {
                    let v = label.strip_suffix(" px").and_then(|n| n.parse().ok());
                    let d = DownloadPrefs {
                        smallest: with_side(app.prefs.downloads.smallest, side, v),
                        ..app.prefs.downloads.clone()
                    };
                    app.set_download_prefs(d, cx);
                }
                cx.notify();
            },
        ));
        let chosen = select.clone();
        watch.push(
            cx.subscribe_in(&field, window, move |app, input, e: &InputEvent, window, cx| {
                if !custom_chosen(&chosen, cx) {
                    return;
                }
                let typed = parse_pixels(&input.read(cx).value());
                let saved = smallest_side(app.prefs.downloads.smallest, side);
                match e {
                    InputEvent::Change => {
                        if let Ok(Some(n)) = typed {
                            let d = DownloadPrefs {
                                smallest: with_side(app.prefs.downloads.smallest, side, Some(n)),
                                ..app.prefs.downloads.clone()
                            };
                            app.set_download_prefs(d, cx);
                        }
                    }
                    // left showing other than what is saved (a bad size, nothing typed, or a common size typed):
                    // the row shows what is saved
                    InputEvent::Blur if smallest_choice(saved) != SMALLEST_CHOICES.len() - 1 || typed != Ok(saved) => {
                        let at = smallest_choice(saved);
                        if at == SMALLEST_CHOICES.len() - 1
                            && let Some(n) = saved
                        {
                            input.update(cx, |f, cx| f.set_value(n.to_string(), window, cx));
                        } else {
                            chosen.update(cx, |s, cx| s.set_selected_index(Some(IndexPath::new(at)), window, cx));
                        }
                    }
                    _ => {}
                }
                cx.notify();
            }),
        );
        controls.push((select, field));
    }
    (controls, watch)
}

/// Settings › Downloads' **Smallest picture**: a row per side, each a select with **Custom**'s field beside it.
fn smallest_section(state: &SettingsState, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    for ((label, id), (select, field)) in SMALLEST_SIDES.iter().zip(&state.smallest) {
        let custom = custom_chosen(select, cx);
        let control = div()
            .id(SharedString::from(format!("settings-{id}")))
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(rems(7.)).child(Select::new(select).accessibility_label(*label)))
            .when(custom, |d| d.child(unit_field(&format!("{id}-custom"), field, "px")));
        rows.push(anchor(id, row(label, control, cx)).into_any_element());
        if custom && parse_pixels(&field.read(cx).value()).is_err() {
            notes.push(
                div()
                    .id(SharedString::from(format!("{id}-bad")))
                    .test_support()
                    .text_color(cx.theme().danger)
                    .text_size(rems(0.875))
                    .child(NOT_PIXELS)
                    .into_any_element(),
            );
        }
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(crate::chrome::section_title("Smallest picture"))
        .child(boxed_list(None, rows, cx))
        .children(notes)
        .child(crate::chrome::meta(
            "Pictures smaller than this aren't downloaded: Mezzotint stops reading one as soon as it knows its size. \
             Every size you set must hold.",
            cx,
        ))
        .into_any_element()
}

/// Settings › Downloads' choices beyond the speed and the hours, each a list of (value, label) for a segmented row.
pub const GALLERIES_AT_ONCE: [(usize, &str); 6] = [(1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5"), (6, "6")];
pub const FROM_ONE_SITE: [(usize, &str); 3] = [(1, "1"), (2, "2"), (3, "3")];
/// **Skip similar pictures**: how many of 64 bits a near copy may differ by (`downloads.skipSimilar`).
pub const SIMILAR: [(u32, &str); 4] = [(0, "Off"), (3, "Close copies"), (6, "Near copies"), (10, "Similar")];
/// **Largest video**, in MB.
pub const LARGEST_VIDEO: [(u64, &str); 5] = [
    (512, "512 MB"),
    (1024, "1 GB"),
    (2048, "2 GB"),
    (4096, "4 GB"),
    (8192, "8 GB"),
];
/// **Keep free on the disk**, in GB (the engine counts MB).
pub const KEEP_FREE: [(u64, &str); 5] = [(1, "1 GB"), (2, "2 GB"), (5, "5 GB"), (10, "10 GB"), (20, "20 GB")];
/// **More pictures than**: 0 never asks.
pub const ASK_PICTURES: [(u64, &str); 5] = [(0, "Never"), (100, "100"), (250, "250"), (500, "500"), (1000, "1000")];
/// **Bigger than**, in MB: 0 never asks.
pub const ASK_SIZE: [(u64, &str); 5] = [
    (0, "Never"),
    (250, "250 MB"),
    (1024, "1 GB"),
    (2048, "2 GB"),
    (5120, "5 GB"),
];
/// **Try failed downloads again**.
pub const RETRY_MODES: [(RetryMode, &str); 3] = [
    (RetryMode::Off, "Off"),
    (RetryMode::Night, "At night"),
    (RetryMode::Always, "Any time"),
];
/// **Every**, in minutes.
pub const RETRY_EVERY: [(u32, &str); 4] = [(15, "15 min"), (30, "30 min"), (60, "1 hour"), (120, "2 hours")];
/// **At most**, in tries.
pub const RETRY_TRIES: [(u32, &str); 4] = [(3, "3 tries"), (5, "5 tries"), (10, "10 tries"), (20, "20 tries")];
/// The word fields' placeholder.
pub const WORDS_HINT: &str = "Words, with commas";

/// A word field as typed: each word or phrase between commas, trimmed, empty ones left out.
#[must_use]
pub fn parse_words(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

impl MezzotintApp {
    /// One change to Settings › Downloads: saved, and given to the running engine at once.
    pub fn change_downloads(&mut self, change: impl FnOnce(&mut DownloadPrefs), cx: &mut Context<MezzotintApp>) {
        let mut d = self.prefs.downloads.clone();
        change(&mut d);
        self.set_download_prefs(d, cx);
    }
}

/// The retry window's two selects and the two word fields, each saving as it changes.
#[allow(clippy::type_complexity)] // the four controls, made together like `download_controls`'
fn more_download_controls(
    app: &MezzotintApp,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> (
    Entity<Labels>,
    Entity<Labels>,
    Entity<InputState>,
    Entity<InputState>,
    Vec<Subscription>,
) {
    let retry = app.downloads.as_ref().map_or_default(|dl| dl.settings().auto_retry);
    let hour = |h: u32, window: &mut Window, cx: &mut Context<MezzotintApp>| {
        let at = usize::try_from(h).ok().filter(|h| *h < 24).map(IndexPath::new);
        cx.new(|cx| SelectState::new(HOURS.to_vec(), at, window, cx))
    };
    let (from, to) = (hour(retry.from, window, cx), hour(retry.to, window, cx));
    let words = |now: &[String], window: &mut Window, cx: &mut Context<MezzotintApp>| {
        cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(WORDS_HINT);
            if !now.is_empty() {
                state.set_value(now.join(", "), window, cx);
            }
            state
        })
    };
    let skip = words(&app.prefs.downloads.skip_words, window, cx);
    let only = words(&app.prefs.downloads.only_words, window, cx);
    let picked = |label: &str| {
        HOURS
            .iter()
            .position(|h| *h == label)
            .and_then(|h| u32::try_from(h).ok())
    };
    // a pick of one end keeps the other as the select shows it
    let window_hours = |app: &MezzotintApp, cx: &gpui_kit::App| {
        let at = |s: &Entity<Labels>| s.read(cx).selected_index(cx).and_then(|i| u32::try_from(i.row).ok());
        app.settings
            .as_ref()
            .and_then(|st| Some([at(&st.retry_from)?, at(&st.retry_to)?]))
    };
    let watch = vec![
        cx.subscribe(&from, move |app, _, e: &SelectEvent<Vec<&'static str>>, cx| {
            if let SelectEvent::Confirm(Some(label)) = e
                && let (Some(h), Some([_, to])) = (picked(label), window_hours(app, cx))
            {
                app.change_downloads(|d| d.retry_hours = Some([h, to]), cx);
            }
        }),
        cx.subscribe(&to, move |app, _, e: &SelectEvent<Vec<&'static str>>, cx| {
            if let SelectEvent::Confirm(Some(label)) = e
                && let (Some(h), Some([from, _])) = (picked(label), window_hours(app, cx))
            {
                app.change_downloads(|d| d.retry_hours = Some([from, h]), cx);
            }
        }),
        cx.subscribe(&skip, |app, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let words = parse_words(&input.read(cx).value());
                app.change_downloads(|d| d.skip_words = words, cx);
            }
        }),
        cx.subscribe(&only, |app, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let words = parse_words(&input.read(cx).value());
                app.change_downloads(|d| d.only_words = words, cx);
            }
        }),
    ];
    (from, to, skip, only, watch)
}

/// A segmented row's segments, `<id>-<n>` each.
fn choices<T: Copy>(id: &str, list: &[(T, &'static str)]) -> Vec<(T, Toggle)> {
    list.iter()
        .enumerate()
        .map(|(i, (v, label))| (*v, option(&format!("{id}-{i}")).label(*label)))
        .collect()
}

/// A switch row of Settings › Downloads (`<id>-switch`, ringed as `<id>`).
fn switch_row(
    id: &'static str,
    label: &'static str,
    on: bool,
    set: fn(&mut DownloadPrefs, bool),
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let switch = Switch::new(SharedString::from(format!("{id}-switch")))
        .checked(on)
        .accessibility_label(label)
        .on_click(cx.listener(move |app, on: &bool, _, cx| {
            let on = *on;
            app.change_downloads(|d| set(d, on), cx);
        }));
    anchor(id, row(label, switch, cx)).into_any_element()
}

/// A segmented row of Settings › Downloads (`settings-<id>`, ringed as `<id>`).
fn choice_row<T: Copy + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    now: T,
    list: &[(T, &'static str)],
    set: fn(&mut DownloadPrefs, T),
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let control = segmented(
        id,
        now,
        choices(&format!("settings-{id}"), list),
        move |app, v, cx| app.change_downloads(|d| set(d, v), cx),
        cx,
    );
    anchor(id, row(label, control, cx)).into_any_element()
}

/// A titled section of Settings › Downloads with a note under its rows.
fn download_section(
    title: &'static str,
    rows: Vec<AnyElement>,
    note: &'static str,
    cx: &Context<MezzotintApp>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        // one `?` on the page, on its first section: a link per section would be the same control again
        .child(crate::chrome::section_title(title))
        .child(boxed_list(None, rows, cx))
        .child(crate::chrome::meta(note, cx))
        .into_any_element()
}

/// **Pace**: how many galleries download together, and slowing down by itself.
fn pace_section(now: &DownloadSettings, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let rows = vec![
        choice_row(
            "galleries-at-once",
            "Galleries at once",
            now.galleries_at_once,
            &GALLERIES_AT_ONCE,
            |d, n| d.galleries_at_once = u32::try_from(n).ok(),
            cx,
        ),
        choice_row(
            "galleries-per-site",
            "From one site at once",
            now.galleries_per_site,
            &FROM_ONE_SITE,
            |d, n| d.galleries_per_site = u32::try_from(n).ok(),
            cx,
        ),
        switch_row(
            "slow-down",
            "Slow down when a site refuses",
            now.auto_slow_down,
            |d, on| d.slow_down = on,
            cx,
        ),
    ];
    download_section(
        "Pace",
        rows,
        "Galleries from one site share its pace, so more at once never asks a site faster.",
        cx,
    )
}

/// **Saving**: what a picture is stored as, near copies, videos and the room kept free.
fn saving_section(now: &DownloadSettings, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let rows = vec![
        switch_row("webp", "Convert to WebP", now.convert_to_webp, |d, on| d.webp = on, cx),
        switch_row(
            "strip-exif",
            "Remove camera and location data",
            now.strip_exif,
            |d, on| d.strip_exif = on,
            cx,
        ),
        choice_row(
            "skip-similar",
            "Skip similar pictures",
            now.skip_similar,
            &SIMILAR,
            |d, n| d.skip_similar = Some(n),
            cx,
        ),
        choice_row(
            "largest-video",
            "Largest video",
            now.max_video_mb,
            &LARGEST_VIDEO,
            |d, n| d.max_video_mb = u32::try_from(n).ok(),
            cx,
        ),
        choice_row(
            "keep-free",
            "Keep free on the disk",
            now.min_free_mb / 1024,
            &KEEP_FREE,
            |d, n| d.min_free_gb = u32::try_from(n).ok(),
            cx,
        ),
    ];
    download_section(
        "Saving",
        rows,
        "Removing camera and location data takes the camera, the place and the time a picture was taken out of it. \
         A similar picture already in the library is skipped, unless the new one is bigger. A download stops before \
         the disk has less free than this.",
        cx,
    )
}

/// **Ask first**: a download this big waits for your yes.
fn ask_section(now: &DownloadSettings, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let rows = vec![
        choice_row(
            "ask-pictures",
            "More pictures than",
            now.confirm_pictures,
            &ASK_PICTURES,
            |d, n| d.ask_pictures = u32::try_from(n).ok(),
            cx,
        ),
        choice_row(
            "ask-size",
            "Bigger than",
            now.confirm_mb,
            &ASK_SIZE,
            |d, n| d.ask_mb = u32::try_from(n).ok(),
            cx,
        ),
    ];
    download_section(
        "Ask first",
        rows,
        "A download this big waits on Downloads until you say yes.",
        cx,
    )
}

/// **Retries**: failed downloads tried again by themselves.
fn retry_section(now: &DownloadSettings, state: &SettingsState, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let r = now.auto_retry;
    let night = r.mode == RetryMode::Night;
    let hours = div()
        .id("settings-retry-hours")
        .test_support()
        .flex()
        .items_center()
        .gap_2()
        .when(!night, |d| d.opacity(0.5))
        .child(
            div().w(rems(6.5)).child(
                Select::new(&state.retry_from)
                    .accessibility_label("From")
                    .disabled(!night),
            ),
        )
        .child("and")
        .child(
            div().w(rems(6.5)).child(
                Select::new(&state.retry_to)
                    .accessibility_label("Until")
                    .disabled(!night),
            ),
        );
    let rows = vec![
        choice_row(
            "retry-mode",
            "Try failed downloads again",
            r.mode,
            &RETRY_MODES,
            |d, m| d.retry_mode = Some(m),
            cx,
        ),
        anchor("retry-hours", row("At night between", hours, cx)).into_any_element(),
        choice_row(
            "retry-every",
            "Every",
            r.every_min,
            &RETRY_EVERY,
            |d, n| d.retry_every_min = Some(n),
            cx,
        ),
        choice_row(
            "retry-tries",
            "At most",
            r.max_tries,
            &RETRY_TRIES,
            |d, n| d.retry_tries = Some(n),
            cx,
        ),
    ];
    download_section(
        "Retries",
        rows,
        "A download that didn't finish, or a picture whose full size isn't there yet, is tried again by itself.",
        cx,
    )
}

/// **Find's titles**: the word lists Find and watched folders tick galleries by.
fn words_section(state: &SettingsState, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let field = |id: &str, input: &Entity<InputState>| {
        div()
            .id(SharedString::from(format!("settings-{id}")))
            .test_support()
            .w(rems(16.))
            .child(Input::new(input))
    };
    let rows = vec![
        anchor(
            "skip-words",
            row("Skip titles with", field("skip-words", &state.skip_words), cx),
        )
        .into_any_element(),
        anchor(
            "only-words",
            row("Only titles with", field("only-words", &state.only_words), cx),
        )
        .into_any_element(),
    ];
    download_section(
        "Found galleries",
        rows,
        "Find its galleries and a watched folder leave a gallery unticked when its title has a skip word, or none of \
         the only words when you set some.",
        cx,
    )
}

/// A segment of a segmented control.
fn option(id: &str) -> Toggle {
    let id = gpui_kit::ElementId::from(SharedString::from(id.to_string()));
    crate::qa::note(&id, crate::qa::Kind::Toggle, None);
    Toggle::new(id)
}

/// One of a few, as a segmented control: a click sets the value (clicking the chosen one keeps it). The chosen
/// segment is filled with the accent and set in semibold, so it stands out by fill, contrast and weight in both themes
/// (gpui-kit's own pressed look is a neutral step that all but vanishes in dark).
fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    current: T,
    options: Vec<(T, Toggle)>,
    set: impl Fn(&mut MezzotintApp, T, &mut Context<MezzotintApp>) + 'static,
    cx: &mut Context<MezzotintApp>,
) -> ToggleGroup {
    let values: Vec<T> = options.iter().map(|(v, _)| *v).collect();
    let (fill, ink) = (cx.theme().primary, cx.theme().primary_foreground);
    ToggleGroup::new(id)
        .segmented()
        .single()
        .outline()
        .children(options.into_iter().map(|(v, t)| {
            let chosen = v == current;
            // the gap keeps an icon off its label
            t.checked(chosen).gap_1p5().when(chosen, |t| {
                t.bg(fill)
                    .border_color(fill)
                    .text_color(ink)
                    .font_weight(FontWeight::SEMIBOLD)
            })
        }))
        .on_click(cx.listener(move |app, picked: &Vec<bool>, _, cx| {
            if let Some(i) = picked.iter().position(|&p| p) {
                set(app, values[i], cx);
            }
        }))
}

/// A labelled row of a boxed list.
/// Named by its label for Show me, so Search settings can ring it (`ENTRIES`).
pub(crate) fn row(label: &'static str, control: impl IntoElement, cx: &Context<MezzotintApp>) -> AnyElement {
    anchor(
        label,
        list_row(SharedString::from(format!("row-{label}")), cx)
            .child(label.test_text(label))
            .child(control),
    )
    .into_any_element()
}

/// The ten accent swatches and **Custom**, the chosen one ringed in the text colour; under them a note when a custom
/// colour reads poorly on the window's background.
fn swatches(look: &Look, state: &SettingsState, window: &mut Window, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let (mode, ring, focus_ring) = (cx.theme().mode, cx.theme().foreground, cx.theme().ring);
    let custom = look.accent_custom.as_deref().and_then(look::parse_hex);
    let current = look.accent;
    let hard_to_see = custom.is_some_and(|c| look::contrast(c.to_rgb(), cx.theme().background.to_rgb()) < 3.);
    let presets: Vec<_> = Accent::ALL.iter().map(|a| look::accent(*a, mode).0).collect();
    let picker = div()
        .id("accent-custom")
        .test_support()
        .p(px(2.))
        .rounded_full()
        .border_2()
        .border_color(if custom.is_some() { ring } else { transparent_black() })
        .child(
            ColorPicker::new(&state.accent_picker)
                .featured_colors(presets)
                .small()
                // the chosen colour once there is one; until then a palette says what it opens
                .when(custom.is_none(), |p| p.icon(IconName::Palette))
                .accessibility_label("Custom accent colour"),
        );
    let row = div()
        .id("settings-accent")
        .flex()
        .items_center()
        .gap_1()
        .children(Accent::ALL.map(|accent| {
            let name = accent.name();
            let mut label = name.to_string();
            label[..1].make_ascii_uppercase();
            let id = SharedString::from(format!("accent-{name}"));
            // a tab stop that Enter and Space pick, named for screen readers by its colour
            let focus = crate::chrome::keyed_focus(id.clone(), window, cx);
            crate::qa::note(&gpui_kit::ElementId::from(id.clone()), crate::qa::Kind::Toggle, None);
            let chosen = accent == current && custom.is_none();
            div()
                .id(id)
                .test_support()
                .track_focus(&focus)
                .tab_index(0)
                .role(Role::Button)
                .aria_label(SharedString::from(label.clone()))
                .aria_selected(chosen)
                // a ring in the accent just outside the swatch, not a tint: a tint under 3:1 is no focus to see, and
                // the chosen one's border is already taken (`focus_visible`)
                .focus_visible(move |s| {
                    s.shadow(vec![
                        gpui_kit::BoxShadow::new(px(0.), px(0.), focus_ring)
                            .blur_radius(px(0.))
                            .spread_radius(px(2.)),
                    ])
                })
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(if chosen { ring } else { transparent_black() })
                .child(div().size(px(20.)).rounded_full().bg(look::accent(accent, mode).0))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(cx.listener(move |app, _, _, cx| {
                    // a preset clears the custom colour
                    app.set_look(
                        Look {
                            accent,
                            accent_custom: None,
                            ..app.prefs.appearance.clone()
                        },
                        cx,
                    );
                }))
        }))
        .child(anchor("accent-custom", picker));
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap_1()
        .child(row)
        .when(hard_to_see, |d| {
            d.child(
                div()
                    .id("accent-hard-to-see")
                    .test_support()
                    .child(crate::chrome::meta(HARD_TO_SEE, cx)),
            )
        })
        .into_any_element()
}

/// Sets one field of the look, keeping the rest.
fn with_look(app: &MezzotintApp, change: impl FnOnce(&mut Look)) -> Look {
    let mut look = app.prefs.appearance.clone();
    change(&mut look);
    look
}

/// A select in a fixed-width box, so the rows line up.
fn select(id: &'static str, select: AnyElement) -> impl IntoElement {
    // findable by UI tests (a no-op in the app's own build); the select inside is the noted control
    div().id(id).test_support().w(rems(14.)).child(select)
}

fn appearance(
    app: &MezzotintApp,
    state: &SettingsState,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> Vec<AnyElement> {
    let look = app.prefs.appearance.clone();
    let theme = segmented(
        "settings-theme",
        look.theme,
        vec![
            (ThemePref::System, option("settings-theme-system").label("System")),
            (
                ThemePref::Light,
                option("settings-theme-light").icon(IconName::Sun).label("Light"),
            ),
            (
                ThemePref::Dark,
                option("settings-theme-dark").icon(IconName::Moon).label("Dark"),
            ),
        ],
        |app, theme, cx| app.set_look(with_look(app, |l| l.theme = theme), cx),
        cx,
    );
    let theme_rows = crate::themes::rows(app, window, cx);
    let text_size = segmented(
        "settings-text-size",
        look.text_size,
        vec![
            (TextSize::Small, option("settings-text-size-small").label("Small")),
            (TextSize::Default, option("settings-text-size-default").label("Default")),
            (TextSize::Large, option("settings-text-size-large").label("Large")),
            (TextSize::Larger, option("settings-text-size-larger").label("Larger")),
        ],
        |app, text_size, cx| app.set_look(with_look(app, |l| l.text_size = text_size), cx),
        cx,
    );
    // the window's zoom beside it: what it is now, and Reset back to 100 % (the keys change it)
    let zoom = look.zoom;
    let text_size = div()
        .flex()
        .items_center()
        .gap_3()
        .child(text_size)
        .child(
            div()
                .id("settings-zoom")
                .test_support()
                .child(crate::chrome::meta(format!("Zoom {}%", zoom.get()), cx)),
        )
        .child(
            crate::chrome::button("settings-zoom-reset", crate::qa::Kind::Button)
                .label("Reset zoom")
                .outline()
                .small()
                .disabled(zoom == look::Zoom::default())
                .on_click(cx.listener(|app, _, _, cx| app.set_zoom(look::Zoom::default(), cx))),
        );
    let accents = swatches(&look, state, window, cx);
    // the warmer look's glow, dialog band and rounder lists off (`warmth`)
    let flat = crate::chrome::switch("flat-look-toggle")
        .checked(look.flat)
        .accessibility_label("Flat look")
        .on_click(cx.listener(|app, on: &bool, _, cx| {
            let on = *on;
            app.set_look(with_look(app, |l| l.flat = on), cx);
        }));
    let mut rows = theme_rows;
    rows.extend([
        row("Light or dark", theme, cx),
        row("Accent", accents, cx),
        row("Text size", text_size, cx),
        row(
            "Font",
            select(
                "settings-font",
                crate::chrome::select("settings-font-select", "Font", Select::new(&state.font)).into_any_element(),
            ),
            cx,
        ),
        row("Flat look", flat, cx),
    ]);
    rows
}

/// Settings › Browsing's own rows: how the grids are laid out (Tag groups follows them as its own section).
fn browsing(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Vec<AnyElement> {
    let look = app.prefs.appearance.clone();
    let density = segmented(
        "settings-density",
        look.density,
        vec![
            (Density::Compact, option("settings-density-compact").label("Compact")),
            (
                Density::Comfortable,
                option("settings-density-comfortable").label("Comfortable"),
            ),
        ],
        |app, density, cx| app.set_look(with_look(app, |l| l.density = density), cx),
        cx,
    );
    let thumb_size = segmented(
        "settings-thumb-size",
        look.thumb_size,
        vec![
            (ThumbSize::Small, option("settings-thumb-size-small").label("Small")),
            (ThumbSize::Medium, option("settings-thumb-size-medium").label("Medium")),
            (ThumbSize::Large, option("settings-thumb-size-large").label("Large")),
        ],
        |app, thumb_size, cx| app.set_look(with_look(app, |l| l.thumb_size = thumb_size), cx),
        cx,
    );
    let layout = segmented(
        "settings-layout",
        look.layout,
        Layout::ALL
            .into_iter()
            .map(|l| (l, option(&format!("settings-layout-{}", l.name())).label(l.label())))
            .collect(),
        |app, layout, cx| app.set_look(with_look(app, |l| l.layout = layout), cx),
        cx,
    );
    let play = segmented(
        "settings-grid-play",
        look.grid_animations,
        crate::moving::GridPlay::ALL
            .into_iter()
            .map(|p| (p, option(&format!("settings-grid-play-{}", p.name())).label(p.label())))
            .collect(),
        |app, play, cx| app.set_look(with_look(app, |l| l.grid_animations = play), cx),
        cx,
    );
    let rotate = Switch::new("rotate-covers-toggle")
        .checked(look.rotate_covers)
        .accessibility_label("Rotate covers")
        .on_click(cx.listener(|app, on: &bool, _, cx| {
            let on = *on;
            app.set_look(with_look(app, |l| l.rotate_covers = on), cx);
        }));
    vec![
        row("Density", density, cx),
        row("Thumbnail size", thumb_size, cx),
        row("Layout", layout, cx),
        row("Play animations in grids", play, cx),
        row("Rotate covers", rotate, cx),
    ]
}

fn privacy(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Vec<AnyElement> {
    // both keys as equal caps, the same size and weight, the words in the tooltips (also each segment's accessible
    // name); the chosen segment's cap sits on the plain background so it stays a cap on the accent fill
    let theme = cx.theme();
    let (fg, plain, muted) = (theme.foreground, theme.background, theme.muted);
    let chosen = app.prefs.hide_key;
    let kbd = |key: &'static str, this: HideKey| {
        Keystroke::parse(key).ok().map(|k| {
            crate::chrome::keycap_for(&k, cx)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .bg(if this == chosen { plain } else { muted })
        })
    };
    let hide_key = segmented(
        "hide-key",
        app.prefs.hide_key,
        vec![
            (
                HideKey::Backquote,
                option("hide-key-backquote")
                    .tooltip("Backtick")
                    .children(kbd("`", HideKey::Backquote)),
            ),
            (
                HideKey::F9,
                option("hide-key-f9").tooltip("F9").children(kbd("f9", HideKey::F9)),
            ),
        ],
        MezzotintApp::set_hide_key,
        cx,
    );
    let blur = Switch::new("blur-toggle")
        .checked(app.prefs.blur)
        .accessibility_label("Blur thumbnails")
        .on_click(cx.listener(|app, on: &bool, _, cx| app.set_blur(*on, cx)));
    let mut rows = vec![
        anchor("blur", row("Blur thumbnails", blur, cx)).into_any_element(),
        anchor("quick-hide-key", row("Quick-hide key", hide_key, cx)).into_any_element(),
    ];
    // only where the system lets an app ask (macOS); Linux has no way to
    if crate::sharing::AVAILABLE {
        let sharing = Switch::new("hide-sharing-toggle")
            .checked(app.prefs.privacy.hide_from_sharing)
            .accessibility_label("Hide from screen sharing")
            .on_click(cx.listener(|app, on: &bool, _, cx| app.set_hide_sharing(*on, cx)));
        rows.push(anchor("hide-sharing", row("Hide from screen sharing", sharing, cx)).into_any_element());
    }
    // what was opened marks galleries and pictures seen (the `unseen` search) and leaves each gallery's place; this
    // forgets both, after asking
    let clear = Button::new("clear-seen")
        .label("Clear what I've seen")
        .outline()
        .on_click(cx.listener(|app, _, window, cx| app.ask_clear_seen(window, cx)));
    rows.push(anchor("clear-seen", row("What you've opened", clear, cx)).into_any_element());
    rows
}

/// Settings › Security's locking rows: the idle time and sleep (an encrypted library's only: a plain one has no key
/// to drop) and, where the desktop tells, the screen lock.
fn locking(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Vec<AnyElement> {
    let mut rows = if app.encrypted() {
        Vec::from(auto_lock(app, cx))
    } else {
        Vec::new()
    };
    // only where the desktop tells (Linux); a plain library is covered instead, so it is never disabled
    if crate::screen_watch::AVAILABLE {
        let screen = Switch::new("lock-screen-toggle")
            .checked(app.prefs.auto_lock.on_screen_lock)
            .accessibility_label("Lock when the screen locks")
            .on_click(cx.listener(|app, on: &bool, _, cx| {
                app.set_auto_lock(
                    AutoLock {
                        on_screen_lock: *on,
                        ..app.prefs.auto_lock
                    },
                    cx,
                );
            }));
        let row = if app.encrypted() {
            row("Lock when the screen locks", screen, cx)
        } else {
            // a plain library has no key to forget: say what the switch does here
            list_row("row-Lock when the screen locks", cx)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child("Lock when the screen locks".test_text("Lock when the screen locks"))
                        .child(crate::chrome::meta(SCREEN_LOCK_PLAIN, cx)),
                )
                .child(screen)
                .into_any_element()
        };
        rows.push(anchor("lock-screen", row).into_any_element());
    }
    rows
}

/// Auto-lock's two rows: the idle time and the sleep switch.
fn auto_lock(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> [AnyElement; 2] {
    let a = app.prefs.auto_lock;
    let mut choices = vec![(None, option("lock-idle-off").label("Off"))];
    choices.extend(IDLE_CHOICES.map(|m| (Some(m), option(&format!("lock-idle-{m}")).label(format!("{m} min")))));
    let idle = segmented(
        "lock-idle",
        a.idle_min,
        choices,
        |app, idle_min, cx| {
            app.set_auto_lock(
                AutoLock {
                    idle_min,
                    ..app.prefs.auto_lock
                },
                cx,
            );
        },
        cx,
    );
    let sleep = Switch::new("lock-sleep")
        .checked(a.on_sleep)
        .accessibility_label("Lock when the computer sleeps")
        .on_click(cx.listener(|app, on: &bool, _, cx| {
            app.set_auto_lock(
                AutoLock {
                    on_sleep: *on,
                    ..app.prefs.auto_lock
                },
                cx,
            );
        }));
    let labelled = |label: &'static str, control: AnyElement, cx: &Context<MezzotintApp>| {
        let row = list_row(SharedString::from(format!("row-{label}")), cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(label.test_text(label))
                    .when(label == "Lock after", |d| d.child(help_link("auto-lock", "encryption"))),
            )
            .child(control);
        anchor(label, row).into_any_element()
    };
    [
        labelled("Lock after", idle.into_any_element(), cx),
        labelled("Lock when the computer sleeps", sleep.into_any_element(), cx),
    ]
}

fn slideshow(app: &MezzotintApp, state: &SettingsState, cx: &mut Context<MezzotintApp>) -> Vec<AnyElement> {
    let p = app.prefs.viewer;
    let speed = div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .id("settings-speed")
                .test_support()
                .w(rems(12.))
                .child(Slider::new(&state.speed).accessibility_label("Speed")),
        )
        .child(div().w(rems(3.5)).child(speed_label(p.interval)));
    let looping = Switch::new("settings-loop")
        .checked(p.loop_on)
        .accessibility_label("Loop")
        .on_click(cx.listener(|app, on: &bool, _, cx| {
            app.set_slide_prefs(
                SlidePrefs {
                    loop_on: *on,
                    ..app.prefs.viewer
                },
                cx,
            );
        }));
    vec![
        row("Speed", speed, cx),
        row(
            "Order",
            select(
                "settings-order",
                crate::chrome::select("settings-order-select", "Order", Select::new(&state.order)).into_any_element(),
            ),
            cx,
        ),
        row(
            "Transition",
            select(
                "settings-transition",
                crate::chrome::select(
                    "settings-transition-select",
                    "Transition",
                    Select::new(&state.transition),
                )
                .into_any_element(),
            ),
            cx,
        ),
        row("Loop", looping, cx),
    ]
}

/// A requests-a-minute field (`settings-<id>`) with its unit, and its note (`<id>-bad`) when what's typed doesn't
/// read.
fn per_minute_row(
    id: &'static str,
    state: &Entity<InputState>,
    bounds: RangeInclusive<u32>,
    cx: &gpui_kit::App,
) -> (impl IntoElement, Option<(&'static str, String)>) {
    let note = parse_per_minute(&state.read(cx).value(), &bounds).err();
    (unit_field(id, state, "to each site"), note.map(|n| (id, n)))
}

/// A Downloads field (`settings-<id>`) with its unit after it.
fn unit_field(id: &str, state: &Entity<InputState>, unit: &'static str) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("settings-{id}")))
        .test_support()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(rems(7.)).child(Input::new(state)))
        .child(unit)
}

/// Settings › Downloads: the speed limit and the download hours. Shown with the engine running (an open library).
fn downloads(app: &MezzotintApp, state: &SettingsState, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let d = &app.prefs.downloads;
    let typed = state.speed_limit.read(cx).value();
    let bad = parse_speed(&typed).is_err();
    let field = unit_field("speed-limit", &state.speed_limit, "KB/s");
    let on = d.hours.is_some();
    let switch = Switch::new("download-hours-switch")
        .checked(on)
        .accessibility_label("Download only between")
        .on_click(cx.listener(|app, on: &bool, _, cx| {
            let hours = on.then(|| app.settings_hours(cx));
            let d = DownloadPrefs {
                hours,
                ..app.prefs.downloads.clone()
            };
            app.set_download_prefs(d, cx);
        }));
    let hours = div().flex().items_center().gap_2().child(switch).child(
        div()
            .id("settings-download-hours")
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .when(!on, |d| d.opacity(0.5))
            .child(
                div()
                    .w(rems(6.5))
                    .child(Select::new(&state.from_hour).accessibility_label("From").disabled(!on)),
            )
            .child("and")
            .child(
                div()
                    .w(rems(6.5))
                    .child(Select::new(&state.to_hour).accessibility_label("Until").disabled(!on)),
            ),
    );
    let (pages, pages_bad) = per_minute_row("pages-per-minute", &state.pages_per_minute, PAGES_PER_MINUTE, cx);
    let (pictures, pictures_bad) = per_minute_row(
        "pictures-per-minute",
        &state.pictures_per_minute,
        PICTURES_PER_MINUTE,
        cx,
    );
    let night = app.downloads.as_ref().and_then(|dl| dl.retry_window());
    let apart =
        matches!((d.limits().1, night), (Some(h), Some(n)) if !mezzotint_core::download::pace::hours_meet(h, n));
    let mut notes: Vec<AnyElement> = Vec::new();
    // a field's note when what's typed doesn't read: the last good value stays
    let speed_bad = bad.then(|| ("speed-limit", NOT_A_SPEED.to_string()));
    for (id, note) in [speed_bad, pages_bad, pictures_bad].into_iter().flatten() {
        notes.push(
            div()
                .id(SharedString::from(format!("{id}-bad")))
                .test_support()
                .text_color(cx.theme().danger)
                .text_size(rems(0.875))
                .child(note)
                .into_any_element(),
        );
    }
    if apart && let Some((from, to)) = night {
        notes.push(
            div()
                .id("hours-apart")
                .test_support()
                .child(crate::chrome::meta(
                    format!(
                        "Automatic retries run at night, {}–{}, outside these hours: they wait until both allow.",
                        HOURS[from as usize % 24],
                        HOURS[to as usize % 24]
                    ),
                    cx,
                ))
                .into_any_element(),
        );
    }
    let rows = vec![
        anchor("speed-limit", row("Speed limit", field, cx)).into_any_element(),
        anchor("pages-per-minute", row("Pages a minute", pages, cx)).into_any_element(),
        anchor("pictures-per-minute", row("Pictures a minute", pictures, cx)).into_any_element(),
        anchor("download-hours", row("Download only between", hours, cx)).into_any_element(),
    ];
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_title_help("Downloads", "download-settings"))
        .child(boxed_list(None, rows, cx))
        .children(notes)
        .child(crate::chrome::meta(
            "The speed limit and the requests a minute cover every picture and page Mezzotint reads, Find and a Test \
             in the editor too, and never make a site faster than its pace. Outside the hours no download or watched \
             check starts its next request; Find and a Test still run.",
            cx,
        ))
        .into_any_element()
}

/// Settings › Search by look's Blur faces style: Blur or Pixelate, for the whole library.
pub(crate) fn face_style_row(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    use mezzotint_core::looks::faces::Style;
    let style = segmented(
        "settings-face-style",
        app.prefs.face_blur.style(),
        vec![
            (Style::Blur, option("settings-face-blur").label("Blur")),
            (Style::Pixelate, option("settings-face-pixelate").label("Pixelate")),
        ],
        MezzotintApp::set_face_style,
        cx,
    );
    row("Style", style, cx)
}

/// Settings › Viewer's Filmstrip and bars.
fn bars_row(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let bars = segmented(
        "settings-bars",
        app.prefs.viewer.bars,
        vec![
            (Bars::Fade, option("settings-bars-fade").label("Fade when idle")),
            (Bars::Stay, option("settings-bars-stay").label("Stay")),
        ],
        |app, bars, cx| {
            app.set_slide_prefs(
                SlidePrefs {
                    bars,
                    ..app.prefs.viewer
                },
                cx,
            );
        },
        cx,
    );
    anchor("viewer-bars", row("Filmstrip and bars", bars, cx)).into_any_element()
}

/// Settings' Viewer section: what the wheel, a double-click and a swipe do.
fn viewer(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Vec<AnyElement> {
    let g = app.prefs.gestures;
    let wheel = segmented(
        "settings-wheel",
        g.wheel,
        vec![
            (Wheel::Zoom, option("settings-wheel-zoom").label("Zoom")),
            (Wheel::Turn, option("settings-wheel-turn").label("Next and previous")),
        ],
        |app, wheel, cx| {
            app.set_gestures(
                GesturePrefs {
                    wheel,
                    ..app.prefs.gestures
                },
                cx,
            );
        },
        cx,
    );
    let double = segmented(
        "settings-double-click",
        g.double_click,
        vec![
            (
                DoubleClick::ActualSize,
                option("settings-double-actual").label("Actual size"),
            ),
            (
                DoubleClick::FullScreen,
                option("settings-double-full").label("Full screen"),
            ),
        ],
        |app, double_click, cx| {
            app.set_gestures(
                GesturePrefs {
                    double_click,
                    ..app.prefs.gestures
                },
                cx,
            );
        },
        cx,
    );
    let swipe = Switch::new("settings-swipe")
        .checked(g.swipe)
        .accessibility_label("Swipe to change pictures")
        .on_click(cx.listener(|app, on: &bool, _, cx| {
            app.set_gestures(
                GesturePrefs {
                    swipe: *on,
                    ..app.prefs.gestures
                },
                cx,
            );
        }));
    let wrap = segmented(
        "settings-wrap",
        app.prefs.viewer.wrap,
        vec![
            (false, option("settings-wrap-stop").label("Stop")),
            (true, option("settings-wrap-go").label("Go back to the first")),
        ],
        |app, wrap, cx| {
            app.set_slide_prefs(
                SlidePrefs {
                    wrap,
                    ..app.prefs.viewer
                },
                cx,
            );
        },
        cx,
    );
    let moving = moving_rows(app, cx);
    vec![
        bars_row(app, cx),
        anchor("viewer-wrap", row("At the last picture", wrap, cx)).into_any_element(),
        moving.0,
        moving.1,
        moving.2,
        row("Mouse wheel", wheel, cx),
        row("Double-click", double, cx),
        row("Swipe to change pictures", swipe, cx),
    ]
}

/// The viewer's zoom and moving on: Opens at, Zoom when you move on, After a star or rating.
fn moving_rows(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> (AnyElement, AnyElement, AnyElement) {
    let opens = segmented(
        "settings-opens-at",
        app.prefs.viewer.opens_at,
        vec![
            (OpensAt::Fit, option("settings-opens-fit").label("Fit")),
            (OpensAt::Actual, option("settings-opens-actual").label("Actual size")),
        ],
        |app, opens_at, cx| {
            app.set_slide_prefs(
                SlidePrefs {
                    opens_at,
                    ..app.prefs.viewer
                },
                cx,
            );
        },
        cx,
    );
    let keep_zoom = segmented(
        "settings-keep-zoom",
        app.prefs.viewer.keep_zoom,
        vec![
            (false, option("settings-zoom-back").label("Back to fit")),
            (true, option("settings-zoom-keep").label("Keep")),
        ],
        |app, keep_zoom, cx| {
            app.set_slide_prefs(
                SlidePrefs {
                    keep_zoom,
                    ..app.prefs.viewer
                },
                cx,
            );
        },
        cx,
    );
    let move_on = segmented(
        "settings-move-on",
        app.prefs.viewer.move_on,
        vec![
            (false, option("settings-move-stay").label("Stay")),
            (true, option("settings-move-next").label("Show the next picture")),
        ],
        |app, move_on, cx| {
            app.set_slide_prefs(
                SlidePrefs {
                    move_on,
                    ..app.prefs.viewer
                },
                cx,
            );
        },
        cx,
    );
    (
        row("Opens at", opens, cx),
        row("Zoom when you move on", keep_zoom, cx),
        row("After a star or rating", move_on, cx),
    )
}

/// Settings › Desktop: keep running in the tray and the plain tray icon where a panel shows the tray, start at login
/// where there is a login item to write, and the browser extension's row everywhere.
fn desktop(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let d = app.desktop;
    let switch = |id: &'static str,
                  label: &'static str,
                  on: bool,
                  set: fn(&mut MezzotintApp, bool, &mut Context<MezzotintApp>)| {
        Switch::new(id)
            .checked(on)
            .accessibility_label(label)
            .on_click(cx.listener(move |app, on: &bool, _, cx| set(app, *on, cx)))
    };
    let mut rows = Vec::new();
    if app.tray_shown() {
        let keep = switch("keep-running-switch", KEEP_RUNNING, d.keep_running, |app, on, cx| {
            let d = DesktopPrefs {
                keep_running: on,
                ..app.desktop
            };
            app.set_desktop(d, cx);
        });
        rows.push(anchor("keep-running", row(KEEP_RUNNING, keep, cx)).into_any_element());
    }
    if crate::background::login_item(&|k: &str| (app.env)(k)).is_some() {
        let login = switch(
            "start-at-login-switch",
            START_AT_LOGIN,
            app.start_at_login,
            MezzotintApp::set_start_at_login,
        );
        rows.push(anchor("start-at-login", row(START_AT_LOGIN, login, cx)).into_any_element());
    }
    if app.tray_shown() {
        let plain = switch(
            "plain-tray-icon-switch",
            PLAIN_TRAY_ICON,
            d.plain_tray_icon,
            |app, on, cx| {
                let d = DesktopPrefs {
                    plain_tray_icon: on,
                    ..app.desktop
                };
                app.set_desktop(d, cx);
            },
        );
        rows.push(anchor("plain-tray-icon", row(PLAIN_TRAY_ICON, plain, cx)).into_any_element());
    }
    rows.push(browser_extension(app, cx));
    anchor(
        "desktop-section",
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_title_help("Desktop", "desktop"))
            .child(boxed_list(None, rows, cx)),
    )
    .into_any_element()
}

/// Browser extension: what the extension can do here now, and Connect browsers or Disconnect browsers (the host's
/// manifests in each present browser's folder, `install::connect_browsers`), with Learn more.
fn browser_extension(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let connected = !app.browsers.is_empty();
    let line = if connected {
        connected_line(&app.browsers)
    } else {
        "Lets the Mezzotint browser extension send addresses here.".to_owned()
    };
    let button = if connected {
        crate::chrome::row_action("disconnect-browsers", "Disconnect browsers")
    } else {
        crate::chrome::row_action("connect-browsers", "Connect browsers")
    }
    .disabled(app.browsers_writing)
    .on_click(cx.listener(move |app, _, _, cx| app.connect_browsers(!connected, cx)));
    let row = list_row(SharedString::from(format!("row-{BROWSER_EXTENSION}")), cx)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(BROWSER_EXTENSION.test_text(BROWSER_EXTENSION))
                .child(crate::chrome::meta(line, cx)),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .child(crate::chrome::learn_more("browser-extension"))
                .child(button),
        );
    anchor("browser-extension", row).into_any_element()
}

/// Under Security's Locking rows: what a lock does to the key, for an encrypted library.
pub const LOCK_NOTE: &str = "Locking forgets the key until you unlock. A key set in the environment or .env stays there. Use the keychain \
     instead.";
/// The same note for a plain library, with nothing to lock (first five minutes, finding 7).
pub const LOCK_NOTE_PLAIN: &str = "Locking needs an encrypted library.";
/// Under Lock when the screen locks on a plain library: what it does there instead.
pub const SCREEN_LOCK_PLAIN: &str = "Covers the window (this library isn't encrypted)";

pub const KEEP_RUNNING: &str = "Keep running in the tray when the window closes";
pub const START_AT_LOGIN: &str = "Start at login";
pub const PLAIN_TRAY_ICON: &str = "Plain tray icon";
pub const BROWSER_EXTENSION: &str = "Browser extension";

/// The browsers' names as a list: "Firefox", "Firefox and Chrome", "Firefox, Chrome and Chromium".
fn browser_names(browsers: &[crate::install::Browser]) -> String {
    let names: Vec<&str> = browsers.iter().map(|b| b.name()).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What Connect browsers says it did: the browsers named, or that none was found.
#[must_use]
pub fn connected_words(browsers: &[crate::install::Browser]) -> String {
    if browsers.is_empty() {
        return "No Firefox, Chrome or Chromium found.".to_owned();
    }
    format!("Connected {}.", browser_names(browsers))
}

/// Browser extension's line once connected: the browsers that are.
#[must_use]
pub fn connected_line(browsers: &[crate::install::Browser]) -> String {
    format!("{} can send addresses here.", browser_names(browsers))
}

impl MezzotintApp {
    /// Whether a row of this kind is drawn here and now (Search settings offers only those).
    #[must_use]
    pub fn settings_row_shown(&self, only: Only) -> bool {
        match only {
            Only::Always => true,
            Only::Encrypted => self.encrypted(),
            Only::Plain => !self.encrypted(),
            Only::ScreenLock => crate::screen_watch::AVAILABLE,
            Only::Sharing => crate::sharing::AVAILABLE,
            Only::Engine => self.downloads.is_some(),
            Only::Tray => self.tray_shown(),
            Only::LoginItem => crate::background::login_item(&|k: &str| (self.env)(k)).is_some(),
            Only::Updates => crate::about::checks_open(),
        }
    }

    /// **Connect browsers** (`connect`) or **Disconnect browsers**: the host's manifests written to (or removed from)
    /// each present browser's folder under the home folder, off the UI thread, then a toast saying what was done.
    pub fn connect_browsers(&mut self, connect: bool, cx: &mut Context<MezzotintApp>) {
        if self.browsers_writing {
            return;
        }
        self.browsers_writing = true;
        let env = self.env.clone();
        cx.spawn(
            async move |this: gpui_kit::WeakEntity<MezzotintApp>, cx: &mut gpui_kit::AsyncApp| {
                let (done, now) = cx
                    .background_spawn(async move {
                        let env = |k: &str| env(k);
                        let done = if connect {
                            std::env::current_exe().and_then(|exe| crate::install::connect_browsers(&env, &exe))
                        } else {
                            crate::install::disconnect_browsers(&env)
                        };
                        (done.map(|d| d.written.len()), crate::install::browsers_connected(&env))
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.browsers_writing = false;
                    let words = match done {
                        Err(e) if connect => format!("Browsers weren't connected: {e}"),
                        Err(e) => format!("Browsers weren't disconnected: {e}"),
                        Ok(_) if connect => connected_words(&now),
                        Ok(_) => "Disconnected.".to_owned(),
                    };
                    app.browsers = now;
                    app.show_toast(words, false, cx);
                    cx.notify();
                });
            },
        )
        .detach();
        cx.notify();
    }

    /// Whether `category` has anything to show: Downloads and Sign-ins need the engine.
    #[must_use]
    pub fn settings_category_shown(&self, category: Category) -> bool {
        match category {
            Category::Downloads | Category::SignIns => self.settings_row_shown(Only::Engine),
            // Browser extension's row is everywhere
            _ => true,
        }
    }

    /// A row Search settings found, opened: its page, scrolled to it and ringed; the search is emptied so the list
    /// of pages is back, the opened one marked.
    pub fn open_settings_row(&mut self, row: &Entry, window: &mut Window, cx: &mut Context<MezzotintApp>) {
        if let Some(s) = &self.settings {
            s.search.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.show(crate::showme::Place::Settings, row.target, cx);
    }
}

/// The page Settings shows: the one last opened, or Appearance when that one has nothing to show now.
pub(crate) fn page(app: &MezzotintApp) -> Category {
    if app.settings_category_shown(app.settings_category) {
        app.settings_category
    } else {
        Category::Appearance
    }
}

/// A titled boxed list with its `?` link, as the sections of other files draw it.
fn titled(title: &'static str, page: &'static str, rows: Vec<AnyElement>, cx: &Context<MezzotintApp>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_title_help(title, page))
        .child(boxed_list(None, rows, cx))
        .into_any_element()
}

/// One page's sections, top to bottom.
fn sections(
    app: &MezzotintApp,
    state: &SettingsState,
    category: Category,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> Vec<AnyElement> {
    // a backup or check started on Backup's page outlives a look at another page
    if category != Category::Backup {
        crate::backup_settings::keep(app, window, cx);
    }
    match category {
        Category::Appearance => {
            let rows = appearance(app, state, window, cx);
            vec![anchor("appearance", boxed_list(Some("Appearance"), rows, cx)).into_any_element()]
        }
        Category::Browsing => {
            let mut all = vec![boxed_list(Some("Browsing"), browsing(app, cx), cx).into_any_element()];
            all.extend(crate::tag_groups_settings::section(app, window, cx));
            all.extend(crate::tidy::tags_section(app, window, cx));
            all
        }
        // each page's first heading is its name in the list (review 2026-12-11, N3); Upscale is a viewer's tool, Blur
        // faces a privacy one
        Category::Viewer => vec![
            boxed_list(Some(Category::Viewer.label()), viewer(app, cx), cx).into_any_element(),
            titled("Slideshow", "slideshow", slideshow(app, state, cx), cx),
            crate::upscale_view::section(app, cx),
        ],
        Category::Privacy => vec![
            titled("Privacy", "privacy", privacy(app, cx), cx),
            crate::faces_view::section(app, cx),
        ],
        Category::Security => {
            let mut all: Vec<AnyElement> = crate::security_settings::section(app, window, cx).into_iter().collect();
            all.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    // the tours' step rings the title: a plain library has no Lock after row
                    .child(anchor("locking", crate::chrome::section_title("Locking")))
                    .when_some(Some(locking(app, cx)).filter(|rows| !rows.is_empty()), |d, rows| {
                        d.child(boxed_list(None, rows, cx))
                    })
                    .child(div().id("lock-help").test_support().child(crate::chrome::meta(
                        if app.encrypted() { LOCK_NOTE } else { LOCK_NOTE_PLAIN },
                        cx,
                    )))
                    .child(
                        crate::chrome::button("help-encryption", crate::qa::Kind::Link)
                            .label("What does encryption protect?")
                            .link()
                            .on_click(open_help("encryption")),
                    )
                    .into_any_element(),
            );
            all
        }
        Category::Backup => crate::backup_settings::section(app, window, cx)
            .into_iter()
            .chain(crate::rebuild_view::section(app, window, cx))
            .collect(),
        Category::Downloads => {
            let now = app.downloads.as_ref().map_or_default(|dl| dl.settings());
            let mut all = vec![
                downloads(app, state, cx),
                pace_section(&now, cx),
                saving_section(&now, cx),
                smallest_section(state, cx),
                ask_section(&now, cx),
                retry_section(&now, state, cx),
                words_section(state, cx),
            ];
            all.extend(crate::tidy::fetched_section(app, window, cx));
            all
        }
        Category::SignIns => crate::sign_ins_view::section(app, window, cx).into_iter().collect(),
        Category::Looks => vec![crate::looks_settings::section(app, cx)],
        Category::Desktop => vec![desktop(app, cx)],
        Category::Keyboard => crate::keys_settings::section(app, window, cx).into_iter().collect(),
        Category::Customise => {
            std::iter::once(section_title_help("Customise", "appearance#customise").into_any_element())
                .chain(crate::customise::settings(app, cx))
                .collect()
        }
        Category::About => crate::about::page(app, cx),
    }
}

/// A row of the list on the left: a page, or a row Search settings found (with its page's name under it). A tab stop
/// that Enter and Space click, ringed in the accent while it has the keyboard, as the sidebar's rows are.
fn nav_row(
    id: SharedString,
    label: &'static str,
    under: Option<&'static str>,
    current: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let theme = cx.theme();
    // the selected page filled as the sidebar's rows are (`warmth::nav_row`), a step stronger than a hover's, so a
    // row under the pointer never reads as a second selection
    let (base, ring) = (theme.background, theme.ring);
    let focus = crate::chrome::keyed_focus(id.clone(), window, cx);
    crate::qa::note(&gpui_kit::ElementId::from(id.clone()), crate::qa::Kind::Row, None);
    let height = look::current(cx).metrics().nav_row;
    div()
        .id(id)
        .test_support()
        .track_focus(&focus)
        .tab_index(0)
        .border_1()
        .border_color(transparent_black())
        .focus_visible(move |s| s.border_color(ring))
        .role(Role::Button)
        .aria_label(label)
        .aria_selected(current)
        .flex()
        .flex_col()
        .justify_center()
        .px_2()
        .min_h(height)
        .rounded(crate::chrome::NAV_RADIUS)
        .map(|d| crate::warmth::nav_row(d, current, base, cx))
        .on_click(on_click)
        .child(label)
        .children(under.map(|u| crate::chrome::meta(u, cx)))
        .into_any_element()
}

/// The list on the left: Search settings over the pages, or over the rows found while something is typed.
fn nav(
    app: &MezzotintApp,
    state: &SettingsState,
    now: Category,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let query = state.search.read(cx).value();
    let found = matching(&query, |o| app.settings_row_shown(o));
    let mut rows: Vec<AnyElement> = Vec::new();
    if query.trim().is_empty() {
        for c in Category::ALL.into_iter().filter(|c| app.settings_category_shown(*c)) {
            rows.push(nav_row(
                c.id().into(),
                c.label(),
                None,
                c == now,
                cx.listener(move |app, _, _, cx| app.set_settings_category(c, cx)),
                window,
                cx,
            ));
        }
    } else if found.is_empty() {
        rows.push(
            div()
                .id("settings-none")
                .test_support()
                .px_2()
                .child(crate::chrome::meta(NO_SETTING, cx))
                .into_any_element(),
        );
    } else {
        for (i, &e) in found.iter().enumerate() {
            rows.push(nav_row(
                format!("settings-found-{i}").into(),
                e.label,
                Some(e.category.label()),
                false,
                cx.listener(move |app, _, window, cx| app.open_settings_row(e, window, cx)),
                window,
                cx,
            ));
        }
    }
    div()
        .id("settings-nav")
        .flex_none()
        .w(rems(14.))
        .h_full()
        .overflow_y_scroll()
        .border_r_1()
        .border_color(cx.theme().border)
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .child(
            div().id("settings-search").test_support().pb_2().child(
                Input::new(&state.search)
                    .prefix(gpui_kit::component::Icon::new(IconName::Search))
                    .cleanable(true),
            ),
        )
        .children(rows)
        .into_any_element()
}

pub fn render(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let Some(state) = &app.settings else {
        return screens::opening();
    };
    let now = page(app);
    let nav = nav(app, state, now, window, cx);
    let mut content = sections(app, state, now, window, cx);
    content.extend(crate::settings_reset::button(app, now, cx));
    let list = div()
        .id("settings")
        // tests scroll it to reach a row below the fold
        .test_support()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_y_scroll()
        .track_scroll(&state.scroll)
        .child(
            div()
                .w(rems(40.))
                .max_w_full()
                .mx_auto()
                .px_4()
                .py_6()
                .flex()
                .flex_col()
                .gap_6()
                .children(content),
        );
    // the same titled toolbar as every other screen; under it the pages' list, and the page open, which scrolls
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(toolbar("Settings", None, [], cx))
        .child(div().flex_1().min_h_0().flex().child(nav).child(list))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Category, ENTRIES, Only, category_of, matching, speed_step, step_interval};

    #[test]
    fn smallest_choices_and_custom_sizes() {
        use super::{NOT_PIXELS, SMALLEST_CHOICES, parse_pixels, smallest_choice};
        assert_eq!(SMALLEST_CHOICES[smallest_choice(None)], "Off");
        assert_eq!(SMALLEST_CHOICES[smallest_choice(Some(1920))], "1920 px");
        assert_eq!(SMALLEST_CHOICES[smallest_choice(Some(1500))], "Custom");
        assert_eq!(parse_pixels(" "), Ok(None));
        assert_eq!(parse_pixels(" 1 "), Ok(Some(1)));
        assert_eq!(parse_pixels("100000"), Ok(Some(100_000)));
        for bad in ["0", "100001", "-5", "1.5", "big"] {
            assert_eq!(parse_pixels(bad), Err(NOT_PIXELS), "{bad}");
        }
    }

    #[test]
    fn per_minute_parses_within_bounds() {
        use super::parse_per_minute;
        let b = 1..=600;
        assert_eq!(parse_per_minute("  ", &b), Ok(None));
        assert_eq!(parse_per_minute(" 30 ", &b), Ok(Some(30)));
        assert_eq!(parse_per_minute("600", &b), Ok(Some(600)));
        for bad in ["0", "601", "-1", "1.5", "lots"] {
            assert_eq!(
                parse_per_minute(bad, &b),
                Err("A whole number from 1 to 600, or empty for no limit".into()),
                "{bad}"
            );
        }
    }
    use crate::slideshow::SPEEDS;

    #[test]
    fn slider_steps_round_trip() {
        for s in SPEEDS {
            assert_eq!(step_interval(speed_step(s)), s);
        }
        assert_eq!(step_interval(0.), 10_000, "slowest on the left");
        assert_eq!(step_interval(6.), 250, "fastest on the right");
        assert_eq!(step_interval(99.), 250, "clamped");
        assert_eq!(
            speed_step(4000),
            speed_step(5000),
            "between steps snaps up, as change_speed does"
        );
    }

    #[test]
    fn search_matches_every_word_in_page_order() {
        let all = |_: Only| true;
        let labels = |q: &str| matching(q, all).iter().map(|e| e.label).collect::<Vec<_>>();
        assert!(
            labels("").is_empty() && labels("   ").is_empty(),
            "nothing typed, nothing found"
        );
        assert_eq!(labels("BLUR"), ["Blur thumbnails"], "any case");
        assert_eq!(labels("lock comp"), ["Lock when the computer sleeps"], "every word");
        assert_eq!(labels("speed"), ["Speed", "Speed limit"], "page order");
        // a row its page won't draw here isn't offered
        let found = matching("sharing", |o| o != Only::Sharing);
        assert_eq!(found.len(), 0);
    }

    #[test]
    fn every_page_has_rows_and_show_me_finds_its_page() {
        for c in Category::ALL {
            assert!(ENTRIES.iter().any(|e| e.category == c), "{c:?} has nothing to find");
        }
        for (target, page) in [
            ("blur", Category::Privacy),
            ("speed-limit", Category::Downloads),
            ("keys-section", Category::Keyboard),
            ("toolbars-section", Category::Customise),
            ("tag-groups", Category::Browsing),
            ("verify-run", Category::Security),
            ("desktop-section", Category::Desktop),
            ("sign-ins", Category::SignIns),
            ("updates-section", Category::About),
            ("appearance", Category::Appearance),
        ] {
            assert_eq!(category_of(target), page, "{target}");
        }
        let mut seen = Vec::new();
        for e in ENTRIES {
            assert!(!seen.contains(&e.label), "{} twice", e.label);
            seen.push(e.label);
        }
    }
}
