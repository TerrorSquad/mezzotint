//! What the family tests share: a library with only the built-in definitions, the engine on it, and the fake site
//! answering as one family's software (`start_as`), with every gap between requests a tenth of the real one
//! (`PACE_PER_MILLE`) so a family's tests don't wait out a second a page. `crawl_delay_kept` checks each gap against
//! robots.txt's Crawl-delay at that scale; `families_real_pace.rs` keeps the real one.
#![allow(dead_code, clippy::unwrap_used)]

use jiff::ZonedDateTime;
use mezzotint_core::download::job::{ItemStatus, Job};
use mezzotint_core::download::net::PACE_PER_MILLE;
use mezzotint_core::download::queue::{Downloads, Env, WatchAction};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Family, Hit, Site, start_as};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn no_env(_: &str) -> Option<String> {
    None
}

fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

pub struct E {
    pub dl: Arc<Downloads>,
    pub lib: Arc<OpenLibrary>,
    pub site: Site,
    pub data: PathBuf,
    pub rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

/// The engine on a fresh library, and a server answering as `f`, its content set by `content` before anything is asked.
pub fn engine(f: Family, content: impl FnOnce(&mut mezzotint_fake_site::Content)) -> E {
    engine_paced(f, 100, content)
}

/// `engine` with every request gap scaled to `per_mille` thousandths (1000: the real pace). The scale is
/// process-wide: a binary holding a real-pace test must hold no scaled one (`families_real_pace.rs`).
pub fn engine_paced(f: Family, per_mille: u64, content: impl FnOnce(&mut mezzotint_fake_site::Content)) -> E {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    PACE_PER_MILLE.store(per_mille, Ordering::Relaxed);
    // two workers for the server: a request noted late under a busy suite would look like a short gap
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start_as("127.0.0.1", f));
    site.set(|k| content(&mut k.content));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let settings = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0 });
    write_stored(&data.join("test-downloads.json"), settings.to_string().as_bytes(), None).unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
    let dl = Downloads::start(lib.clone(), env(), d.path().to_path_buf()).unwrap();
    assert!(dl.sites().errors.is_empty(), "{:?}", dl.sites().errors);
    E {
        dl,
        lib,
        site,
        data,
        rt,
        _d: d,
    }
}

impl E {
    pub fn idle(&self) {
        assert!(self.dl.wait_idle(Duration::from_secs(60)), "{:?}", self.dl.snapshot());
    }

    pub fn download_from(&self, site: &Site, path: &str) -> Job {
        let id = self.dl.add(&[site.url(path)]).remove(0).unwrap().id;
        self.idle();
        self.dl.job(&id).unwrap()
    }

    pub fn download(&self, path: &str) -> Job {
        self.download_from(&self.site, path)
    }

    pub fn hits(&self, prefix: &str) -> Vec<String> {
        hits(&self.site, prefix)
    }

    /// The pictures' file names in the gallery's folder, sorted (content-named, so equal across libraries).
    pub fn files(&self, job: &Job) -> Vec<String> {
        let re = regex::Regex::new(r"^[a-f0-9]{12}\.[a-z0-9]{3,4}$").unwrap();
        let mut out: Vec<String> = std::fs::read_dir(self.data.join("images").join(job.name.as_ref().unwrap()))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| re.is_match(n))
            .collect();
        out.sort();
        out
    }

    /// A subscription check run now, waited for to its end.
    pub fn check(&self, id: &str) {
        let sub = || self.dl.watches().into_iter().find(|s| s.id == id).unwrap();
        let before = sub().last_checked;
        assert!(self.dl.watch_act(id, WatchAction::CheckNow));
        std::thread::sleep(Duration::from_millis(2));
        self.dl.watch_due(&ZonedDateTime::now());
        let deadline = Instant::now() + Duration::from_secs(60);
        while sub().last_checked == before && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.idle();
    }
}

pub fn hits(site: &Site, prefix: &str) -> Vec<String> {
    site.hits()
        .into_iter()
        .map(|h| h.path_and_query)
        .filter(|p| p.starts_with(prefix))
        .collect()
}

pub fn saved(job: &Job) -> usize {
    job.items.iter().filter(|i| i.status == ItemStatus::Saved).count()
}

/// Every request but robots.txt and the full-size pictures: the API and HTML pages, a probe among them.
pub fn page_hits(site: &Site, pictures: &[&str]) -> Vec<Hit> {
    site.hits()
        .into_iter()
        .filter(|h| h.path_and_query != "/robots.txt" && !pictures.iter().any(|p| h.path_and_query.starts_with(p)))
        .collect()
}

/// robots.txt asked first, and every page `floor` or more after the one before it: `Crawl-delay: 3` at a tenth of
/// the pace is 300 ms jittered down to 225 ms at the least, so 200 ms leaves room for a request noted late, and is
/// still twice a definition's 100 ms pace hint (a gap kept only by the hint would fail).
pub fn crawl_delay_kept(site: &Site, pictures: &[&str], least_pages: usize, floor: Duration) {
    assert_eq!(site.hits()[0].path_and_query, "/robots.txt");
    let pages = page_hits(site, pictures);
    assert!(pages.len() >= least_pages, "{pages:?}");
    for pair in pages.windows(2) {
        let gap = pair[1].at.duration_since(pair[0].at);
        assert!(
            gap >= floor,
            "{} came {gap:?} after {}",
            pair[1].path_and_query,
            pair[0].path_and_query
        );
    }
}

/// The scaled test's robots.txt.
pub const SLOW_ROBOTS: &str = "User-agent: *\nCrawl-delay: 3\n";
pub const SCALED_FLOOR: Duration = Duration::from_millis(200);
