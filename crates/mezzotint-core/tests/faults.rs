//! Faults (M32, decision 5): a full or failing disk, a file gone mid-read, a read-only library, damaged sealed files
//! and a flaky site. The rule each test holds: a clear error (an item or job error, a `LibraryError`, never a panic),
//! nothing lost (what the faulting step didn't touch is byte for byte as it was) and never a half-written library
//! (no temp file left in `images/`, every `gallery.json` parses, the library opens and Verify passes after).
#![allow(clippy::unwrap_used)]

use crate::common;
use mezzotint_core::download::job::ItemStatus;
use mezzotint_core::download::queue::{Action, Downloads, Env};
use mezzotint_core::fsio::{Fault, Faults, Op};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::stored::{StoredError, read_stored, write_stored};
use mezzotint_core::thumbs::Size;
use mezzotint_core::verify::{Problem, Progress};
use mezzotint_fake_site::{Fault as SiteFault, Site, start};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const GALLERY: &str = "/g/faults-6-800-0";

fn no_env(_: &str) -> Option<String> {
    None
}

/// Every file under `dir` with its bytes.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(tree(&p));
        } else {
            out.insert(p.clone(), std::fs::read(&p).unwrap());
        }
    }
    out
}

/// No half-written file in `images/`, every `gallery.json` parses, and the library opens and verifies clean.
fn whole(data: &Path, key: Option<&str>) {
    for (path, bytes) in tree(&data.join("images")) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            !name.to_ascii_lowercase().ends_with(".tmp"),
            "a temp file left: {}",
            path.display()
        );
        if name == "gallery.json" {
            let k = key.map(|k| Key::parse(k).unwrap());
            let plain = mezzotint_core::stored::open_stored(bytes, k.as_ref()).unwrap();
            serde_json::from_slice::<serde_json::Value>(&plain).unwrap();
        }
    }
    let lib = OpenLibrary::open(data.to_path_buf(), &no_env, key.map(|k| Key::parse(k).unwrap())).unwrap();
    lib.sync().unwrap();
    let damaged = lib.verify(&Progress::default()).unwrap().unwrap();
    assert!(damaged.is_empty(), "{damaged:?}");
}

/// The I/O error's kind under a library error, as the window would word it.
fn io_kind(e: &LibraryError) -> Option<std::io::ErrorKind> {
    match e {
        LibraryError::Io(e) | LibraryError::Stored(StoredError::Io(e)) => Some(e.kind()),
        _ => None,
    }
}

struct Engine {
    dl: Option<Arc<Downloads>>,
    site: Site,
    data: PathBuf,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

impl Engine {
    /// A plain library with a gallery of its own (`keep`), the engine on it and the fake site.
    fn new() -> Engine {
        mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let site = rt.block_on(start("127.0.0.1"));
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images/keep")).unwrap();
        let mut png = Vec::new();
        image::RgbImage::from_pixel(64, 48, image::Rgb([40, 90, 160]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let name = format!("{}.png", mezzotint_core::key::content_id(&png, None));
        std::fs::write(data.join("images/keep").join(name), png).unwrap();
        std::fs::write(
            data.join("images/keep/gallery.json"),
            r#"{"title":"Keep","sources":[],"files":[]}"#,
        )
        .unwrap();
        let settings = json!({ "pageDelayMs": 20, "imageDelayMs": 5 });
        write_stored(&data.join("test-downloads.json"), settings.to_string().as_bytes(), None).unwrap();
        let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
        let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
        let dl = Downloads::start(lib, &env).unwrap();
        Engine {
            dl: Some(dl),
            site,
            data,
            _rt: rt,
            _d: d,
        }
    }

    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    /// Adds `path` and waits for the engine to settle; the job's id.
    fn download(&self, path: &str) -> String {
        let id = self.dl().add(&[self.site.url(path)]).remove(0).unwrap().id;
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
        id
    }

    fn retry(&self, id: &str) {
        assert!(self.dl().act(id, Action::Retry));
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
    }

    fn statuses(&self, id: &str) -> Vec<ItemStatus> {
        self.dl().job(id).unwrap().items.iter().map(|i| i.status).collect()
    }

    /// Stops the engine, so the library can be opened and checked on its own.
    fn stop(&mut self) {
        if let Some(dl) = self.dl.take() {
            dl.shutdown();
        }
    }
}

/// The disk fills after the first few writes of a download: the pictures that couldn't be stored fail with a
/// plain error, the library's own gallery is untouched, nothing half-written is left, and once there is room a
/// retry brings every picture.
#[test]
fn full_disk_mid_download_loses_nothing() {
    let mut e = Engine::new();
    let keep = tree(&e.data.join("images/keep"));
    let faults = Faults::under(&e.data.join("images"));
    faults.add(&[Op::Open, Op::Write, Op::Link, Op::Rename], 2, None, Fault::Full);
    let id = e.download(GALLERY);
    assert!(faults.hits()[0] > 0, "the disk never filled");
    let job = e.dl().job(&id).unwrap();
    let failed: Vec<_> = job.items.iter().filter(|i| i.status == ItemStatus::Failed).collect();
    assert!(
        !failed.is_empty() || job.error.is_some(),
        "a full disk is an error: {job:?}"
    );
    for i in &failed {
        assert!(i.error.as_deref().is_some_and(|m| !m.is_empty()), "{i:?}");
    }
    assert_eq!(
        tree(&e.data.join("images/keep")),
        keep,
        "the library's own gallery changed"
    );
    faults.clear();
    e.retry(&id);
    let saved = e.statuses(&id).iter().filter(|s| **s == ItemStatus::Saved).count();
    assert_eq!(saved, 6, "{:?}", e.statuses(&id));
    e.stop();
    whole(&e.data, None);
}

/// A mount that refuses hard links (a FUSE or portal mount answers EXDEV, a drive without links EPERM or ENOTSUP):
/// every picture is still saved, moved in instead of linked, with no temp file left (ADR 0026).
#[test]
fn save_falls_back_when_link_refused() {
    use rustix::io::Errno;
    let mut e = Engine::new();
    let faults = Faults::under(&e.data.join("images"));
    for errno in [Errno::XDEV, Errno::PERM, Errno::NOTSUP] {
        faults.add(&[Op::Link], 0, Some(2), Fault::Errno(errno.raw_os_error()));
    }
    let id = e.download(GALLERY);
    assert_eq!(faults.hits(), [2, 2, 2], "every refusal was met");
    let saved = e.statuses(&id).iter().filter(|s| **s == ItemStatus::Saved).count();
    assert_eq!(saved, 6, "{:?}", e.statuses(&id));
    e.stop();
    whole(&e.data, None);
}

/// A picture removed between its listing and its thumbnail's read: a `NotFound` error, no thumbnail written, and
/// the rest of the library as it was.
#[test]
fn vanishing_picture_mid_thumbnail() {
    let d = tempfile::tempdir().unwrap();
    common::fixture_library("plain", d.path());
    let lib = OpenLibrary::open(d.path().to_path_buf(), &no_env, None).unwrap();
    lib.sync().unwrap();
    let picture = lib.pictures("alpha").unwrap().remove(0).file;
    let before = tree(&d.path().join("images/beta"));
    let faults = Faults::under(&d.path().join("images/alpha"));
    faults.add(&[Op::Read], 0, Some(1), Fault::Vanish);
    let err = lib.thumbnail("alpha", &picture, Size::Normal).unwrap_err();
    assert_eq!(faults.hits(), [1]);
    assert!(io_kind(&err) == Some(std::io::ErrorKind::NotFound), "{err:?}");
    assert!(!d.path().join("thumbs/alpha").join(&picture).exists());
    assert_eq!(tree(&d.path().join("images/beta")), before);
    // a picture gone is the owner's business, not damage: the library still opens and its pictures list
    drop(lib);
    let lib = OpenLibrary::open(d.path().to_path_buf(), &no_env, None).unwrap();
    lib.sync().unwrap();
    assert!(lib.pictures("alpha").unwrap().iter().all(|p| p.file != picture));
}

/// A slow disk only slows: the write completes, whole.
#[test]
fn slow_disk_still_writes_whole() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("gallery.json");
    let faults = Faults::under(d.path());
    faults.add(&[Op::Rename], 0, None, Fault::Slow(Duration::from_millis(50)));
    let t = std::time::Instant::now();
    write_stored(&path, b"{}", None).unwrap();
    assert!(t.elapsed() >= Duration::from_millis(50));
    assert_eq!(std::fs::read(&path).unwrap(), b"{}");
    assert_eq!(faults.hits(), [1]);
}

/// An I/O error mid-write leaves the old file as it was and no temp file beside it.
#[test]
fn io_error_keeps_the_old_file() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("starred.json");
    write_stored(&path, b"[\"old\"]", None).unwrap();
    let faults = Faults::under(d.path());
    faults.add(&[Op::Write], 0, Some(1), Fault::Io);
    let err = write_stored(&path, b"[\"new\"]", None).unwrap_err();
    assert!(
        matches!(&err, StoredError::Io(e) if e.raw_os_error().is_some()),
        "{err:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"[\"old\"]");
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1, "a temp file left");
}

/// A gallery folder made read-only (real permissions, not the seam): starring in it fails with a plain error and
/// writes nothing; once writable again it works. Skipped as root, which permissions don't stop.
#[cfg(unix)]
#[test]
fn read_only_library_refuses_cleanly() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    common::fixture_library("plain", d.path());
    let lib = OpenLibrary::open(d.path().to_path_buf(), &no_env, None).unwrap();
    lib.sync().unwrap();
    let dir = d.path().join("images/alpha");
    let picture = lib.pictures("alpha").unwrap().remove(0).file;
    let before = tree(&dir);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(dir.join(".probe"), b"").is_ok() {
        std::fs::remove_file(dir.join(".probe")).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!("skipped: running as root, which a read-only folder doesn't stop");
        return;
    }
    let starred = lib
        .pictures("alpha")
        .unwrap()
        .iter()
        .find(|p| p.file == picture)
        .unwrap()
        .starred;
    let err = lib.set_starred("alpha", &picture, !starred).unwrap_err();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(io_kind(&err) == Some(std::io::ErrorKind::PermissionDenied), "{err:?}");
    assert_eq!(tree(&dir), before, "a refused write changed the folder");
    lib.set_starred("alpha", &picture, !starred).unwrap();
    whole(d.path(), None);
}

/// How a sealed file can be damaged on disk.
const DAMAGE: [&str; 5] = ["truncated", "flipped tag", "wrong magic", "empty", "another key"];

fn damage(bytes: &[u8], how: &str, key: &Key) -> Vec<u8> {
    let mut b = bytes.to_vec();
    match how {
        "truncated" => b.truncate(b.len() - 7),
        "flipped tag" => *b.last_mut().unwrap() ^= 0x01,
        "wrong magic" => b[0] ^= 0x20,
        "empty" => b.clear(),
        "another key" => {
            let plain = mezzotint_core::stored::open_stored(b, Some(key)).unwrap();
            b = mezzotint_core::sealed::seal(&plain, &[9; 32]);
        }
        _ => unreachable!(),
    }
    b
}

/// Each damage on each sealed file of a keyed gallery: a read is an error, never a default, and Verify names the
/// file; the rest of the library still opens.
#[test]
fn damaged_sealed_files_are_errors() {
    let key = Key::parse(K1).unwrap();
    let probe = tempfile::tempdir().unwrap();
    common::fixture_library("keyed", probe.path());
    let gallery = "eod6s3b9y2";
    let files: Vec<String> = std::fs::read_dir(probe.path().join("images").join(gallery))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.ends_with(".deleted"))
        .collect();
    assert!(files.len() >= 8, "{files:?}");
    for file in &files {
        for how in DAMAGE {
            let d = tempfile::tempdir().unwrap();
            common::fixture_library("keyed", d.path());
            let path = d.path().join("images").join(gallery).join(file);
            let bytes = std::fs::read(&path).unwrap();
            std::fs::write(&path, damage(&bytes, how, &key)).unwrap();
            if matches!(how, "truncated" | "flipped tag" | "another key") {
                let err = read_stored(&path, Some(&key)).unwrap_err();
                assert!(matches!(err, StoredError::Unseal(_)), "{file} {how}: {err:?}");
            }
            let lib = OpenLibrary::open(d.path().to_path_buf(), &no_env, Some(Key::parse(K1).unwrap())).unwrap();
            let _ = lib.sync();
            let damaged = lib.verify(&Progress::default()).unwrap().unwrap();
            let named = damaged.iter().find(|x| x.file.ends_with(file.as_str()));
            let named = named.unwrap_or_else(|| panic!("{file} {how}: not named in {damaged:?}"));
            let want: &[Problem] = match how {
                "wrong magic" | "empty" => &[Problem::NotSealed],
                _ => &[Problem::WontOpen],
            };
            assert!(want.contains(&named.problem), "{file} {how}: {:?}", named.problem);
        }
    }
}

/// The site drops the connection for a picture twice: the engine retries and saves it.
#[test]
fn fake_site_drop_retries() {
    let mut e = Engine::new();
    e.site.fault("/p/faults-1-", SiteFault::Drop, Some(2));
    let id = e.download(GALLERY);
    let hits = e
        .site
        .hits()
        .iter()
        .filter(|h| h.path_and_query.starts_with("/p/faults-1-"))
        .count();
    assert!(hits >= 3, "{hits} requests for the dropped picture");
    let statuses = e.statuses(&id);
    assert_eq!(
        statuses.iter().filter(|s| **s == ItemStatus::Saved).count(),
        6,
        "{statuses:?}"
    );
    e.stop();
    whole(&e.data, None);
}

/// A picture that trickles slower than the idle timeout lets through fails as timed out, never hangs; one in time
/// arrives whole.
#[test]
fn fake_site_trickle_times_out() {
    use mezzotint_core::download::Kind;
    use mezzotint_core::download::net::{Net, NetConfig, NetError, Timeouts};
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let site = start("127.0.0.1").await;
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("images")).unwrap();
        let lib = OpenLibrary::open(d.path().to_path_buf(), &no_env, None).unwrap();
        let settings = mezzotint_core::download::settings::read_settings(lib.paths(), None).unwrap();
        let jar = Arc::new(mezzotint_core::download::cookies::load(&lib).unwrap());
        let net = Net::new(NetConfig {
            allow: |_| true,
            // short clocks, but wide of both trickles below: under a full test run the fake site's thread can be
            // starved for hundreds of milliseconds, and at 300 ms the steady trickle sometimes timed out
            timeouts: Timeouts {
                headers: Duration::from_secs(2),
                idle: Duration::from_secs(1),
            },
            settings: Arc::new(std::sync::RwLock::new(settings)),
            own_pace: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
            jar,
            random: || 0.5,
        })
        .unwrap();
        let stop = mezzotint_core::download::Stop::new();
        let read = |path: String| {
            let (net, stop) = (&net, &stop);
            async move {
                let mut r = net.polite_get(&path, Kind::Image, stop, &[], true).await?;
                let mut n = 0;
                while let Some(c) = r.chunk(stop).await? {
                    n += c.len();
                }
                Ok::<usize, NetError>(n)
            }
        };
        site.fault(
            "/p/slow-0-",
            SiteFault::Trickle {
                bytes: 2048,
                every: Duration::from_secs(3),
            },
            None,
        );
        let t = std::time::Instant::now();
        let err = read(site.url("/p/slow-0-800-0.png")).await.unwrap_err();
        assert!(matches!(err, NetError::Timeout { .. }), "{err:?}");
        assert!(t.elapsed() < Duration::from_secs(5));
        site.fault(
            "/p/quick-0-",
            SiteFault::Trickle {
                bytes: 4096,
                every: Duration::from_millis(20),
            },
            Some(1),
        );
        let trickled = read(site.url("/p/quick-0-800-0.png")).await.unwrap();
        assert!(trickled > 0);
        assert_eq!(
            trickled,
            read(site.url("/p/quick-0-800-0.png")).await.unwrap(),
            "cut short"
        );
    });
}

/// The site resets the connection mid-body (and answers 503 with Retry-After, then garbage, once each): no cut-off
/// picture lands in the gallery, and the retry brings it whole.
#[test]
fn reset_mid_body_leaves_no_partial() {
    let mut e = Engine::new();
    e.site.fault("/p/faults-2-", SiteFault::ResetAfter(1000), Some(1));
    e.site.fault(
        "/p/faults-3-",
        SiteFault::Status {
            code: 503,
            retry_after: Some("1".into()),
        },
        Some(1),
    );
    e.site.fault("/p/faults-4-", SiteFault::Garbage, Some(1));
    e.site
        .fault("/p/faults-5-", SiteFault::StallFor(Duration::from_millis(200)), Some(1));
    let id = e.download(GALLERY);
    let mut statuses = e.statuses(&id);
    if statuses.contains(&ItemStatus::Failed) {
        e.retry(&id);
        statuses = e.statuses(&id);
    }
    assert_eq!(
        statuses.iter().filter(|s| **s == ItemStatus::Saved).count(),
        6,
        "{statuses:?}"
    );
    e.stop();
    let data = &e.data;
    // every stored picture is whole: its content id is its name (Verify), and there are six
    whole(data, None);
    let job_gallery: Vec<_> = tree(&data.join("images"))
        .into_keys()
        .filter(|p| !p.starts_with(data.join("images/keep")))
        .filter(|p| mezzotint_core::gallery::picture_name(&p.file_name().unwrap().to_string_lossy()))
        .collect();
    assert_eq!(job_gallery.len(), 6, "{job_gallery:?}");
}

/// `test-hooks` (the faults) is turned on only from `[dev-dependencies]` and mezzotint-app's test-only
/// `test-support` (`pace_knob_test_only` reads the manifests); here, everything that can fault in `fsio.rs` is behind
/// it, and the shipped build's check does nothing.
#[test]
fn fsio_faults_test_only() {
    let src = std::fs::read_to_string(common::root().join("crates/mezzotint-core/src/fsio.rs")).unwrap();
    let lines: Vec<&str> = src.lines().collect();
    let gate = "#[cfg(feature = \"test-hooks\")]";
    for (i, l) in lines.iter().enumerate() {
        let item = l.starts_with("mod faults")
            || l.starts_with("pub use faults")
            || l.starts_with("use faults")
            || l.contains("std::thread::sleep")
            || (l.contains("remove_file") && !l.starts_with("pub fn remove_file"));
        if item && !l.starts_with("    ") {
            assert_eq!(lines[i - 1], gate, "line {}: {l}", i + 1);
        }
    }
    let shipped = src
        .find("#[cfg(not(feature = \"test-hooks\"))]\n#[inline(always)]")
        .unwrap();
    let body = &src[shipped..];
    let body = &body[body.find("fn check").unwrap()..];
    assert!(
        body.starts_with("fn check(_op: Op, _path: &Path) -> io::Result<()> {\n    Ok(())\n}"),
        "{body}"
    );
    // the faults module is the last thing in the file, all under the gate
    let module = src.find(&format!("{gate}\nmod faults {{")).unwrap();
    assert!(src[module..].trim_end().ends_with('}'));
}

/// The library's writers make no write of their own: every create, write, rename, link, copy and folder goes
/// through `fsio`, so a fault reaches them all.
#[test]
fn fsio_is_the_only_writer() {
    let writers = [
        "stored.rs",
        "download/store.rs",
        "download/cookies.rs",
        "download/fetch.rs",
        "regroup.rs",
        "trash.rs",
        "organise.rs",
        "thumbs.rs",
    ];
    let forbidden = regex::Regex::new(
        r"std::fs::(write|rename|hard_link|create_dir|create_dir_all|copy)\(|File::create\(|OpenOptions::new\(\)[^;]*?\.open\(",
    )
    .unwrap();
    for w in writers {
        let src = std::fs::read_to_string(common::root().join("crates/mezzotint-core/src").join(w)).unwrap();
        // the file's own unit tests set up their folders directly
        let code = src.split("#[cfg(test)]\nmod tests").next().unwrap();
        if let Some(m) = forbidden.find(code) {
            panic!("{w} writes around fsio: {}", m.as_str());
        }
    }
    // Start over (ADR 0028) removes only through fsio too: `remove_file` and `remove_dir`, so faults reach them
    let removals = regex::Regex::new(r"std::fs::remove_(file|dir|dir_all)\(").unwrap();
    // the purge and Delete now (ADR 0029) too
    let src = std::fs::read_to_string(common::root().join("crates/mezzotint-core/src/trash.rs")).unwrap();
    let code = src.split("#[cfg(test)]\nmod tests").next().unwrap();
    assert!(!removals.is_match(code), "trash.rs removes around fsio");
    let src = std::fs::read_to_string(common::root().join("crates/mezzotint-core/src/start_over.rs")).unwrap();
    assert!(!forbidden.is_match(&src), "start_over.rs writes around fsio");
    assert!(!removals.is_match(&src), "start_over.rs removes around fsio");
}

/// Every I/O error an owner can meet reads in plain words: no system code, and the common ones named.
#[test]
fn io_words_are_plain() {
    use mezzotint_core::paths::io_words;
    use std::io::{Error, ErrorKind};
    for (e, want) in [
        (Error::from_raw_os_error(28), "the disk is full"),
        (Error::from(ErrorKind::PermissionDenied), "isn't allowed"),
        (Error::from(ErrorKind::NotFound), "isn't there"),
        (Error::from_raw_os_error(5), "the drive couldn't read or write"),
        (Error::from_raw_os_error(30), "read-only"),
        (Error::other("Odd thing"), "odd thing"),
    ] {
        let words = io_words(&e);
        assert!(words.contains(want), "{e}: {words}");
        assert!(!words.contains("os error"), "{words}");
    }
    // the library's own errors carry them
    let e = LibraryError::from(Error::from_raw_os_error(28));
    assert_eq!(e.to_string(), "the disk is full");
    let e = StoredError::from(Error::from(ErrorKind::PermissionDenied));
    assert!(!e.to_string().contains("os error"));
}

/// A removal failing partway through Delete now (ADR 0029) leaves no half state the owner sees: a picture whose
/// removal failed is still in the Trash with its time (restorable), and a gallery entry cut off mid-way is already
/// out of the Trash's list, renamed for removal, and the next purge finishes it.
#[test]
fn delete_now_fault_leaves_no_half_state() {
    use mezzotint_core::trash::TrashPick;
    let d = tempfile::tempdir().unwrap();
    common::fixture_library("plain", d.path());
    let lib = OpenLibrary::open(d.path().to_path_buf(), &no_env, None).unwrap();
    lib.sync().unwrap();
    let picture = lib.pictures("alpha").unwrap().remove(0).file;
    lib.set_aside("alpha", std::slice::from_ref(&picture), 1_800_000_000_000)
        .unwrap();
    let entry = lib.trash_gallery("beta", 1_800_000_000_000).unwrap();
    let faults = Faults::under(&d.path().join("images"));
    // the picture's removal fails; then the gallery's second removal (one file in, the entry already renamed)
    faults.add(&[Op::Remove], 0, Some(1), Fault::Io);
    faults.add(&[Op::Remove], 2, Some(1), Fault::Io);
    let pick = TrashPick {
        galleries: vec![entry.clone()],
        pictures: vec![("alpha".into(), picture.clone())],
    };
    let report = lib.delete_now(&pick, 1_800_000_000_000).unwrap();
    assert_eq!(
        (report.pictures, report.galleries, report.skipped),
        (0, 0, 2),
        "{report:?}"
    );
    faults.clear();
    let list = lib.trash().unwrap();
    assert!(
        list.pictures.iter().any(|p| p.file == picture && p.at_ms.is_some()),
        "still restorable"
    );
    assert!(
        list.galleries.iter().all(|g| g.name != "beta"),
        "the cut-off entry isn't listed"
    );
    assert_eq!(lib.restore("alpha", std::slice::from_ref(&picture)).unwrap(), [picture]);
    let cut = d.path().join("images/.trash").join(format!(".purging-{entry}"));
    assert!(cut.is_dir(), "renamed for removal");
    let report = lib.purge(1_800_000_000_000, &std::sync::atomic::AtomicBool::new(false));
    assert!(report.galleries >= 1, "{report:?}");
    assert!(!cut.exists(), "the next purge finishes it");
}

/// A disk that fails at any write of an import carrying sidecars (the pictures, `gallery.json`, then the carried
/// tags, note, ratings and stars) leaves no loose file: every gallery folder in the library has its `gallery.json`,
/// nothing half-written, and the library opens and verifies.
#[test]
fn import_io_error_with_sidecars() {
    use mezzotint_core::import::{Mode, plan_import};
    use mezzotint_core::sidecars::{GalleryCarried, PictureCarried, write_gallery_xmp, write_picture_xmp};
    // 27 writes in all: up to 11 the pictures and gallery.json, 12 to 26 the carried files; 27 none (all whole)
    for skip in 0..=27 {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images")).unwrap();
        let src = d.path().join("Trip");
        std::fs::create_dir_all(&src).unwrap();
        for i in 0..3u8 {
            std::fs::write(src.join(format!("{i}.png")), common::ways_in::shade_png(40 + i * 20)).unwrap();
            let carried = PictureCarried {
                tags: vec![format!("tag{i}")],
                rating: 2,
                starred: true,
                source: None,
            };
            std::fs::write(src.join(format!("{i}.png.xmp")), write_picture_xmp(&carried).unwrap()).unwrap();
        }
        let gallery = GalleryCarried {
            tags: vec!["trip".into()],
            note: Some("A note.".into()),
            rating: 3,
            ..GalleryCarried::default()
        };
        std::fs::write(src.join("gallery.xmp"), write_gallery_xmp(&gallery)).unwrap();
        let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
        let plan = plan_import(&src).unwrap();
        let faults = Faults::under(&data);
        faults.add(&[Op::Open, Op::Write, Op::Rename, Op::Link], skip, None, Fault::Io);
        let got = lib.import(&plan, Mode::Copy, true, &Progress::default());
        let hit = faults.hits()[0];
        faults.clear();
        assert_eq!(
            hit > 0,
            skip < 27,
            "{skip}: the fault lands on each write, and there are 27"
        );
        if skip == 27 {
            assert!(
                got.as_ref().is_ok_and(|r| r.error.is_none() && r.carried == 3),
                "{got:?}"
            );
        }
        if let Ok(r) = &got {
            assert!(r.error.is_some() || r.made.len() == 1, "{skip}: {r:?}");
        }
        drop(lib);
        for e in std::fs::read_dir(data.join("images")).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() && !name.starts_with('.') {
                assert!(
                    e.path().join("gallery.json").exists(),
                    "{skip}: {name} is a loose folder"
                );
            }
        }
        whole(&data, None);
    }
}

/// A landing of carried tags that fails (a disk fault at its first write) still leaves the gallery made, listed for
/// the import's undo, and the rules hear of it; nothing carried is counted.
#[test]
fn failed_landing_still_publishes() {
    use mezzotint_core::import::{Mode, plan_import};
    use mezzotint_core::rules::events::{Bus, Event};
    use mezzotint_core::sidecars::{GalleryCarried, write_gallery_xmp};
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let src = d.path().join("Trip");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), common::ways_in::shade_png(70)).unwrap();
    let gallery = GalleryCarried {
        tags: vec!["trip".into()],
        ..GalleryCarried::default()
    };
    std::fs::write(src.join("gallery.xmp"), write_gallery_xmp(&gallery)).unwrap();
    let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
    let bus = Arc::new(Bus::new());
    lib.set_rules_bus(Some(bus.clone()));
    let plan = plan_import(&src).unwrap();
    let faults = Faults::under(&data);
    // the picture and gallery.json take the first writes; tags.json's open is where it fails
    faults.add(&[Op::Open, Op::Write, Op::Rename, Op::Link], 6, None, Fault::Io);
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    faults.clear();
    assert!(r.error.is_some(), "{r:?}");
    assert_eq!((r.made.len(), r.carried), (1, 0), "{r:?}");
    assert!(matches!(&bus.drain()[..], [Event::GalleryAdded { gallery, .. }] if *gallery == r.made[0]));
}
