//! Favourites reads inside the download engine, against the local fake site: they run in the background, one per
//! folder, answer a check until told to carry on, stop and keep what was read, never queue a download, share the page
//! lane with downloads, carry on after a restart, and are stopped by Forget and Undo before the file moves.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::favourites::state::folder_file;
use mezzotint_core::download::favourites::{FavouritesRead, FindHow, Known};
use mezzotint_core::download::job::JobStatus;
use mezzotint_core::download::queue::{Downloads, END_PAUSE_MS, Env, FORGET_HOLD_MS, REFRESH_PAUSE_MS};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const FOLDER: &str = "/showfavorites.php?userid=5&folderid=1";
const PAGE2: &str = "/showfavorites.php?userid=5&folderid=1&page=2";

/// A folder whose photo pages each take the site's `photo_delay` (300 ms here); `n` keeps folders apart.
fn slow(n: u32) -> String {
    format!("/showfavorites.php?userid={n}&folderid=slow")
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

const GO: FindHow = FindHow {
    carry_on: false,
    retry: false,
};
const CARRY_ON: FindHow = FindHow {
    carry_on: true,
    retry: false,
};

struct T {
    dl: Option<Arc<Downloads>>,
    lib: Arc<OpenLibrary>,
    site: Site,
    rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

fn setup_with(settings: &Value) -> T {
    setup_keyed(settings, false)
}

fn setup_keyed(settings: &Value, keyed: bool) -> T {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    site.set(|k| k.photo_delay = Duration::from_millis(300));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let key = keyed.then(|| Key::parse(K1).unwrap());
    if let Some(k) = &key {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    let mut s = json!({ "pageDelayMs": 20, "imageDelayMs": 0, "minFreeMB": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    write_stored(
        &data.join("test-downloads.json"),
        s.to_string().as_bytes(),
        key.as_ref(),
    )
    .unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, key).unwrap());
    let dl = Downloads::start(lib.clone(), &env()).unwrap();
    T {
        dl: Some(dl),
        lib,
        site,
        rt,
        _d: d,
    }
}

fn setup() -> T {
    setup_with(&json!({}))
}

impl T {
    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    fn url(&self, path: &str) -> String {
        self.site.url(path)
    }

    fn find(&self, path: &str, how: FindHow) -> Arc<FavouritesRead> {
        self.dl().find(&self.url(path), how).unwrap()
    }

    fn view(&self, id: &str) -> Arc<FavouritesRead> {
        self.dl().find_view(id).unwrap()
    }

    /// Polls the read's view until `f` holds.
    fn until(&self, id: &str, f: impl Fn(&FavouritesRead) -> bool) -> Arc<FavouritesRead> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let v = self.view(id);
            if f(&v) {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out: {v:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn finished(&self, id: &str) -> Arc<FavouritesRead> {
        self.until(id, |v| v.finished)
    }

    fn hits(&self) -> Vec<String> {
        self.site.hits().into_iter().map(|h| h.path_and_query).collect()
    }

    fn count(&self, path: &str) -> usize {
        self.site.hits_to(path).len()
    }

    fn file(&self, path: &str) -> PathBuf {
        folder_file(&self.lib, &self.url(path)).unwrap()
    }

    fn gallery(&self, v: &FavouritesRead, n: u32) -> Option<Known> {
        let url = self.url(&format!("/gallery/{n}"));
        v.galleries.iter().find(|g| g.url == url).unwrap().known
    }
}

fn aside(p: &std::path::Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

#[test]
fn find_reads_in_background() {
    let t = setup();
    let first = t.find(FOLDER, GO);
    assert!(!first.finished);
    assert!(first.id.starts_with("favourites "));
    let v = t.finished(&first.id);
    assert_eq!(v.galleries.len(), 4, "{v:?}");
    assert_eq!((v.error.as_deref(), v.cancelled), (None, false));
    assert!(v.seq > first.seq);
}

#[test]
fn find_twice_answers_same_read() {
    let t = setup();
    let a = t.find(&slow(3), GO);
    let b = t.find(&slow(3), GO);
    assert_eq!(a.id, b.id);
    t.finished(&a.id);
    assert_eq!(t.count(&slow(3)), 1);
    assert_eq!(t.count(&format!("{}&page=2", slow(3))), 1);
}

/// Two links of one kind that differ only in a query parameter the kind doesn't name are two lists: the second
/// gets its own read and file, never the first's galleries (while it runs, or after).
#[test]
fn another_list_shows_its_own_galleries() {
    let t = setup();
    let other = "/showfavorites.php?userid=5&folderid=1&list=9";
    let a = t.finished(&t.find(FOLDER, GO).id);
    let b = t.find(other, GO);
    assert_ne!(a.id, b.id, "a new read");
    assert_eq!(b.url, t.url(other));
    assert!(b.galleries.is_empty(), "the other list's galleries shown: {b:?}");
    let b = t.finished(&b.id);
    let five = t.url("/gallery/5");
    assert!(b.galleries.iter().all(|g| g.url != five), "{b:?}");
    assert_eq!(b.galleries.len(), 4, "{b:?}");
    assert_ne!(t.file(FOLDER), t.file(other));
    // the first is still there as it was read
    let again = t.finished(&t.find(FOLDER, GO).id);
    assert!(again.galleries.iter().any(|g| g.url == five), "{again:?}");
}

/// A page-2 address of a folder is the same folder as its first page.
#[test]
fn page_two_is_the_same_folder() {
    let t = setup();
    let a = t.find(&slow(4), GO);
    let b = t.find(&format!("{}&page=2", slow(4)), GO);
    assert_eq!(a.id, b.id);
    assert_eq!(t.file(&slow(4)), t.file(&format!("{}&p=2", slow(4))));
    t.finished(&a.id);
}

#[test]
fn check_answered_until_carry_on() {
    let t = setup();
    t.site.set(|k| k.folder_captcha = true);
    let a = t.find(FOLDER, GO);
    let v = t.finished(&a.id);
    assert_eq!(v.check.as_ref().unwrap().url, t.url(PAGE2));
    let asked = t.hits().len();
    let again = t.find(FOLDER, GO);
    assert_eq!(again.id, a.id, "the same finished read");
    assert!(again.finished && again.check.is_some());
    assert_eq!(t.hits().len(), asked, "nothing asked again");
    t.site.set(|k| k.folder_captcha = false);
    let carried = t.find(FOLDER, CARRY_ON);
    assert_ne!(carried.id, a.id);
    let v = t.finished(&carried.id);
    assert_eq!((v.check.as_ref(), v.galleries.len()), (None, 4), "{v:?}");
    assert_eq!(t.count(FOLDER), 1, "carried on from the second page");
}

#[test]
fn find_stop_keeps_what_was_read() {
    let t = setup();
    let a = t.find(&slow(4), GO);
    t.until(&a.id, |v| v.done >= 2);
    assert!(t.dl().find_stop(&a.id));
    let v = t.finished(&a.id);
    assert!(v.cancelled);
    assert_eq!(v.error, None);
    assert!(!t.dl().find_stop(&a.id), "not running any more");
    let saved = std::fs::read_to_string(t.file(&slow(4))).unwrap();
    let state: Value = serde_json::from_str(&saved).unwrap();
    let read = state["photos"]
        .as_object()
        .unwrap()
        .values()
        .filter(|p| p.get("gallery").is_some())
        .count();
    assert_eq!(read, 2, "{saved}");
}

#[test]
fn read_never_queues() {
    let t = setup();
    let a = t.find(FOLDER, GO);
    t.finished(&a.id);
    assert_eq!(t.dl().snapshot().len(), 0);
    let hits = t.hits();
    assert!(
        hits.iter()
            .all(|h| h == "/robots.txt" || h.starts_with("/showfavorites.php") || h.starts_with("/photo/")),
        "{hits:?}"
    );
}

#[test]
fn add_refuses_list_pages() {
    let t = setup();
    let folder = t.url(FOLDER);
    let got = t.dl().add(&[folder.clone(), t.url("/g/r-2-800-0")]);
    assert_eq!(
        got[0],
        Err(format!(
            "That's a favourites folder, not a gallery: press Find its galleries to pick its galleries ({folder})"
        ))
    );
    assert!(got[1].is_ok());
    let snap = t.dl().snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].url, t.url("/g/r-2-800-0"));
    let organizer = t.url("/organizer/10/name");
    assert!(
        t.dl()
            .add(&[organizer])
            .remove(0)
            .unwrap_err()
            .starts_with("That's a organizer")
    );
}

#[test]
fn known_follows_library_and_list() {
    let t = setup();
    // gallery 7 is refused, so it stays on the list without reaching the library
    t.site
        .set(|k| k.robots = "User-agent: *\nDisallow: /gallery/7\n".into());
    t.dl().add(&[t.url("/gallery/5")]);
    assert!(t.dl().wait_idle(Duration::from_secs(20)));
    assert_eq!(t.dl().snapshot()[0].status, JobStatus::Done);
    let a = t.find(FOLDER, GO);
    let v = t.finished(&a.id);
    assert_eq!(t.gallery(&v, 5), Some(Known::Library));
    assert_eq!(t.gallery(&v, 7), None);
    assert!(
        v.galleries
            .iter()
            .filter(|g| g.known.is_none())
            .all(|g| g.skipped.is_none())
    );
    let asked = t.hits().len();
    let seq = v.seq;
    t.dl().add(&[t.url("/gallery/7")]);
    let v = t.view(&a.id);
    assert_eq!(t.gallery(&v, 7), Some(Known::List), "{v:?}");
    assert!(v.seq > seq, "published again");
    assert!(t.dl().wait_idle(Duration::from_secs(20)));
    assert_eq!(
        t.gallery(&t.view(&a.id), 7),
        Some(Known::List),
        "failed: still only on the list"
    );
    let read_again = t.hits()[asked..]
        .iter()
        .any(|h| h.starts_with("/showfavorites.php") || h.starts_with("/photo/"));
    assert!(!read_again, "no new read");
}

#[test]
fn read_and_download_share_the_page_lane() {
    let t = setup_with(&json!({ "galleriesPerSite": 3, "galleriesAtOnce": 3 }));
    let a = t.find(&slow(2), GO);
    t.until(&a.id, |v| v.pages >= 1);
    t.dl()
        .add(&[t.url("/g/la-3-800-0"), t.url("/g/lb-3-800-0"), t.url("/g/lc-3-800-0")]);
    t.finished(&a.id);
    assert!(t.dl().wait_idle(Duration::from_secs(20)));
    let pages: Vec<(String, Instant)> = t
        .site
        .hits()
        .into_iter()
        .filter(|h| !h.path_and_query.starts_with("/p/") && h.path_and_query != "/robots.txt")
        .map(|h| (h.path_and_query, h.at))
        .collect();
    let photos: Vec<Instant> = pages
        .iter()
        .filter(|(p, _)| p.contains("?slow=1"))
        .map(|(_, at)| *at)
        .collect();
    assert_eq!(photos.len(), 5);
    // a photo page takes 300 ms to answer: no other page is asked for meanwhile
    for &at in &photos {
        let during: Vec<&String> = pages
            .iter()
            .filter(|(_, other)| *other > at && *other < at + Duration::from_millis(250))
            .map(|(p, _)| p)
            .collect();
        assert!(during.is_empty(), "asked while a photo page was on its way: {during:?}");
    }
    // and the downloads' pages did wait in between, not only before or after the read
    let (first, last) = (photos.iter().min().unwrap(), photos.iter().max().unwrap());
    assert!(
        pages
            .iter()
            .any(|(p, at)| p.starts_with("/g/") && at > first && at < last),
        "{pages:?}"
    );
}

#[test]
fn shutdown_then_restart_carries_on() {
    let mut t = setup();
    let a = t.find(&slow(8), GO);
    t.until(&a.id, |v| v.done >= 2);
    t.dl.take().unwrap().shutdown();
    t.dl = Some(Downloads::start(t.lib.clone(), &env()).unwrap());
    assert_eq!(t.dl().find_view(&a.id), None, "gone with the restart");
    let folders = t.dl().folders().unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].url, t.url(&slow(8)));
    assert!(folders[0].unfinished);
    let asked = t.hits().len();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(t.hits().len(), asked, "nothing reads by itself");
    let b = t.find(&slow(8), CARRY_ON);
    assert_ne!(b.id, a.id);
    let v = t.finished(&b.id);
    assert_eq!((v.galleries.len(), v.error.as_deref()), (4, None), "{v:?}");
    // the photo in hand at the shutdown was answered and kept, not asked for again
    for k in 1..=5 {
        assert_eq!(t.count(&format!("/photo/80{k}?slow=1")), 1, "photo {k}");
    }
    assert_eq!(t.count(&slow(8)), 1, "went on from the second page");
    assert!(!t.dl().folders().unwrap()[0].unfinished);
}

#[test]
fn forget_stops_and_restores() {
    let t = setup();
    let path = slow(9);
    let file = t.file(&path);
    let forgotten = aside(&file, ".forgotten");
    let first = t.find(&path, GO);
    t.until(&first.id, |v| v.done >= 1);
    assert!(t.dl().forget_folder(&t.url(&path)));
    assert!(
        t.view(&first.id).cancelled && t.view(&first.id).finished,
        "stopped first"
    );
    assert!(!file.exists() && forgotten.exists());
    let kept = std::fs::read(&forgotten).unwrap();
    // a read started since is stopped before Undo, so its saves don't land on what comes back
    let second = t.find(&path, GO);
    assert_ne!(second.id, first.id);
    t.until(&second.id, |v| v.pages >= 1);
    assert!(t.dl().restore_folder(&t.url(&path)));
    assert!(t.view(&second.id).cancelled);
    assert_eq!(std::fs::read(&file).unwrap(), kept);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(std::fs::read(&file).unwrap(), kept, "nothing written over it later");
    // and a read goes on from what came back
    let asked_901 = t.count("/photo/901?slow=1");
    let third = t.find(&path, GO);
    let v = t.finished(&third.id);
    assert_eq!(v.galleries.len(), 4, "{v:?}");
    assert_eq!(
        t.count("/photo/901?slow=1"),
        asked_901,
        "photo 1 was read before the forget"
    );
    assert!(!t.dl().restore_folder(&t.url(&path)), "nothing set aside any more");
}

#[test]
fn forget_drops_a_check() {
    let t = setup();
    t.site.set(|k| k.folder_captcha = true);
    let a = t.find(FOLDER, GO);
    assert!(t.finished(&a.id).check.is_some());
    assert!(t.dl().forget_folder(&t.url(FOLDER)));
    assert_eq!(t.view(&a.id).check, None);
    t.site.set(|k| k.folder_captcha = false);
    let b = t.find(FOLDER, GO);
    assert_ne!(b.id, a.id, "a new read, not the check answered");
    let v = t.finished(&b.id);
    assert_eq!(v.galleries.len(), 4);
    assert_eq!(t.count(FOLDER), 2, "read afresh");
}

#[test]
fn restore_drops_a_check() {
    let t = setup();
    t.site.set(|k| k.folder_captcha = true);
    let a = t.find(FOLDER, GO);
    assert!(t.finished(&a.id).check.is_some());
    assert!(!t.dl().restore_folder(&t.url(FOLDER)), "nothing was set aside");
    assert_eq!(t.view(&a.id).check, None);
}

#[test]
fn republishing_never_hides_the_last_view() {
    // each republish holds its copy a while: a read's last view lands in the middle of one
    REFRESH_PAUSE_MS.store(30, std::sync::atomic::Ordering::Relaxed);
    let t = setup();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let lost = std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                t.dl().refresh_known();
            }
        });
        let mut lost = Vec::new();
        for n in 20..24 {
            let a = t.find(&format!("/showfavorites.php?userid={n}&folderid=1"), GO);
            // a finished view written over by an older copy never shows finished again
            let deadline = Instant::now() + Duration::from_secs(5);
            while !t.view(&a.id).finished && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(100));
            if !t.view(&a.id).finished {
                lost.push(n);
            }
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        lost
    });
    assert!(lost.is_empty(), "finished views written over: {lost:?}");
}

#[test]
fn view_is_a_shared_snapshot() {
    let t = setup();
    let a = t.find(FOLDER, GO);
    t.finished(&a.id);
    let (x, y) = (t.view(&a.id), t.view(&a.id));
    assert!(Arc::ptr_eq(&x, &y));
    assert_eq!(t.dl().find_view("favourites 1"), None);
}

#[test]
fn not_a_list_page() {
    let t = setup();
    let url = t.url("/g/a-2-800-0");
    assert_eq!(
        t.dl().find(&url, GO).unwrap_err(),
        format!("Not a favourites folder or organizer: {url}")
    );
}

#[test]
fn corrupt_file_is_a_finished_read() {
    let t = setup();
    let file = t.file(FOLDER);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{ half").unwrap();
    let a = t.find(FOLDER, GO);
    assert!(a.finished);
    assert!(a.error.as_deref().unwrap().contains("couldn't be read back"));
    assert!(t.hits().is_empty(), "no request");
    let b = t.find(FOLDER, GO);
    assert_ne!(b.id, a.id);
    assert_eq!(t.finished(&b.id).galleries.len(), 4, "starts afresh");
}

/// Restates M5's rule for this milestone: a sealed library opened without its key doesn't open, so no engine starts
/// and no folder file can be read.
#[test]
fn locked_library_reads_nothing() {
    let t = setup();
    let data = t.lib.paths().data_dir.clone();
    let a = t.find(FOLDER, GO);
    t.finished(&a.id);
    let k = Key::parse(K1).unwrap();
    std::fs::write(
        data.join("key-check"),
        seal(mezzotint_core::key::CHECK_TEXT, k.content()),
    )
    .unwrap();
    // sealed now, opened without its key: no library, so no engine and no folder file read
    assert!(OpenLibrary::open(data, &no_env, None).is_err());
}

#[test]
fn finished_read_is_over_while_it_puts_its_state_away() {
    // the read's last view is out 200 ms before its task ends: Carry on and Stop in that moment see it as over
    END_PAUSE_MS.store(200, std::sync::atomic::Ordering::Relaxed);
    let t = setup();
    t.site.set(|k| k.folder_captcha = true);
    let a = t.find(FOLDER, GO);
    t.finished(&a.id);
    assert!(!t.dl().find_stop(&a.id), "nothing left to stop");
    t.site.set(|k| k.folder_captcha = false);
    let carried = t.find(FOLDER, CARRY_ON);
    assert_ne!(carried.id, a.id, "a new read, not the old one answered");
    assert_eq!(t.finished(&carried.id).galleries.len(), 4);
}

#[test]
fn second_forget_keeps_what_undo_brings_back() {
    let t = setup();
    let a = t.find(FOLDER, GO);
    t.finished(&a.id);
    let file = t.file(FOLDER);
    let kept = std::fs::read(&file).unwrap();
    assert!(t.dl().forget_folder(&t.url(FOLDER)));
    // Read again's new read has begun when a second press forgets again
    let b = t.find(FOLDER, CARRY_ON);
    t.until(&b.id, |v| v.pages >= 1);
    assert!(
        !t.dl().forget_folder(&t.url(FOLDER)),
        "refused: the first forget's read stays set aside"
    );
    t.finished(&b.id);
    assert!(t.dl().restore_folder(&t.url(FOLDER)));
    assert_eq!(std::fs::read(&file).unwrap(), kept, "Undo brings back the first read");
    assert!(
        t.dl().forget_folder(&t.url(FOLDER)),
        "after an Undo, Forget works again"
    );
}

#[test]
fn second_read_again_after_the_window_forgets() {
    let t = setup();
    FORGET_HOLD_MS.store(150, std::sync::atomic::Ordering::Relaxed);
    let a = t.find(FOLDER, GO);
    t.finished(&a.id);
    assert!(t.dl().forget_folder(&t.url(FOLDER)));
    let b = t.find(FOLDER, CARRY_ON);
    t.finished(&b.id);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        t.dl().forget_folder(&t.url(FOLDER)),
        "a legitimate second Read again, later"
    );
}

/// The page requests one site answered, with when each arrived (robots.txt left out).
fn page_hits(site: &Site) -> Vec<(String, Instant)> {
    site.hits()
        .into_iter()
        .filter(|h| !h.path_and_query.starts_with("/p/") && h.path_and_query != "/robots.txt")
        .map(|h| (h.path_and_query, h.at))
        .collect()
}

/// When a site's first and last slow photo page arrived.
fn photo_span(site: &Site) -> (Instant, Instant) {
    let at: Vec<Instant> = page_hits(site)
        .into_iter()
        .filter(|(p, _)| p.contains("?slow=1"))
        .map(|(_, at)| at)
        .collect();
    (*at.iter().min().unwrap(), *at.iter().max().unwrap())
}

/// Several folders at once (the Find panel's several rows): folders on two sites read side by side, each on its own
/// site's page lane.
#[test]
fn folders_on_two_sites_read_side_by_side() {
    let t = setup();
    let other = t.rt.block_on(start("localhost"));
    other.set(|k| k.photo_delay = Duration::from_millis(300));
    let a = t.find(&slow(11), GO);
    let b = t.dl().find(&other.url(&slow(12)), GO).unwrap();
    let (va, vb) = (t.finished(&a.id), t.finished(&b.id));
    assert_eq!((va.galleries.len(), vb.galleries.len()), (4, 4), "{va:?} {vb:?}");
    let ((a0, a1), (b0, b1)) = (photo_span(&t.site), photo_span(&other));
    assert!(
        a0 < b1 && b0 < a1,
        "one site waited for the other: a {a0:?}..{a1:?}, b {b0:?}..{b1:?}"
    );
}

/// Two folders on one site take turns on its page lane: never two page requests on their way at once, and each
/// folder's state saved under its own file.
#[test]
fn folders_on_one_site_take_turns() {
    let t = setup();
    let a = t.find(&slow(13), GO);
    let b = t.find(&slow(14), GO);
    assert_ne!(a.id, b.id, "a read each");
    let (va, vb) = (t.finished(&a.id), t.finished(&b.id));
    assert_eq!((va.galleries.len(), vb.galleries.len()), (4, 4), "{va:?} {vb:?}");
    let pages = page_hits(&t.site);
    let photos: Vec<Instant> = pages
        .iter()
        .filter(|(p, _)| p.contains("?slow=1"))
        .map(|(_, at)| *at)
        .collect();
    assert_eq!(photos.len(), 10, "{pages:?}");
    // a photo page takes 300 ms to answer: no other page is asked for meanwhile
    for &at in &photos {
        let during: Vec<&String> = pages
            .iter()
            .filter(|(_, other)| *other > at && *other < at + Duration::from_millis(250))
            .map(|(p, _)| p)
            .collect();
        assert!(during.is_empty(), "asked while a photo page was on its way: {during:?}");
    }
    assert_eq!(t.site.max_in_flight(), 1, "one request at a time");
    let (fa, fb) = (t.file(&slow(13)), t.file(&slow(14)));
    assert_ne!(fa, fb);
    assert!(fa.is_file() && fb.is_file(), "{fa:?} {fb:?}");
}

/// The galleries as the Find screen compares them: address, title, favourites, where.
fn found(v: &FavouritesRead) -> Vec<(String, Option<String>, u32, Option<Known>)> {
    v.galleries
        .iter()
        .map(|g| (g.url.clone(), g.title.clone(), g.favourites, g.known))
        .collect()
}

#[test]
fn folder_view_reads_nothing() {
    for keyed in [false, true] {
        let mut t = setup_keyed(&json!({}), keyed);
        let a = t.find(FOLDER, GO);
        let read = t.finished(&a.id);
        let asked = t.hits().len();
        // while the engine keeps the read, and after a restart from the file alone
        let v = t.dl().folder_view(&t.url(FOLDER)).unwrap().unwrap();
        assert!(v.finished, "keyed {keyed}");
        assert_eq!(found(&v), found(&read), "keyed {keyed}");
        t.dl.take().unwrap().shutdown();
        t.dl = Some(Downloads::start(t.lib.clone(), &env()).unwrap());
        let v = t.dl().folder_view(&t.url(FOLDER)).unwrap().unwrap();
        assert_eq!(found(&v), found(&read), "keyed {keyed}");
        assert_eq!(v.url, t.url(FOLDER));
        assert_ne!(v.folder, "");
        assert_eq!(t.hits().len(), asked, "no request, keyed {keyed}");
        assert!(t.dl().snapshot().is_empty(), "nothing queued");
    }
}

#[test]
fn folder_view_labels_known() {
    for keyed in [false, true] {
        let t = setup_keyed(&json!({ "onlyWords": ["zzz"] }), keyed);
        let a = t.find(FOLDER, GO);
        t.finished(&a.id);
        t.dl().add(&[t.url("/gallery/5")]);
        assert!(t.dl().wait_idle(Duration::from_secs(20)));
        let v = t.dl().folder_view(&t.url(FOLDER)).unwrap().unwrap();
        assert_eq!(t.gallery(&v, 5), Some(Known::Library), "keyed {keyed}");
        for g in &v.galleries {
            assert_eq!(g.skipped.is_some(), g.known.is_none(), "{g:?}");
        }
    }
}

#[test]
fn folder_view_none_when_unread() {
    for keyed in [false, true] {
        let t = setup_keyed(&json!({}), keyed);
        assert_eq!(t.dl().folder_view(&t.url(FOLDER)).unwrap(), None);
        assert_eq!(
            t.dl().folder_view(&t.url("/gallery/5")).unwrap(),
            None,
            "not a list page"
        );
        assert_eq!(t.hits().len(), 0);
    }
}

#[test]
fn keep_holds_sixty() {
    let t = setup();
    let ids: Vec<String> = (1..=61)
        .map(|n| {
            let a = t.find(&format!("/organizer/{}/name", n * 10), GO);
            t.finished(&a.id);
            a.id.clone()
        })
        .collect();
    // the next start lets the oldest go: 61 finished beside it is one past KEEP (a moment for the last read's task
    // to end after its last view)
    std::thread::sleep(Duration::from_millis(300));
    t.find(&format!("/organizer/{}/name", 62 * 10), GO);
    assert!(t.dl().find_view(&ids[0]).is_none());
    assert!(t.dl().find_view(&ids[1]).is_some());
}
