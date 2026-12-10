//! Repair a gallery (ADR 0018): one ordinary job per source into the same gallery, on the polite lanes. Failed
//! pictures and pictures lost on disk are fetched again; a picture set aside stays away; a gallery in use, in the
//! Trash or with no source is refused.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::job::{ItemStatus, Job, JobStatus};
use mezzotint_core::download::queue::{Downloads, Env, REPAIR_IN_TRASH, REPAIR_IN_USE, REPAIR_NO_SOURCE, Repaired};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn no_env(_: &str) -> Option<String> {
    None
}

struct E {
    dl: Arc<Downloads>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    _rt: tokio::runtime::Runtime,
    d: tempfile::TempDir,
}

fn engine(settings: &Value) -> E {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    write_stored(&data.join("test-downloads.json"), settings.to_string().as_bytes(), None).unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), env, d.path().to_path_buf()).unwrap();
    E {
        dl,
        lib,
        site,
        data,
        _rt: rt,
        d,
    }
}

fn fast() -> Value {
    json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "minFreeMB": 0 })
}

impl E {
    fn idle(&self) {
        assert!(self.dl.wait_idle(Duration::from_secs(60)), "{:?}", self.dl.snapshot());
    }

    fn download(&self, path: &str) -> Job {
        let id = self.dl.add(&[self.site.url(path)]).remove(0).unwrap().id;
        self.idle();
        self.dl.job(&id).unwrap()
    }

    fn dir(&self, job: &Job) -> PathBuf {
        self.data.join("images").join(job.name.as_ref().unwrap())
    }

    fn picture_hits(&self, seed: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .site
            .hits()
            .into_iter()
            .map(|h| h.path_and_query)
            .filter(|p| p.starts_with(&format!("/p/{seed}-")))
            .collect();
        v.sort();
        v
    }
}

fn file(job: &Job, offset: u32) -> String {
    job.items
        .iter()
        .find(|i| i.item.offset == offset)
        .unwrap()
        .file
        .clone()
        .unwrap()
}

fn pic(seed: &str, i: u32) -> String {
    format!("/p/{seed}-{i}-800-0.{}", ["jpeg", "png", "webp"][(i % 3) as usize])
}

fn on_disk(dir: &Path, file: &str) -> bool {
    dir.join(file).exists()
}

#[test]
fn repair_fetches_missing() {
    let e = engine(&fast());
    e.site.set(|k| k.missing_once = vec![pic("rep", 1)]);
    let job = e.download("/g/rep-4-800-0");
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    let failed: Vec<u32> = job
        .items
        .iter()
        .filter(|i| i.status == ItemStatus::Failed)
        .map(|i| i.item.offset)
        .collect();
    assert_eq!(failed, [1], "{job:?}");
    // a picture removed by hand, with no `.deleted` copy: lost
    let dir = e.dir(&job);
    let lost = file(&job, 2);
    std::fs::remove_file(dir.join(&lost)).unwrap();
    let before = e.picture_hits("rep");

    // it says how many lost pictures it fetches again: the failed one isn't lost, the removed one is
    assert_eq!(
        e.dl.repair(job.name.as_ref().unwrap()),
        Ok(Repaired { downloads: 1, lost: 1 })
    );
    let snap = e.dl.snapshot();
    assert!(snap.iter().any(|s| s.repair), "the card says Repair: {snap:?}");
    e.idle();
    let after = e.picture_hits("rep");
    let mut fetched: Vec<String> = after.clone();
    for b in &before {
        let at = fetched.iter().position(|x| x == b).unwrap();
        fetched.remove(at);
    }
    assert_eq!(
        fetched,
        [pic("rep", 1), pic("rep", 2)],
        "exactly the failed one and the lost one"
    );
    let job = e.dl.job(&job.id).unwrap();
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert!(job.items.iter().all(|i| i.status == ItemStatus::Saved), "{job:?}");
    assert!(on_disk(&dir, &lost), "the lost picture is back under its name");
    assert!(job.refetch.is_empty(), "the archive's pass is for this run only");
}

#[test]
fn repair_respects_set_aside() {
    let e = engine(&fast());
    let job = e.download("/g/aside-3-800-0");
    let name = job.name.clone().unwrap();
    let dir = e.dir(&job);
    let aside = file(&job, 0);
    e.lib
        .set_aside(&name, std::slice::from_ref(&aside), 1_800_000_000_000)
        .unwrap();
    let before = e.picture_hits("aside");

    assert_eq!(e.dl.repair(&name), Ok(Repaired { downloads: 1, lost: 0 }));
    e.idle();
    assert_eq!(e.picture_hits("aside"), before, "nothing fetched again");
    assert!(!on_disk(&dir, &aside), "set aside stays aside");
    assert!(on_disk(&dir, &format!("{aside}.deleted")));
    // and never removes a picture
    for off in 1..3 {
        assert!(on_disk(&dir, &file(&job, off)));
    }
}

#[test]
fn repair_refused() {
    // a download waiting for the owner's yes (a big one) is in use
    let e =
        engine(&json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "minFreeMB": 0, "confirmPictures": 2 }));
    let job = e.download("/g/big-3-800-0");
    let name = job.name.clone().unwrap();
    assert_eq!(e.dl.repair(&name), Err(REPAIR_IN_USE.into()), "{job:?}");
    assert!(e.dl.repair_busy(&name));

    let e = engine(&fast());
    let job = e.download("/g/gone-2-800-0");
    let name = job.name.clone().unwrap();
    e.lib.trash_gallery(&name, 1_800_000_000_000).unwrap();
    assert_eq!(e.dl.repair(&name), Err(REPAIR_IN_TRASH.into()));

    // a gallery made by hand: no source address
    std::fs::create_dir_all(e.data.join("images/mine")).unwrap();
    std::fs::write(e.data.join("images/mine/aaaaaaaaaaaa.png"), b"x").unwrap();
    assert_eq!(e.dl.repair("mine"), Err(REPAIR_NO_SOURCE.into()));
    let hits = e.site.hits().len();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(e.site.hits().len(), hits, "a refusal asks the site for nothing");
}

/// A picture set aside and then purged leaves a tombstone: Repair never takes it for one lost on disk, not before
/// the job (the archive's pass) nor during it (the pictures the job counts as there).
#[test]
fn repair_skips_purged() {
    let e = engine(&fast());
    let job = e.download("/g/purged-3-800-0");
    let name = job.name.clone().unwrap();
    let dir = e.dir(&job);
    let gone = file(&job, 0);
    let at = 1_800_000_000_000;
    e.lib.set_aside(&name, std::slice::from_ref(&gone), at).unwrap();
    let day = 24 * 60 * 60 * 1000;
    let report = e.lib.purge(at + 30 * day, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!(report.pictures, 1);
    assert!(!on_disk(&dir, &gone) && !on_disk(&dir, &format!("{gone}.deleted")));
    let before = e.picture_hits("purged");

    assert_eq!(e.dl.repair(&name), Ok(Repaired { downloads: 1, lost: 0 }));
    e.idle();
    assert_eq!(
        e.picture_hits("purged"),
        before,
        "a purged picture is never fetched again"
    );
    assert!(!on_disk(&dir, &gone));
}

/// With the download's job gone (removed, or from before jobs were kept), Repair seeds a fresh job from
/// gallery.json. A set-aside picture gallery.json doesn't record (written elsewhere, or cut short) is walked again
/// and held back by the archive alone: it ends Removed and is never asked for.
#[test]
fn repair_respects_set_aside_without_job() {
    let mut e = engine(&fast());
    let job = e.download("/g/fresh-3-800-0");
    let name = job.name.clone().unwrap();
    let dir = e.dir(&job);
    let aside = file(&job, 2);
    e.lib
        .set_aside(&name, std::slice::from_ref(&aside), 1_800_000_000_000)
        .unwrap();
    e.dl.shutdown();
    std::fs::remove_dir_all(e.data.join("stillroom/jobs")).unwrap();
    let meta_path = dir.join("gallery.json");
    let mut meta: Value = serde_json::from_slice(&std::fs::read(&meta_path).unwrap()).unwrap();
    meta["files"]
        .as_array_mut()
        .unwrap()
        .retain(|f| f["file"] != aside.as_str());
    write_stored(&meta_path, meta.to_string().as_bytes(), None).unwrap();
    let env: mezzotint_core::download::queue::Env =
        Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    e.dl = Downloads::start(e.lib.clone(), env, e.d.path().to_path_buf()).unwrap();
    assert!(e.dl.snapshot().is_empty(), "no job left");
    let before = e.picture_hits("fresh");

    assert_eq!(e.dl.repair(&name), Ok(Repaired { downloads: 1, lost: 0 }));
    e.idle();
    assert_eq!(
        e.picture_hits("fresh"),
        before,
        "the set-aside picture is never asked for"
    );
    let snap = e.dl.snapshot();
    let job = e.dl.job(&snap[0].id).unwrap();
    let item = job.items.iter().find(|i| i.item.offset == 2).unwrap();
    assert_eq!(item.status, ItemStatus::Removed, "{job:?}");
    assert!(!on_disk(&dir, &aside) && on_disk(&dir, &format!("{aside}.deleted")));
}

/// A download of the gallery's source queued before its folder was chosen (here held by the download hours) is in
/// use: Repair refuses rather than racing it into the same gallery.
#[test]
fn repair_refuses_unnamed_download_of_its_source() {
    let e = engine(&fast());
    let h = u32::try_from(jiff::ZonedDateTime::now().hour()).unwrap();
    e.dl.set_limits(0, Some(((h + 2) % 24, (h + 3) % 24)));
    let url = e.site.url("/g/race-2-800-0");
    let id = e.dl.add(std::slice::from_ref(&url)).remove(0).unwrap().id;
    assert_eq!(e.dl.job(&id).unwrap().name, None);
    std::fs::create_dir_all(e.data.join("images/mine")).unwrap();
    std::fs::write(e.data.join("images/mine/aaaaaaaaaaaa.png"), b"x").unwrap();
    let meta = json!({ "sources": [{ "url": url }], "files": [] });
    write_stored(
        &e.data.join("images/mine/gallery.json"),
        meta.to_string().as_bytes(),
        None,
    )
    .unwrap();
    assert!(!e.dl.repair_busy("mine"), "nothing names the gallery yet");
    assert_eq!(e.dl.repair("mine"), Err(REPAIR_IN_USE.into()));
    assert_eq!(e.dl.job(&id).unwrap().name, None, "the download was left as it was");
    assert!(!e.dl.job(&id).unwrap().repair);
}

/// A purge by a build from before tombstones left the shape a picture lost on disk has: recorded, no file, no
/// `.deleted` copy, no `deleted.json` entry. Repair can't tell them apart, so it says how many it fetches again.
#[test]
fn repair_counts_pre_tombstone_purge() {
    let e = engine(&fast());
    let job = e.download("/g/oldpurge-3-800-0");
    let name = job.name.clone().unwrap();
    let dir = e.dir(&job);
    let gone = file(&job, 1);
    e.lib
        .set_aside(&name, std::slice::from_ref(&gone), 1_800_000_000_000)
        .unwrap();
    std::fs::remove_file(dir.join(format!("{gone}.deleted"))).unwrap();
    std::fs::write(dir.join("deleted.json"), "{}").unwrap();

    assert_eq!(e.dl.repair(&name), Ok(Repaired { downloads: 1, lost: 1 }));
    e.idle();
    assert!(on_disk(&dir, &gone), "fetched again, as the notice said");
}

/// A Repair that is stopped (or fails) keeps its lost pictures for the next run: a Resume, a Retry or the night
/// retry fetches them, never sends them to the archive to end Removed.
#[test]
fn stopped_repair_keeps_lost() {
    let e = engine(&fast());
    let job = e.download("/g/again-3-800-0");
    let name = job.name.clone().unwrap();
    let dir = e.dir(&job);
    let lost = file(&job, 1);
    std::fs::remove_file(dir.join(&lost)).unwrap();
    // pictures come slowly, so the Repair is stopped while it fetches the lost one
    e.site.set(|k| k.trickle = Some(Duration::from_secs(5)));
    let before = e.picture_hits("again").len();

    assert_eq!(e.dl.repair(&name), Ok(Repaired { downloads: 1, lost: 1 }));
    let t0 = std::time::Instant::now();
    while e.picture_hits("again").len() == before {
        assert!(t0.elapsed() < Duration::from_secs(30), "the lost picture is asked for");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(e.dl.act(&job.id, mezzotint_core::download::queue::Action::Stop));
    e.idle();
    let stopped = e.dl.job(&job.id).unwrap();
    assert_eq!(stopped.status, JobStatus::Stopped, "{stopped:?}");
    assert!(!on_disk(&dir, &lost));

    e.site.set(|k| k.trickle = None);
    assert!(e.dl.act(&job.id, mezzotint_core::download::queue::Action::Resume));
    e.idle();
    let again = e.dl.job(&job.id).unwrap();
    assert_eq!(again.status, JobStatus::Done, "{again:?}");
    assert!(
        on_disk(&dir, &lost),
        "the resumed Repair fetched the lost picture: {again:?}"
    );
    assert!(
        again.refetch.is_empty() && !again.repair,
        "and once done, the pass is spent"
    );
}
