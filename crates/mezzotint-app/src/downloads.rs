//! The Downloads screen: paste gallery addresses, watch each download's progress, and stop, resume, retry or remove
//! it. The engine (mezzotint-core's `Downloads`) does the work; this view only reads its in-memory snapshot, on a 500 ms
//! timer while the screen is shown, and runs `add` and `act` on the background executor (they read and write files).
//! Under the jobs, "Watching" (`watching.rs`) lists the galleries and listings checked on a schedule, and a finished
//! or stopped job's Watch button adds one. Under the box, "Read before" lists the favourites folders and organizers read before, to check them for new
//! galleries on the Find screen (`find_screen.rs`), which this view holds so its reads carry on off screen.

use crate::arrivals::{ArrivalsEvent, ArrivalsView};
use crate::bookmarklet::{DEFAULT_PATTERN, bookmarklet_code, capped};
use crate::chrome::{self, boxed_list, icon_button, list_row, section_title};
use crate::find_many::{MAX_FOLDERS, find_label, over_cap};
use crate::find_screen::{FindEvent, FindScreen, session_over_cap};
use crate::listing::{plural, relative_time, size_label};
use crate::look::{self, Metrics};
use crate::out_of_sight::{Ask, HIDDEN_GALLERY, Sight, job_key};
use crate::sites::SitesSection;
use crate::watching::WatchingView;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEditsEvent, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, UniformListScrollHandle,
    WeakEntity, Window, div, px, relative, rems, uniform_list,
};
use mezzotint_core::download::favourites::{FindHow, FolderSummary};
pub use mezzotint_core::download::job::found_no_pictures;
use mezzotint_core::download::job::{
    Counts, FailReason, FailedPicture, Failure, JobStatus, JobSummary, plain_error, retryable,
};
use mezzotint_core::download::queue::{Action, AddOptions, BOT_CHECK_NOTE, Downloads, RetriedAll};
use mezzotint_core::download::watch::Subscription as Watched;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::ports::list_pages::list_page_of;
use mezzotint_core::send::is_list_page;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// How often the screen reads the engine's snapshot while it is shown.
pub const POLL: Duration = Duration::from_millis(500);
/// How often it reads it off screen while something is running or queued: the sidebar count and the galleries grid
/// keep up, and nothing is read once all is idle.
pub const SLOW_POLL: Duration = Duration::from_secs(2);
/// The addresses box grows to this many lines, then scrolls.
const BOX_LINES: usize = 8;
/// "Read before" shows this many rows before it scrolls.
const FOLDER_ROWS_SHOWN: usize = 4;

/// A download ended (done, failed or stopped) since the last snapshot: the galleries grid lists again.
pub struct JobEnded;

// the flags are independent screen states (a Forget under way, the archive tick, shown, a listing read under way)
#[allow(clippy::struct_excessive_bools)]
pub struct DownloadsView {
    /// The engine's last snapshot, newest first.
    pub rows: Vec<JobSummary>,
    /// What the last "Download" couldn't take, one line each.
    pub problem: Option<String>,
    /// How the last action went, when nothing went wrong ("Queued 3 galleries").
    pub notice: Option<String>,
    /// The folders read before, newest first.
    pub folders: Vec<FolderSummary>,
    folders_scroll: UniformListScrollHandle,
    /// The whole column's scroll, which Show me's ring brings a control into view with.
    pub column_scroll: ScrollHandle,
    pub input: Entity<TextareaState>,
    /// The box's text as of its last edit (or this view's own change of it): what a paste over a selection puts
    /// back, and what an IME commit's whole-text edit is told apart from.
    box_before: String,
    /// "Fetch pictures I deleted before": the next Download ignores the archive; it unticks itself after.
    pub ignore_archive: bool,
    /// The box's Options disclosure (the archive tick and Open a list of addresses…) is open.
    pub options_open: bool,
    /// Which rows "Recent" lists.
    pub filter: JobFilter,
    /// Each job's name and gallery, by job id, from the last look.
    pub titles: HashMap<String, RowTitle>,
    /// The rows (`job_key`) the titles were looked up for: a new one, or one whose gallery became known, looks again.
    titled: HashSet<String>,
    /// The box's first address and whether it can be read as a list (`Downloads::lists`, asked off the UI thread).
    pub box_lists: Option<(String, bool)>,
    /// The "Watching" section.
    pub watching: Entity<WatchingView>,
    _watching_watch: Subscription,
    _sites_watch: Subscription,
    /// The Find screen: its reads, ticks and words, kept while the library is open (shown as `Screen::Find`).
    pub find_screen: Entity<FindScreen>,
    _find_watch: Subscription,
    /// Addresses a page sent, above the box, waiting for a click.
    pub arrivals: Entity<ArrivalsView>,
    /// The "Sites" section under the box.
    pub sites: Entity<SitesSection>,
    /// A listing read from the box's Find its galleries is under way.
    pub finding: bool,
    _arrivals_watch: Subscription,
    /// The "Send to Mezzotint" section: collapsed, open, or open with the bookmarklet just copied; and its pattern box.
    send: SendSection,
    pub pattern: Entity<InputState>,
    _pattern_watch: Subscription,
    /// Re-renders as the box changes, so the button says what it will do.
    _input_watch: Subscription,
    /// A paste of several addresses (or text with addresses in it) goes to the arrivals panel.
    _paste_watch: Subscription,
    /// Why queued and running downloads wait, said on their cards: Pause everything (`PAUSED_ALL`) or the download
    /// hours (`WAITING_HOURS`); none while they go.
    pub held: Option<&'static str>,
    downloads: Arc<Downloads>,
    /// The open library: which rows name a gallery out of sight (ADR 0019).
    lib: Arc<OpenLibrary>,
    /// What the job, Watching and Find rows may show (`Sight`): none until the first look lands, so every row reads
    /// "Hidden gallery" until then.
    pub sight: Option<Sight>,
    /// A look runs; `look_again`: asked again meanwhile (the view changed), so it runs once more after.
    looking: bool,
    look_again: bool,
    /// The refresh timer and its period: `POLL` while shown, `SLOW_POLL` off screen while busy, none when idle.
    poll: Option<(Duration, Task<()>)>,
    shown: bool,
    scroll: UniformListScrollHandle,
    /// The open Details: one download's pictures that didn't arrive.
    pub details: Option<Details>,
    /// The Details list's keyboard: Esc closes it.
    pub details_focus: FocusHandle,
    /// What Needs attention shows, and the sidebar's badge counts: worked out again at most once a second.
    pub problems: Problems,
    problems_at: Option<Instant>,
    /// Sites whose sign-in has a cookie past its expiry, read from the jar with `problems` (at most once a second),
    /// never per frame: only site names, never a cookie.
    expired: BTreeSet<String>,
    /// One count owed for when the second is up: a change landed inside it.
    recount_later: Option<Task<()>>,
    /// Recent lists only one group's rows, from Needs attention's **Show**; Esc or **Show all** ends it.
    pub only: Option<Only>,
    /// The jobs' keyboard while `only` holds: Esc shows them all again.
    only_focus: FocusHandle,
}

/// A download's Details (its row's **Details**): the pictures that didn't arrive and why, as the engine listed them
/// when it opened (`Downloads::failed_pictures`), and how many there are in all.
pub struct Details {
    pub id: String,
    /// The row's title as it showed when Details opened; the list closes when the row goes out of sight.
    pub title: String,
    /// The row's `job_key`, which `Sight` is asked about.
    pub key: String,
    /// `None` while the list is being read.
    pub pictures: Option<Vec<FailedPicture>>,
    pub total: usize,
}

impl EventEmitter<JobEnded> for DownloadsView {}

/// What Find its galleries says when a page lists none.
pub const NONE_FOUND: &str = "No galleries found on that page. Set \"Gallery links look like\" under Browser \
    button…, or add a site definition.";

/// A list of addresses with none in it.
pub const NO_ADDRESSES: &str = "No web addresses in that file.";
/// A queued or running download's line outside the download hours.
pub const WAITING_HOURS: &str = "Waiting for download hours";
/// A queued or running download's line while Pause everything is on.
pub const PAUSED_ALL: &str = "Paused";
/// The banner over Downloads while Pause everything is on.
pub const PAUSED_BANNER: &str = crate::app::PAUSED_LABEL;

/// The Watching line while nothing is watched and a download has finished.
pub const WATCH_HINT: &str = "Watch a finished download to check it for new pictures.";
const ARCHIVE_HELP: &str = "Mezzotint remembers every picture it saved. Deleted ones aren't downloaded again unless \
    this is ticked.";

const SEND_HELP: &str = "Make a bookmark in your browser and paste this as its address. On a gallery it sends that \
    gallery; on a page of galleries, every gallery link that looks like the pattern; on a favourites folder or \
    organizer, the folder. Your browser asks before opening Mezzotint, and Mezzotint asks before downloading.";

/// The "Send to Mezzotint" section's state.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SendSection {
    Closed,
    Open,
    Copied,
}

/// The "Gallery links look like" box was edited: the app remembers it (`galleryPattern`), capped at `MAX_PATTERN`.
pub struct PatternChanged(pub String);
impl EventEmitter<PatternChanged> for DownloadsView {}

/// A finished download's Open: the gallery (its folder name) to show.
pub struct OpenJobGallery(pub String);
impl EventEmitter<OpenJobGallery> for DownloadsView {}

/// A job row's **Show log**: the Log, on that download's steps (its id, and its name as the row shows it).
pub struct ShowJobLog {
    pub id: String,
    pub title: String,
}
impl EventEmitter<ShowJobLog> for DownloadsView {}

/// A failed row's **Test on Sites**: the Sites screen with this address in its Test box, not yet tested.
pub struct TestOnSites(pub String);
impl EventEmitter<TestOnSites> for DownloadsView {}

/// A failed row's **Report this site…** (`downloads.report_site`): the report's preview for this download (its id).
pub struct ReportSite(pub String);
impl EventEmitter<ReportSite> for DownloadsView {}

/// How often Needs attention and the sidebar's badge are worked out again, at most (as the tray).
pub const PROBLEMS_EVERY: Duration = Duration::from_secs(1);

/// A group Needs attention's **Show** narrows Recent to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Only {
    /// Downloads that failed for this cause.
    Failure(Failure),
    Asks,
}

impl Only {
    #[must_use]
    pub fn keeps(self, s: &JobSummary) -> bool {
        match self {
            Only::Failure(f) => Failure::of(s) == Some(f),
            Only::Asks => s.status == JobStatus::Stopped && s.confirm.is_some(),
        }
    }
}

/// What a failed row says of its cause (ADR 0040); none where the row keeps the engine's own words (`Library`,
/// `Other`). Plain words that never carry an address, so a hidden gallery's row says them too.
#[must_use]
pub fn failure_words(f: Failure) -> Option<&'static str> {
    match f {
        Failure::SignIn => Some("Needs a sign-in"),
        Failure::Check => Some("The site showed a bot check"),
        Failure::SlowDown => Some("The site asked us to slow down"),
        Failure::SiteChanged => Some("Found no pictures: the site may have changed"),
        Failure::Gone => Some("Gone from the site"),
        Failure::KeptOut => Some("The site's robots.txt asks programs to stay out"),
        Failure::Library | Failure::Other => None,
    }
}

/// What a sign-in row says when the jar holds a sign-in for its site that has expired.
pub const SIGN_IN_EXPIRED: &str = "Your sign-in may have expired";

/// The sites in `sign_ins` whose soonest cookie has expired by `now_ms`.
#[must_use]
pub fn expired_sites(sign_ins: &[mezzotint_core::download::cookies::SignIn], now_ms: u64) -> BTreeSet<String> {
    sign_ins
        .iter()
        .filter(|s| s.soonest_ms.is_some_and(|at| at <= now_ms))
        .map(|s| s.site.clone())
        .collect()
}

/// Whether `s` failed for want of a sign-in on a site whose jar entry has expired (`expired`: `expired_sites`).
#[must_use]
pub fn sign_in_expired(s: &JobSummary, expired: &BTreeSet<String>) -> bool {
    Failure::of(s) == Some(Failure::SignIn)
        && mezzotint_core::ports::port_util::site_of(&s.url).is_ok_and(|site| expired.contains(&site))
}

/// The one button a failed row offers for its cause, beside Remove from list (ADR 0040).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailedButton {
    /// **Set up sign-in…** (a sign-in, or a browser's cookies past a bot check).
    SignIn,
    /// **Retry** the download.
    Retry,
    /// **Test on Sites** with its address (never for a gallery out of sight).
    TestSite,
    /// **Remove** it from the list.
    Remove,
}

impl FailedButton {
    /// The button for a failed row, none for one that didn't fail or whose cause nothing here fixes. A row out of
    /// sight gets no Test on Sites: it would show the gallery's address.
    #[must_use]
    pub fn of(s: &JobSummary, hidden: bool) -> Option<FailedButton> {
        match Failure::of(s)? {
            Failure::SignIn | Failure::Check => Some(FailedButton::SignIn),
            // tried again tonight by itself: nothing to press
            Failure::SlowDown => s.retry_at.is_none().then_some(FailedButton::Retry),
            Failure::SiteChanged => (!hidden).then_some(FailedButton::TestSite),
            Failure::Gone => Some(FailedButton::Remove),
            // a full disk or a missing folder keeps the row's own `job-retry` (`row`)
            Failure::KeptOut | Failure::Library => None,
            Failure::Other => Some(FailedButton::Retry),
        }
    }

    /// Its control's id stem (`row-…-<i>`) and label.
    #[must_use]
    pub fn control(self) -> (&'static str, &'static str) {
        match self {
            FailedButton::SignIn => ("row-sign-in", "Set up sign-in…"),
            FailedButton::Retry => ("row-retry", "Retry"),
            FailedButton::TestSite => ("row-test-site", "Test on Sites"),
            FailedButton::Remove => ("row-remove", "Remove"),
        }
    }
}

/// Whether a failed row offers **Report this site…** (ADR 0042): the site may have changed, or it failed for a reason
/// nothing here names. Never for a gallery out of sight: the report would carry its steps.
#[must_use]
pub fn reportable(s: &JobSummary, hidden: bool) -> bool {
    !hidden && matches!(Failure::of(s), Some(Failure::SiteChanged | Failure::Other))
}

/// What needs the owner on Downloads, by kind: counts only, from the engine's snapshot and its subscriptions. No
/// title, address or site name: a hidden gallery's row says only "Hidden gallery", so nothing here may say more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Problems {
    /// Downloads that need a sign-in (a login wall or a refusal).
    pub sign_in: usize,
    /// Of those, the downloads whose site has a sign-in in the jar that has expired.
    pub sign_in_expired: usize,
    /// Sites a download or a watched address waits on, behind a bot check they showed.
    pub checks: usize,
    /// Of those, the downloads listed in Recent (Show narrows to them; a watched address isn't a row there).
    pub check_downloads: usize,
    /// Downloads the site asked to slow down.
    pub slow_down: usize,
    /// Downloads that found no pictures, or whose site plugin failed: the site may have changed.
    pub site_changed: usize,
    /// Downloads whose gallery is gone from the site.
    pub gone: usize,
    /// Downloads that failed otherwise, and the pictures that failed in downloads Retry all tries again.
    pub failed_downloads: usize,
    pub failed_pictures: u64,
    /// Downloads stopped by a full disk, or by a library folder that went away.
    pub disk_full: usize,
    pub folder_missing: usize,
    /// Big downloads waiting for a yes.
    pub asks: usize,
    /// Downloads and watched addresses in any group: the sidebar's badge.
    pub count: usize,
}

impl Problems {
    #[must_use]
    pub fn of(rows: &[JobSummary], subs: &[Watched], expired: &BTreeSet<String>) -> Problems {
        use mezzotint_core::ports::port_util::site_of;
        let mut p = Problems::default();
        let mut sites = HashSet::new();
        for r in rows {
            let needs = match r.status {
                JobStatus::Failed => {
                    match Failure::of(r) {
                        Some(Failure::SignIn) => {
                            p.sign_in += 1;
                            p.sign_in_expired += usize::from(sign_in_expired(r, expired));
                        }
                        Some(Failure::Check) => {
                            sites.insert(r.bot_check.as_deref().and_then(|u| site_of(u).ok()).unwrap_or_default());
                            p.check_downloads += 1;
                        }
                        Some(Failure::SlowDown) => p.slow_down += 1,
                        Some(Failure::SiteChanged) => p.site_changed += 1,
                        Some(Failure::Gone) => p.gone += 1,
                        _ if r.reason == Some(FailReason::DiskFull) => p.disk_full += 1,
                        _ if r.reason == Some(FailReason::Folder) => p.folder_missing += 1,
                        _ => p.failed_downloads += 1,
                    }
                    true
                }
                JobStatus::Done => r.counts.failed > 0,
                JobStatus::Stopped if r.confirm.is_some() => {
                    p.asks += 1;
                    true
                }
                _ => false,
            };
            if needs && retryable(r) {
                p.failed_pictures += r.counts.failed;
            }
            p.count += usize::from(needs);
        }
        for s in subs {
            if let Some(site) = &s.bot_check
                && sites.insert(site.clone())
            {
                p.count += 1;
            }
        }
        p.checks = sites.len();
        p
    }

    /// The strip's lines, each with the button it carries: its control's id and label, or none.
    #[must_use]
    pub fn lines(&self, min_free_mb: u64) -> Vec<(String, Option<(&'static str, &'static str)>)> {
        let mut out = Vec::new();
        let mut retry = Some(("attention-retry-all", "Retry all"));
        let show = |id| Some((id, "Show"));
        if self.sign_in > 0 {
            let mut text = format!("{} a sign-in", plural(self.sign_in, "download needs", "downloads need"));
            if self.sign_in_expired > 0 {
                let _ = write!(text, " ({} may have expired)", self.sign_in_expired);
            }
            out.push((text, show("attention-show-sign-in")));
        }
        if self.checks > 0 {
            out.push((
                format!("{} a bot check", plural(self.checks, "site showed", "sites showed")),
                // a watched address alone has no row in Recent to show
                if self.check_downloads > 0 {
                    show("attention-show-checks")
                } else {
                    None
                },
            ));
        }
        if self.slow_down > 0 {
            out.push((
                format!(
                    "{} asked to slow down",
                    plural(self.slow_down, "download was", "downloads were")
                ),
                show("attention-show-slow-down"),
            ));
        }
        if self.site_changed > 0 {
            out.push((
                format!(
                    "{} no pictures: the site may have changed",
                    plural(self.site_changed, "download found", "downloads found")
                ),
                show("attention-show-site-changed"),
            ));
        }
        if self.gone > 0 {
            out.push((
                format!(
                    "{} gone from the site",
                    plural(self.gone, "gallery is", "galleries are")
                ),
                show("attention-show-gone"),
            ));
        }
        let pictures = usize::try_from(self.failed_pictures).unwrap_or(usize::MAX);
        let failed = match (self.failed_downloads, pictures) {
            (0, 0) => None,
            (d, 0) => Some(plural(d, "download", "downloads")),
            (0, n) => Some(plural(n, "picture", "pictures")),
            (d, n) => Some(format!(
                "{} and {}",
                plural(d, "download", "downloads"),
                plural(n, "picture", "pictures")
            )),
        };
        if let Some(what) = failed {
            out.push((format!("{what} failed"), retry.take()));
        }
        if self.disk_full > 0 {
            let until = if min_free_mb > 0 {
                format!(
                    "until at least {} is free",
                    size_label(min_free_mb.saturating_mul(1 << 20))
                )
            } else {
                "until there is room".into()
            };
            out.push((
                format!(
                    "The disk is full: {} {until}",
                    plural(self.disk_full, "download waits", "downloads wait")
                ),
                retry.take(),
            ));
        }
        if self.folder_missing > 0 {
            out.push((
                format!(
                    "The library folder is missing: {} until it's back",
                    plural(self.folder_missing, "download waits", "downloads wait")
                ),
                retry.take(),
            ));
        }
        if self.asks > 0 {
            out.push((
                format!("{} for your yes", plural(self.asks, "download waits", "downloads wait")),
                Some(("attention-show-asks", "Show")),
            ));
        }
        out
    }
}

/// Retry all's toast: how many downloads go again, and how many wait on their site's check.
#[must_use]
pub fn retried_words(r: RetriedAll) -> String {
    let held = |n: usize| {
        if n == 1 {
            "1 waits for its site's check".to_string()
        } else {
            format!("{n} wait for their site's check")
        }
    };
    match (r.retried, r.held) {
        (0, 0) => "Nothing to retry".into(),
        (0, h) => format!("Nothing retried: {}", held(h)),
        (n, 0) => format!("Retrying {}", plural(n, "download", "downloads")),
        (n, h) => format!("Retrying {}; {}", plural(n, "download", "downloads"), held(h)),
    }
}

/// Which rows "Recent" lists: its pills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobFilter {
    #[default]
    All,
    /// Downloading, waiting or stopped part way: what isn't over yet.
    Active,
    Failed,
    Done,
}

impl JobFilter {
    pub const ALL: [JobFilter; 4] = [JobFilter::All, JobFilter::Active, JobFilter::Failed, JobFilter::Done];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            JobFilter::All => "All",
            JobFilter::Active => "Active",
            JobFilter::Failed => "Failed",
            JobFilter::Done => "Done",
        }
    }

    /// Whether a row with this status shows under the pill.
    #[must_use]
    pub fn keeps(self, status: JobStatus) -> bool {
        match self {
            JobFilter::All => true,
            JobFilter::Active => !finished(status),
            JobFilter::Failed => status == JobStatus::Failed,
            JobFilter::Done => status == JobStatus::Done,
        }
    }
}

/// A download that is over: done or failed. A stopped one can still resume, so it stays.
#[must_use]
pub fn finished(status: JobStatus) -> bool {
    matches!(status, JobStatus::Done | JobStatus::Failed)
}

/// What a job's row is called: the title of the library's gallery it landed in, else the title its page showed,
/// else its address. A folder name is never shown: it is a slug made from one of those.
#[must_use]
pub fn row_title(library: Option<&str>, page: Option<&str>, url: &str) -> String {
    let some = |t: Option<&str>| t.map(str::trim).filter(|t| !t.is_empty()).map(String::from);
    some(library).or_else(|| some(page)).unwrap_or_else(|| url.to_string())
}

/// A row's name and the gallery its Open goes to, from the last look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowTitle {
    pub title: String,
    /// The library's gallery (folder name) the download landed in, once it is there.
    pub gallery: Option<String>,
}

/// Whether the box shows its own "Find its galleries" beside Download: its first address can be read as a list
/// (`lists`, the engine's answer for that address), and isn't a favourites page, for which Download itself already
/// says "Find its galleries".
#[must_use]
pub fn shows_find(first: Option<&str>, lists: Option<&(String, bool)>) -> bool {
    match (first, lists) {
        (Some(url), Some((asked, yes))) => *yes && asked == url && !is_list_page(url),
        _ => false,
    }
}

/// A folder's second line: its counts, then when it was last read through or that it wasn't.
#[must_use]
pub fn folder_line(f: &FolderSummary, now: SystemTime) -> String {
    let counts = format!(
        "{} in {}",
        plural(f.galleries, "gallery", "galleries"),
        plural(f.photos, "favourite", "favourites")
    );
    match (&f.read_at, f.unfinished) {
        (_, true) => format!("{counts} · Not read to the end"),
        (Some(at), false) => format!("{counts} · read through {}", relative_time(at, now)),
        (None, false) => counts,
    }
}

/// Splits pasted text into web addresses to take and, per line, what isn't one (kept together on its line).
#[must_use]
pub fn split_addresses(text: &str) -> (Vec<String>, Vec<String>) {
    let mut take = Vec::new();
    let mut keep = Vec::new();
    for line in text.lines() {
        let (good, bad): (Vec<&str>, Vec<&str>) = line.split_whitespace().partition(|t| {
            let t = t.to_ascii_lowercase();
            t.starts_with("http://") || t.starts_with("https://")
        });
        take.extend(good.into_iter().map(String::from));
        if !bad.is_empty() {
            keep.push(bad.join(" "));
        }
    }
    (take, keep)
}

/// The box's list addresses (favourites folders, organizers, tag lists), each once, in the order typed.
#[must_use]
pub fn box_lists(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for u in split_addresses(text).0 {
        if list_page_of(&u).is_some() && !out.contains(&u) {
            out.push(u);
        }
    }
    out
}

/// The box's text with `url` back at its top (a "Find its galleries" that found nothing).
fn put_back(text: &str, url: &str) -> String {
    if text.trim().is_empty() {
        url.to_string()
    } else {
        format!("{url}\n{text}")
    }
}

/// The box's text with the first `token` taken out of its line, and a line left empty dropped.
fn without_first(text: &str, token: &str) -> String {
    let mut done = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if !done && let Some(at) = words.iter().position(|w| *w == token) {
            done = true;
            let rest: Vec<&str> = words
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != at)
                .map(|(_, w)| *w)
                .collect();
            if !rest.is_empty() {
                out.push(rest.join(" "));
            }
        } else if !line.trim().is_empty() {
            out.push(line.to_string());
        }
    }
    out.join("\n")
}

/// A job's name on its card: a gallery's Repair says so.
#[must_use]
pub fn card_title(s: &JobSummary) -> String {
    titled(s, &s.title)
}

/// `title` as a card shows it: a repair says so.
fn titled(s: &JobSummary, title: &str) -> String {
    if s.repair {
        format!("Repair: {title}")
    } else {
        title.to_string()
    }
}

/// A job row's fixed height, so the virtual list stays O(visible): the density's padding, the title (Body), the
/// status line with its notes (Meta) and the 4 px gap between them. The progress bar sits in the bottom padding, so
/// it needs no room of its own and rows never jump.
#[must_use]
pub fn row_height(m: &Metrics, rem: Pixels) -> f32 {
    let r = f32::from(rem);
    (2. * f32::from(m.row_pad_y) + r * 1.5 + r * 0.875 * 1.5 + 4.).ceil()
}

/// A "Read before" row's fixed height: the padding, the folder's line (Body) and its counts (Meta), and room for the
/// button.
#[must_use]
pub fn folder_row_height(m: &Metrics, rem: Pixels) -> f32 {
    let r = f32::from(rem);
    (2. * f32::from(m.row_pad_y) + (r * 1.5 + r * 0.875 * 1.5).max(32.)).ceil()
}

/// What a job row's status icon shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusIcon {
    Running,
    Waiting,
    Done,
    /// Done, but some pictures failed: not the all-clear tick beside a Retry.
    Problems,
    Failed,
    Paused,
}

impl StatusIcon {
    #[must_use]
    pub fn of(s: &JobSummary) -> StatusIcon {
        match s.status {
            JobStatus::Running => StatusIcon::Running,
            JobStatus::Queued => StatusIcon::Waiting,
            JobStatus::Done if s.counts.failed > 0 => StatusIcon::Problems,
            JobStatus::Done => StatusIcon::Done,
            JobStatus::Failed => StatusIcon::Failed,
            JobStatus::Stopped => StatusIcon::Paused,
        }
    }

    /// The name tests find the icon by.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            StatusIcon::Running => "running",
            StatusIcon::Waiting => "waiting",
            StatusIcon::Done => "done",
            StatusIcon::Problems => "problems",
            StatusIcon::Failed => "failed",
            StatusIcon::Paused => "paused",
        }
    }
}

/// A job row's status icon in its colour: a spinner while running (one per running row, and a job list is short).
fn status_icon(kind: StatusIcon, cx: &gpui_kit::App) -> AnyElement {
    let theme = cx.theme();
    match kind {
        // one spinner per running row: only these animate, and a job list is short
        StatusIcon::Running => Spinner::new()
            .icon(IconName::LoaderCircle)
            .small()
            .color(theme.primary)
            .into_any_element(),
        StatusIcon::Waiting => Icon::new(IconName::LoaderCircle)
            .small()
            .text_color(theme.muted_foreground)
            .into_any_element(),
        StatusIcon::Done => Icon::new(IconName::CircleCheck)
            .small()
            .text_color(theme.success)
            .into_any_element(),
        StatusIcon::Problems => Icon::new(IconName::TriangleAlert)
            .small()
            .text_color(theme.warning)
            .into_any_element(),
        StatusIcon::Failed => Icon::new(IconName::CircleAlert)
            .small()
            .text_color(theme.danger)
            .into_any_element(),
        StatusIcon::Paused => Icon::new(IconName::Pause)
            .small()
            .text_color(theme.muted_foreground)
            .into_any_element(),
    }
}

/// The progress bar shows only while a download is under way or waiting for its turn.
#[must_use]
pub fn shows_progress(s: &JobSummary) -> bool {
    matches!(s.status, JobStatus::Running | JobStatus::Queued)
}

/// A row's title (`card_title`, "Repair: <title>" for a repair), but "Hidden gallery" for one out of sight.
#[must_use]
pub fn title_shown(s: &JobSummary, hidden: bool) -> String {
    title_shown_as(s, None, hidden)
}

/// `title_shown` with the row's looked-up title (`row_title`) in place of the engine's, when there is one.
#[must_use]
pub fn title_shown_as(s: &JobSummary, title: Option<&RowTitle>, hidden: bool) -> String {
    match (hidden, title) {
        (true, _) => HIDDEN_GALLERY.into(),
        (false, Some(t)) => titled(s, &t.title),
        (false, None) => card_title(s),
    }
}

/// A row's status (`card_line`), but for a gallery out of sight: an engine's failure words may carry its address or
/// a path, so only the cause's own words (`failure_words`), else "Failed".
#[must_use]
pub fn status_shown(s: &JobSummary, hidden: bool, held: Option<&str>) -> String {
    if hidden && s.status == JobStatus::Failed {
        Failure::of(s).and_then(failure_words).unwrap_or("Failed").into()
    } else {
        card_line(s, held)
    }
}

/// A download's state in plain words.
#[must_use]
pub fn status_line(s: &JobSummary) -> String {
    let c = &s.counts;
    if let Some(ask) = s.confirm {
        let pictures = usize::try_from(ask.pictures).unwrap_or(usize::MAX);
        return match ask.bytes {
            Some(b) => format!(
                "Asks first: {}, about {}",
                plural(pictures, "picture", "pictures"),
                size_label(b)
            ),
            None => format!("Asks first: {}", plural(pictures, "picture", "pictures")),
        };
    }
    let mut line = match s.status {
        // nothing found yet: "0 of 0" would read as nothing to download
        JobStatus::Running if c.total == 0 => "Downloading · reading the gallery…".into(),
        JobStatus::Running => format!("Downloading · {} of {} saved", c.saved, c.total),
        JobStatus::Queued if s.retry_at.is_some() => return "Tries again tonight".into(),
        JobStatus::Queued => return "Waiting to start".into(),
        JobStatus::Stopped => "Stopped".into(),
        JobStatus::Failed => match Failure::of(s).and_then(failure_words) {
            Some(words) => words.into(),
            None => format!(
                "Failed: {}",
                s.error
                    .as_deref()
                    .map_or_else(|| "the download didn't finish".into(), plain_error)
            ),
        },
        JobStatus::Done => {
            let mut done = if c.failed > 0 {
                format!("Done with problems · {} saved", c.saved)
            } else {
                format!("Done · {} saved", c.saved)
            };
            let there = c.duplicate + c.similar;
            if there > 0 {
                let _ = write!(done, ", {there} already there");
            }
            if c.too_small > 0 {
                let _ = write!(done, ", {} too small", c.too_small);
            }
            if c.failed > 0 {
                let _ = write!(done, ", {}", failed_words(c));
            }
            done
        }
    };
    if c.waiting > 0 {
        let _ = write!(line, " · Waiting for its full size: {}", c.waiting);
    }
    if s.retry_at.is_some() && s.status != JobStatus::Running {
        line += " · Tries again tonight";
    }
    line
}

/// A row's notes and warnings as drawn. A sign-in or bot check row leaves out the engine's bot-check note: its
/// cause ("Needs a sign-in") and **Set up sign-in…** say it already, and the note's Retry is the one button that
/// row doesn't offer.
#[must_use]
pub fn notes_shown(s: &JobSummary) -> Vec<&str> {
    let checked = matches!(Failure::of(s), Some(Failure::SignIn | Failure::Check));
    s.notes
        .iter()
        .chain(&s.warnings)
        .map(String::as_str)
        .filter(|n| !(checked && *n == BOT_CHECK_NOTE))
        .collect()
}

/// A download's failed pictures by their main reason: "3 not found on the site" when they share it, "5 failed, 3
/// of them not found on the site" when they don't, "5 failed" when no reason was kept.
#[must_use]
pub fn failed_words(c: &Counts) -> String {
    match c.main_failure() {
        Some((r, n)) if n == c.failed => format!("{n} {}", r.words(n)),
        Some((r, n)) => format!("{} failed, {n} of them {}", c.failed, r.words(n)),
        None => format!("{} failed", c.failed),
    }
}

/// Whether a row offers Details: some of its pictures failed, wait for their full size or were too small, and its
/// gallery is in sight (an address could name one that isn't).
#[must_use]
pub fn has_details(s: &JobSummary, hidden: bool) -> bool {
    !hidden && not_arrived(&s.counts) > 0
}

/// The pictures Details lists: failed, waiting for their full size, or under the smallest picture.
fn not_arrived(c: &Counts) -> u64 {
    c.failed + c.waiting + c.too_small
}

/// The card's status line: a queued or running download that is `held` says why it waits.
#[must_use]
pub fn card_line(s: &JobSummary, held: Option<&str>) -> String {
    match held {
        Some(why) if shows_progress(s) => why.into(),
        _ => status_line(s),
    }
}

/// Pictures dealt with (saved, already there, filtered or failed) out of the gallery's count, 0 to 1.
#[must_use]
pub fn progress(s: &JobSummary) -> f32 {
    let c = &s.counts;
    let settled = c.saved + c.duplicate + c.similar + c.filtered + c.failed;
    if c.total == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)] // a fraction for a bar's width
    let f = settled as f32 / c.total as f32;
    f.clamp(0.0, 1.0)
}

/// Engines let go (a library closed or opened again, the app quitting). `settle` shuts each down in turn and holds
/// a gate while it does, so the next engine, which starts only after `settle` returns, never writes the same files
/// while an old one is still saving them.
#[derive(Default)]
pub struct Retiring {
    gate: Mutex<()>,
    /// Each engine, and whether its jobs are stopped before it shuts down (the panic key's).
    list: Mutex<Vec<(Arc<Downloads>, bool)>>,
    /// Held by a write of what was seen while it runs: a lock drops what is pending, but a write already under way
    /// still ends, and `settle` waits for it.
    flushing: Mutex<()>,
}

impl Retiring {
    /// Held for a seen write's whole run.
    pub fn flushing(&self) -> MutexGuard<'_, ()> {
        self.flushing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, dl: Arc<Downloads>) {
        self.list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((dl, false));
    }

    /// As `push`, and its jobs are stopped (`pause_all`) before the shutdown, so they are saved stopped, not queued.
    pub fn push_paused(&self, dl: Arc<Downloads>) {
        self.list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((dl, true));
    }

    /// Shuts down every engine let go so far (blocking), and any another thread is shutting down meanwhile; the
    /// guard keeps further `settle`s waiting while it is held.
    pub fn settle(&self) -> MutexGuard<'_, ()> {
        let gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        let list = std::mem::take(&mut *self.list.lock().unwrap_or_else(PoisonError::into_inner));
        for (dl, pause) in list {
            if pause {
                pause_all(&dl);
            }
            dl.shutdown();
        }
        drop(self.flushing());
        gate
    }
}

/// Stops every job that runs or waits, as its Stop button does (blocking: off the UI thread). A stopped job stays
/// stopped across a restart, so unlocking doesn't start it again.
pub fn pause_all(dl: &Downloads) {
    for job in dl.snapshot() {
        if matches!(job.status, JobStatus::Running | JobStatus::Queued) {
            dl.act(&job.id, Action::Stop);
        }
    }
}

fn ended(status: JobStatus) -> bool {
    matches!(status, JobStatus::Done | JobStatus::Failed | JobStatus::Stopped)
}

impl DownloadsView {
    pub fn new(
        downloads: Arc<Downloads>,
        lib: Arc<OpenLibrary>,
        pattern: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Paste gallery addresses, one per line")
                .auto_grow(3, BOX_LINES)
        });
        let input_watch = cx.observe(&input, |v, _, cx| {
            v.ask_lists(cx);
            cx.notify();
        });
        let paste_watch = cx.subscribe_in(&input, window, |v, _, e: &InputEditsEvent, window, cx| {
            v.pasted(e, window, cx);
        });
        let pattern_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(DEFAULT_PATTERN);
            state.set_value(pattern.to_string(), window, cx);
            state
        });
        let pattern_watch = cx.subscribe(&pattern_input, |v, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                v.send = SendSection::Open;
                cx.emit(PatternChanged(capped(&input.read(cx).value())));
                cx.notify();
            }
        });
        let arrivals = cx.new(|_| ArrivalsView::new(downloads.clone()));
        let watching = cx.new(|_| WatchingView::new(downloads.clone()));
        let sites = cx.new(|cx| SitesSection::new(downloads.clone(), window, cx));
        // its rows change the job rows' Watch buttons
        let watching_watch = cx.observe(&watching, |_, _, cx| cx.notify());
        // opening Sites hides the empty jobs hint
        let sites_watch = cx.observe(&sites, |_, _, cx| cx.notify());
        let arrivals_watch = cx.subscribe(&arrivals, |v, _, e: &ArrivalsEvent, cx| match e {
            ArrivalsEvent::Find(url) => v.open_find(url.clone(), FindHow::default(), cx),
            ArrivalsEvent::FindAll(urls) => v.open_finds(urls.clone(), cx),
            ArrivalsEvent::Queued => v.refresh(cx),
            ArrivalsEvent::Watch(url) => v.watch_listing(url.clone(), cx),
        });
        let find_screen = cx.new(|cx| FindScreen::new(downloads.clone(), window, cx));
        let find_watch = cx.subscribe(&find_screen, |v, _, e: &FindEvent, cx| {
            match e {
                FindEvent::Queued => v.refresh(cx),
                FindEvent::Ended => v.refresh_folders(cx),
                FindEvent::Watched => v.watching.update(cx, WatchingView::refresh),
                // the app's: Save to Settings, Esc, showing the screen and the toast
                FindEvent::SaveWords(_) | FindEvent::Back | FindEvent::Show | FindEvent::Forgotten(_) => {}
            }
            cx.notify();
        });
        let mut view = DownloadsView {
            rows: Vec::new(),
            problem: None,
            notice: None,
            folders: Vec::new(),
            folders_scroll: UniformListScrollHandle::new(),
            column_scroll: ScrollHandle::new(),
            input,
            box_before: String::new(),
            ignore_archive: false,
            options_open: false,
            filter: JobFilter::default(),
            titles: HashMap::new(),
            titled: HashSet::new(),
            box_lists: None,
            watching,
            _watching_watch: watching_watch,
            find_screen,
            _find_watch: find_watch,
            arrivals,
            sites,
            _sites_watch: sites_watch,
            finding: false,
            _arrivals_watch: arrivals_watch,
            send: SendSection::Closed,
            pattern: pattern_input,
            _pattern_watch: pattern_watch,
            _input_watch: input_watch,
            _paste_watch: paste_watch,
            held: None,
            downloads,
            lib,
            sight: None,
            looking: false,
            look_again: false,
            poll: None,
            shown: false,
            scroll: UniformListScrollHandle::new(),
            details: None,
            details_focus: cx.focus_handle(),
            problems: Problems::default(),
            problems_at: None,
            expired: BTreeSet::new(),
            recount_later: None,
            only: None,
            only_focus: cx.focus_handle(),
        };
        view.refresh(cx);
        view
    }

    /// The folders read before, listed again off the UI thread (it reads their files).
    pub fn refresh_folders(&mut self, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { dl.folders() }).await;
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(list) => v.folders = list,
                    Err(e) => v.problem = Some(crate::screens::problem_text(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Where found galleries are, worked out again (the library changed), and the Find screen shown it.
    pub fn refresh_known(&mut self, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_spawn(async move { dl.refresh_known() }).await;
            let _ = this.update(cx, |v, cx| v.find_screen.update(cx, FindScreen::reload));
        })
        .detach();
    }

    /// Reads the engine's snapshot (memory only). A job that ended since the last one tells the app.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let rows = self.downloads.snapshot();
        let any_ended = rows
            .iter()
            .any(|r| ended(r.status) && self.rows.iter().find(|o| o.id == r.id).map(|o| o.status) != Some(r.status));
        self.rows = rows;
        self.details_follow(cx);
        self.held = if self.downloads.paused_all() {
            Some(PAUSED_ALL)
        } else {
            self.downloads.outside_hours().then_some(WAITING_HOURS)
        };
        if any_ended {
            cx.emit(JobEnded);
        }
        // a new row, a row whose gallery became known, or one that ended (its gallery may have a title now) is
        // named again
        let unnamed = self
            .rows
            .iter()
            .any(|r| !self.titled.contains(&job_key(&r.id, &r.title)));
        if any_ended || unnamed || Sight::due(self.sight.as_ref(), self.sight_keys(cx).iter().map(String::as_str)) {
            self.look(cx);
        }
        // the subscriptions ride on the same poll, only while the screen is up
        if self.shown {
            self.watching.update(cx, WatchingView::refresh);
        }
        self.repoll(cx);
        // the last read before the timer stops always counts: nothing would correct it after
        self.recount(self.poll.is_none(), cx);
        cx.notify();
    }

    /// The row **Report this site…** reports: download `job`, or with none (the palette) the newest one that offers
    /// it; none when it isn't listed, didn't fail so, or its gallery is out of sight (`reportable`).
    #[must_use]
    pub fn report_row(&self, job: Option<&str>) -> Option<JobSummary> {
        self.rows
            .iter()
            .filter(|s| job.is_none_or(|id| s.id == id))
            .find(|s| reportable(s, Sight::hides(self.sight.as_ref(), &job_key(&s.id, &s.title))))
            .cloned()
    }

    /// Needs attention's groups from the rows as they are, at most once a second (`force` skips the wait: an
    /// owner's own action, a read the timer won't follow). A change inside the second is counted when the second is
    /// up, never dropped; the first problem after a calm count shows at once.
    pub fn recount(&mut self, force: bool, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let wait = self.problems_at.map_or(Duration::ZERO, |t| {
            PROBLEMS_EVERY.saturating_sub(now.saturating_duration_since(t))
        });
        if !force && !wait.is_zero() && self.problems.count > 0 {
            if self.recount_later.is_none() {
                self.recount_later = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    this.update(cx, |v, cx| {
                        v.recount_later = None;
                        v.recount(true, cx);
                    })
                    .ok();
                }));
            }
            return;
        }
        self.recount_later = None;
        self.problems_at = Some(now);
        let now_ms = crate::undo::now_ms();
        self.expired = expired_sites(&self.downloads.sign_ins(), now_ms);
        self.problems = Problems::of(&self.rows, &self.downloads.watches(), &self.expired);
        // a group that emptied (its rows retried, removed or done) no longer narrows the list
        if self.only.is_some_and(|o| !self.rows.iter().any(|r| o.keeps(r))) {
            self.only = None;
        }
        cx.notify();
    }

    /// Whether Retry all has something to try again.
    #[must_use]
    pub fn can_retry(&self) -> bool {
        self.rows.iter().any(retryable)
    }

    /// Needs attention's **Show**: Recent lists only that group's rows, with the keyboard on them for Esc.
    pub fn show_only(&mut self, only: Only, window: &mut Window, cx: &mut Context<Self>) {
        self.filter = JobFilter::All;
        self.only = Some(only);
        self.only_focus.focus(window, cx);
        cx.notify();
    }

    /// **Show all** (or Esc): every row again.
    pub fn show_all(&mut self, cx: &mut Context<Self>) {
        if self.only.take().is_some() {
            cx.notify();
        }
    }

    /// The keys of every row that may name a gallery: jobs (`job_key`), watched addresses, and Find's galleries
    /// already in the library.
    fn sight_keys(&self, cx: &App) -> Vec<String> {
        let mut keys: Vec<String> = self.rows.iter().map(|r| job_key(&r.id, &r.title)).collect();
        keys.extend(self.watching.read(cx).subs.iter().map(|s| s.url.clone()));
        keys.extend(self.found_in_library(cx));
        keys
    }

    /// The Find screen's galleries already in the library, by address.
    fn found_in_library(&self, cx: &App) -> Vec<String> {
        self.find_screen.read(cx).session.in_library()
    }

    /// What the library shows changed (a reveal, safe mode, a hide): every row hides until it is looked at again.
    pub fn sight_changed(&mut self, cx: &mut Context<Self>) {
        self.sight = None;
        self.share_sight(cx);
        self.look(cx);
    }

    /// Which rows name a gallery out of sight, looked at off the UI thread (the jobs' galleries, watched and found
    /// addresses matched to the galleries that have them).
    fn look(&mut self, cx: &mut Context<Self>) {
        if self.looking {
            self.look_again = true;
            return;
        }
        self.looking = true;
        let (lib, dl) = (self.lib.clone(), self.downloads.clone());
        let subs: Vec<String> = self.watching.read(cx).subs.iter().map(|s| s.url.clone()).collect();
        let found = self.found_in_library(cx);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let looked = cx
                .background_spawn(async move {
                    let mut asks = Vec::new();
                    let mut by_url = HashMap::new();
                    let mut titles = HashMap::new();
                    let mut named_keys = HashSet::new();
                    // every gallery, hidden ones too: a hidden row's title is never drawn, and its Open never shows
                    let every = lib.every_gallery().unwrap_or_default();
                    for j in dl.snapshot() {
                        let job = dl.job(&j.id);
                        let name = job.as_ref().and_then(|job| job.name.clone());
                        let page = job
                            .as_ref()
                            .and_then(|job| job.page_title.clone().or_else(|| job.title.clone()));
                        // a gallery without a title of its own lists its folder name or "Untitled gallery": the
                        // page's title says more
                        let had = name.as_ref().and_then(|n| every.iter().find(|g| &g.name == n));
                        let library = had
                            .map(|g| g.title.as_str())
                            .filter(|t| Some(*t) != name.as_deref() && *t != mezzotint_core::gallery::UNTITLED);
                        titles.insert(
                            j.id.clone(),
                            RowTitle {
                                title: row_title(library, page.as_deref(), &j.url),
                                gallery: had.map(|g| g.name.clone()),
                            },
                        );
                        named_keys.insert(job_key(&j.id, &j.title));
                        if let Some(n) = &name {
                            by_url.insert(j.url.clone(), n.clone());
                        }
                        asks.push(Ask {
                            key: job_key(&j.id, &j.title),
                            name,
                            url: None,
                            unknown_hides: true,
                        });
                    }
                    for url in subs {
                        asks.push(Ask {
                            key: url.clone(),
                            name: by_url.get(&url).cloned(),
                            url: Some(url),
                            unknown_hides: true,
                        });
                    }
                    // a found gallery not in the library is the site's, not the library's: it shows
                    for url in found {
                        asks.push(Ask {
                            key: url.clone(),
                            name: None,
                            url: Some(url),
                            unknown_hides: false,
                        });
                    }
                    (Sight::look(&lib, asks), titles, named_keys)
                })
                .await;
            let (looked, titles, named_keys) = looked;
            let _ = this.update(cx, |v, cx| {
                v.looking = false;
                v.titles = titles;
                v.titled = named_keys;
                if std::mem::take(&mut v.look_again) {
                    v.look(cx);
                    return;
                }
                // a look that failed leaves every row hidden
                v.sight = looked.ok();
                v.share_sight(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The Watching section and the Find screen read the same look.
    fn share_sight(&self, cx: &mut Context<Self>) {
        let sight = self.sight.clone();
        self.watching.update(cx, |w, cx| {
            w.sight.clone_from(&sight);
            cx.notify();
        });
        self.find_screen.update(cx, |f, cx| f.set_sight(sight, cx));
    }

    /// The screen is up or not: it reads the snapshot every `POLL` while shown.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            self.repoll(cx);
            // the folders read before and the subscriptions are listed as the screen opens; what the engine left out
            // at start (a broken subscriptions.json entry, a gallery.json the archive couldn't read) is said
            if shown {
                if self.problem.is_none() {
                    let notes = self.downloads.start_notes();
                    self.problem = (!notes.is_empty()).then(|| notes.join("\n"));
                }
                self.refresh_folders(cx);
                self.watching.update(cx, WatchingView::refresh);
            }
        }
    }

    /// How often the snapshot is read now, if at all.
    #[must_use]
    pub fn polling(&self) -> Option<Duration> {
        self.poll.as_ref().map(|p| p.0)
    }

    fn repoll(&mut self, cx: &mut Context<Self>) {
        let busy = self
            .rows
            .iter()
            .any(|r| matches!(r.status, JobStatus::Running | JobStatus::Queued));
        let want = if self.shown {
            Some(POLL)
        } else {
            busy.then_some(SLOW_POLL)
        };
        if want == self.polling() {
            return;
        }
        self.poll = want.map(|every| {
            let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(every).await;
                    if this.update(cx, Self::refresh).is_err() {
                        return;
                    }
                }
            });
            (every, task)
        });
    }

    /// What the button does with the box as it is: "Find its galleries" when a line is a list page, "Find galleries
    /// in 3 folders" when several are; the plain gallery addresses beside them wait for the next press.
    #[must_use]
    pub fn add_label(&self, cx: &gpui_kit::App) -> String {
        let lists = box_lists(&self.input.read(cx).value());
        match lists.len() {
            0 => "Download".into(),
            1 => "Find its galleries".into(),
            _ => find_label(&lists),
        }
    }

    /// Asks the engine, off the UI thread, whether the box's first address can be read as a list; the answer for an
    /// address the box no longer starts with is dropped.
    fn ask_lists(&mut self, cx: &mut Context<Self>) {
        let first = split_addresses(&self.input.read(cx).value()).0.into_iter().next();
        let Some(url) = first else {
            self.box_lists = None;
            return;
        };
        if self.box_lists.as_ref().is_some_and(|(asked, _)| *asked == url) {
            return;
        }
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let u = url.clone();
            let yes = cx.background_spawn(async move { dl.lists(&u) }).await;
            let _ = this.update(cx, |v, cx| {
                let now = split_addresses(&v.input.read(cx).value()).0.into_iter().next();
                if now.as_deref() == Some(url.as_str()) {
                    v.box_lists = Some((url, yes));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The rows "Recent" lists under its pill, as indices into `rows`.
    #[must_use]
    pub fn shown_rows(&self) -> Vec<usize> {
        (0..self.rows.len())
            .filter(|&i| self.filter.keeps(self.rows[i].status))
            .filter(|&i| self.only.is_none_or(|o| o.keeps(&self.rows[i])))
            .collect()
    }

    /// Clear finished: every done or failed download leaves the list through the engine's Remove, which forgets its
    /// record only; its gallery and pictures stay. Off the UI thread, then a fresh snapshot.
    pub fn clear_finished(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self
            .rows
            .iter()
            .filter(|r| finished(r.status))
            .map(|r| r.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_spawn(async move {
                for id in ids {
                    dl.act(&id, Action::Remove);
                }
            })
            .await;
            let _ = this.update(cx, Self::refresh);
        })
        .detach();
    }

    /// Puts the bookmarklet, for the pattern as typed, on the clipboard.
    pub fn copy_bookmarklet(&mut self, cx: &mut Context<Self>) {
        let pattern = self.pattern.read(cx).value();
        cx.write_to_clipboard(ClipboardItem::new_string(bookmarklet_code(capped(&pattern).trim())));
        self.send = SendSection::Copied;
        cx.notify();
    }

    /// The toolbar's **Browser button…**: opens and closes the help about the Send to Mezzotint bookmarklet.
    fn send_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = crate::chrome::button("send-help", crate::qa::Kind::Button)
            .icon(IconName::Link)
            .label("Browser button…")
            .tooltip("A bookmark that sends the page you're on to Mezzotint")
            .outline()
            .selected(self.send != SendSection::Closed)
            .on_click(cx.listener(|v, _, _, cx| {
                v.send = if v.send == SendSection::Closed {
                    SendSection::Open
                } else {
                    SendSection::Closed
                };
                cx.notify();
            }));
        crate::showme::anchor("send-to-mezzotint", button).into_any_element()
    }

    /// The bookmarklet help and Copy, as a card under the toolbar while **Browser button…** is open.
    fn send_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.send == SendSection::Closed {
            return None;
        }
        let theme = cx.theme();
        Some(
            div()
                .w_full()
                .min_w_0()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(div().w_full().min_w_0().child(SEND_HELP))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(chrome::meta("Gallery links look like", cx))
                        .child(
                            div()
                                .debug_selector(|| "bookmarklet-pattern".into())
                                .flex_1()
                                .child(Input::new(&self.pattern)),
                        )
                        .child(
                            Button::new("bookmarklet-copy")
                                .icon(IconName::Copy)
                                .label("Copy bookmarklet")
                                .outline()
                                .on_click(cx.listener(|v, _, _, cx| v.copy_bookmarklet(cx))),
                        )
                        .children((self.send == SendSection::Copied).then(|| chrome::meta("Copied", cx))),
                )
                .into_any_element(),
        )
    }

    /// Find its galleries for one folder: its read starts on the Find screen (or the one running is joined), and the
    /// screen shows.
    /// A "Read before" row's remove button (`downloads.forget_folder`): the Find screen forgets it, and the app's
    /// toast offers the Undo.
    pub fn forget_read_before(&mut self, url: String, cx: &mut Context<Self>) {
        self.find_screen.update(cx, |s, cx| s.forget_row(url, cx));
    }

    pub fn open_find(&mut self, url: String, how: FindHow, cx: &mut Context<Self>) {
        self.open_finds_how(vec![url], how, cx);
    }

    /// Find its galleries for several folders (the caller keeps them to `MAX_FOLDERS`): as many as the session holds
    /// are read; the line under the box says how many were left.
    pub fn open_finds(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        self.open_finds_how(urls, FindHow::default(), cx);
    }

    fn open_finds_how(&mut self, mut urls: Vec<String>, how: FindHow, cx: &mut Context<Self>) {
        self.notice = None;
        let fits = self.find_screen.read(cx).fits(&urls);
        let left = urls.len() - fits;
        urls.truncate(fits);
        if left > 0 {
            self.problem = Some(session_over_cap(left));
        }
        if !urls.is_empty() {
            self.find_screen.update(cx, |f, cx| f.find(urls, how, cx));
        }
        cx.notify();
    }

    /// The button: with a list page in the box, its first opens the Find panel and leaves the box (the other lines
    /// wait for the next press); else every address goes to the engine.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let mut lists = box_lists(&text);
        if lists.is_empty() {
            return self.download(window, cx);
        }
        let left = lists.len().saturating_sub(MAX_FOLDERS);
        lists.truncate(MAX_FOLDERS);
        // past the session's cap the rest stay in the box too, for when a folder is forgotten
        let fits = self.find_screen.read(cx).fits(&lists);
        let held = lists.split_off(fits);
        let rest = lists.iter().fold(text, |t, l| without_first(&t, l));
        self.set_box(rest, window, cx);
        self.problem = if held.is_empty() {
            (left > 0).then(|| over_cap(left))
        } else {
            Some(session_over_cap(held.len() + left))
        };
        let problem = self.problem.clone();
        if !lists.is_empty() {
            self.open_finds(lists, cx);
        }
        // the cap's line stays under the box: opening the screen clears only the notice
        self.problem = problem;
        cx.notify();
    }

    /// A paste into the box: more than one address, or addresses in other text, leaves the box (as it was before the
    /// paste) for the arrivals panel, where recognised galleries come ticked; nothing downloads until Download. One
    /// address alone stays in the box. Typing never goes there (one character at a time).
    fn pasted(&mut self, e: &InputEditsEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((edit, after)) = e.edits().last() else { return };
        let after = after.to_string();
        let prev = std::mem::replace(&mut self.box_before, after.clone());
        if e.edits().len() != 1 {
            return;
        }
        let Some((inserted, before)) =
            paste_parts(&prev, edit.start_byte, edit.old_end_byte, edit.new_end_byte, &after)
        else {
            return;
        };
        let Some(arrival) = crate::send::paste_for_panel(inserted) else {
            return;
        };
        self.set_box(before, window, cx);
        self.to_panel(arrival, cx);
    }

    /// Sets the box's text (no edit event comes of it) and remembers it as the text before the next edit.
    fn set_box(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.box_before.clone_from(&text);
        self.input.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// Addresses from a paste or a list file into the arrivals panel, recognised ones ticked (asked of the engine off
    /// the UI thread: it reads prefs.json).
    pub fn to_panel(&mut self, arrival: crate::send::Arrival, cx: &mut Context<Self>) {
        self.problem = None;
        let dl = self.downloads.clone();
        let urls = arrival.addresses.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let recognised = cx.background_spawn(async move { dl.recognised(&urls) }).await;
            let _ = this.update(cx, |v, cx| {
                v.arrivals.update(cx, |a, cx| {
                    a.add_pasted(arrival, &recognised);
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// **Open a list of addresses…**: a text file picked, read off the UI thread (at most `send::MAX_TEXT`), its
    /// addresses into the arrivals panel as a paste's are.
    pub fn open_list(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open this list".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(mut paths))) = picked.await else { return };
            let Some(path) = paths.pop() else { return };
            let read = cx.background_spawn(async move { crate::send::read_list(&path) }).await;
            let _ = this.update(cx, |v, cx| match read {
                Ok(a) if a.addresses.is_empty() => {
                    v.problem = Some(NO_ADDRESSES.into());
                    cx.notify();
                }
                Ok(a) => v.to_panel(a, cx),
                Err(e) => {
                    v.problem = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The box's "Find its galleries", for its first address: a favourites list page opens the Find panel; any other
    /// page is read as a listing on the background (pages only), and its galleries go to the arrivals panel, ticked,
    /// waiting for Download. The address leaves the box; the other lines wait.
    pub fn find_galleries(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let (urls, _) = split_addresses(&text);
        let Some(url) = urls.into_iter().next() else { return };
        if self.finding {
            return;
        }
        let rest = without_first(&text, &url);
        self.set_box(rest, window, cx);
        self.problem = None;
        self.notice = None;
        if list_page_of(&url).is_some() {
            return self.open_find(url, FindHow::default(), cx);
        }
        self.finding = true;
        cx.notify();
        let dl = self.downloads.clone();
        cx.spawn_in(window, async move |this: WeakEntity<Self>, cx| {
            let u = url.clone();
            let found = cx.background_spawn(async move { dl.read_listing(&u) }).await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.finding = false;
                let problem = match found {
                    Ok(galleries) if galleries.is_empty() => Some(NONE_FOUND.to_string()),
                    Ok(galleries) => {
                        v.arrivals.update(cx, |a, cx| {
                            a.add_listing(url.clone(), galleries);
                            cx.notify();
                        });
                        None
                    }
                    Err(e) => Some(e),
                };
                // nothing came of it: the address goes back in the box, to fix or to download as a gallery
                if let Some(p) = problem {
                    let text = v.input.read(cx).value().to_string();
                    v.set_box(put_back(&text, &url), window, cx);
                    v.problem = Some(p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Watch this page" in the arrivals panel: the listing read is watched every day, as a listing.
    pub fn watch_listing(&mut self, url: String, cx: &mut Context<Self>) {
        let arrivals = self.arrivals.clone();
        self.watching.update(cx, |w, cx| {
            w.watch_listing(url, cx, move |w, got, cx| {
                match got {
                    Ok(_) => arrivals.update(cx, |a, cx| {
                        a.watched = true;
                        cx.notify();
                    }),
                    Err(e) => w.problem = Some(e),
                }
                cx.notify();
            });
        });
    }

    /// History's **Download again** or **Find again**: the address goes through the box as if pasted there and
    /// Download (or Find its galleries) pressed; what the box held waits there again after.
    pub fn again(&mut self, url: String, find: bool, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.input.read(cx).value().to_string();
        self.set_box(url, window, cx);
        if find {
            self.find_galleries(window, cx);
        } else {
            self.download(window, cx);
        }
        if !held.trim().is_empty() {
            let left = self.input.read(cx).value().to_string();
            let text = if left.trim().is_empty() {
                held
            } else {
                format!("{left}\n{held}")
            };
            self.set_box(text, window, cx);
        }
    }

    /// "Download": the addresses go to the engine; what isn't one stays in the box and is reported under it.
    pub fn download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let (urls, keep) = split_addresses(&text);
        self.notice = None;
        self.problem = (!keep.is_empty()).then(|| {
            keep.iter()
                .map(|l| format!("Not a web address: {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        });
        self.set_box(keep.join("\n"), window, cx);
        cx.notify();
        if urls.is_empty() {
            return;
        }
        let dl = self.downloads.clone();
        // the tick is for this one Download
        let o = AddOptions {
            ignore_archive: std::mem::take(&mut self.ignore_archive),
            ..AddOptions::default()
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let added = cx.background_spawn(async move { dl.add_with(&urls, o) }).await;
            let _ = this.update(cx, |v, cx| {
                let refused: Vec<String> = added.into_iter().filter_map(Result::err).collect();
                if !refused.is_empty() {
                    let mut lines: Vec<String> = v.problem.take().into_iter().collect();
                    lines.extend(refused);
                    v.problem = Some(lines.join("\n"));
                }
                v.refresh(cx);
            });
        })
        .detach();
    }

    /// Stop, Resume (also "Download anyway"), Retry or Remove, off the UI thread, then a fresh snapshot.
    pub fn act(&mut self, id: String, a: Action, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_spawn(async move { dl.act(&id, a) }).await;
            let _ = this.update(cx, Self::refresh);
        })
        .detach();
    }

    /// A row's Details: opens its list of the pictures that didn't arrive (read off the UI thread), with the
    /// keyboard, or closes it when it is that row's already.
    pub fn toggle_details(
        &mut self,
        id: String,
        title: String,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.details.as_ref().is_some_and(|d| d.id == id) {
            self.close_details(cx);
            return;
        }
        self.details = Some(Details {
            id: id.clone(),
            title,
            key,
            pictures: None,
            total: 0,
        });
        self.details_focus.focus(window, cx);
        self.load_details(id, cx);
        cx.notify();
    }

    pub fn close_details(&mut self, cx: &mut Context<Self>) {
        if self.details.take().is_some() {
            cx.notify();
        }
    }

    /// The engine's list for `id`, into the open Details if it is still that job's.
    fn load_details(&mut self, id: String, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let asked = id.clone();
            let (pictures, total) = cx.background_spawn(async move { dl.failed_pictures(&asked) }).await;
            let _ = this.update(cx, |v, cx| {
                if let Some(d) = v.details.as_mut().filter(|d| d.id == id) {
                    d.pictures = Some(pictures);
                    d.total = total;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// After a new snapshot: the open Details closes with its row (removed, or nothing left that failed) and reads
    /// its list again when the row's counts moved (a Retry under way).
    fn details_follow(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.details else { return };
        let row = self.rows.iter().find(|r| r.id == d.id);
        match row {
            Some(r) if not_arrived(&r.counts) > 0 => {
                let now = usize::try_from(not_arrived(&r.counts)).unwrap_or(usize::MAX);
                if d.pictures.is_some() && d.total != now {
                    let id = d.id.clone();
                    self.load_details(id, cx);
                }
            }
            _ => self.details = None,
        }
    }

    /// The open Details, under the jobs card: what didn't arrive and why, address under each. Not drawn for a row
    /// out of sight (`Sight`), where an address could name the gallery.
    fn details_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.details.as_ref()?;
        if Sight::hides(self.sight.as_ref(), &d.key) {
            return None;
        }
        let theme = cx.theme();
        let rows: Vec<AnyElement> = match &d.pictures {
            None => vec![
                div()
                    .px_4()
                    .py_2()
                    .child(chrome::meta("Reading the list…", cx))
                    .into_any_element(),
            ],
            Some(list) if list.is_empty() => vec![
                div()
                    .px_4()
                    .py_2()
                    .child(chrome::meta("Nothing failed.", cx))
                    .into_any_element(),
            ],
            Some(list) => list
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    div()
                        .debug_selector(move || format!("download-detail-{k}"))
                        .px_4()
                        .py_2()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().child(chrome::text(p.why())))
                        .child(
                            div()
                                .truncate()
                                .text_size(rems(0.875))
                                .text_color(theme.muted_foreground)
                                .child(chrome::text(p.address.clone())),
                        )
                        .into_any_element()
                })
                .collect(),
        };
        let shown = d.pictures.as_ref().map_or(0, Vec::len);
        let more = (d.total > shown).then(|| chrome::meta(format!("And {} more.", d.total - shown), cx));
        // the row's name as it shows now: the one frozen at the click could be the engine's before the row's title
        // was looked up (review 2026-12-02: a folder slug)
        let now = self
            .rows
            .iter()
            .find(|r| r.id == d.id)
            .map_or_else(|| d.title.clone(), |r| title_shown_as(r, self.titles.get(&r.id), false));
        let title: SharedString = format!("Didn't arrive: {now}").into();
        Some(
            div()
                .id("download-details")
                .test_support()
                .track_focus(&self.details_focus)
                .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        v.close_details(cx);
                    }
                }))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(chrome::text(title)),
                        )
                        .child(chrome::help_link("download-details", "downloading"))
                        .child(
                            icon_button("download-details-close", IconName::Close, "Close details")
                                .on_click(cx.listener(|v, _, _, cx| v.close_details(cx))),
                        ),
                )
                .child(
                    div()
                        .id("download-details-list")
                        .max_h(rems(20.))
                        .overflow_y_scroll()
                        .child(boxed_list(None, rows, cx)),
                )
                .children(more)
                .into_any_element(),
        )
    }

    /// A job row's Watch: its gallery checked every day for new pictures.
    pub fn watch(&mut self, url: String, cx: &mut Context<Self>) {
        self.watching.update(cx, |w, cx| {
            w.watch(url, cx, |w, got, cx| {
                w.problem = got.err();
                cx.notify();
            });
        });
    }

    /// A failed row's button for its cause: `row-sign-in-<i>`, `row-retry-<i>`, `row-test-site-<i>` or
    /// `row-remove-<i>`.
    fn failed_button(&self, b: FailedButton, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let (name, label) = b.control();
        let s = &self.rows[i];
        let (id, url) = (s.id.clone(), s.url.clone());
        let button = chrome::row_action((name, i), label);
        match b {
            // the help card (`downloads.sign_in_help`), which names no site
            FailedButton::SignIn => button
                .tooltip("Brings your browser's sign-in to Mezzotint")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::SignInHelp), cx)),
            FailedButton::Retry => {
                button.on_click(cx.listener(move |v, _, _, cx| v.act(id.clone(), Action::Retry, cx)))
            }
            FailedButton::TestSite => button
                .tooltip("Opens Sites with this address ready to test")
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(TestOnSites(url.clone())))),
            FailedButton::Remove => {
                button.on_click(cx.listener(move |v, _, _, cx| v.act(id.clone(), Action::Remove, cx)))
            }
        }
        .into_any_element()
    }

    #[allow(clippy::too_many_lines)] // one row, left to right
    /// Row `i` of `rows`; `top`: the first the card lists, with no rule above it.
    fn row(&self, i: usize, top: bool, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.rows[i];
        let button = |name: &'static str, label: &'static str, a: Action, cx: &mut Context<Self>| {
            let id = s.id.clone();
            chrome::row_action((name, i), label)
                .on_click(cx.listener(move |v, _, _, cx| v.act(id.clone(), a, cx)))
                .into_any_element()
        };
        // a gallery out of sight: no title, no address, no notes (they may name it), no Open, no Details; the
        // counts stay
        let key = job_key(&s.id, &s.title);
        let hidden = Sight::hides(self.sight.as_ref(), &key);
        let mut buttons = Vec::new();
        match s.status {
            JobStatus::Running | JobStatus::Queued => buttons.push(button("job-stop", "Stop", Action::Stop, cx)),
            JobStatus::Stopped if s.confirm.is_some() => {
                buttons.push(button("job-yes", "Download anyway", Action::Resume, cx));
            }
            JobStatus::Stopped => buttons.push(button("job-resume", "Resume", Action::Resume, cx)),
            // a full disk or a missing folder keeps the Retry it always had
            JobStatus::Failed if Failure::of(s) == Some(Failure::Library) => {
                buttons.push(button("job-retry", "Retry", Action::Retry, cx));
            }
            // one button for its cause (ADR 0040)
            JobStatus::Failed => {
                if let Some(b) = FailedButton::of(s, hidden) {
                    buttons.push(self.failed_button(b, i, cx));
                }
                if reportable(s, hidden) {
                    let id = s.id.clone();
                    buttons.push(
                        chrome::row_action(("row-report", i), "Report this site…")
                            .tooltip(crate::actions::find("downloads.report_site").map_or("", |d| d.description))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ReportSite(id.clone()))))
                            .into_any_element(),
                    );
                }
            }
            JobStatus::Done if s.counts.failed + s.counts.waiting > 0 => {
                buttons.push(button("job-retry", "Retry", Action::Retry, cx));
            }
            JobStatus::Done => {}
        }
        let looked = self.titles.get(&s.id);
        if has_details(s, hidden) {
            let open = self.details.as_ref().is_some_and(|d| d.id == s.id);
            let (id, title) = (s.id.clone(), title_shown_as(s, looked, hidden));
            buttons.push(
                chrome::button(
                    SharedString::from(format!("download-details-{}", s.id)),
                    crate::qa::Kind::Toggle,
                )
                .label("Details")
                .icon(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .outline()
                .small()
                .selected(open)
                .tooltip("Lists the pictures that didn't arrive, and why")
                .on_click(cx.listener(move |v, _, window, cx| {
                    v.toggle_details(id.clone(), title.clone(), key.clone(), window, cx);
                }))
                .into_any_element(),
            );
        }
        if s.status == JobStatus::Done
            && !hidden
            && let Some(name) = looked.and_then(|t| t.gallery.clone())
        {
            buttons.push(
                chrome::row_action(("job-open", i), "Open")
                    .tooltip("Shows the gallery it downloaded into")
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenJobGallery(name.clone()))))
                    .into_any_element(),
            );
        }
        if matches!(s.status, JobStatus::Done | JobStatus::Stopped) {
            let watched = self.watching.read(cx).watches(&s.url);
            let url = s.url.clone();
            // a bell, not the eye: the eye is the sidebar's cover and blur
            buttons.push(
                chrome::action_button(("job-watch", i), "downloads.watch")
                    .label(if watched { "Watching" } else { "Watch" })
                    .accessibility_label(if watched { "Watching" } else { "Watch" })
                    // quiet, like Show log: the row's state action is the one outlined
                    .small()
                    .disabled(watched)
                    .on_click(cx.listener(move |v, _, _, cx| v.watch(url.clone(), cx)))
                    .into_any_element(),
            );
        }
        // a gallery out of sight: its steps would say nothing but "Hidden gallery"
        if !hidden {
            let (id, title) = (s.id.clone(), title_shown_as(s, looked, false));
            buttons.push(
                chrome::row_quiet(("job-log", i), "Show log")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ShowJobLog {
                            id: id.clone(),
                            title: title.clone(),
                        });
                    }))
                    .into_any_element(),
            );
        }
        let id = s.id.clone();
        buttons.push(
            icon_button(("job-remove", i), IconName::Close, "Remove from list")
                .on_click(cx.listener(move |v, _, _, cx| v.act(id.clone(), Action::Remove, cx)))
                .into_any_element(),
        );
        let theme = cx.theme();
        let title: SharedString = title_shown_as(s, looked, hidden).into();
        let notes: Vec<&str> = if hidden { Vec::new() } else { notes_shown(s) };
        let kind = StatusIcon::of(s);
        let icon = status_icon(kind, cx);
        // a gallery out of sight keeps the cause's plain words: its address would say which site
        let status = if hidden || !sign_in_expired(s, &self.expired) {
            status_shown(s, hidden, self.held)
        } else {
            SIGN_IN_EXPIRED.into()
        };
        let bar = div()
            .debug_selector(move || format!("job-progress-{i}"))
            .absolute()
            .left_4()
            .right_4()
            .bottom(px(3.))
            .h(px(4.))
            .rounded_full()
            .bg(theme.muted)
            .child(
                div()
                    .h_full()
                    .w(relative(progress(s)))
                    .rounded_full()
                    .bg(theme.progress_bar),
            );
        let height = row_height(&look::current(cx).metrics(), cx.theme().font_size);
        // a gallery out of sight: no address to open or copy
        let address = (!hidden).then(|| s.url.clone());
        let row = list_row(("job", i), cx)
            .relative()
            .w_full()
            .h(px(height))
            .when(!top, |d| d.border_t_1().border_color(theme.border))
            .child(
                div()
                    .debug_selector(move || format!("job-icon-{}-{i}", kind.name()))
                    .flex_none()
                    // a fixed slot, so the spinner and each icon leave every title on one edge
                    .w(rems(1.))
                    .flex()
                    .justify_center()
                    // level with the title line, not the middle of the row
                    .self_start()
                    .pt(px(3.))
                    .child(icon),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(chrome::text(title)),
                    )
                    // the status and its notes share one line, so a row is two lines tall
                    .child(
                        div()
                            .debug_selector(move || format!("job-notes-{i}"))
                            .text_size(rems(0.875))
                            // its counts tick as pictures arrive
                            .font_features(chrome::tabular())
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child({
                                let line = SharedString::from(
                                    std::iter::once(status.as_str())
                                        .chain(notes)
                                        .collect::<Vec<_>>()
                                        .join(" · "),
                                );
                                line.clone().test_text(line)
                            }),
                    ),
            )
            .when(shows_progress(s), |d| d.child(bar))
            .child(div().flex().flex_none().items_center().gap_1().children(buttons))
            .test_support();
        crate::addresses::menu(row, address.as_deref(), cx)
    }
}

impl DownloadsView {
    fn folder_row(&self, i: usize, now: SystemTime, cx: &mut Context<Self>) -> AnyElement {
        let Some(f) = self.folders.get(i) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (url, forget, address) = (f.url.clone(), f.url.clone(), f.url.clone());
        let height = folder_row_height(&look::current(cx).metrics(), theme.font_size);
        let row = list_row(("folder", i), cx)
            .w_full()
            .h(px(height))
            .when(i > 0, |d| d.border_t_1().border_color(theme.border))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(format!("{} · {}", f.site, f.folder)))
                    .child(
                        div()
                            .debug_selector(move || format!("folder-line-{i}"))
                            .text_size(rems(0.875))
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(folder_line(f, now)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .child(
                        chrome::row_action(("folder-open", i), "Check for new")
                            .on_click(cx.listener(move |v, _, _, cx| v.open_find(url.clone(), FindHow::default(), cx))),
                    )
                    .child(
                        chrome::action_button(("folder-remove", i), "downloads.forget_folder")
                            .disabled(self.find_screen.read(cx).forgetting())
                            .on_click(cx.listener(move |v, _, _, cx| v.forget_read_before(forget.clone(), cx))),
                    ),
            )
            .test_support();
        crate::addresses::menu(row, Some(&address), cx)
    }

    /// "Read before": the folders read before, under the jobs, as a titled boxed list; nothing while there are none.
    fn read_before(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.folders.is_empty() {
            return None;
        }
        let row = folder_row_height(&look::current(cx).metrics(), cx.theme().font_size);
        #[allow(clippy::cast_precision_loss)] // a handful of rows
        let height = row * self.folders.len().min(FOLDER_ROWS_SHOWN) as f32;
        let list = uniform_list(
            "folders",
            self.folders.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let now = SystemTime::now();
                range.map(|i| this.folder_row(i, now, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.folders_scroll)
        .h(px(height));
        Some(boxed_list(Some("Read before"), [list.into_any_element()], cx).into_any_element())
    }
}

impl DownloadsView {
    /// The jobs in a boxed list, or what to do while there are none.
    /// `room` is the column's visible height: the card is never taller, so a long list scrolls inside it (built
    /// row by row as it scrolls) while the column scrolls around it.
    fn jobs(&self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if self.rows.is_empty() {
            let paste = crate::actions::find("downloads.paste").map_or("", |d| d.label);
            let paste = chrome::action_button("empty-paste", "downloads.paste")
                .label(paste)
                // outline: the box's Download is the screen's one default commit (review 2026-12-11, K7). An
                // action button starts ghost, whose outline is transparent: the default variant draws it
                .with_variant(gpui_kit::component::button::ButtonVariant::Default)
                .outline()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::FocusAddresses), cx));
            div()
                .id("empty-downloads")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(chrome::empty_state(
                    IconName::Download,
                    "Nothing downloading yet",
                    "Downloads show here as they go. Paste gallery addresses in the box, or send a page from your \
                     browser with the Send to Mezzotint bookmark.",
                    vec![paste, chrome::learn_more("downloading")],
                ))
                .test_support()
                .into_any_element()
        } else {
            let row = row_height(&look::current(cx).metrics(), theme.font_size);
            let shown = self.shown_rows();
            #[allow(clippy::cast_precision_loss)] // the height only has to be as tall as the room it shrinks into
            let rows = row * shown.len() as f32;
            // the card is as tall as its rows, up to the column's room (at least one whole row); the column scrolls
            // rather than squeezing it or the sections around it. Titled, as "Read before" under it is.
            let height = rows.min(room.max(row));
            let card = if shown.is_empty() {
                // a pill nothing matches: one quiet line in place of the card
                div()
                    .id("jobs-none")
                    .test_support()
                    .child(chrome::meta("No downloads here.", cx))
                    .into_any_element()
            } else {
                self.jobs_card(shown, height, cx)
            };
            div()
                .id("downloads-jobs")
                .track_focus(&self.only_focus)
                .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" && v.only.is_some() {
                        cx.stop_propagation();
                        v.show_all(cx);
                    }
                }))
                .flex_none()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.recent_header(cx))
                .child(card)
                .children(self.details_panel(cx))
                .into_any_element()
        }
    }

    /// "Recent", its pills (All, Active, Failed, Done) and Clear finished, on one line.
    fn recent_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let pills = JobFilter::ALL.map(|f| {
            Button::new(SharedString::from(format!("jobs-filter-{}", f.label().to_lowercase())))
                .label(f.label())
                .ghost()
                .xsmall()
                .selected(self.filter == f)
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.filter = f;
                    cx.notify();
                }))
                .into_any_element()
        });
        let any_finished = self.rows.iter().any(|r| finished(r.status));
        let clear = chrome::action_button("jobs-clear-finished", "downloads.clear_finished")
            .label("Clear finished")
            .xsmall()
            .disabled(!any_finished)
            .on_click(cx.listener(|v, _, _, cx| v.clear_finished(cx)));
        // Needs attention's Show narrows the list past the pills: its way back sits with them
        let show_all = self.only.is_some().then(|| {
            chrome::button("jobs-show-all", crate::qa::Kind::Button)
                .label("Show all")
                .ghost()
                .xsmall()
                .on_click(cx.listener(|v, _, _, cx| v.show_all(cx)))
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(section_title("Recent"))
            .child(div().flex().items_center().gap_1().children(pills).children(show_all))
            .child(div().ml_auto().child(clear))
            .into_any_element()
    }

    /// The toolbar's Retry all: disabled, saying why, with nothing to try again.
    /// Needs attention: under the toolbar, one line per kind of problem that needs the owner, each with what to do
    /// about it. Counts only (`Problems`); nothing at all while everything is fine.
    fn attention(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lines = self.problems.lines(self.downloads.min_free_mb());
        if lines.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (warning, muted, border) = (theme.warning, theme.muted, theme.border);
        // one warning icon for the strip: a single line carries it, several sit under a heading that does (six
        // triangles in a column outweighed the screen's own task: review 2026-12-18 #4)
        let several = lines.len() > 1;
        let heading = several.then(|| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(Icon::new(IconName::TriangleAlert).text_color(warning))
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child("Needs attention".test_text("Needs attention")),
                )
        });
        let rows = lines.into_iter().map(move |(text, button)| {
            let button = button.map(|(id, label)| {
                let b = chrome::row_action(id, label);
                match id {
                    "attention-retry-all" => {
                        b.on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::RetryAll), cx))
                    }
                    id => {
                        let only = match id {
                            "attention-show-sign-in" => Only::Failure(Failure::SignIn),
                            "attention-show-checks" => Only::Failure(Failure::Check),
                            "attention-show-slow-down" => Only::Failure(Failure::SlowDown),
                            "attention-show-site-changed" => Only::Failure(Failure::SiteChanged),
                            "attention-show-gone" => Only::Failure(Failure::Gone),
                            _ => Only::Asks,
                        };
                        b.on_click(cx.listener(move |v, _, window, cx| v.show_only(only, window, cx)))
                    }
                }
            });
            let text = SharedString::from(text);
            div()
                .flex()
                .items_center()
                .gap_3()
                .map(|d| {
                    if several {
                        // under the heading's text, where its icon's width leaves it
                        d.pl(rems(1.75))
                    } else {
                        d.child(Icon::new(IconName::TriangleAlert).text_color(warning))
                    }
                })
                .child(div().flex_1().min_w_0().child(text.clone().test_text(text)))
                .children(button)
        });
        Some(
            div()
                .id("needs-attention")
                .test_support()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap_1()
                .px_3()
                .py_2()
                .bg(muted)
                .border_b_1()
                .border_color(border)
                .children(heading)
                .children(rows)
                .into_any_element(),
        )
    }

    /// The jobs card: the rows `shown` (indices into `rows`), built as they scroll into view.
    fn jobs_card(&self, shown: Vec<usize>, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let count = shown.len();
        div()
            .debug_selector(|| "jobs-card".into())
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(
                uniform_list(
                    "jobs",
                    count,
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        range
                            .filter_map(|j| shown.get(j).map(|&i| (i, j == 0)))
                            .map(|(i, top)| this.row(i, top, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .w_full()
                .h(px(height)),
            )
            .into_any_element()
    }

    /// Nothing watched yet, but something finished that could be: one line saying what Watch is for.
    fn watch_hint(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        (!self.watching.read(cx).is_shown() && self.rows.iter().any(|r| r.status == JobStatus::Done)).then(|| {
            div()
                .id("watch-hint")
                .test_support()
                .flex()
                .items_center()
                .gap_1()
                .child(chrome::meta(WATCH_HINT, cx))
                .child(chrome::help_link("watch-hint", "watching"))
                .into_any_element()
        })
    }

    /// The paste box: a card with Download inside at the bottom-right, "Find its galleries" beside it when the first
    /// address can be read as a list, and the rarer options behind "Options".
    /// The addresses box's text field.
    fn box_text(&self) -> gpui_kit::Stateful<gpui_kit::Div> {
        // a wheel over a box with more lines than it shows is the box's, never the screen's: the field
        // scrolls its own lines first (its listener is the inner one), then the wheel stops here, short of
        // the column around it, even where the field would let it go (at either end of its lines). A box
        // whose lines all show leaves the wheel to the screen.
        div()
            .id("downloads-box-text")
            .debug_selector(|| "downloads-box-text".into())
            .on_scroll({
                let input = self.input.clone();
                move |_, _, cx| {
                    if input.read(cx).value().lines().count() > BOX_LINES {
                        cx.stop_propagation();
                    }
                }
            })
            .child(Textarea::new(&self.input).appearance(false))
    }

    fn paste_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let label = self.add_label(cx);
        let first = split_addresses(&self.input.read(cx).value()).0.into_iter().next();
        let find = shows_find(first.as_deref(), self.box_lists.as_ref()).then(|| {
            Button::new("box-find")
                .icon(IconName::Search)
                .label(if self.finding {
                    "Reading the page…"
                } else {
                    "Find its galleries"
                })
                .outline()
                .disabled(self.finding)
                .tooltip("Reads the page's gallery links. Nothing downloads until you press Download.")
                .on_click(cx.listener(|v, _, window, cx| v.find_galleries(window, cx)))
        });
        let open = self.options_open;
        let options = crate::chrome::button("box-options", crate::qa::Kind::Menu)
            .label("Options")
            .icon(if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .ghost()
            .small()
            .selected(open)
            .tooltip("Fetch pictures deleted before, or open a list of addresses")
            .on_click(cx.listener(|v, _, _, cx| {
                v.options_open = !v.options_open;
                cx.notify();
            }));
        let options_row = open.then(|| {
            div()
                .id("box-options-row")
                .test_support()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(crate::showme::anchor(
                            "archive",
                            Checkbox::new("box-ignore-archive")
                                .checked(self.ignore_archive)
                                .label("Fetch pictures I deleted before")
                                .tooltip(ARCHIVE_HELP)
                                .small()
                                .on_click(cx.listener(|v, on: &bool, _, cx| {
                                    v.ignore_archive = *on;
                                    cx.notify();
                                })),
                        ))
                        .child(chrome::help_link("archive", "downloading")),
                )
                .child(crate::showme::anchor(
                    "open-address-list",
                    Button::new("box-open-list")
                        .icon(IconName::FileText)
                        .label("Open a list of addresses…")
                        .ghost()
                        .tooltip("Reads a text file's web addresses. Nothing downloads until you press Download.")
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::actions::OpenAddressList), cx);
                        }),
                ))
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(self.box_text())
            .child(
                // too narrow for one line (the Find panel open beside it), the buttons move down a line, whole,
                // rather than squeezing into each other
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(crate::showme::anchor("box-options", options))
                    .child(
                        div().flex().flex_shrink_0().ml_auto().gap_3().children(find).child(
                            crate::chrome::button("download-add", crate::qa::Kind::Button)
                                .icon(IconName::Download)
                                .label(label)
                                .primary()
                                .on_click(cx.listener(|v, _, window, cx| v.submit(window, cx))),
                        ),
                    ),
            )
            .children(options_row)
            .into_any_element()
    }
}

impl Render for DownloadsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let problem = self.problem.clone().map(|p| {
            div()
                .debug_selector(|| "download-problem".into())
                .text_size(rems(0.875))
                .text_color(theme.danger)
                .child(p)
        });
        let notice = self.notice.clone().map(|n| {
            div()
                .debug_selector(|| "download-notice".into())
                .text_size(rems(0.875))
                .text_color(theme.muted_foreground)
                .child(n)
        });
        // while Find reads or holds ticked galleries: how it goes, and Open
        let finding = self.find_screen.read(cx).busy().then(|| {
            let line = self.find_screen.read(cx).line();
            div()
                .flex()
                .gap_2()
                .items_center()
                .text_size(rems(0.875))
                .child(div().debug_selector(|| "find-line".into()).child(chrome::text(line)))
                .child(
                    chrome::button("find-open", crate::qa::Kind::Navigates)
                        .label("Open")
                        .outline()
                        .small()
                        .on_click(
                            cx.listener(|v, _, _, cx| v.find_screen.update(cx, |_, cx| cx.emit(FindEvent::Show))),
                        ),
                )
        });
        let read_before = self.read_before(cx);
        let paused = self.downloads.paused_all().then(|| paused_banner(cx));
        let gutter = if look::current(cx).density == look::Density::Compact {
            px(12.)
        } else {
            px(16.)
        };
        // the column under the toolbar, inside its gutters, less the jobs' title line
        let room = f32::from(window.viewport_size().height)
            - f32::from(look::current(cx).metrics().toolbar)
            - 2. * f32::from(gutter)
            - f32::from(cx.theme().font_size) * (1.125 * 1.5 + 0.5);
        let list = Some(crate::showme::anchor("downloads-recent", self.jobs(room, cx)).into_any_element());
        // Show me's Watching: the section, or while nothing is watched the jobs, where Watch is pressed
        let (list, watching) = if self.watching.read(cx).is_shown() {
            (list, Some(self.watching.clone().into_any_element()))
        } else {
            (None, list)
        };
        let watch_hint = self.watch_hint(cx);
        let paste = crate::showme::anchor("downloads-box", self.paste_box(cx));
        let send = self.send_button(cx);
        // Retry all is the Needs attention strip's, shown only when something failed (review 2026-12-11 R1)
        let (find, history, log, sites) = (find_button(), history_button(), log_button(), sites_button());
        let attention = self.attention(cx);
        let jobs = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(chrome::toolbar(
                "Downloads",
                None,
                [find, history, log, sites, send],
                cx,
            ))
            .children(paused)
            .children(attention)
            .child(
                // one scroll for the whole column: with the arrivals, jobs, Watching and Read before all
                // showing, each keeps its own size and the column scrolls, rather than each squeezing the others
                div()
                    .id("downloads-column")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.column_scroll)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p(gutter)
                    .children(self.send_section(cx))
                    // an empty panel would still take a gap
                    .when(self.arrivals.read(cx).is_shown(), |d| d.child(self.arrivals.clone()))
                    .child(paste)
                    .children(problem)
                    .children(notice)
                    .children(finding)
                    // what is downloading comes straight under the box it was pasted into; the folders read before
                    // follow as their own list
                    .children(list)
                    .children(watching.map(|w| crate::showme::anchor("watching", w)))
                    .children(watch_hint)
                    .children(read_before),
            );
        div().size_full().flex().child(jobs)
    }
}

/// The banner under the toolbar while Pause everything is on, with Resume (the same action as the sidebar's switch).
fn paused_banner(cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("paused-banner")
        .test_support()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .bg(theme.muted)
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::new(IconName::Pause).text_color(theme.muted_foreground))
        .child(
            div()
                .flex_1()
                .child(SharedString::from(PAUSED_BANNER).test_text(PAUSED_BANNER)),
        )
        .child(
            Button::new("paused-resume")
                .label("Resume")
                .small()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::PauseEverything), cx)),
        )
        .into_any_element()
}

/// What an edit of the box inserted, and the box as it was before it, when two or more bytes went in (typing puts in
/// one character at a time). `prev` is the text after the edit before, trusted only when it fits this edit (a change
/// made with `set_value` sends no edit); else the box before is the text with the insertion taken out. An IME
/// commit comes as one edit of the whole text, so it is narrowed to the part that changed: a composed character
/// never carries the addresses already typed with it.
fn paste_parts<'a>(
    prev: &str,
    start: usize,
    old_end: usize,
    new_end: usize,
    after: &'a str,
) -> Option<(&'a str, String)> {
    let fits = prev.len() + new_end == old_end + after.len()
        && prev.get(..start).is_some_and(|p| after.get(..start) == Some(p))
        && prev.get(old_end..).is_some_and(|p| after.get(new_end..) == Some(p));
    let (mut start, mut new_end) = (start, new_end);
    if fits && start == 0 && old_end == prev.len() && new_end == after.len() {
        let mut p = prev.bytes().zip(after.bytes()).take_while(|(a, b)| a == b).count();
        while !after.is_char_boundary(p) {
            p -= 1;
        }
        let room = prev.len().min(after.len()) - p;
        let same = |(a, b): &(u8, u8)| a == b;
        let mut s = prev
            .bytes()
            .rev()
            .zip(after.bytes().rev())
            .take(room)
            .take_while(same)
            .count();
        while !after.is_char_boundary(after.len() - s) {
            s -= 1;
        }
        (start, new_end) = (p, after.len() - s);
    }
    if new_end < start + 2 {
        return None;
    }
    let inserted = after.get(start..new_end)?;
    let before = if fits {
        prev.to_string()
    } else {
        format!("{}{}", after.get(..start)?, after.get(new_end..)?)
    };
    Some((inserted, before))
}

/// The toolbar's **Find galleries**: the Find screen, with its folders read before and what this session found.
fn find_button() -> AnyElement {
    chrome::action_button("downloads-find", "downloads.find_screen")
        .label("Find galleries")
        .outline()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::OpenFind), cx))
        .into_any_element()
}

/// The toolbar's **History** (ADR 0035): every address worked with.
fn history_button() -> AnyElement {
    crate::showme::anchor(
        "downloads-history",
        chrome::action_button("downloads-history", "app.go_history")
            .label("History")
            .outline()
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::GoHistory), cx)),
    )
    .into_any_element()
}

/// The toolbar's **Sites**: the Sites screen, where the definitions and how each site's downloads went live (review
/// 2026-12-11 L1: they were a section under the box).
fn sites_button() -> AnyElement {
    chrome::action_button("downloads-sites", "app.go_sites")
        .label("Sites")
        .outline()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::GoSites), cx))
        .into_any_element()
}

/// The toolbar's **Log**: what each download and Find read did.
fn log_button() -> AnyElement {
    crate::showme::anchor(
        "downloads-log",
        chrome::action_button("downloads-log", "app.go_log")
            .label("Log")
            .outline()
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::GoLog), cx)),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        failed_words, folder_line, notes_shown, paste_parts, progress, put_back, row_height, split_addresses,
        status_line, status_shown, title_shown, without_first,
    };
    use crate::look::Look;
    use gpui_kit::px;
    use mezzotint_core::download::favourites::FolderSummary;
    use mezzotint_core::download::job::{Ask, Counts, FailReason, JobStatus, JobSummary};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn paste_parts_table() {
        let two = "https://a.org/1\nhttps://a.org/2";
        // a paste over a selection: the box as it was, the selected text kept
        let after = format!("keep {two}");
        assert_eq!(
            paste_parts("keep me", 5, 7, 5 + two.len(), &after),
            Some((two, "keep me".to_string()))
        );
        // a box changed without an edit (set_value): the edit's own range, the paste taken out
        assert_eq!(paste_parts("stale", 0, 0, two.len(), two), Some((two, String::new())));
        // typing: one character is never a paste
        assert_eq!(paste_parts("ab", 2, 2, 3, "abc"), None);
        // an IME commit is one edit of the whole text: only what it changed is judged
        let box_ = format!("{two}\n");
        let composed = format!("{two}\né");
        assert_eq!(
            paste_parts(&box_, 0, box_.len(), composed.len(), &composed),
            Some(("é", box_.clone()))
        );
        let one = "https://a.org/1é";
        assert_eq!(
            paste_parts("https://a.org/1", 0, 15, one.len(), one),
            Some(("é", "https://a.org/1".to_string()))
        );
    }

    fn job(status: JobStatus, counts: Counts) -> JobSummary {
        JobSummary {
            id: "j".into(),
            url: "https://example.com/g".into(),
            title: "g".into(),
            status,
            error: None,
            reason: None,
            stated: None,
            counts,
            confirm: None,
            bot_check: None,
            sign_in: false,
            retry_at: None,
            notes: vec![],
            warnings: vec![],
            updated_at: String::new(),
            repair: false,
        }
    }

    /// A sign-in or bot check row drops the engine's bot-check note (the cause and its button say it); other notes
    /// and other rows keep theirs.
    #[test]
    fn bot_check_note_left_out_where_the_row_says_it() {
        use mezzotint_core::download::queue::BOT_CHECK_NOTE;
        let mut s = job(JobStatus::Failed, Counts::default());
        s.notes = vec![BOT_CHECK_NOTE.into(), "Another note".into()];
        // no check: every note shows
        assert_eq!(notes_shown(&s), [BOT_CHECK_NOTE, "Another note"]);
        s.bot_check = Some("https://example.com/check".into());
        assert_eq!(notes_shown(&s), ["Another note"]);
        s.sign_in = true;
        s.warnings = vec!["A warning".into()];
        assert_eq!(notes_shown(&s), ["Another note", "A warning"]);
        // a check got past (done): whatever the job kept shows
        s.status = JobStatus::Done;
        assert_eq!(notes_shown(&s), [BOT_CHECK_NOTE, "Another note", "A warning"]);
    }

    #[test]
    fn splits_addresses_and_keeps_the_rest() {
        let (take, keep) = split_addresses("https://a.com/1 HTTP://b.com/2\nnot a url\n\n  ftp://c  https://d.com\n");
        assert_eq!(take, ["https://a.com/1", "HTTP://b.com/2", "https://d.com"]);
        assert_eq!(keep, ["not a url", "ftp://c"]);
    }

    #[test]
    fn takes_the_first_list_page_out_of_the_box() {
        assert_eq!(without_first("a L b\nL\nc", "L"), "a b\nL\nc");
        assert_eq!(without_first("L\n\nhttps://g", "L"), "https://g");
        assert_eq!(put_back("", "L"), "L");
        assert_eq!(put_back("https://g", "L"), "L\nhttps://g");
    }

    /// A job row is two lines tall (title, then status and notes) plus padding, with no empty band where a notes
    /// line or the bar used to keep room: 10 + 21 + 18.375 + 4 + 10 at the default look and 14 px rem.
    #[test]
    fn job_row_fits_two_lines() {
        assert!((row_height(&Look::default().metrics(), px(14.)) - 64.).abs() < f32::EPSILON);
    }

    #[test]
    fn status_lines_in_plain_words() {
        let c = |saved, duplicate, failed, waiting, total| Counts {
            saved,
            duplicate,
            failed,
            waiting,
            total,
            ..Counts::default()
        };
        assert_eq!(
            status_line(&job(JobStatus::Running, c(12, 0, 0, 0, 40))),
            "Downloading · 12 of 40 saved"
        );
        assert_eq!(
            status_line(&job(JobStatus::Done, c(40, 2, 0, 0, 42))),
            "Done · 40 saved, 2 already there"
        );
        assert_eq!(status_line(&job(JobStatus::Stopped, c(1, 0, 0, 0, 4))), "Stopped");
        // pictures under the smallest picture: counted, and Details lists them
        let small = Counts {
            filtered: 3,
            too_small: 3,
            ..c(7, 0, 0, 0, 10)
        };
        let done = job(JobStatus::Done, small);
        assert_eq!(status_line(&done), "Done · 7 saved, 3 too small");
        assert!(super::has_details(&done, false) && !super::has_details(&done, true));
        assert_eq!(
            status_line(&job(JobStatus::Done, c(10, 0, 1, 0, 11))),
            "Done with problems · 10 saved, 1 failed"
        );
        // the main reason, in words
        let mut why = c(10, 0, 3, 0, 13);
        why.failed_by.insert(FailReason::Missing, 3);
        assert_eq!(
            status_line(&job(JobStatus::Done, why.clone())),
            "Done with problems · 10 saved, 3 not found on the site"
        );
        why.failed = 5;
        why.failed_by.insert(FailReason::TooBig, 2);
        assert_eq!(failed_words(&why), "5 failed, 3 of them not found on the site");
        why.failed = 6;
        why.failed_by.insert(FailReason::TooBig, 3);
        assert_eq!(
            failed_words(&why),
            "6 failed, 3 of them not found on the site",
            "a tie goes to the reason listed first"
        );
        // a failure with no cause of its own (pictures found): the engine's words, plain
        let mut code = job(JobStatus::Failed, c(0, 0, 0, 0, 3));
        code.error = Some("HTTP 404".into());
        assert_eq!(status_line(&code), "Failed: Not found on the site (HTTP 404)");
        assert_eq!(status_shown(&code, true, None), "Failed");
        let mut failed = job(JobStatus::Failed, c(0, 0, 0, 0, 3));
        failed.error = Some("The page didn't load".into());
        assert_eq!(status_line(&failed), "Failed: The page didn't load");
        assert_eq!(
            status_shown(&failed, true, None),
            "Failed",
            "out of sight: no words that may name it"
        );
        assert_eq!(status_shown(&failed, false, None), "Failed: The page didn't load");
        // a Repair of a gallery out of sight says neither Repair nor its title
        let mut repair = job(JobStatus::Running, c(0, 0, 0, 0, 3));
        repair.repair = true;
        assert_eq!(title_shown(&repair, true), crate::out_of_sight::HIDDEN_GALLERY);
        assert_eq!(title_shown(&repair, false), format!("Repair: {}", repair.title));
        let mut waits = job(JobStatus::Done, c(3, 0, 0, 3, 6));
        waits.retry_at = Some("2026-11-30T02:00:00.000Z".into());
        assert_eq!(
            status_line(&waits),
            "Done · 3 saved · Waiting for its full size: 3 · Tries again tonight"
        );
        let mut ask = job(JobStatus::Stopped, c(0, 0, 0, 0, 812));
        ask.confirm = Some(Ask {
            pictures: 812,
            bytes: Some(1_288_490_189),
        });
        assert_eq!(status_line(&ask), "Asks first: 812 pictures, about 1.2 GB");
        let mut tonight = job(JobStatus::Queued, c(0, 0, 0, 0, 0));
        tonight.retry_at = Some("x".into());
        assert_eq!(status_line(&tonight), "Tries again tonight");
        assert!((progress(&job(JobStatus::Running, c(1, 1, 0, 0, 4))) - 0.5).abs() < f32::EPSILON);
        assert!(progress(&job(JobStatus::Queued, Counts::default())).abs() < f32::EPSILON);
    }

    /// A failed download names its cause in plain words (ADR 0040), out of sight too: they never carry an address.
    #[test]
    fn failure_lines_in_plain_words() {
        let c = |total| Counts {
            total,
            ..Counts::default()
        };
        // each cause in its own words, out of sight too (they name no address)
        let cause = |reason: Option<FailReason>, total, check: Option<bool>| {
            let mut j = job(JobStatus::Failed, c(total));
            j.error = Some("https://example.com/g showed a bot check".into());
            j.reason = reason;
            j.bot_check = check.map(|_| "https://example.com/g".into());
            j.sign_in = check == Some(true);
            j
        };
        for (j, words) in [
            (cause(Some(FailReason::Blocked), 3, Some(true)), "Needs a sign-in"),
            (
                cause(Some(FailReason::Blocked), 3, Some(false)),
                "The site showed a bot check",
            ),
            (
                cause(Some(FailReason::SlowDown), 3, None),
                "The site asked us to slow down",
            ),
            (cause(None, 0, None), "Found no pictures: the site may have changed"),
            (
                cause(Some(FailReason::Plugin), 3, None),
                "Found no pictures: the site may have changed",
            ),
            (cause(Some(FailReason::Missing), 3, None), "Gone from the site"),
            (
                cause(Some(FailReason::Robots), 3, None),
                "The site's robots.txt asks programs to stay out",
            ),
        ] {
            assert_eq!(status_line(&j), words);
            assert_eq!(status_shown(&j, true, None), words, "out of sight");
        }
        let mut slow_tonight = cause(Some(FailReason::SlowDown), 3, None);
        slow_tonight.retry_at = Some("x".into());
        assert_eq!(
            status_line(&slow_tonight),
            "The site asked us to slow down · Tries again tonight"
        );
        // pictures asked to slow down, after their count
        let mut slowed = Counts { failed: 2, ..c(5) };
        slowed.failed_by.insert(FailReason::SlowDown, 2);
        assert_eq!(failed_words(&slowed), "2 asked to slow down by the site");
        let mut full = cause(Some(FailReason::DiskFull), 3, None);
        full.error = Some("The disk is full".into());
        assert_eq!(status_line(&full), "Failed: The disk is full");
    }

    #[test]
    fn folder_lines() {
        let f = |read_at: Option<&str>, unfinished| FolderSummary {
            url: "u".into(),
            site: "s".into(),
            what: "favourites folder",
            folder: "userid 1, folderid 2".into(),
            holds: None,
            photos: 5,
            galleries: 1,
            read_at: read_at.map(String::from),
            unfinished,
            changed_at: UNIX_EPOCH,
        };
        // 2026-11-29T12:00:00Z
        let now = UNIX_EPOCH + Duration::from_hours(498_876);
        assert_eq!(
            folder_line(&f(Some("2026-11-29T11:55:00.000Z"), false), now),
            "1 gallery in 5 favourites · read through 5 min ago"
        );
        assert_eq!(
            folder_line(&f(Some("2026-11-29T11:55:00.000Z"), true), now),
            "1 gallery in 5 favourites · Not read to the end"
        );
        assert_eq!(
            folder_line(&f(None, false), SystemTime::now()),
            "1 gallery in 5 favourites"
        );
    }
}
