//! The Find screen's model, pure: every folder this session read or opened, the galleries they point at (one row a
//! gallery, however many folders list it), the ticks, which of them the owner set by hand, and this session's skip
//! and only words. Memory only: it goes with the library (a lock, a close, quit).
//!
//! What starts ticked: a gallery a read started this session finds, the first time it shows, when it is new (not in
//! the library or on the download list) and no word skips it. A folder read before opens with nothing ticked. A tick
//! set by hand is never changed by a filter or a word.

use indexmap::IndexMap;
use mezzotint_core::download::favourites::state::{TitleWords, title_words_skip};
use mezzotint_core::download::favourites::{FavouritesRead, Known};
use mezzotint_core::ports::port_util::site_of;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The most folders one session holds (the engine keeps as many finished reads, `favourites::KEEP`).
pub const MAX_SESSION: usize = 60;

/// Which galleries the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    /// Not in the library or on the download list, and no word skips it.
    #[default]
    New,
    All,
    /// In the library (a hidden gallery too).
    Have,
    Skipped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// The folders' order, then each folder's.
    #[default]
    Folder,
    Title,
    /// Most favourites first.
    Favourites,
}

/// What the list shows: the folders picked (none: all), a text the title must have, which galleries, in what order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub folders: Vec<String>,
    pub text: String,
    pub show: Show,
    pub sort: Sort,
}

impl Filter {
    /// Whether the list leaves any gallery out (the foot then says how many it shows).
    #[must_use]
    pub fn narrows(&self) -> bool {
        !self.folders.is_empty() || !self.text.trim().is_empty() || self.show != Show::All
    }
}

/// How a folder's read is going.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadState {
    /// Asked for, or reading.
    Reading {
        page: u32,
    },
    Finished,
    /// The site showed a check: Carry on once past it.
    Checked,
    /// Stopped by the owner (or let go by the engine): Carry on goes on.
    Stopped,
    Failed(String),
    /// Read before, opened as saved: nothing read this session.
    Saved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRow {
    pub url: String,
    pub name: String,
    pub site: String,
    pub new: usize,
    pub have: usize,
    pub skipped: usize,
    pub state: ReadState,
}

/// A gallery's state on its row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chip {
    New,
    /// In the library.
    Have,
    /// On the download list.
    Downloading,
    /// Why a word skips it ("Has “party”").
    Skipped(String),
    /// In the library, in a gallery out of sight: no title, no address.
    Hidden,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub url: String,
    /// `None` for a hidden gallery (and one without a title: the screen shows its address then).
    pub title: Option<String>,
    pub favourites: u32,
    /// The names of the folders that list it, in the folders' order.
    pub folders: Vec<String>,
    pub chip: Chip,
    pub ticked: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Every tick, shown or not.
    pub ticked: usize,
    pub shown: usize,
    pub folders_with_ticks: usize,
}

struct Folder {
    /// `None` until the engine answers (or when it refused: `problem`).
    read: Option<Arc<FavouritesRead>>,
    problem: Option<String>,
}

pub struct FindSession {
    words: TitleWords,
    /// By address, in the order they came.
    folders: IndexMap<String, Folder>,
    ticked: HashSet<String>,
    by_hand: HashSet<String>,
    /// Galleries a read started this session showed: each is ticked once, the first time.
    offered: HashSet<String>,
    /// The library's galleries out of sight, by address; `None` until looked at, when every one in the library hides.
    hidden: Option<HashSet<String>>,
}

impl FindSession {
    #[must_use]
    pub fn new(words: TitleWords) -> Self {
        FindSession {
            words,
            folders: IndexMap::new(),
            ticked: HashSet::new(),
            by_hand: HashSet::new(),
            offered: HashSet::new(),
            hidden: None,
        }
    }

    #[must_use]
    pub fn words(&self) -> &TitleWords {
        &self.words
    }

    /// How many more folders the session takes.
    #[must_use]
    pub fn room(&self) -> usize {
        MAX_SESSION.saturating_sub(self.folders.len())
    }

    #[must_use]
    pub fn has(&self, url: &str) -> bool {
        self.folders.contains_key(url)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
    }

    /// A folder asked for and not answered yet: its row says it is being read.
    pub fn asked(&mut self, url: &str) {
        let f = self.folders.entry(url.to_string()).or_insert(Folder {
            read: None,
            problem: None,
        });
        f.problem = None;
    }

    /// The engine refused the folder (not a list page, a sealed file that won't open, everything paused).
    pub fn fail(&mut self, url: &str, why: String) {
        let f = self.folders.entry(url.to_string()).or_insert(Folder {
            read: None,
            problem: None,
        });
        f.problem = Some(why);
    }

    /// A view of a folder's read merged in (an older one than shown is dropped). `started_here`: a read this session
    /// started, whose new galleries are ticked the first time they show.
    pub fn take(&mut self, read: Arc<FavouritesRead>, started_here: bool) {
        let f = self.folders.entry(read.url.clone()).or_insert(Folder {
            read: None,
            problem: None,
        });
        // a newer read of the folder (a new id) always wins over the last; within one read, the higher number
        if f.read
            .as_ref()
            .is_some_and(|old| old.id == read.id && read.seq < old.seq)
        {
            return;
        }
        f.problem = None;
        if started_here {
            for g in &read.galleries {
                if self.offered.insert(g.url.clone())
                    && !self.by_hand.contains(&g.url)
                    && g.known.is_none()
                    && title_words_skip(g.title.as_deref(), &self.words).is_none()
                {
                    self.ticked.insert(g.url.clone());
                }
            }
        }
        f.read = Some(read);
    }

    /// The engine let a running read go: it shows as stopped.
    pub fn let_go(&mut self, url: &str) {
        if let Some(Folder { read: Some(r), .. }) = self.folders.get_mut(url)
            && !r.finished
        {
            let mut stopped = (**r).clone();
            stopped.finished = true;
            stopped.cancelled = true;
            *r = Arc::new(stopped);
        }
    }

    /// The folder leaves the session (Forget); its galleries' ticks stay for any other folder listing them.
    pub fn forget(&mut self, url: &str) {
        self.folders.shift_remove(url);
    }

    /// The library's galleries out of sight now.
    pub fn set_hidden(&mut self, hidden: Option<HashSet<String>>) {
        self.hidden = hidden;
    }

    /// The reads still going: their address and the read's id, for the polls.
    #[must_use]
    pub fn running(&self) -> Vec<(String, String)> {
        self.folders
            .iter()
            .filter_map(|(u, f)| {
                let r = f.read.as_ref()?;
                (!r.finished).then(|| (u.clone(), r.id.clone()))
            })
            .collect()
    }

    /// A folder's last view.
    #[must_use]
    pub fn read(&self, url: &str) -> Option<&Arc<FavouritesRead>> {
        self.folders.get(url)?.read.as_ref()
    }

    /// The galleries in the library any folder lists, by address: what the look is asked about.
    #[must_use]
    pub fn in_library(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .galleries()
            .filter(|g| g.known == Some(Known::Library))
            .map(|g| g.url.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn galleries(&self) -> impl Iterator<Item = &mezzotint_core::download::favourites::FoundGallery> {
        self.folders
            .values()
            .filter_map(|f| f.read.as_ref())
            .flat_map(|r| r.galleries.iter())
    }

    /// A tick set by hand: never changed by a filter or a word after this.
    pub fn tick(&mut self, url: &str, on: bool) {
        self.by_hand.insert(url.to_string());
        if on {
            self.ticked.insert(url.to_string());
        } else {
            self.ticked.remove(url);
        }
    }

    /// Tick (or untick) every gallery the filter shows, as by hand.
    pub fn tick_shown(&mut self, f: &Filter, on: bool) {
        for r in self.rows(f) {
            self.tick(&r.url, on);
        }
    }

    /// This session's words changed: every gallery a read started here showed and the owner hasn't ticked or unticked
    /// is ticked again by them (new and not skipped).
    pub fn set_words(&mut self, words: TitleWords) {
        self.words = words;
        let mut redo: Vec<(String, bool)> = Vec::new();
        for g in self.galleries() {
            if self.offered.contains(&g.url) && !self.by_hand.contains(&g.url) {
                let on = g.known.is_none() && title_words_skip(g.title.as_deref(), &self.words).is_none();
                redo.push((g.url.clone(), on));
            }
        }
        for (url, on) in redo {
            if on {
                self.ticked.insert(url);
            } else {
                self.ticked.remove(&url);
            }
        }
    }

    /// Download pressed: the queued galleries are unticked (the engine then tells they are on the download list).
    pub fn queued(&mut self, urls: &[String]) {
        for u in urls {
            self.ticked.remove(u);
        }
    }

    /// The ticked galleries, each once, in the folders' order (shown or not).
    #[must_use]
    pub fn ticked(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.galleries()
            .filter(|g| self.ticked.contains(&g.url) && seen.insert(g.url.as_str()))
            .map(|g| g.url.clone())
            .collect()
    }

    /// The ticked galleries the reads ticked themselves: **Download as found**'s. One ticked by hand waits for Download.
    #[must_use]
    pub fn ticked_as_found(&self) -> Vec<String> {
        let mut urls = self.ticked();
        urls.retain(|u| !self.by_hand.contains(u));
        urls
    }

    fn chip(&self, known: Option<Known>, url: &str, title: Option<&str>) -> Chip {
        match known {
            Some(Known::Library) if self.hidden.as_ref().is_none_or(|h| h.contains(url)) => Chip::Hidden,
            Some(Known::Library) => Chip::Have,
            Some(Known::List) => Chip::Downloading,
            None => title_words_skip(title, &self.words).map_or(Chip::New, Chip::Skipped),
        }
    }

    /// Each folder's row: its name, site, counts and how its read goes.
    #[must_use]
    pub fn folders(&self) -> Vec<FolderRow> {
        self.folders
            .iter()
            .map(|(url, f)| {
                let (mut new, mut have, mut skipped) = (0, 0, 0);
                let mut seen = HashSet::new();
                for g in f.read.iter().flat_map(|r| r.galleries.iter()) {
                    if !seen.insert(g.url.as_str()) {
                        continue;
                    }
                    match self.chip(g.known, &g.url, g.title.as_deref()) {
                        Chip::New => new += 1,
                        Chip::Have | Chip::Hidden => have += 1,
                        Chip::Skipped(_) => skipped += 1,
                        Chip::Downloading => {}
                    }
                }
                FolderRow {
                    url: url.clone(),
                    name: folder_name(url, f.read.as_deref()),
                    site: site_of(url).unwrap_or_default(),
                    new,
                    have,
                    skipped,
                    state: state_of(f),
                }
            })
            .collect()
    }

    /// The galleries the filter shows, one row each, sorted.
    #[must_use]
    pub fn rows(&self, f: &Filter) -> Vec<Row> {
        let mut rows: IndexMap<&str, Row> = IndexMap::new();
        let names: HashMap<&str, String> = self
            .folders
            .iter()
            .map(|(u, x)| (u.as_str(), folder_name(u, x.read.as_deref())))
            .collect();
        for (url, folder) in &self.folders {
            for g in folder.read.iter().flat_map(|r| r.galleries.iter()) {
                if let Some(row) = rows.get_mut(g.url.as_str()) {
                    // the same photos may be in both folders: the larger count, never their sum
                    row.favourites = row.favourites.max(g.favourites);
                    if !row.folders.contains(&names[url.as_str()]) {
                        row.folders.push(names[url.as_str()].clone());
                    }
                    continue;
                }
                let chip = self.chip(g.known, &g.url, g.title.as_deref());
                let title = if chip == Chip::Hidden { None } else { g.title.clone() };
                rows.insert(
                    &g.url,
                    Row {
                        url: g.url.clone(),
                        title,
                        favourites: g.favourites,
                        folders: vec![names[url.as_str()].clone()],
                        chip,
                        ticked: self.ticked.contains(&g.url),
                    },
                );
            }
        }
        // a gallery is shown when a picked folder lists it
        let picked: HashSet<&str> = if f.folders.is_empty() {
            rows.keys().copied().collect()
        } else {
            self.folders
                .iter()
                .filter(|(u, _)| f.folders.iter().any(|p| p == *u))
                .filter_map(|(_, x)| x.read.as_ref())
                .flat_map(|r| r.galleries.iter().map(|g| g.url.as_str()))
                .collect()
        };
        let text = f.text.trim().to_lowercase();
        let mut out: Vec<Row> = rows
            .into_iter()
            .filter(|(u, _)| picked.contains(u))
            .map(|(_, r)| r)
            .filter(|r| match f.show {
                Show::New => r.chip == Chip::New,
                Show::All => true,
                Show::Have => matches!(r.chip, Chip::Have | Chip::Hidden),
                Show::Skipped => matches!(r.chip, Chip::Skipped(_)),
            })
            // a hidden row never matches a text: matching would tell its title
            .filter(|r| text.is_empty() || (r.chip != Chip::Hidden && label(r).to_lowercase().contains(&text)))
            .collect();
        match f.sort {
            Sort::Folder => {}
            Sort::Title => out.sort_by_cached_key(|r| {
                if r.chip == Chip::Hidden {
                    String::new()
                } else {
                    label(r).to_lowercase()
                }
            }),
            Sort::Favourites => out.sort_by_key(|r| std::cmp::Reverse(r.favourites)),
        }
        out
    }

    #[must_use]
    pub fn counts(&self, f: &Filter) -> Counts {
        let ticked = self.ticked();
        let folders_with_ticks = self
            .folders
            .values()
            .filter(|x| {
                x.read
                    .iter()
                    .flat_map(|r| r.galleries.iter())
                    .any(|g| self.ticked.contains(&g.url))
            })
            .count();
        Counts {
            ticked: ticked.len(),
            shown: self.rows(f).len(),
            folders_with_ticks,
        }
    }
}

/// What a row reads: its title, else a name made from its address as the library shows an untitled gallery
/// ("summer holiday (example.org)"), else the address (a hidden row shows neither: the screen says "Hidden gallery").
#[must_use]
pub fn label(r: &Row) -> std::borrow::Cow<'_, str> {
    match r.title.as_deref().filter(|t| !t.is_empty()) {
        Some(t) => t.into(),
        None => mezzotint_core::gallery::title_from_url(&r.url).map_or(r.url.as_str().into(), Into::into),
    }
}

/// A folder's name: the engine's label of it ("organizer 12"), else its site and path.
fn folder_name(url: &str, read: Option<&FavouritesRead>) -> String {
    if let Some(r) = read
        && !r.folder.is_empty()
    {
        return r.folder.clone();
    }
    url.split_once("://").map_or(url, |(_, rest)| rest).to_string()
}

fn state_of(f: &Folder) -> ReadState {
    if let Some(p) = &f.problem {
        return ReadState::Failed(p.clone());
    }
    let Some(r) = &f.read else {
        return ReadState::Reading { page: 0 };
    };
    if !r.finished {
        ReadState::Reading { page: r.pages }
    } else if r.check.is_some() {
        ReadState::Checked
    } else if let Some(e) = &r.error {
        ReadState::Failed(e.clone())
    } else if r.cancelled {
        ReadState::Stopped
    } else if r.id.is_empty() {
        // opened through `folder_view`: no read of this session
        ReadState::Saved
    } else {
        ReadState::Finished
    }
}

#[cfg(test)]
mod tests {
    use super::{Chip, Filter, FindSession, ReadState, Show, Sort};
    use mezzotint_core::download::favourites::state::TitleWords;
    use mezzotint_core::download::favourites::{Check, FavouritesRead, FoundGallery, Known};
    use std::collections::HashSet;
    use std::sync::Arc;

    const A: &str = "https://a.example/organizer/1/a";
    const B: &str = "https://a.example/organizer/2/b";

    fn g(n: u32, title: &str, known: Option<Known>) -> FoundGallery {
        FoundGallery {
            url: format!("https://a.example/gallery/{n}"),
            title: (!title.is_empty()).then(|| title.to_string()),
            favourites: n,
            known,
            skipped: None,
        }
    }

    fn read(url: &str, id: &str, galleries: Vec<FoundGallery>) -> Arc<FavouritesRead> {
        Arc::new(FavouritesRead {
            id: id.into(),
            seq: 1,
            url: url.into(),
            what: "organizer",
            folder: format!("organizer {}", if url == A { 1 } else { 2 }),
            galleries,
            finished: true,
            ..FavouritesRead::default()
        })
    }

    fn words(skip: &[&str]) -> TitleWords {
        TitleWords {
            skip: skip.iter().map(|s| (*s).to_string()).collect(),
            only: vec![],
        }
    }

    fn url(n: u32) -> String {
        format!("https://a.example/gallery/{n}")
    }

    fn all() -> Filter {
        Filter {
            show: Show::All,
            ..Filter::default()
        }
    }

    #[test]
    fn ticks_only_reads_started_here() {
        let mut s = FindSession::new(words(&["party"]));
        s.take(
            read(
                A,
                "r1",
                vec![
                    g(1, "One", None),
                    g(2, "Party", None),
                    g(3, "Had", Some(Known::Library)),
                ],
            ),
            true,
        );
        s.take(read(B, "", vec![g(4, "Four", None)]), false);
        assert_eq!(
            s.ticked(),
            [url(1)],
            "new and not skipped, from a read started here only"
        );
        assert_eq!(s.folders()[1].state, ReadState::Saved);
        // a later view of the same read doesn't tick again what the owner unticked
        s.tick(&url(1), false);
        let mut again = (*read(A, "r1", vec![g(1, "One", None), g(5, "Five", None)])).clone();
        again.seq = 2;
        s.take(Arc::new(again), true);
        assert_eq!(s.ticked(), [url(5)]);
    }

    #[test]
    fn as_found_leaves_hand_ticks() {
        let mut s = FindSession::new(words(&["party"]));
        s.take(
            read(
                A,
                "r1",
                vec![g(1, "One", None), g(2, "Party", None), g(3, "Three", None)],
            ),
            true,
        );
        s.take(read(B, "", vec![g(4, "Four", None)]), false);
        s.tick(&url(2), true);
        s.tick(&url(3), false);
        s.tick(&url(4), true);
        assert_eq!(s.ticked_as_found(), [url(1)]);
    }

    #[test]
    fn by_hand_survives_words() {
        let mut s = FindSession::new(words(&[]));
        s.take(
            read(A, "r1", vec![g(1, "Beach party", None), g(2, "Forest", None)]),
            true,
        );
        s.tick(&url(1), false);
        s.tick(&url(2), true);
        s.set_words(words(&["forest"]));
        assert_eq!(s.ticked(), [url(2)], "the owner's ticks stand");
        s.set_words(words(&[]));
        assert_eq!(s.ticked(), [url(2)]);
    }

    #[test]
    fn words_reskip_untouched() {
        let mut s = FindSession::new(words(&[]));
        s.take(
            read(A, "r1", vec![g(1, "Beach party", None), g(2, "Forest", None)]),
            true,
        );
        s.take(read(B, "", vec![g(3, "Lake", None)]), false);
        s.set_words(words(&["party"]));
        assert_eq!(s.ticked(), [url(2)]);
        let rows = s.rows(&all());
        assert_eq!(rows[0].chip, Chip::Skipped("Has “party”".into()));
        s.set_words(words(&[]));
        assert_eq!(s.ticked(), [url(1), url(2)], "a saved folder's gallery stays unticked");
    }

    #[test]
    fn one_row_for_two_folders() {
        let mut s = FindSession::new(words(&[]));
        s.take(read(A, "r1", vec![g(1, "One", None), g(2, "Two", None)]), true);
        s.take(read(B, "r2", vec![g(2, "Two", None), g(3, "Three", None)]), true);
        let rows = s.rows(&all());
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].folders, ["organizer 1", "organizer 2"]);
        s.tick(&url(2), false);
        s.tick(&url(2), true);
        assert_eq!(s.ticked(), [url(1), url(2), url(3)], "queued once");
        // shown under each folder picked alone
        let only_b = Filter {
            folders: vec![B.into()],
            ..all()
        };
        assert_eq!(s.rows(&only_b).len(), 2);
    }

    #[test]
    fn download_counts_hidden_ticks() {
        let mut s = FindSession::new(words(&[]));
        s.take(
            read(A, "r1", vec![g(1, "One", None), g(2, "Two", None), g(3, "Three", None)]),
            true,
        );
        let f = Filter {
            text: "two".into(),
            ..all()
        };
        let c = s.counts(&f);
        assert_eq!((c.ticked, c.shown, c.folders_with_ticks), (3, 1, 1));
        assert_eq!(s.ticked().len(), 3, "what the filter hides still downloads");
        s.queued(&s.ticked());
        assert_eq!(s.counts(&f).ticked, 0);
    }

    #[test]
    fn failed_read_keeps_its_galleries() {
        let mut s = FindSession::new(words(&[]));
        let mut r = (*read(A, "r1", vec![g(1, "One", None)])).clone();
        r.error = Some("The page didn't load".into());
        s.take(Arc::new(r.clone()), true);
        assert_eq!(s.folders()[0].state, ReadState::Failed("The page didn't load".into()));
        assert_eq!(s.rows(&all()).len(), 1);
        s.tick(&url(1), false);
        assert_eq!(s.ticked().len(), 0);
        r.check = Some(Check {
            site: "a.example".into(),
            url: A.into(),
        });
        r.seq = 2;
        s.take(Arc::new(r), true);
        assert_eq!(s.folders()[0].state, ReadState::Checked);
        s.fail(B, "Everything paused".into());
        assert_eq!(s.folders()[1].state, ReadState::Failed("Everything paused".into()));
        // a running read the engine let go shows as stopped
        let mut running = (*read(B, "r3", vec![g(4, "Four", None)])).clone();
        running.finished = false;
        running.pages = 3;
        s.take(Arc::new(running), true);
        assert_eq!(s.folders()[1].state, ReadState::Reading { page: 3 });
        assert_eq!(s.running(), [(B.to_string(), "r3".to_string())]);
        s.let_go(B);
        assert_eq!(s.folders()[1].state, ReadState::Stopped);
    }

    #[test]
    fn hidden_rows_have_no_title() {
        let mut s = FindSession::new(words(&[]));
        s.take(
            read(
                A,
                "r1",
                vec![g(1, "Secret", Some(Known::Library)), g(2, "Open", Some(Known::Library))],
            ),
            true,
        );
        let rows = s.rows(&all());
        assert!(
            rows.iter().all(|r| r.chip == Chip::Hidden && r.title.is_none()),
            "hidden until looked at"
        );
        s.set_hidden(Some(HashSet::from([url(1)])));
        let rows = s.rows(&all());
        assert_eq!((rows[0].chip.clone(), rows[0].title.clone()), (Chip::Hidden, None));
        assert_eq!(rows[1].chip, Chip::Have);
        let text = Filter {
            text: "secret".into(),
            ..all()
        };
        assert_eq!(s.rows(&text).len(), 0, "a text never finds a hidden title");
        assert_eq!(s.folders()[0].have, 2, "counts under have");
        assert_eq!(s.in_library(), [url(1), url(2)]);
    }

    #[test]
    fn filters_and_sorts() {
        let mut s = FindSession::new(words(&["skip"]));
        s.take(
            read(
                A,
                "r1",
                vec![
                    g(2, "beta", None),
                    g(1, "Alpha", None),
                    g(3, "Skip me", None),
                    g(4, "Delta", Some(Known::Library)),
                    g(5, "Echo", Some(Known::List)),
                ],
            ),
            true,
        );
        s.set_hidden(Some(HashSet::new()));
        let titles = |f: &Filter| -> Vec<String> { s.rows(f).iter().map(|r| r.title.clone().unwrap()).collect() };
        assert_eq!(
            titles(&Filter::default()),
            ["beta", "Alpha"],
            "New by default, folder order"
        );
        let mut f = all();
        f.sort = Sort::Title;
        assert_eq!(titles(&f), ["Alpha", "beta", "Delta", "Echo", "Skip me"]);
        f.sort = Sort::Favourites;
        assert_eq!(titles(&f)[0], "Echo");
        f.show = Show::Have;
        assert_eq!(titles(&f), ["Delta"]);
        f.show = Show::Skipped;
        assert_eq!(titles(&f), ["Skip me"]);
        f.show = Show::All;
        f.text = "  ALP ".into();
        assert_eq!(titles(&f), ["Alpha"], "case-folded substring");
        assert_eq!(s.rows(&all())[4].chip, Chip::Downloading);
    }

    #[test]
    fn counts() {
        let mut s = FindSession::new(words(&[]));
        s.take(
            read(A, "r1", vec![g(1, "One", None), g(2, "Two", Some(Known::Library))]),
            true,
        );
        s.take(read(B, "r2", vec![g(3, "Three", None)]), true);
        s.set_hidden(Some(HashSet::new()));
        let c = s.counts(&Filter::default());
        assert_eq!((c.ticked, c.shown, c.folders_with_ticks), (2, 2, 2));
        let rows = s.folders();
        assert_eq!((rows[0].new, rows[0].have, rows[0].skipped), (1, 1, 0));
        assert_eq!(rows[0].name, "organizer 1");
        assert_eq!(rows[0].site, "a.example");
        assert_eq!(s.room(), super::MAX_SESSION - 2);
        s.forget(B);
        assert_eq!(
            s.counts(&Filter::default()).ticked,
            1,
            "a forgotten folder's galleries leave the count"
        );
    }
}
