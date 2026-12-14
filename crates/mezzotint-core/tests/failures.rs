//! Why a download failed, by cause (ADR 0040): the engine against the local fake site carries a login wall or a
//! refusal as a sign-in, a captcha as a check, and being asked to slow down as its own reason; `Failure::of` reads
//! the summary's typed fields into one cause; site health reads slowing down as the refusal it was.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::health::{self, Cause};
use mezzotint_core::download::job::{Counts, FailReason, Failure, Job, JobStatus, JobSummary, found_no_pictures};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn no_env(_: &str) -> Option<String> {
    None
}

/// An engine on an empty plain library with no gaps, and the fake site.
struct Run {
    dl: Arc<Downloads>,
    site: Site,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.dl.shutdown();
    }
}

fn run() -> Run {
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
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, None).unwrap());
    // the fake site is on the loopback, which the guard lets through only with this
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib, &env).unwrap();
    Run {
        dl,
        site,
        _rt: rt,
        _d: d,
    }
}

impl Run {
    /// Downloads `path` to its end: the job and its summary.
    fn download(&self, path: &str) -> (Job, JobSummary) {
        let id = self.dl.add(&[self.site.url(path)]).remove(0).unwrap().id;
        assert!(self.dl.wait_idle(Duration::from_secs(60)), "{:?}", self.dl.snapshot());
        let job = self.dl.job(&id).unwrap();
        let summary = self.dl.snapshot().into_iter().find(|s| s.id == id).unwrap();
        (job, summary)
    }
}

/// A gallery for members only sends guests to its sign-in page: a check a sign-in gets past.
#[test]
fn login_redirect_is_sign_in() {
    let r = run();
    let (job, s) = r.download("/members/1");
    assert_eq!(job.status, JobStatus::Failed, "{job:?}");
    assert!(job.bot_check.is_some() && job.bot_sign_in, "{job:?}");
    assert!(s.sign_in);
    assert_eq!(Failure::of(&s), Some(Failure::SignIn));
}

/// A plain 403 on the gallery page (no captcha in it) is a refusal a sign-in gets past.
#[test]
fn refused_403_is_sign_in() {
    let r = run();
    r.site.set(|k| k.album.login_status = Some(403));
    let (job, s) = r.download("/members/2");
    assert!(job.bot_check.is_some() && job.bot_sign_in, "{job:?}");
    assert_eq!(Failure::of(&s), Some(Failure::SignIn));
}

/// A captcha is a check, not a sign-in: the row names it as such.
#[test]
fn captcha_is_check_not_sign_in() {
    let r = run();
    let (job, s) = r.download("/b/check-3-800-0");
    assert!(job.bot_check.is_some(), "{job:?}");
    assert!(!job.bot_sign_in && !s.sign_in);
    assert_eq!(Failure::of(&s), Some(Failure::Check));
}

/// A gallery page that keeps answering 429 past its retries fails as asked to slow down, never as refused; a hand
/// Retry clears the sign-in flag with the check.
#[test]
fn rate_limit_is_slow_down() {
    let r = run();
    r.site.set(|k| {
        k.busy_times = 1000;
        k.retry_after = Some("0".into()); // at least a second, rounded up
    });
    let (job, s) = r.download("/busy");
    assert_eq!(job.status, JobStatus::Failed, "{job:?}");
    assert_eq!(job.reason, Some(FailReason::SlowDown), "{job:?}");
    assert!(job.bot_check.is_none());
    assert_eq!(Failure::of(&s), Some(Failure::SlowDown));
    assert_eq!(FailReason::SlowDown.words(1), "asked to slow down by the site");
    assert!(FailReason::ALL.contains(&FailReason::SlowDown));
    // its health reads as the refusal it always was
    assert_eq!(health::job_outcome(&job), Some(Err(Cause::Refused)));
}

/// A hand Retry of a download waiting on a sign-in clears the flag with the check.
#[test]
fn retry_clears_sign_in() {
    let r = run();
    let (job, _) = r.download("/members/3");
    assert!(job.bot_sign_in);
    r.site.set(|k| k.album.login_status = Some(500));
    assert!(r.dl.act(&job.id, mezzotint_core::download::queue::Action::Retry));
    assert!(r.dl.wait_idle(Duration::from_secs(60)));
    let again = r.dl.job(&job.id).unwrap();
    assert!(again.bot_check.is_none() && !again.bot_sign_in, "{again:?}");
}

/// A job file written before `botSignIn` reads as no sign-in, and the flag is written only when set.
#[test]
fn old_job_file_without_bot_sign_in_reads() {
    let old = json!({
        "id": "j", "url": "https://example.org/g/1", "selector": "#gallery", "slideshowSelector": "#slideshow",
        "name": "g", "status": "failed", "error": "example.org showed a bot check", "reason": "blocked",
        "stated": null, "pagesRead": 0, "complete": false, "botCheck": "https://example.org/g/1", "items": [],
        "recent": [], "notes": [], "warnings": [], "createdAt": "t", "updatedAt": "t"
    });
    let mut job: Job = serde_json::from_value(old.clone()).unwrap();
    assert!(!job.bot_sign_in);
    assert_eq!(
        serde_json::to_value(&job).unwrap(),
        old,
        "round-trips with no botSignIn"
    );
    job.bot_sign_in = true;
    assert_eq!(serde_json::to_value(&job).unwrap()["botSignIn"], true);
    let slow = json!({ "reason": "slow-down" });
    assert_eq!(
        serde_json::from_value::<FailReason>(slow["reason"].clone()).unwrap(),
        FailReason::SlowDown
    );
}

fn summary(status: JobStatus) -> JobSummary {
    JobSummary {
        id: "j".into(),
        url: "https://example.org/g/1".into(),
        title: "g".into(),
        status,
        error: Some("words".into()),
        reason: None,
        stated: None,
        counts: Counts {
            total: 3,
            ..Counts::default()
        },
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

/// Every row of the decision's table, from typed fields only (the words never matter).
#[test]
fn failure_of_table() {
    let failed = |reason: Option<FailReason>| JobSummary {
        reason,
        ..summary(JobStatus::Failed)
    };
    let checked = |sign_in: bool| JobSummary {
        bot_check: Some("https://example.org/g/1".into()),
        sign_in,
        reason: Some(FailReason::Blocked),
        ..summary(JobStatus::Failed)
    };
    let empty = JobSummary {
        counts: Counts::default(),
        ..failed(None)
    };
    assert!(found_no_pictures(&empty));
    for (s, want) in [
        (checked(true), Failure::SignIn),
        (checked(false), Failure::Check),
        (failed(Some(FailReason::SlowDown)), Failure::SlowDown),
        (empty, Failure::SiteChanged),
        (failed(Some(FailReason::Plugin)), Failure::SiteChanged),
        (failed(Some(FailReason::PluginLimit)), Failure::SiteChanged),
        (failed(Some(FailReason::Missing)), Failure::Gone),
        (failed(Some(FailReason::Robots)), Failure::KeptOut),
        (failed(Some(FailReason::DiskFull)), Failure::Library),
        (failed(Some(FailReason::Folder)), Failure::Library),
        (failed(None), Failure::Other),
        (failed(Some(FailReason::Blocked)), Failure::Other),
        (failed(Some(FailReason::Timeout)), Failure::Other),
        (failed(Some(FailReason::Network)), Failure::Other),
    ] {
        assert_eq!(Failure::of(&s), Some(want), "{s:?}");
    }
    for status in [
        JobStatus::Done,
        JobStatus::Running,
        JobStatus::Queued,
        JobStatus::Stopped,
    ] {
        assert_eq!(Failure::of(&summary(status)), None, "{status:?}");
    }
}

/// Site health reads asked to slow down as `Refused`, exactly as the refusal it was before it had a reason.
#[test]
fn health_unchanged_for_slow_down() {
    use mezzotint_core::download::job::ItemStatus;
    let job = |status: &str, reason: Option<&str>, items: serde_json::Value| -> Job {
        serde_json::from_value(json!({
            "id": "j", "url": "https://example.org/g/1", "selector": "#gallery", "slideshowSelector": "#slideshow",
            "name": "g", "status": status, "error": "words", "reason": reason, "stated": null, "items": items,
            "createdAt": "t", "updatedAt": "t"
        }))
        .unwrap()
    };
    let slow = job("failed", Some("slow-down"), json!([]));
    let blocked = job("failed", Some("blocked"), json!([]));
    assert_eq!(health::job_outcome(&slow), health::job_outcome(&blocked));
    assert_eq!(health::job_outcome(&slow), Some(Err(Cause::Refused)));
    let item = |reason: &str| {
        json!({ "offset": 0, "via": "https://example.org/s#0", "thumb": null,
                "variants": ["https://example.org/p.jpg"], "page": "https://example.org/g/1",
                "status": "failed", "attempts": 3, "reason": reason })
    };
    let done = job("done", None, json!([item("slow-down")]));
    assert_eq!(done.items[0].status, ItemStatus::Failed);
    assert_eq!(health::job_outcome(&done), Some(Err(Cause::Refused)));
    // a rate limit on a page is still `Refused` by its typed refusal
    let e = mezzotint_core::download::net::NetError::Blocked(
        "words".into(),
        mezzotint_core::download::net::Refusal::RateLimit,
    );
    assert_eq!(health::net_cause(&e), Cause::Refused);
}

/// A picture that keeps answering 429 past its retries fails as asked to slow down, not as refused.
#[test]
fn rate_limited_picture_is_slow_down() {
    use mezzotint_core::download::job::ItemStatus;
    use mezzotint_fake_site::Fault;
    let r = run();
    r.site.fault(
        "/p/slowpic-0-",
        Fault::Status {
            code: 429,
            retry_after: Some("0".into()),
        },
        None,
    );
    let (job, s) = r.download("/g/slowpic-2-800-0");
    let failed: Vec<_> = job.items.iter().filter(|i| i.status == ItemStatus::Failed).collect();
    assert_eq!(failed.len(), 1, "{job:?}");
    assert_eq!(failed[0].reason, Some(FailReason::SlowDown), "{job:?}");
    assert_eq!(s.counts.failed_by.get(&FailReason::SlowDown), Some(&1));
}
