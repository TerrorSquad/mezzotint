//! One library through the whole download engine against the local fake site, plain and keyed: full-size pictures
//! only, near-copies skipped or set aside, no address downloaded twice, the result opening in the reference
//! implementation, everything sealed with a key, cookie values kept in the jar, and the reference's own files left
//! as they were.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::job::{ItemStatus, JobStatus};
use mezzotint_core::download::meta::read_meta;
use mezzotint_core::download::queue::{Action, AddOptions, Downloads, Env};
use mezzotint_core::key::{Key, content_id};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::{SEALED_MAGIC, seal};
use mezzotint_core::stored::{read_stored, write_stored};
use mezzotint_fake_site::{Site, picture, start};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const SESSION_VALUE: &str = "SECRETVALUE";
const SET_COOKIE_VALUE: &str = "ROTATEDVALUE";
const TXT_VALUE: &str = "TXTVALUE";
const BIG: &str = "/g/e2e-12-800-0";
const SMALL: &str = "/g/e2e-12-400-0";
const ALL: [&str; 5] = [BIG, SMALL, "/pictures/p", "/v/c", "/g/broken-4-800-0"];
/// The pre-existing gallery holding the reference's `hashes.json`.
const SEEDED: &str = "aaaaaaaaaa";

fn no_env(_: &str) -> Option<String> {
    None
}

/// The fake site is on the loopback, which the guard lets through only with this.
fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

struct Run {
    // dropped first: the engine stops before the site and the folder go
    dl: Option<Arc<Downloads>>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    start_dir: PathBuf,
    key: Option<Key>,
    /// Address path → job id.
    jobs: Vec<(&'static str, String)>,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

fn key(keyed: bool) -> Option<Key> {
    keyed.then(|| Key::parse(K1).unwrap())
}

/// A library with the reference's files (settings, a profile for the paged site, a saved session for 127.0.0.1, a
/// gallery with
/// `hashes.json`) and a `cookies.txt` in the start folder; the engine started on it.
fn library(keyed: bool) -> Run {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    site.set(|k| k.set_cookie = Some(format!("rot={SET_COOKIE_VALUE}; Path=/")));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let start_dir = d.path().join("start");
    std::fs::create_dir_all(data.join("images")).unwrap();
    std::fs::create_dir_all(&start_dir).unwrap();
    let k = key(keyed);
    let k = k.as_ref();
    if let Some(k) = k {
        std::fs::write(data.join("key-check"), seal(b"stillroom-key-check-v1", k.content())).unwrap();
    }
    let put = |rel: &str, v: &Value| write_stored(&data.join(rel), v.to_string().as_bytes(), k).unwrap();
    put(
        "test-downloads.json",
        &json!({ "convertTo": "webp", "stripExif": true, "skipSimilar": 6, "pageDelayMs": 50, "imageDelayMs": 10 }),
    );
    put(
        "profiles.json",
        &json!({ "localhost": { "pageQuery": "view=2", "pageParam": "page" } }),
    );
    std::fs::create_dir_all(data.join("sessions")).unwrap();
    let session_name = k.map_or_else(|| "127.0.0.1".to_string(), |k| k.name_hmac(b"127.0.0.1"));
    put(
        &format!("sessions/{session_name}.json"),
        &json!({ "site": "127.0.0.1", "savedAt": "2026-01-01T00:00:00.000Z", "mode": "cookies",
                 "userAgent": mezzotint_core::download::UA,
                 "cookies": [{ "name": "sid", "value": SESSION_VALUE, "domain": "127.0.0.1", "path": "/",
                               "expires": -1, "httpOnly": false, "secure": false, "sameSite": "Lax" }] }),
    );
    std::fs::write(
        start_dir.join("cookies.txt"),
        format!("# Netscape HTTP Cookie File\n127.0.0.1\tFALSE\t/\tFALSE\t0\ttxt\t{TXT_VALUE}\n"),
    )
    .unwrap();
    // a gallery the reference made: one 800 px picture of one colour (far from every fake-site picture)
    let mut png = Vec::new();
    image::RgbImage::from_pixel(800, 600, image::Rgb([40, 90, 160]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let file = format!("{}.png", content_id(&png, k));
    std::fs::create_dir_all(data.join("images").join(SEEDED)).unwrap();
    write_stored(&data.join("images").join(SEEDED).join(&file), &png, k).unwrap();
    put(
        &format!("images/{SEEDED}/hashes.json"),
        &json!({ file: { "m": 1, "s": 1, "h": "0000000000000000" } }),
    );

    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, key(keyed)).unwrap());
    let dl = Downloads::start(lib.clone(), env(), start_dir.clone()).unwrap();
    Run {
        dl: Some(dl),
        lib,
        site,
        data,
        start_dir,
        key: key(keyed),
        jobs: Vec::new(),
        _rt: rt,
        _d: d,
    }
}

/// The five addresses, one after another.
fn main_run(keyed: bool) -> Run {
    let mut r = library(keyed);
    for p in ALL {
        r.download(p);
    }
    r
}

impl Run {
    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    fn download(&mut self, path: &'static str) {
        let id = self.dl().add(&[self.url(path)]).remove(0).unwrap().id;
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
        self.jobs.push((path, id));
    }

    /// The paged site is the same server under another name, so its profile is its own (a site's profile applies
    /// to all its addresses, and the page parameter would find nothing on the `/g/` galleries).
    fn url(&self, path: &str) -> String {
        if path.starts_with("/pictures/") {
            format!("http://localhost:{}{path}", self.site.port)
        } else {
            self.site.url(path)
        }
    }

    fn id(&self, path: &str) -> String {
        self.jobs.iter().find(|(p, _)| *p == path).unwrap().1.clone()
    }

    fn gallery_of(&self, path: &str) -> String {
        self.dl().job(&self.id(path)).unwrap().name.unwrap()
    }

    /// Requests for pictures and videos.
    fn media_hits(&self) -> usize {
        let hits = self.site.hits();
        hits.iter()
            .filter(|h| h.path_and_query.starts_with("/p/") || h.path_and_query.starts_with("/m/"))
            .count()
    }

    /// Every file under `dir`, recursively.
    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(Self::files(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    /// Every stored picture or video (set aside ones too) under `images/`.
    fn pictures_on_disk(&self) -> Vec<PathBuf> {
        let re = regex::Regex::new(r"^[a-f0-9]{12}\.[a-z0-9]{3,4}(\.deleted)?$").unwrap();
        Self::files(&self.data.join("images"))
            .into_iter()
            .filter(|p| re.is_match(&p.file_name().unwrap().to_string_lossy()))
            .collect()
    }
}

fn is_video(file: &str) -> bool {
    // stored names are lower case (`<12 hex>.<ext>`)
    std::path::Path::new(file)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("webm") || e.eq_ignore_ascii_case("mp4"))
}

// --- never a thumbnail ------------------------------------------------------------------------------

fn never_a_thumbnail(keyed: bool) {
    let r = main_run(keyed);
    r.lib.sync().unwrap();
    let small = r.gallery_of(SMALL);
    let mut saved = 0;
    for g in r.lib.galleries().unwrap() {
        // the 400 px gallery's full size is 400 (see near_copies_skipped for what it may keep)
        let full = if g.name == small { 400 } else { 800 };
        for p in r.lib.pictures(&g.name).unwrap() {
            if is_video(&p.file) {
                continue;
            }
            // landscape 800 × 600, portrait 800 × 1067: the full width, never the 120 px thumbnail
            assert_eq!(p.width, Some(full), "{}/{} keyed={keyed}", g.name, p.file);
            if g.name != small {
                saved += 1;
            }
        }
    }
    // 12 + 7 (paged) + 2 + 3 (one broken) + the seeded one
    assert_eq!(saved, 12 + 7 + 2 + 3 + 1, "keyed={keyed}");
    let hits = r.site.hits();
    assert!(
        !hits.iter().any(|h| h.path_and_query.contains("/images/thumbs/")),
        "a thumbnail was asked for"
    );
    let thumbs: Vec<Vec<u8>> = [("e2e", 12), ("p", 7), ("c", 3), ("broken", 4)]
        .iter()
        .flat_map(|&(seed, n)| (0..n).map(move |i| picture(seed, i, 120)))
        .collect();
    for f in r.pictures_on_disk() {
        let bytes = read_stored(&f, r.key.as_ref()).unwrap();
        assert!(!thumbs.contains(&bytes), "{} is a thumbnail", f.display());
    }
}

#[test]
fn e2e_never_a_thumbnail() {
    never_a_thumbnail(false);
    never_a_thumbnail(true);
}

// --- near-copies --------------------------------------------------------------------------------------

fn near_copies_skipped(keyed: bool) {
    let r = main_run(keyed);
    let small = r.dl().job(&r.id(SMALL)).unwrap();
    let big = r.dl().job(&r.id(BIG)).unwrap();
    assert_eq!(small.items.len(), 12);
    let big_gallery = big.name.clone().unwrap();
    let mut kept = 0;
    for item in &small.items {
        if item.status == ItemStatus::Similar {
            assert_eq!(item.similar.as_ref().unwrap().gallery, big_gallery);
            continue;
        }
        // The full size is stored converted to WebP, and the next job hashes that file, as the reference does. On
        // one of these pictures the vendored dHash port lands one bit past the threshold where the reference's
        // sharp lands on it (7 against 6, within the port's 2-bit tolerance): that one is kept. Anything further
        // off is a real miss.
        assert_eq!(item.status, ItemStatus::Saved, "{item:?}");
        let twin = big.items.iter().find(|b| b.item.offset == item.item.offset).unwrap();
        let stored = read_stored(
            &r.data
                .join("images")
                .join(&big_gallery)
                .join(twin.file.as_ref().unwrap()),
            r.key.as_ref(),
        )
        .unwrap();
        let hash = |b: &[u8]| u64::from_str_radix(&mezzotint_core::ports::dhash::dhash(b).unwrap(), 16).unwrap();
        let apart = (hash(&stored) ^ hash(&picture("e2e", item.item.offset, 400))).count_ones();
        assert_eq!(apart, 7, "offset {} keyed={keyed}", item.item.offset);
        kept += 1;
    }
    assert!(kept <= 1, "{kept} near-copies kept, keyed={keyed}");

    // the other way round: the small one first, then the full size sets each small copy aside
    let mut r = library(keyed);
    r.download(SMALL);
    r.download(BIG);
    let small = r.gallery_of(SMALL);
    let dir = r.data.join("images").join(&small);
    let record: Value =
        serde_json::from_slice(&read_stored(&dir.join("deleted.json"), r.key.as_ref()).unwrap()).unwrap();
    let record = record.as_object().unwrap();
    assert_eq!(record.len(), 12, "keyed={keyed}");
    for (file, at) in record {
        assert!(dir.join(format!("{file}.deleted")).exists(), "{file}");
        assert!(!dir.join(file).exists(), "{file}");
        assert!(at.as_f64().unwrap() > 0.0);
    }
    let big = r.dl().snapshot().into_iter().find(|s| s.id == r.id(BIG)).unwrap();
    assert_eq!((big.status, big.counts.saved), (JobStatus::Done, 12), "{big:?}");
}

#[test]
fn e2e_near_copies_skipped() {
    near_copies_skipped(false);
    near_copies_skipped(true);
}

// --- dedupe by address --------------------------------------------------------------------------------

#[test]
fn e2e_dedupe_by_address() {
    for keyed in [false, true] {
        let mut r = main_run(keyed);
        let before = r.media_hits();
        r.download(BIG);
        assert_eq!(r.media_hits(), before, "keyed={keyed}: a picture was asked for again");
    }
}

// --- reads back ------------------------------------------------------------------------------------------

/// What a download wrote lists back from the folder: every picture with its size (a video's is read when played),
/// where it came from, and the gallery's address.
fn reads_back(keyed: bool) {
    let r = main_run(keyed);
    r.lib.sync().unwrap();
    let ours = r.lib.galleries().unwrap();
    assert!(ours.len() >= 5, "{ours:?}");
    // the seeded gallery was put there by hand, not downloaded
    for g in ours.iter().filter(|g| g.name != SEEDED) {
        assert!(!g.sources.is_empty(), "{}", g.name);
        let pics = r.lib.pictures(&g.name).unwrap();
        assert_eq!(pics.len(), g.count, "{}", g.name);
        for p in &pics {
            let at = format!("{} {}, keyed={keyed}", g.name, p.file);
            assert!(p.bytes > 0 && p.src.is_some(), "{at}");
            if !is_video(&p.file) {
                assert!(p.width.is_some() && p.height.is_some(), "{at}");
            }
        }
    }
}

#[test]
fn e2e_reads_back() {
    reads_back(false);
    reads_back(true);
}

// --- sealed with a key --------------------------------------------------------------------------------

/// Every file M5 writes starts with the seal's magic; gallery folders are 10-character ids; no address or title in a
/// name.
fn check_sealed(r: &Run) {
    let own = r.data.join("stillroom");
    let mut files = Run::files(&r.data.join("images"));
    for dir in ["jobs", "partial", "archive"] {
        files.extend(Run::files(&own.join(dir)));
    }
    for f in ["cookies.json", "prefs.json"] {
        if own.join(f).exists() {
            files.push(own.join(f));
        }
    }
    assert!(own.join("cookies.json").exists(), "the rotated cookie was kept");
    assert!(files.iter().any(|f| f.ends_with("gallery.json")));
    for f in &files {
        let head = std::fs::read(f).unwrap();
        assert!(head.starts_with(SEALED_MAGIC), "{} isn't sealed", f.display());
    }

    let id = regex::Regex::new(r"^[a-z0-9]{10}$").unwrap();
    for e in std::fs::read_dir(r.data.join("images")).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        assert!(id.is_match(&name), "gallery folder {name}");
    }
    let mut words: Vec<String> = vec!["127.0.0.1".into(), "pictures".into(), "localhost".into()];
    for (path, id) in &r.jobs {
        words.extend(path.split('/').filter(|s| s.len() > 3).map(String::from));
        if let Some(name) = r.dl().job(id).unwrap().name
            && r.data.join("images").join(&name).exists()
            && let Some(t) = read_meta(r.lib.paths(), r.key.as_ref(), &name).unwrap().title
        {
            words.push(t);
        }
    }
    let all = Run::files(&r.data);
    for p in &all {
        let rel = p.strip_prefix(&r.data).unwrap().to_string_lossy().into_owned();
        for w in &words {
            assert!(!rel.contains(w.as_str()), "{rel} names {w}");
        }
    }
}

#[test]
fn e2e_keyed_all_sealed() {
    let r = main_run(true);
    check_sealed(&r);
    // a library where pictures were set aside: deleted.json and the .deleted files too
    let mut r = library(true);
    r.download(SMALL);
    r.download(BIG);
    assert!(
        Run::files(&r.data.join("images"))
            .iter()
            .any(|f| f.ends_with("deleted.json"))
    );
    check_sealed(&r);
}

// --- cookie values ------------------------------------------------------------------------------------

/// The engine run of `e2e_cookie_values_stay_in_the_jar`, in its own process so its stdout and stderr can be read.
/// Does nothing unless that test started it.
#[test]
#[ignore = "started by e2e_cookie_values_stay_in_the_jar"]
fn cookie_run() {
    let Ok(mode) = std::env::var("MEZZOTINT_E2E_COOKIE_RUN") else {
        return;
    };
    let keyed = mode == "keyed";
    let snapshot = |r: &Run| -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Run::files(&r.data.join("sessions"));
        files.push(r.start_dir.join("cookies.txt"));
        files
            .into_iter()
            .map(|f| (f.clone(), std::fs::read(&f).unwrap()))
            .collect()
    };
    let r = library(keyed);
    let before = snapshot(&r);
    let mut r = r;
    for p in ALL {
        r.download(p);
    }
    // the jar was used: the session's cookie and cookies.txt's went out
    let sent = r
        .site
        .hits()
        .iter()
        .filter_map(|h| h.header("cookie").map(String::from))
        .collect::<Vec<_>>();
    assert!(
        sent.iter().any(|c| c.contains("sid=") && c.contains("txt=")),
        "no cookie was sent"
    );

    let secrets = [SESSION_VALUE, SET_COOKIE_VALUE, TXT_VALUE];
    let mut texts: Vec<(String, String)> = Vec::new();
    for f in Run::files(&r.data.join("stillroom/jobs")) {
        let plain = read_stored(&f, r.key.as_ref()).unwrap();
        texts.push((format!("{f:?}"), String::from_utf8_lossy(&plain).into_owned()));
    }
    let prefs = r.data.join("stillroom/prefs.json");
    if prefs.exists() {
        let plain = read_stored(&prefs, r.key.as_ref()).unwrap();
        texts.push(("prefs.json".into(), String::from_utf8_lossy(&plain).into_owned()));
    }
    texts.push(("snapshot".into(), format!("{:?}", r.dl().snapshot())));
    for (_, id) in &r.jobs {
        // the whole job: its note, error and each picture's error
        texts.push((format!("job {id}"), format!("{:?}", r.dl().job(id))));
    }
    assert!(texts.iter().any(|(n, _)| n.contains(".json")), "no job file");
    for (name, text) in &texts {
        for s in secrets {
            assert!(!text.contains(s), "a cookie value is in {name}");
        }
    }
    r.dl.take().unwrap().shutdown();
    assert_eq!(snapshot(&r), before, "sessions/ or cookies.txt changed");
    println!("cookie_run done");
}

#[test]
fn e2e_cookie_values_stay_in_the_jar() {
    for mode in ["plain", "keyed"] {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "download_e2e::cookie_run",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("MEZZOTINT_E2E_COOKIE_RUN", mode)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        for s in [SESSION_VALUE, SET_COOKIE_VALUE, TXT_VALUE] {
            assert!(!text.contains(s), "{mode}: a cookie value was printed");
        }
        assert!(out.status.success(), "{mode}: {text}");
        assert!(
            text.contains("cookie_run done"),
            "{mode}: the run didn't happen: {text}"
        );
    }
}

// --- the reference's files ----------------------------------------------------------------------------

#[test]
fn e2e_reference_files_untouched() {
    for keyed in [false, true] {
        let r = library(keyed);
        let watched = |r: &Run| -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
            let mut files = vec![
                r.data.join("test-downloads.json"),
                r.data.join("profiles.json"),
                r.data.join("images").join(SEEDED).join("hashes.json"),
                r.start_dir.join("cookies.txt"),
            ];
            files.extend(Run::files(&r.data.join("sessions")));
            files
                .into_iter()
                .map(|f| {
                    let mtime = std::fs::metadata(&f).unwrap().modified().unwrap();
                    (f.clone(), std::fs::read(&f).unwrap(), mtime)
                })
                .collect()
        };
        let before = watched(&r);
        assert_eq!(before.len(), 5);
        let mut r = r;
        for p in ALL {
            r.download(p);
        }
        r.dl.take().unwrap().shutdown();
        assert_eq!(watched(&r), before, "keyed={keyed}");
    }
}

// --- the download archive -----------------------------------------------------------------------------

/// Three pictures; `ARC_MORE` lists the same three at the same addresses, then two more.
const ARC: &str = "/g/arc-3-800-0";
const ARC_MORE: &str = "/g/arc-5-800-0";
const ARC_FOUR: &str = "/g/arc-4-800-0";

/// Picture `i`'s full-size address on the fake site.
fn arc_picture(i: u32) -> String {
    format!("/p/arc-{i}-800-0.{}", ["jpeg", "png", "webp"][(i % 3) as usize])
}

const ARCHIVE_NOTE: &str = "saved before and deleted since; they stay deleted \
    (tick \"Fetch pictures I deleted before\" to fetch them)";

impl Run {
    fn add_with(&mut self, path: &'static str, o: AddOptions) -> String {
        let id = self.dl().add_with(&[self.url(path)], o).remove(0).unwrap().id;
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
        self.jobs.retain(|(p, _)| *p != path);
        self.jobs.push((path, id.clone()));
        id
    }

    fn status(&self, path: &str, offset: u32) -> ItemStatus {
        let job = self.dl().job(&self.id(path)).unwrap();
        job.items.iter().find(|i| i.item.offset == offset).unwrap().status
    }

    fn notes(&self, path: &str) -> Vec<String> {
        self.dl().job(&self.id(path)).unwrap().notes
    }

    /// `ARC` downloaded, its picture 1 set aside and its download record removed.
    fn arc_with_one_set_aside(keyed: bool) -> Run {
        let mut r = library(keyed);
        r.download(ARC);
        let job = r.dl().job(&r.id(ARC)).unwrap();
        assert!(job.items.iter().all(|i| i.status == ItemStatus::Saved), "{job:?}");
        let file = job.items[1].file.clone().unwrap();
        mezzotint_core::download::store::set_aside(&r.lib, &r.gallery_of(ARC), &file).unwrap();
        r.lib.sync().unwrap();
        assert!(r.dl().act(&r.id(ARC), Action::Remove));
        assert_eq!(r.site.hits_to(&arc_picture(1)).len(), 1);
        r
    }
}

fn archived_address_not_fetched(keyed: bool) {
    let mut r = Run::arc_with_one_set_aside(keyed);
    // the same address again: its gallery.json still lists the set-aside picture, so it counts as there (as before)
    r.download(ARC);
    assert_eq!(
        r.site.hits_to(&arc_picture(1)).len(),
        1,
        "keyed={keyed}: asked for again"
    );
    assert_eq!(r.status(ARC, 1), ItemStatus::Duplicate);

    // another gallery listing it: not in the library any more, so the archive keeps it back, with no request
    r.download(ARC_MORE);
    assert_eq!(
        r.site.hits_to(&arc_picture(1)).len(),
        1,
        "keyed={keyed}: asked for again"
    );
    assert_eq!(r.status(ARC_MORE, 1), ItemStatus::Removed);
    let notes = r.notes(ARC_MORE);
    assert!(notes.contains(&format!("1 picture was {ARCHIVE_NOTE}")), "{notes:?}");
    // the two it lacked are fetched
    assert_eq!(r.status(ARC_MORE, 3), ItemStatus::Saved);
    assert_eq!(r.status(ARC_MORE, 4), ItemStatus::Saved);

    // the whole gallery trashed, and the archive rebuilt from the library's gallery.json files alone
    let gallery = r.gallery_of(ARC);
    assert!(r.dl().act(&r.id(ARC), Action::Remove));
    r.dl.take().unwrap().shutdown();
    let images = r.data.join("images");
    std::fs::create_dir_all(images.join(".trash")).unwrap();
    std::fs::rename(
        images.join(&gallery),
        images.join(".trash").join(format!("1700000000000-{gallery}")),
    )
    .unwrap();
    std::fs::remove_dir_all(r.data.join("stillroom").join("archive")).unwrap();
    r.lib.sync().unwrap();
    r.dl = Some(Downloads::start(r.lib.clone(), env(), r.start_dir.clone()).unwrap());
    let before: Vec<usize> = (0..3).map(|i| r.site.hits_to(&arc_picture(i)).len()).collect();
    r.download(ARC);
    let after: Vec<usize> = (0..3).map(|i| r.site.hits_to(&arc_picture(i)).len()).collect();
    assert_eq!(after, before, "keyed={keyed}: a trashed picture was asked for");
    assert!((0..3).all(|i| r.status(ARC, i) == ItemStatus::Removed));
    let notes = r.notes(ARC);
    assert!(notes.contains(&format!("3 pictures were {ARCHIVE_NOTE}")), "{notes:?}");
    assert!(r.data.join("stillroom").join("archive").join("imported").exists());
}

#[test]
fn archived_address_not_fetched_plain() {
    archived_address_not_fetched(false);
}

#[test]
fn keyed_archive_e2e() {
    archived_address_not_fetched(true);
}

#[test]
fn ignore_once_fetches_again() {
    let mut r = Run::arc_with_one_set_aside(false);
    r.download(ARC_MORE);
    assert_eq!(r.status(ARC_MORE, 1), ItemStatus::Removed);
    // ticked off for this download: the one the archive kept back is fetched after all, and its note goes
    r.add_with(
        ARC_MORE,
        AddOptions {
            ignore_archive: true,
            ..AddOptions::default()
        },
    );
    assert_eq!(r.site.hits_to(&arc_picture(1)).len(), 2);
    assert_eq!(r.status(ARC_MORE, 1), ItemStatus::Saved);
    assert!(
        !r.dl().job(&r.id(ARC_MORE)).unwrap().ignore_archive,
        "the tick is for one download: cleared when its run ends"
    );
    assert!(!r.notes(ARC_MORE).iter().any(|n| n.ends_with(ARCHIVE_NOTE)));
    // the next plain download holding it doesn't fetch it again
    r.download(ARC_FOUR);
    assert_eq!(r.site.hits_to(&arc_picture(1)).len(), 2);
    assert!(!r.dl().job(&r.id(ARC_FOUR)).unwrap().ignore_archive);
}

/// A big download's size sample never asks for a picture the archive keeps back: "never asked for again" holds for
/// the probe too.
#[test]
fn size_sample_skips_archived() {
    let mut r = Run::arc_with_one_set_aside(false);
    r.download("/g/arc-20-800-0");
    assert_eq!(
        r.site.hits_to(&arc_picture(1)).len(),
        1,
        "the size sample asked for a deleted picture"
    );
    assert_eq!(r.status("/g/arc-20-800-0", 1), ItemStatus::Removed);
    // the sample still ran, on the next pictures
    assert_eq!(r.site.hits_to(&arc_picture(3)).len(), 2);
}

/// The archive's tick is for one download: a run that ends waiting on a bot check isn't over, so it keeps it.
#[test]
fn archive_tick_kept_across_bot_check() {
    let mut r = library(false);
    let id = r.add_with(
        "/b/tick-3-800-0",
        AddOptions {
            ignore_archive: true,
            ..AddOptions::default()
        },
    );
    let job = r.dl().job(&id).unwrap();
    assert!(job.bot_check.is_some(), "{job:?}");
    assert!(job.ignore_archive, "the tick went with the bot check");
}

/// A Stop (the panic key's pause among them) isn't the download's end: Resume carries on with the archive's tick.
#[test]
fn archive_tick_kept_across_stop() {
    let r = library(false);
    let id = r
        .dl()
        .add_with(
            &[r.url("/g/tickstop-20-800-200")],
            AddOptions {
                ignore_archive: true,
                ..AddOptions::default()
            },
        )
        .remove(0)
        .unwrap()
        .id;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !r.dl().snapshot().iter().any(|j| j.id == id && j.counts.saved >= 1) {
        assert!(std::time::Instant::now() < deadline, "nothing saved");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(r.dl().act(&id, Action::Stop));
    assert!(r.dl().wait_idle(Duration::from_secs(60)));
    let job = r.dl().job(&id).unwrap();
    assert_eq!(job.status, JobStatus::Stopped);
    assert!(job.ignore_archive, "the tick went with the Stop");
}

/// A job's end writes the pictures it saved to the archive on disk at once, not up to `FLUSH_EVERY` later, so a crash
/// right after can't lose them.
#[test]
fn archive_flushed_when_job_ends() {
    let mut r = library(false);
    r.download("/g/fa-3-800-0");
    r.download("/g/fb-3-800-0");
    let on_disk = mezzotint_core::download::archive::Archive::open(&r.lib).unwrap();
    let ids = mezzotint_core::download::archive::archive_ids([r.url("/p/fb-2-800-0.webp").as_str()]);
    assert!(on_disk.has_any(&ids, None), "the second job's pictures wait in memory");
}

/// A `gallery.json` the archive's import can't read is counted and said, not just dropped.
#[test]
fn import_skips_are_said() {
    let r = library(false);
    let bad = r.data.join("images").join("broken");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("gallery.json"), b"{ not json").unwrap();
    r.dl().shutdown();
    // no marker: the next start imports again
    let _ = std::fs::remove_dir_all(r.data.join("stillroom").join("archive"));
    let dl = Downloads::start(r.lib.clone(), env(), r.start_dir.clone()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while dl.start_notes().is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "no note about the broken gallery.json"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        dl.start_notes()[0].starts_with("1 gallery.json file couldn't be read"),
        "{:?}",
        dl.start_notes()
    );
    dl.shutdown();
}

#[test]
fn cross_gallery_link_still_wins() {
    let mut r = Run::arc_with_one_set_aside(false);
    r.download(ARC_MORE);
    // pictures 0 and 2 are in the library (gallery ARC): linked from there, as before, not kept back
    let job = r.dl().job(&r.id(ARC_MORE)).unwrap();
    for i in [0, 2] {
        let item = job.items.iter().find(|it| it.item.offset == i).unwrap();
        assert_eq!(item.status, ItemStatus::Similar, "{item:?}");
        assert_eq!(item.same_address, Some(true));
        assert_eq!(r.site.hits_to(&arc_picture(i)).len(), 1);
    }
}

/// Requests per picture address.
fn picture_hits(r: &Run, seed: &str) -> std::collections::BTreeMap<String, usize> {
    let mut hits = std::collections::BTreeMap::new();
    for h in r.site.hits() {
        if h.path_and_query.starts_with(&format!("/p/{seed}-")) {
            *hits.entry(h.path_and_query).or_default() += 1;
        }
    }
    hits
}

/// A plain download asks for each picture once. The only second request is the size sample a big download takes
/// before it starts (`sampleSizes`, as the reference: the first `SAMPLE` pictures' headers, for the "this download
/// is big" question), and a download under `WORTH_SAMPLING` pictures takes none.
#[test]
fn each_picture_requested_once() {
    for keyed in [false, true] {
        let mut r = library(keyed);
        r.download("/g/small-19-800-0");
        let small = picture_hits(&r, "small");
        assert_eq!(small.len(), 19, "keyed={keyed}: {small:?}");
        assert!(small.values().all(|n| *n == 1), "keyed={keyed}: {small:?}");
        r.download("/g/big-20-800-0");
        let big = picture_hits(&r, "big");
        assert_eq!(big.len(), 20, "keyed={keyed}: {big:?}");
        let sampled = mezzotint_core::download::job::SAMPLE;
        for (i, ext) in (0..20).map(|i| (i, ["jpeg", "png", "webp"][i % 3])) {
            let want = if i < sampled { 2 } else { 1 };
            assert_eq!(big[&format!("/p/big-{i}-800-0.{ext}")], want, "keyed={keyed}: {big:?}");
        }
    }
}
