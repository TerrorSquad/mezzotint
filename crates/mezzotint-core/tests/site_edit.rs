//! The definition editor and import in core (ADR 0018): text checked by the one validator, typing that never asks
//! the site for anything, a Test's three pages kept and reused, saving as the owner's plain file, and an import's
//! preview that reads only the file.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::download::sites::def::DefKind;
use mezzotint_core::download::sites::edit::{TestPages, check, preview_file, save};
use mezzotint_core::download::sites::{MAX_USER_DEFS, Registry, USER_DIR};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn no_env(_: &str) -> Option<String> {
    None
}

fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

const HTML: &str = r##"format = 1
id = "album-html"
name = "Album pages"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/album/(?<album>\d+)$']

[gallery]
title = { css = "h1.title" }

[list]
url = "{origin}/album/{album}?page={page}"
per_page = 7
css = "a.photo"
attr = "href"
thumb = "img.src"

[post]
css = "#full"
attr = "src"
"##;

/// One list page per address, no `[post]`: one request per Test.
const API: &str = r#"format = 1
id = "album-api"
name = "Album API"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/album/(?<album>\d+)$']

[list]
url = "{origin}/api/album/{album}/photos?page={page}"
json = ["photos[*]"]
full = ["file_url"]
"#;

const COOKIE_VALUE: &str = "c00kie-value-never-shown";
const SET_COOKIE_VALUE: &str = "rotated-value-never-shown";

struct E {
    dl: Arc<Downloads>,
    site: Site,
    dir: PathBuf,
    _rt: tokio::runtime::Runtime,
    d: tempfile::TempDir,
}

/// A library with a cookie for the fake site in its jar, the engine started on it.
fn engine() -> E {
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
    std::fs::create_dir_all(data.join("images")).unwrap();
    let put = |rel: &str, v: &Value| write_stored(&data.join(rel), v.to_string().as_bytes(), None).unwrap();
    put(
        "test-downloads.json",
        &json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0 }),
    );
    crate::common::jar_cookie(&data, None, "127.0.0.1", "sid", COOKIE_VALUE);
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
    let dl = Downloads::start(lib, &env()).unwrap();
    E {
        dl,
        site,
        dir: data.join("mezzotint").join(USER_DIR),
        _rt: rt,
        d,
    }
}

impl E {
    /// Requests the site saw, robots.txt left out.
    fn pages(&self) -> Vec<String> {
        self.site
            .hits()
            .into_iter()
            .map(|h| h.path_and_query)
            .filter(|p| p != "/robots.txt")
            .collect()
    }
}

#[test]
fn check_reports_lines() {
    let bad_key = HTML.replace("per_page = 7", "per_page = 7\ncolour = \"red\"");
    let e = check(&bad_key, &HashSet::new()).unwrap_err();
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].message.contains("unknown key `colour`"), "{e:?}");
    assert_eq!(e[0].line, Some(14), "{e:?}");

    // no [list]: the validator's sentence; a bad selector beside it gets its table's line
    let start = HTML.find("[list]").unwrap();
    let no_list = format!("{}[post]\ncss = \"#full[\"\n", &HTML[..start]);
    let e = check(&no_list, &HashSet::new()).unwrap_err();
    assert!(
        e.iter()
            .any(|e| e.message.contains("needs [list] (pictures) or [listing]")),
        "{e:?}"
    );
    let css = e.iter().find(|e| e.message.contains("doesn't parse")).unwrap();
    assert_eq!(css.line, Some(12), "{e:?}");
    let pace = HTML.replace("[post]", "[pace]\npictures_at_once = 9\n\n[post]");
    let e = check(&pace, &HashSet::new()).unwrap_err();
    assert_eq!(e[0].line, Some(19), "{e:?}");
}

#[test]
fn editor_refuses_credentials() {
    let header = HTML.replace("[post]", "[headers]\nreferer = \"x\"\n\n[post]");
    let e = check(&header, &HashSet::new()).unwrap_err();
    assert!(e[0].message.contains("can't set request headers"), "{e:?}");
    assert_eq!(e[0].line, Some(18));

    let post = HTML.replace("per_page = 7", "per_page = 7\nmethod = \"POST\"");
    let e = check(&post, &HashSet::new()).unwrap_err();
    assert!(e[0].message.contains("unknown key `method`"), "{e:?}");

    let token = HTML.replace("[list]", "[vars]\ntoken = { query = \"t\" }\n\n[list]");
    let e = check(&token, &HashSet::new()).unwrap_err();
    assert!(e[0].message.contains("`token` looks like a credential"), "{e:?}");
    assert_eq!(e[0].line, Some(12));
    let query = HTML.replace("?page={page}", "?page={page}&api_key=1");
    assert!(check(&query, &HashSet::new()).is_err());

    // the engine's Test refuses the same text before it asks for anything
    let e2 = engine();
    let got = e2
        .dl
        .test_text(&token, &e2.site.url("/album/3"), &TestPages::default(), true);
    assert!(got.is_err());
    assert!(e2.site.hits().is_empty());
}

#[test]
fn id_clash_refused() {
    let others: HashSet<String> = ["album-html".to_string()].into();
    let e = check(HTML, &others).unwrap_err();
    assert!(e[0].message.contains("already used"), "{e:?}");
    // a built-in's id can't be saved over
    let en = engine();
    let builtin = HTML.replace("id = \"album-html\"", "id = \"lychee\"");
    let err = en.dl.save_site(&builtin, None).unwrap_err();
    assert!(err.contains("already used"), "{err}");
    assert!(!en.dir.join("lychee.toml").exists());
}

#[test]
fn typing_fetches_nothing() {
    let e = engine();
    let pages = TestPages::default();
    let url = e.site.url("/album/3");
    for i in 0..50 {
        let text = HTML.replace("Album pages", &format!("Album pages {i}"));
        let t = e.dl.test_text(&text, &url, &pages, false).unwrap();
        let problem = t.problem.unwrap();
        assert!(problem.starts_with("Press Test to read "), "{problem}");
        assert!(problem.contains("/album/3?page=…"), "{problem}");
    }
    assert!(e.site.hits().is_empty(), "{:?}", e.site.hits());
}

#[test]
fn test_budget_per_press() {
    let e = engine();
    let pages = TestPages::default();
    let t = e.dl.test_text(HTML, &e.site.url("/album/3"), &pages, true).unwrap();
    assert_eq!(t.problem, None, "{t:?}");
    assert_eq!(t.pictures, 3);
    assert!(t.first_full.is_some(), "{t:?}");
    let asked = e.pages();
    assert!(asked.len() <= 3, "{asked:?}");
    assert!(
        asked
            .iter()
            .all(|p| p.starts_with("/album/") || p.starts_with("/photo/")),
        "a picture or thumbnail was asked for: {asked:?}"
    );
}

#[test]
fn kept_pages_reused() {
    let e = engine();
    let pages = TestPages::default();
    let url = e.site.url("/album/3");
    let first = e.dl.test_text(HTML, &url, &pages, true).unwrap();
    let asked = e.site.hits().len();
    for i in 0..5 {
        let text = HTML.replace("Album pages", &format!("Edited {i}"));
        let t = e.dl.test_text(&text, &url, &pages, false).unwrap();
        assert_eq!(t, first);
    }
    // an edit that reads the same pages differently: re-run on them, still no request
    let fewer = HTML.replace("per_page = 7\n", "");
    let t = e.dl.test_text(&fewer, &url, &pages, false).unwrap();
    assert_eq!(t.problem, None, "{t:?}");
    assert_eq!(e.site.hits().len(), asked);
}

#[test]
fn pages_capped() {
    let e = engine();
    let pages = TestPages::default();
    for n in 1..=9 {
        let t =
            e.dl.test_text(API, &e.site.url(&format!("/album/{n}")), &pages, true)
                .unwrap();
        assert_eq!(t.problem, None, "{t:?}");
    }
    assert_eq!(e.pages().len(), 9);
    // the first page went; the second is still kept
    let first = e.dl.test_text(API, &e.site.url("/album/1"), &pages, false).unwrap();
    assert!(first.problem.unwrap().starts_with("Press Test to read"));
    let second = e.dl.test_text(API, &e.site.url("/album/2"), &pages, false).unwrap();
    assert_eq!(second.problem, None);
    assert_eq!(e.pages().len(), 9);
}

#[test]
fn test_result_has_no_cookie() {
    let e = engine();
    let pages = TestPages::default();
    let t = e.dl.test_text(HTML, &e.site.url("/album/3"), &pages, true).unwrap();
    // the jar's cookie went out with the requests, and appears in nothing the Test gives back
    assert!(
        e.site
            .hits()
            .iter()
            .any(|h| h.header("cookie").is_some_and(|c| c.contains(COOKIE_VALUE)))
    );
    let shown = format!("{t:?}");
    for v in [COOKIE_VALUE, SET_COOKIE_VALUE] {
        assert!(!shown.contains(v), "{shown}");
    }
    // nor in a refused address' words
    let bad =
        e.dl.test_text(HTML, "https://example.org/album/3", &pages, false)
            .unwrap();
    assert!(!format!("{bad:?}").contains(COOKIE_VALUE));
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn save_writes_plain_atomic() {
    let e = engine();
    let path = e.dl.save_site(HTML, None).unwrap();
    assert_eq!(path, e.dir.join("album-html.toml"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), HTML);
    // no temp file left beside it, and the registry has it
    assert_eq!(files(&e.dir), ["album-html.toml"]);
    assert!(e.dl.sites().defs.iter().any(|d| d.id == "album-html"));
    // replacing the file being edited, with its own id, is no clash
    let edited = HTML.replace("Album pages", "Album pages, edited");
    e.dl.save_site(&edited, Some(&path)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    assert_eq!(files(&e.dir), ["album-html.toml"]);
}

#[test]
fn save_never_through_symlink() {
    let d = tempfile::tempdir().unwrap();
    let sites = d.path().join("sites");
    std::fs::create_dir(&sites).unwrap();
    let elsewhere = d.path().join("elsewhere.toml");
    std::fs::write(&elsewhere, "kept").unwrap();
    let link = sites.join("album-html.toml");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    assert!(save(&sites, HTML, "album-html", Some(&link)).is_err());
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "kept");
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    // nor into a sites folder that is a link
    let real = d.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let linked = d.path().join("linked");
    std::os::unix::fs::symlink(&real, &linked).unwrap();
    assert!(save(&linked, HTML, "album-html", None).is_err());
    assert_eq!(files(&real), Vec::<String>::new());
    // an id is never a path
    assert!(save(&sites, HTML, "../x", None).is_err());
}

#[test]
fn replace_needs_confirm() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("album-html.toml");
    std::fs::write(&file, "the owner's").unwrap();
    let err = save(d.path(), HTML, "album-html", None).unwrap_err();
    assert!(err.contains("already"), "{err}");
    // naming another file isn't confirming this one
    assert!(save(d.path(), HTML, "album-html", Some(&d.path().join("other.toml"))).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "the owner's");
    save(d.path(), HTML, "album-html", Some(&file)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), HTML);
}

#[test]
fn save_respects_max() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..MAX_USER_DEFS {
        std::fs::write(d.path().join(format!("d{i:03}.toml")), "").unwrap();
    }
    let err = save(d.path(), HTML, "album-html", None).unwrap_err();
    assert!(err.contains("200"), "{err}");
    assert!(!d.path().join("album-html.toml").exists());
    // replacing one of them still works
    let one = d.path().join("d007.toml");
    save(d.path(), HTML, "d007", Some(&one)).unwrap();
    assert_eq!(std::fs::read_to_string(&one).unwrap(), HTML);
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/sites/examples")
        .join(name)
}

#[test]
fn preview_describes() {
    let d = tempfile::tempdir().unwrap();
    let sites = d.path().join("sites");
    std::fs::create_dir(&sites).unwrap();
    let file = example("wikimedia-commons-category.toml");
    let p = preview_file(&file, &Registry::default(), &sites).unwrap();
    assert_eq!(p.id, "commons-category");
    assert_eq!(p.name, "Wikimedia Commons category");
    assert_eq!(p.kind, DefKind::Site);
    assert_eq!(p.hosts, ["commons.wikimedia.org"]);
    assert_eq!(p.paths.len(), 1);
    assert_eq!(p.replaces, None);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    // a file of the same id already there: it would replace it
    std::fs::write(sites.join("commons-category.toml"), "").unwrap();
    let p = preview_file(&file, &Registry::default(), &sites).unwrap();
    assert_eq!(p.replaces, Some(sites.join("commons-category.toml")));
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    // nothing was written
    assert_eq!(files(&sites), ["commons-category.toml"]);
    // a file with problems is still described, beside them
    let bad = d.path().join("bad.toml");
    std::fs::write(
        &bad,
        std::fs::read_to_string(&file).unwrap().replace("[pace]", "[headers]"),
    )
    .unwrap();
    let p = preview_file(&bad, &Registry::default(), &sites).unwrap();
    assert_eq!(p.problems.len(), 1, "{:?}", p.problems);
    // a file too big isn't read
    let big = d.path().join("big.toml");
    std::fs::write(&big, "#".repeat(65 * 1024)).unwrap();
    assert!(preview_file(&big, &Registry::default(), &sites).is_err());
}

#[test]
fn preview_reads_no_address() {
    let e = engine();
    let file = e.d.path().join("shared.toml");
    let family = format!(
        "format = 1\nid = \"shared\"\nname = \"Shared\"\nkind = \"family\"\nauto = true\n\
         paths = ['^/album/(?<album>\\d+)$']\n\n[detect]\nurl = \"{}\"\njson = \"photos[0].id\"\n\n\
         [list]\nurl = \"{{origin}}/api/album/{{album}}/photos?page={{page}}\"\njson = [\"photos[*]\"]\n\
         full = [\"file_url\"]\n",
        "{origin}/api/album/1/photos?page=1"
    );
    std::fs::write(&file, family).unwrap();
    let p = preview_file(&file, &Registry::default(), &e.dir).unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert_eq!(p.kind, DefKind::Family);
    assert!(e.site.hits().is_empty(), "{:?}", e.site.hits());
}

#[test]
fn failed_page_not_kept() {
    let e = engine();
    e.site.set(|k| k.fail_once = vec!["/api/album/3/photos?page=1".into()]);
    let pages = TestPages::default();
    let url = e.site.url("/album/3");
    let first = e.dl.test_text(API, &url, &pages, true).unwrap();
    assert!(first.problem.is_some(), "{first:?}");
    // the server error wasn't kept: typing has nothing to read, and the next press asks again and reads it
    let typed = e.dl.test_text(API, &url, &pages, false).unwrap();
    assert!(typed.problem.unwrap().starts_with("Press Test to read"));
    let second = e.dl.test_text(API, &url, &pages, true).unwrap();
    assert_eq!(second.problem, None, "{second:?}");
    assert_eq!(second.pictures, 3);
}

#[test]
fn edit_writes_its_own_file() {
    let e = engine();
    std::fs::create_dir_all(&e.dir).unwrap();
    let foo = e.dir.join("foo.toml");
    std::fs::write(&foo, HTML).unwrap();
    e.dl.reload_sites();
    let edited = HTML.replace("Album pages", "Album pages, edited");
    assert_eq!(e.dl.save_site(&edited, Some(&foo)).unwrap(), foo);
    assert_eq!(std::fs::read_to_string(&foo).unwrap(), edited);
    assert_eq!(files(&e.dir), ["foo.toml"], "no second file of the same id");
    // a new id is still written where it was opened from
    let renamed = edited.replace("id = \"album-html\"", "id = \"album-two\"");
    assert_eq!(e.dl.save_site(&renamed, Some(&foo)).unwrap(), foo);
    assert_eq!(files(&e.dir), ["foo.toml"]);
    assert!(e.dl.sites().defs.iter().any(|d| d.id == "album-two"));
}

#[test]
fn builtin_id_flagged_while_typing() {
    let e = engine();
    let text = HTML.replace("id = \"album-html\"", "id = \"lychee\"");
    let err =
        e.dl.test_text(&text, &e.site.url("/album/3"), &TestPages::default(), false)
            .unwrap_err();
    assert!(err[0].message.contains("already used"), "{err:?}");
}

#[test]
fn site_text_and_preview_for_the_window() {
    let e = engine();
    let (text, path) = e.dl.site_text("lychee").unwrap();
    assert!(text.contains("id = \"lychee\"") && path.is_none());
    let saved = e.dl.save_site(HTML, None).unwrap();
    assert_eq!(
        e.dl.site_text("album-html").unwrap(),
        (HTML.to_string(), Some(saved.clone()))
    );
    assert!(e.dl.site_text("nothing").is_err());
    // the preview of a file of that id says it replaces the owner's file, and hands back the text it read
    let shared = e.d.path().join("shared.toml");
    std::fs::write(&shared, HTML).unwrap();
    let (p, read) = e.dl.preview_site(&shared).unwrap();
    assert_eq!((p.replaces, read), (Some(saved), HTML.to_string()));
    assert!(e.site.hits().is_empty());
}

/// The owner's definition goes with its file; a built-in, a link and a file elsewhere never do.
#[test]
fn remove_only_the_owners_file() {
    use mezzotint_core::download::sites::edit::remove;
    let e = engine();
    let path = e.dl.save_site(HTML, None).unwrap();
    assert!(e.dl.remove_site("lychee").is_err(), "a built-in has no file");
    e.dl.remove_site("album-html").unwrap();
    assert!(!path.exists());
    assert!(!e.dl.sites().defs.iter().any(|d| d.id == "album-html"));
    assert!(e.dl.remove_site("album-html").is_err(), "gone already");

    let outside = e.dir.parent().unwrap().join("other.toml");
    std::fs::write(&outside, HTML).unwrap();
    assert!(remove(&e.dir, &outside).is_err(), "not in the sites folder");
    let link = e.dir.join("link.toml");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    assert!(remove(&e.dir, &link).is_err(), "a link");
    let text = e.dir.join("notes.txt");
    std::fs::write(&text, "mine").unwrap();
    assert!(remove(&e.dir, &text).is_err(), "not a definition");
    assert!(outside.exists() && link.symlink_metadata().is_ok() && text.exists());
}
