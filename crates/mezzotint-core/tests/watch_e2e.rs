//! Subscriptions through the whole engine against the local fake site: a watched gallery's new pictures (added at
//! the end or the top) land in the gallery it already fills, a watched organizer queues only its new galleries, and
//! checks stay polite: ordinary jobs on the same lanes, backing off and pausing themselves on failures, held by a bot
//! check, started one per tick, and never while the engine is down.
#![allow(clippy::unwrap_used)]

use jiff::ZonedDateTime;
use mezzotint_core::download::favourites::FindHow;
use mezzotint_core::download::job::JobStatus;
use mezzotint_core::download::queue::{Action, AddOptions, Downloads, Env, WatchAction};
use mezzotint_core::download::watch::{self, SELF_PAUSE_AFTER, Subscription};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
/// Galleries 10 ("First"), 11 ("Second", skipped by `skipWords`) and 12 ("Third", on its second page).
const ORGANIZER: &str = "/organizer/10/name";

fn no_env(_: &str) -> Option<String> {
    None
}

/// The fake site is on the loopback, which the guard lets through only with this.
fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

fn key(keyed: bool) -> Option<Key> {
    keyed.then(|| Key::parse(K1).unwrap())
}

struct W {
    // dropped first: the engine stops before the site and the folder go
    dl: Option<Arc<Downloads>>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

fn setup(keyed: bool) -> W {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let k = key(keyed);
    if let Some(k) = &k {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    let settings = json!({ "pageDelayMs": 20, "imageDelayMs": 5, "galleriesPerSite": 1, "skipWords": ["Second"] });
    write_stored(
        &data.join("test-downloads.json"),
        settings.to_string().as_bytes(),
        k.as_ref(),
    )
    .unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, key(keyed)).unwrap());
    let dl = Downloads::start(lib.clone(), &env()).unwrap();
    W {
        dl: Some(dl),
        lib,
        site,
        data,
        _rt: rt,
        _d: d,
    }
}

fn ext(i: u32) -> &'static str {
    ["jpeg", "png", "webp"][(i % 3) as usize]
}

impl W {
    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    fn url(&self, path: &str) -> String {
        self.site.url(path)
    }

    fn idle(&self) {
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
    }

    /// Downloads an address to the end; its job id.
    fn download(&self, path: &str) -> String {
        let id = self.dl().add(&[self.url(path)]).remove(0).unwrap().id;
        self.idle();
        id
    }

    /// One minute tick, as the engine's ticker runs it.
    fn tick(&self) {
        let now = ZonedDateTime::now();
        self.dl().auto_retry_due(&now);
        self.dl().watch_due(&now);
    }

    fn sub(&self, id: &str) -> Subscription {
        self.dl().watches().into_iter().find(|s| s.id == id).unwrap()
    }

    /// Check now, one tick, and wait for the check to be over (its `last_checked` moved and nothing runs).
    fn check(&self, id: &str) {
        let before = self.sub(id).last_checked;
        assert!(self.dl().watch_act(id, WatchAction::CheckNow));
        std::thread::sleep(Duration::from_millis(2)); // `next_at` is to the millisecond
        self.tick();
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.sub(id).last_checked == before && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.idle();
    }

    fn pictures(&self, gallery: &str) -> usize {
        let re = regex::Regex::new(r"^[a-f0-9]{12}\.[a-z0-9]{3,4}$").unwrap();
        std::fs::read_dir(self.data.join("images").join(gallery))
            .unwrap()
            .flatten()
            .filter(|e| re.is_match(&e.file_name().to_string_lossy()))
            .count()
    }

    fn gallery(&self, job: &str) -> String {
        self.dl().job(job).unwrap().name.unwrap()
    }

    fn picture_hits(&self, seed: &str, i: u32) -> usize {
        self.site.hits_to(&format!("/p/{seed}-{i}-800-0.{}", ext(i))).len()
    }

    fn job_urls(&self) -> Vec<String> {
        self.dl().snapshot().into_iter().map(|j| j.url).collect()
    }
}

fn hours(from: &str, to: &str) -> f64 {
    let (a, b) = (
        from.parse::<jiff::Timestamp>().unwrap(),
        to.parse::<jiff::Timestamp>().unwrap(),
    );
    #[allow(clippy::cast_precision_loss)]
    let s = (b.as_second() - a.as_second()) as f64;
    s / 3600.0
}

/// Downloads `/grow/<seed>-<n>`, watches it, grows it as `grow` says, checks once: the gallery and the job.
fn grow_and_check(w: &W, seed: &str, n: u32, grow: impl FnOnce(&mut mezzotint_fake_site::Grow)) -> (String, String) {
    let path = format!("/grow/{seed}-{n}");
    let job = w.download(&path);
    let gallery = w.gallery(&job);
    assert_eq!(w.pictures(&gallery), n as usize);
    let id = w.dl().watch(&w.url(&path), 24, false).unwrap();
    w.site.set(|k| grow(&mut k.grow));
    w.check(&id);
    (gallery, id)
}

fn new_pictures_join(keyed: bool) {
    let w = setup(keyed);
    let (gallery, id) = grow_and_check(&w, "a", 5, |g| g.append = 2);
    assert_eq!(
        w.pictures(&gallery),
        7,
        "keyed={keyed}: exactly the 2 new ones, in the same gallery"
    );
    let s = w.sub(&id);
    assert_eq!(s.last_new, Some(2));
    assert_eq!(s.fails, 0);
    let h = hours(s.last_checked.as_deref().unwrap(), s.next_at.as_deref().unwrap());
    assert!((21.5..=26.5).contains(&h), "next check in about a day: {h}");
    for i in 0..5 {
        assert_eq!(w.picture_hits("a", i), 1, "old picture {i} asked for again");
    }
    for i in 5..7 {
        assert_eq!(w.picture_hits("a", i), 1);
    }
    // the job is an ordinary download again
    let job = w.dl().job(&w.dl().snapshot()[0].id).unwrap();
    assert_eq!((job.watch, job.fresh, job.status), (None, false, JobStatus::Done));
    assert_eq!(w.dl().snapshot().len(), 1, "one job per address: no new row");
}

#[test]
fn new_pictures_join_existing_gallery() {
    new_pictures_join(false);
}

#[test]
fn new_pictures_join_existing_gallery_keyed() {
    new_pictures_join(true);
}

#[test]
fn prepended_pictures_found() {
    let w = setup(false);
    let (gallery, id) = grow_and_check(&w, "b", 5, |g| g.prepend = 2);
    assert_eq!(w.pictures(&gallery), 7);
    assert_eq!(w.sub(&id).last_new, Some(2));
    for i in 0..5 {
        assert_eq!(w.picture_hits("b", i), 1, "old picture {i} asked for again");
    }
    assert_eq!(w.picture_hits("b", 1000) + w.picture_hits("b", 1001), 2);
}

#[test]
fn fresh_walk_stops_after_known_pages() {
    // twelve pictures, three to a page: two added at the top, then pages 2 and 3 are all known and the walk stops
    let w = setup(false);
    let (gallery, _) = grow_and_check(&w, "c", 12, |g| g.prepend = 2);
    assert_eq!(w.pictures(&gallery), 14);
    assert_eq!(
        w.site.hits_to("/grow/c-12?page=3").len(),
        1,
        "read by the first download only"
    );
    assert!(
        w.site.hits_to("/grow/c-12?page=4").is_empty(),
        "the page the two new ones pushed out isn't read"
    );
    // the pictures past where the walk stopped move down with the rest: every offset unique, in the site's order
    let site_order: Vec<u32> = [1001, 1000].into_iter().chain(0..12).collect();
    let meta: Value =
        serde_json::from_slice(&std::fs::read(w.data.join("images").join(&gallery).join("gallery.json")).unwrap())
            .unwrap();
    let mut by_offset: Vec<(u64, u32)> = meta["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let src = f["src"].as_str().unwrap();
            let id = src
                .rsplit('/')
                .next()
                .unwrap()
                .split('-')
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            (f["offset"].as_u64().unwrap(), id)
        })
        .collect();
    by_offset.sort_unstable();
    assert_eq!(
        by_offset.iter().map(|x| x.1).collect::<Vec<_>>(),
        site_order,
        "{by_offset:?}"
    );
    assert_eq!(
        by_offset.iter().map(|x| x.0).collect::<Vec<_>>(),
        (0..14).collect::<Vec<u64>>()
    );
    let job = w.dl().job(&w.dl().snapshot()[0].id).unwrap();
    assert_eq!(
        job.items.iter().map(|i| u64::from(i.item.offset)).collect::<Vec<_>>(),
        (0..14).collect::<Vec<u64>>(),
        "the job keeps every picture too"
    );
    // a gallery that adds at the end is read to its end
    w.site.set(|k| k.grow.prepend = 0);
    let (gallery, id) = grow_and_check(&w, "d", 12, |g| g.append = 2);
    assert_eq!(w.pictures(&gallery), 14);
    assert_eq!(w.sub(&id).last_new, Some(2));
}

#[test]
fn check_is_ordinary_job_on_lanes() {
    let w = setup(false);
    let a = w.dl().watch(&w.url("/g/la-6-800-150"), 6, false).unwrap();
    let b = w.dl().watch(&w.url("/g/lb-6-800-150"), 6, false).unwrap();
    w.tick();
    w.tick();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut both_started = false;
    loop {
        let snap = w.dl().snapshot();
        let running = snap.iter().filter(|j| j.status == JobStatus::Running).count();
        assert!(running <= 1, "two checks on one site at once: {snap:?}");
        both_started |= snap.len() == 2;
        if snap.len() == 2 && snap.iter().all(|j| j.status == JobStatus::Done) {
            break;
        }
        assert!(Instant::now() < deadline, "{snap:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(both_started);
    assert!(
        w.site.max_in_flight() <= 4,
        "past the site's pictures at once: {}",
        w.site.max_in_flight()
    );
    w.idle();
    assert_eq!(w.sub(&a).last_new, Some(6));
    assert_eq!(w.sub(&b).last_new, Some(6));
}

#[test]
fn subscription_never_refetches_set_aside() {
    let w = setup(false);
    let path = "/grow/s-5";
    let job = w.download(path);
    let gallery = w.gallery(&job);
    let file = w.dl().job(&job).unwrap().items[1].file.clone().unwrap();
    mezzotint_core::download::store::set_aside(&w.lib, &gallery, &file).unwrap();
    w.lib.sync().unwrap();
    let id = w.dl().watch(&w.url(path), 24, false).unwrap();
    w.site.set(|k| k.grow.append = 1);
    w.check(&id);
    assert_eq!(w.picture_hits("s", 1), 1, "the set-aside picture was asked for again");
    assert_eq!(w.picture_hits("s", 5), 1);
    // the job record removed: the archive (and the gallery's own record) still keeps it back
    assert!(w.dl().act(&job, Action::Remove));
    w.site.set(|k| k.grow.append = 2);
    w.check(&id);
    assert_eq!(w.picture_hits("s", 1), 1, "asked for again after the job record went");
    assert_eq!(w.picture_hits("s", 6), 1);
    assert_eq!(w.picture_hits("s", 5), 1);
}

#[test]
fn backoff_then_self_pause() {
    let w = setup(false);
    w.site.set(|k| k.grow.fail = true);
    let id = w.dl().watch(&w.url("/grow/f-3"), 6, false).unwrap();
    for fails in 1..=SELF_PAUSE_AFTER {
        w.check(&id);
        let s = w.sub(&id);
        assert_eq!(s.fails, fails);
        let h = hours(s.last_checked.as_deref().unwrap(), s.next_at.as_deref().unwrap());
        let want = f64::from((6u32 << fails.min(5)).min(168));
        assert!(
            (want * 0.89..=want * 1.11).contains(&h),
            "after {fails}: {h} h, not about {want}"
        );
        assert_eq!(s.paused, fails >= SELF_PAUSE_AFTER);
    }
    let s = w.sub(&id);
    assert!(s.paused_why.as_deref().is_some_and(|why| !why.is_empty()), "{s:?}");
    // paused: Check now and a tick start nothing
    let hits = w.site.hits().len();
    assert!(w.dl().watch_act(&id, WatchAction::CheckNow));
    w.tick();
    w.idle();
    assert_eq!(w.site.hits().len(), hits);
    assert!(w.dl().watch_act(&id, WatchAction::Resume));
    let s = w.sub(&id);
    assert_eq!((s.paused, s.fails, s.paused_why), (false, 0, None));
}

#[test]
fn bot_check_holds_site() {
    let w = setup(false);
    let held = w.dl().watch(&w.url("/b/bot-3-800-0"), 6, false).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    let other = w.dl().watch(&w.url("/g/oth-3-800-0"), 6, false).unwrap();
    w.tick();
    w.idle();
    let s = w.sub(&held);
    assert!(!s.paused, "a bot check pauses nothing");
    assert_eq!(s.fails, 0);
    let job = w.dl().snapshot().remove(0);
    assert!(job.bot_check.is_some(), "{job:?}");
    for _ in 0..3 {
        w.tick();
        w.idle();
    }
    assert!(
        !w.job_urls().contains(&w.url("/g/oth-3-800-0")),
        "a subscription on a held site was started"
    );
    assert!(w.sub(&other).last_checked.is_none());
    assert_eq!(w.dl().snapshot().len(), 1);
}

/// The first check records the folder as a baseline: what it lists when watching starts is never queued, even the
/// galleries the owner left unticked in Find. Galleries added after it are, unless a skip word holds them back.
#[test]
fn listing_queues_only_new_galleries() {
    let w = setup(false);
    let id = w.dl().watch(&w.url(ORGANIZER), 24, false).unwrap();
    w.check(&id);
    assert!(w.job_urls().is_empty(), "the baseline queued {:?}", w.job_urls());
    assert_eq!(w.sub(&id).last_new, Some(0));
    let settings = json!({ "pageDelayMs": 20, "imageDelayMs": 5, "galleriesPerSite": 1, "skipWords": ["More 1"] });
    write_stored(
        &w.data.join("test-downloads.json"),
        settings.to_string().as_bytes(),
        None,
    )
    .unwrap();
    w.site.set(|k| k.grow.organizer = 2);
    w.check(&id);
    assert_eq!(
        w.job_urls(),
        vec![w.url("/gallery/13")],
        "the new gallery with a skip word isn't queued"
    );
    assert_eq!(w.sub(&id).last_new, Some(1));
    // its job removed: still seen, so not queued again
    let job = w.dl().snapshot().remove(0).id;
    assert!(w.dl().act(&job, Action::Remove));
    w.check(&id);
    assert!(w.job_urls().is_empty(), "{:?}", w.job_urls());
    assert_eq!(w.sub(&id).fails, 0);
}

#[test]
fn due_after_start_staggered() {
    let mut w = setup(false);
    for g in ["/g/st1-2-800-0", "/g/st2-2-800-0", "/g/st3-2-800-0"] {
        w.dl().watch(&w.url(g), 6, false).unwrap();
    }
    w.dl.take().unwrap().shutdown();
    w.dl = Some(Downloads::start(w.lib.clone(), &env()).unwrap());
    assert_eq!(w.dl().watches().len(), 3, "kept across the restart");
    for n in 1..=3 {
        w.tick();
        assert_eq!(w.dl().snapshot().len(), n, "one check started per tick");
    }
    w.idle();
}

fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files(&p));
        } else if !p.file_name().unwrap().to_string_lossy().starts_with("index.db") {
            out.push((p.clone(), std::fs::read(&p).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn locked_engine_checks_nothing() {
    let w = setup(false);
    let id = w.dl().watch(&w.url("/g/lk-2-800-0"), 6, false).unwrap();
    w.dl().shutdown();
    let before = files(&w.data);
    w.tick();
    std::thread::sleep(Duration::from_millis(100));
    assert!(w.site.hits().is_empty(), "a check after shutdown");
    assert!(!w.dl().watch_act(&id, WatchAction::CheckNow));
    assert!(w.dl().watch(&w.url("/g/lk2-2-800-0"), 6, false).is_err());
    assert_eq!(files(&w.data), before, "nothing written");
}

#[test]
fn remove_keeps_gallery() {
    let w = setup(false);
    let job = w.download("/grow/r-3");
    let gallery = w.gallery(&job);
    let id = w.dl().watch(&w.url("/grow/r-3"), 24, false).unwrap();
    assert_eq!(watch::load(&w.lib).unwrap().0.len(), 1);
    assert!(w.dl().watch_act(&id, WatchAction::Remove));
    assert_eq!(w.dl().watches().len(), 0);
    assert!(!w.dl().watch_act(&id, WatchAction::Remove));
    assert_eq!(watch::load(&w.lib).unwrap().0.len(), 0);
    assert!(w.dl().job(&job).is_some(), "the job stays");
    assert_eq!(w.pictures(&gallery), 3, "the gallery stays");
}

#[test]
fn restore_puts_back_as_it_was() {
    let w = setup(false);
    let id = w.dl().watch(&w.url("/grow/rs-3"), 72, true).unwrap();
    w.check(&id);
    let was = w.sub(&id);
    assert!(was.last_checked.is_some());
    assert!(w.dl().watch_act(&id, WatchAction::Remove));
    assert_eq!(w.dl().watch_restore(was.clone()).unwrap(), id);
    let back = w.sub(&id);
    assert_eq!(
        (
            &back.last_checked,
            back.fails,
            &back.next_at,
            back.every_hours,
            back.night_only,
            &back.created_at
        ),
        (&was.last_checked, was.fails, &was.next_at, 72, true, &was.created_at),
        "its schedule and history, not a fresh subscription due now"
    );
    assert_eq!(watch::load(&w.lib).unwrap().0.len(), 1, "written");
    // twice changes nothing; a closing engine takes none
    assert!(w.dl().watch_restore(was.clone()).is_ok());
    assert_eq!(w.dl().watches().len(), 1);
    w.dl().shutdown();
    assert!(w.dl().watch_restore(was).is_err());
}

#[test]
fn load_skips_bad_entries() {
    for keyed in [false, true] {
        let w = setup(keyed);
        let k = key(keyed);
        let good = json!({ "id": "abc", "url": "https://a.example/g", "kind": "gallery", "everyHours": 7,
                           "nightOnly": false, "paused": false, "fails": 0, "createdAt": "t" });
        let bad = json!({ "id": "abd", "kind": "gallery", "everyHours": 24, "nightOnly": false, "paused": false,
                          "createdAt": "t" });
        let file = w.data.join("mezzotint").join(watch::FILE);
        let body = Value::Array(vec![good, bad]).to_string();
        write_stored(&file, body.as_bytes(), k.as_ref()).unwrap();
        let (subs, skipped) = watch::load(&w.lib).unwrap();
        assert_eq!((subs.len(), skipped), (1, 1), "keyed={keyed}");
        // the engine says so on the Downloads screen
        let dl = Downloads::start(w.lib.clone(), &env()).unwrap();
        let notes = dl.start_notes();
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("1 subscription was in subscriptions.json")),
            "keyed={keyed}: {notes:?}"
        );
        dl.shutdown();
        assert_eq!(subs[0].url, "https://a.example/g");
        assert_eq!(subs[0].every_hours, 12, "a hand-edited interval reads as a choice");
        if keyed {
            write_stored(&file, body.as_bytes(), Some(&Key::parse(K2).unwrap())).unwrap();
            assert!(watch::load(&w.lib).is_err(), "sealed with another key");
        }
    }
}

fn wait_for(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn future(iso: Option<&str>, more_than_hours: f64) -> bool {
    let now = jiff::Timestamp::now().to_string();
    iso.is_some_and(|t| hours(&now, t) > more_than_hours)
}

/// A listing check the owner stopped is no failure and waits for its next time; it isn't started again each minute.
#[test]
fn owner_stopped_listing_check_waits() {
    let w = setup(false);
    w.site.set(|k| k.photo_delay = Duration::from_secs(1));
    let folder = "/showfavorites.php?userid=30&folderid=slow";
    let id = w.dl().watch(&w.url(folder), 6, false).unwrap();
    w.tick();
    let read = w.dl().find(&w.url(folder), FindHow::default()).unwrap();
    assert!(w.dl().find_stop(&read.id), "the check's read is running");
    wait_for("the check to end", || w.sub(&id).last_checked.is_some());
    let s = w.sub(&id);
    assert_eq!((s.fails, s.last_new, s.paused), (0, Some(0), false));
    assert!(future(s.next_at.as_deref(), 5.0), "{s:?}");
    let reads = w.site.hits_to(folder).len();
    w.tick();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(w.site.hits_to(folder).len(), reads, "read again a minute later");
}

/// A bot check met by a listing check holds the site past a restart, until the owner says to check again.
#[test]
fn listing_bot_check_held_across_restart() {
    let mut w = setup(false);
    w.site.set(|k| k.folder_captcha = true);
    let listing = w
        .dl()
        .watch(&w.url("/showfavorites.php?userid=5&folderid=1"), 6, false)
        .unwrap();
    std::thread::sleep(Duration::from_millis(5));
    let gallery = w.dl().watch(&w.url("/g/held-3-800-0"), 6, false).unwrap();
    w.tick();
    wait_for("the check to end", || w.sub(&listing).last_checked.is_some());
    let s = w.sub(&listing);
    assert_eq!(
        (s.fails, s.paused, s.bot_check.as_deref()),
        (0, false, Some("127.0.0.1")),
        "{s:?}"
    );
    w.dl.take().unwrap().shutdown();
    w.dl = Some(Downloads::start(w.lib.clone(), &env()).unwrap());
    for _ in 0..3 {
        w.tick();
        w.idle();
    }
    assert!(
        w.sub(&gallery).last_checked.is_none(),
        "a subscription on a held site was started"
    );
    assert_eq!(w.dl().snapshot().len(), 0, "{:?}", w.dl().snapshot());
    assert!(w.dl().watch_act(&listing, WatchAction::CheckNow));
    assert_eq!(w.sub(&listing).bot_check, None, "the owner's Check now lets it go");
}

/// An old clean read on the site, its views published again after the check (each refresh bumps their `seq`), never
/// lets the check go, across a restart too; a clean read started after the check does.
#[test]
fn old_clean_read_never_clears_a_later_check() {
    let mut w = setup(false);
    w.site.set(|k| k.photo_delay = Duration::from_millis(10));
    let read = w.dl().find(&w.url(ORGANIZER), FindHow::default()).unwrap();
    wait_for("the clean read", || {
        w.dl()
            .find_view(&read.id)
            .is_some_and(|v| v.finished && v.error.is_none() && !v.cancelled)
    });
    w.site.set(|k| k.folder_captcha = true);
    let folder = "/showfavorites.php?userid=5&folderid=1";
    let listing = w.dl().watch(&w.url(folder), 6, false).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    let gallery = w.dl().watch(&w.url("/g/held2-3-800-0"), 6, false).unwrap();
    w.tick();
    wait_for("the check to end", || w.sub(&listing).last_checked.is_some());
    assert_eq!(w.sub(&listing).bot_check.as_deref(), Some("127.0.0.1"));
    w.dl().refresh_known();
    for _ in 0..3 {
        w.tick();
        w.idle();
    }
    assert!(
        w.sub(&listing).bot_check.is_some(),
        "an old clean read let the check go"
    );
    assert!(
        w.sub(&gallery).last_checked.is_none(),
        "a subscription on a held site was started"
    );
    w.dl.take().unwrap().shutdown();
    w.dl = Some(Downloads::start(w.lib.clone(), &env()).unwrap());
    w.dl().refresh_known();
    w.tick();
    w.idle();
    assert!(w.sub(&listing).bot_check.is_some(), "held after the restart");
    // past the check: a read of the folder started now that ends cleanly lets it go
    w.site.set(|k| k.folder_captcha = false);
    let how = FindHow {
        carry_on: true,
        retry: false,
    };
    let again = w.dl().find(&w.url(folder), how).unwrap();
    wait_for("the clean read", || {
        w.dl()
            .find_view(&again.id)
            .is_some_and(|v| v.finished && v.error.is_none() && !v.cancelled)
    });
    w.tick();
    assert_eq!(
        w.sub(&listing).bot_check,
        None,
        "a clean read after the check lets it go"
    );
    w.idle();
}

/// A new interval or night setting moves the next check now, not after the one already planned.
#[test]
fn interval_change_reschedules() {
    let w = setup(false);
    let id = w.dl().watch(&w.url("/g/ivl-3-800-0"), 6, false).unwrap();
    assert!(!future(w.sub(&id).next_at.as_deref(), 1.0), "the first check is now");
    assert!(w.dl().watch_act(&id, WatchAction::Every(168)));
    assert!(future(w.sub(&id).next_at.as_deref(), 150.0), "{:?}", w.sub(&id));
    assert!(w.dl().watch_act(&id, WatchAction::Every(6)));
    assert!(!future(w.sub(&id).next_at.as_deref(), 7.0), "{:?}", w.sub(&id));
    // watching it again with other settings does the same
    w.dl().watch(&w.url("/g/ivl-3-800-0"), 72, false).unwrap();
    assert!(future(w.sub(&id).next_at.as_deref(), 60.0), "{:?}", w.sub(&id));
}

/// A check that finds its gallery's download running leaves it as it is: the archive tick stays for that run.
#[test]
fn check_leaves_running_job_alone() {
    let w = setup(false);
    w.site.set(|k| k.trickle = Some(Duration::from_millis(400)));
    let path = "/g/run-4-800-0";
    let job = w
        .dl()
        .add_with(
            &[w.url(path)],
            AddOptions {
                ignore_archive: true,
                ..AddOptions::default()
            },
        )
        .remove(0)
        .unwrap()
        .id;
    wait_for("the download to run", || {
        w.dl().job(&job).unwrap().status == JobStatus::Running
    });
    let id = w.dl().watch(&w.url(path), 6, false).unwrap();
    w.tick();
    let j = w.dl().job(&job).unwrap();
    assert!(j.ignore_archive, "the running download's archive tick was cleared");
    assert!(!j.fresh);
    w.idle();
    assert!(w.sub(&id).last_checked.is_some(), "its end counts as the check");
}

/// Getting past a bot check lets the site go at once, with no restart in between: the old read that met the check no
/// longer holds the site once a newer read of it ended cleanly.
#[test]
fn carry_on_releases_hold_without_restart() {
    let w = setup(false);
    w.site.set(|k| k.folder_captcha = true);
    let folder = "/showfavorites.php?userid=5&folderid=1";
    let listing = w.dl().watch(&w.url(folder), 6, false).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    let gallery = w.dl().watch(&w.url("/g/past-3-800-0"), 6, false).unwrap();
    w.tick();
    wait_for("the check to end", || w.sub(&listing).last_checked.is_some());
    assert_eq!(w.sub(&listing).bot_check.as_deref(), Some("127.0.0.1"));
    w.site.set(|k| k.folder_captcha = false);
    let how = FindHow {
        carry_on: true,
        retry: false,
    };
    let again = w.dl().find(&w.url(folder), how).unwrap();
    wait_for("the clean read", || {
        w.dl()
            .find_view(&again.id)
            .is_some_and(|v| v.finished && v.error.is_none() && !v.cancelled)
    });
    w.tick();
    assert_eq!(w.sub(&listing).bot_check, None);
    wait_for("the gallery's check", || w.sub(&gallery).last_checked.is_some());
    w.idle();
}

/// A check after a walk that was cut off reads the whole gallery: stopping after known pages would skip its unread
/// end for good when the gallery also adds at the top.
#[test]
fn cut_off_walk_is_read_to_the_end() {
    let w = setup(false);
    let path = "/grow/cut-12";
    let job = w.download(path);
    let id = w.dl().watch(&w.url(path), 24, false).unwrap();
    // six added at the end, and the check cut off before it reaches them
    w.site.set(|k| {
        k.grow.append = 6;
        k.grow.fail_from = Some(4);
    });
    w.check(&id);
    assert_eq!(w.dl().job(&job).unwrap().status, JobStatus::Failed);
    // then three at the top: a whole new first page, then pages the job knows
    w.site.set(|k| {
        k.grow.fail_from = None;
        k.grow.prepend = 3;
    });
    w.check(&id);
    for i in 12..18 {
        assert_eq!(w.picture_hits("cut", i), 1, "picture {i} of the unread end");
    }
    assert_eq!(w.pictures(&w.gallery(&job)), 21);
}

/// A check finding its gallery's download queued and not yet run leaves it as it is: the owner's archive tick stays.
#[test]
fn check_keeps_queued_jobs_tick() {
    let w = setup(false);
    w.site.set(|k| k.trickle = Some(Duration::from_millis(400)));
    let first = w.dl().add(&[w.url("/g/qa-4-800-0")]).remove(0).unwrap().id;
    wait_for("the first download to run", || {
        w.dl().job(&first).unwrap().status == JobStatus::Running
    });
    // one gallery per site at once: this one waits
    let path = "/g/qb-3-800-0";
    let job = w
        .dl()
        .add_with(
            &[w.url(path)],
            AddOptions {
                ignore_archive: true,
                ..AddOptions::default()
            },
        )
        .remove(0)
        .unwrap()
        .id;
    assert_eq!(w.dl().job(&job).unwrap().status, JobStatus::Queued);
    let id = w.dl().watch(&w.url(path), 6, false).unwrap();
    w.tick();
    let j = w.dl().job(&job).unwrap();
    assert!(j.ignore_archive, "the queued download's archive tick was cleared");
    w.idle();
    assert!(w.sub(&id).last_checked.is_some(), "its end counts as the check");
}

/// A subscription check that only the archive stops: the picture is gone from the library and from its gallery's
/// own record (purged), and the job record is gone too, so nothing but the archive remembers it was saved.
#[test]
fn subscription_check_stopped_by_archive_alone() {
    let w = setup(false);
    let path = "/grow/pa-4";
    let job = w.download(path);
    let gallery = w.gallery(&job);
    let file = w.dl().job(&job).unwrap().items[1].file.clone().unwrap();
    let id = w.dl().watch(&w.url(path), 24, false).unwrap();
    assert!(w.dl().act(&job, Action::Remove));
    // purged: the file and its entry in gallery.json both gone
    let dir = w.data.join("images").join(&gallery);
    std::fs::remove_file(dir.join(&file)).unwrap();
    let meta_path = dir.join("gallery.json");
    let mut meta: Value =
        serde_json::from_slice(&mezzotint_core::stored::read_stored(&meta_path, None).unwrap()).unwrap();
    meta["files"]
        .as_array_mut()
        .unwrap()
        .retain(|f| f["file"].as_str() != Some(file.as_str()));
    write_stored(&meta_path, meta.to_string().as_bytes(), None).unwrap();
    w.lib.sync().unwrap();
    w.site.set(|k| k.grow.append = 1);
    w.check(&id);
    assert_eq!(w.picture_hits("pa", 1), 1, "the purged picture was asked for again");
    assert_eq!(w.picture_hits("pa", 4), 1, "the new picture was fetched");
}

/// A watched organizer, its baseline taken, then 25 galleries added: the id.
fn organizer_grown_by_25(w: &W) -> String {
    let id = w.dl().watch(&w.url(ORGANIZER), 24, false).unwrap();
    w.check(&id);
    assert!(w.job_urls().is_empty(), "the baseline queued {:?}", w.job_urls());
    w.site.set(|k| k.grow.organizer = 25);
    id
}

/// ADR 0041: one listing check queues at most `PER_CHECK` new galleries; the rest wait in `held`, in the listing's
/// order, never drawn or requested until a later check or Fetch the rest.
#[test]
fn listing_check_queues_at_most_per_check() {
    let w = setup(false);
    let id = organizer_grown_by_25(&w);
    w.check(&id);
    assert_eq!(w.job_urls().len(), watch::PER_CHECK);
    let s = w.sub(&id);
    assert_eq!(s.held.len(), 5, "{:?}", s.held);
    assert_eq!(s.last_new, Some(20));
    let want: Vec<String> = (33..=37).map(|n| w.url(&format!("/gallery/{n}"))).collect();
    assert_eq!(s.held, want, "the listing's last five");
    for n in 33..=37 {
        let path = format!("/gallery/{n}");
        assert!(w.site.hits_to(&path).is_empty(), "{path} was asked for");
    }
    assert!(!w.site.hits_to("/gallery/32").is_empty(), "a queued one was");
    // kept on disk: a restart carries on with them
    let (saved, _) = watch::load(&w.lib).unwrap();
    assert_eq!(saved[0].held, s.held);
}

/// The next check queues the held galleries first, though the listing has nothing new.
#[test]
fn held_galleries_queue_first_next_check() {
    let w = setup(false);
    let id = organizer_grown_by_25(&w);
    w.check(&id);
    assert_eq!(w.job_urls().len(), 20);
    w.check(&id);
    assert_eq!(w.job_urls().len(), 25);
    let s = w.sub(&id);
    assert!(s.held.is_empty(), "{:?}", s.held);
    assert_eq!(s.last_new, Some(5));
    // nothing left: a third check queues nothing
    w.check(&id);
    assert_eq!(w.job_urls().len(), 25);
    assert_eq!(w.sub(&id).last_new, Some(0));
}

/// Fetch the rest queues every held gallery at once, and saves the subscription without them.
#[test]
fn fetch_the_rest_queues_every_held() {
    let w = setup(false);
    let id = organizer_grown_by_25(&w);
    w.check(&id);
    assert_eq!(w.sub(&id).held.len(), 5);
    let bus = Arc::new(mezzotint_core::rules::events::Bus::new());
    w.lib.set_rules_bus(Some(bus.clone()));
    assert!(w.dl().watch_act(&id, WatchAction::FetchRest));
    assert_eq!(w.job_urls().len(), 25);
    assert_eq!(w.sub(&id).held, Vec::<String>::new());
    assert!(watch::load(&w.lib).unwrap().0[0].held.is_empty(), "saved");
    let found: Vec<_> = bus
        .drain()
        .into_iter()
        .filter_map(|e| match e {
            mezzotint_core::rules::events::Event::SubscriptionFound {
                subscription,
                galleries,
            } => Some((subscription, galleries.len())),
            _ => None,
        })
        .collect();
    assert_eq!(found, [(id.clone(), 5)]);
    // twice: nothing more
    assert!(w.dl().watch_act(&id, WatchAction::FetchRest));
    assert_eq!(w.job_urls().len(), 25);
    w.idle();
}

/// A closing engine takes no Fetch the rest: nothing queued, the held galleries kept.
#[test]
fn fetch_the_rest_while_closing_refused() {
    let w = setup(false);
    let id = organizer_grown_by_25(&w);
    w.check(&id);
    w.dl().shutdown();
    let before = w.job_urls().len();
    assert!(!w.dl().watch_act(&id, WatchAction::FetchRest));
    assert_eq!(w.job_urls().len(), before);
    assert_eq!(w.sub(&id).held.len(), 5);
    assert_eq!(watch::load(&w.lib).unwrap().0[0].held.len(), 5, "kept on disk");
}

/// A `subscriptions.json` from before `held` reads, and is saved without the key while nothing is held.
#[test]
fn old_subscriptions_without_held_read() {
    let w = setup(false);
    let old = json!([{ "id": "abc", "url": "https://a.example/organizer/1/x", "kind": "listing", "everyHours": 24,
                       "nightOnly": false, "paused": false, "fails": 0, "seen": [], "createdAt": "t" }]);
    let file = w.data.join("mezzotint").join(watch::FILE);
    write_stored(&file, old.to_string().as_bytes(), None).unwrap();
    let (subs, skipped) = watch::load(&w.lib).unwrap();
    assert_eq!((subs.len(), skipped), (1, 0));
    assert_eq!(subs[0].held, Vec::<String>::new());
    watch::save(&w.lib, &subs).unwrap();
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(!raw.contains("held"), "{raw}");
    let mut held = subs;
    held[0].held = vec!["https://a.example/gallery/2".into()];
    watch::save(&w.lib, &held).unwrap();
    assert_eq!(watch::load(&w.lib).unwrap().0[0].held, held[0].held);
}

/// The `[listing]` path (a page read through a site definition, here the generic listing) keeps the same cap.
#[test]
fn site_listing_check_is_capped_too() {
    let e = crate::families_common::engine(mezzotint_fake_site::Family::Listing, |_| {});
    let id = e.dl.watch_listing(&e.site.url("/list"), 24, false).unwrap();
    e.check(&id);
    assert_eq!(e.dl.snapshot().len(), 0, "the baseline");
    e.site.set(|k| k.content.added = 25);
    e.check(&id);
    let sub = || e.dl.watches().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(e.dl.snapshot().len(), watch::PER_CHECK);
    assert_eq!((sub().held.len(), sub().last_new), (5, Some(20)));
    e.check(&id);
    assert_eq!(e.dl.snapshot().len(), 25);
    assert_eq!(sub().held, Vec::<String>::new());
}
