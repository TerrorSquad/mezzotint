//! The Sites section's **Sites you download from** against a real engine and the fake site: after four downloads
//! (a robots refusal, a 404, one with only thumbnails, a good one), one row with its words and the likely cause; and
//! nothing of it drawn under the cover.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::sites::{SitesSection, cause_words, health_line};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::health::Cause;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::start as site;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn shown(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frame(cx);
}

fn section(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<SitesSection> {
    let screen = view.read_with(cx, |app, _| app.downloads_view.clone()).unwrap();
    screen.read_with(cx, |v, _| v.sites.clone())
}

#[gpui_kit::test]
fn sites_health_rows(cx: &mut TestAppContext) {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let fake = rt.block_on(site("127.0.0.1"));
    fake.set(|k| k.robots = "User-agent: *\nDisallow: /g/robots\n".into());
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "skipSimilar": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(d.path(), &vars));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2400.)));
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    for path in ["/g/robots-3-800-0", "/nothing-here", "/w/thumbs", "/g/good-3-800-0"] {
        engine.add(&[fake.url(path)]).remove(0).unwrap();
        assert!(engine.wait_idle(Duration::from_secs(30)), "{:?}", engine.snapshot());
    }
    frame(cx);

    // the row's action (a new empty library's sidebar grows Sites only with a download's row, M46)
    cx.update(|window, cx| assert!(mezzotint_app::actions::run("app.go_sites", window, cx)));
    frame(cx);
    let s = section(&view, cx);
    let health = s.read_with(cx, |s, _| s.health.clone());
    assert_eq!(health.len(), 1, "{health:?}");
    assert!(shown(cx, "site-health"));
    assert!(shown(cx, ("health", 0usize)));
    let line = health_line(&health[0], health[0].ok.unwrap() + 2 * 86_400_000);
    assert_eq!(line, "Worked 2 days ago · 3 of the last 4 failed");
    assert_eq!(
        cause_words(health[0].likely.unwrap()),
        cause_words(Cause::OnlyThumbnails)
    );
    assert!(
        cx.debug_bounds("health-likely-0").is_some(),
        "the likely cause is drawn"
    );
    assert!(
        shown(cx, ("health-fix", 0usize)),
        "a cause a definition fixes links to how"
    );

    // Save the source's tags: off by default, one click per site, kept in prefs.json
    assert!(engine.source_tag_sites().is_empty());
    click(cx, ("source-tags", 0usize));
    assert_eq!(
        s.read_with(cx, |s, _| s.source_tags.clone()),
        ["127.0.0.1".to_string()].into()
    );
    assert!(engine.source_tag_sites().contains("127.0.0.1"));
    click(cx, ("source-tags", 0usize));
    assert!(engine.source_tag_sites().is_empty());

    // under the cover: nothing of it
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(shown(cx, "cover"));
    for id in ["site-health", "sites-body"] {
        assert!(!shown(cx, id), "{id} drawn under the cover");
    }
    assert!(!shown(cx, ("health", 0usize)));
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(shown(cx, "site-health"));
    drop(engine);
    drop(rt);
}
