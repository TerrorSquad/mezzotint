//! The definition editor and Import in the window (ADR 0018), against a real engine on a temp library and the fake
//! site: a new definition written, tested and saved; a built-in edited as a copy; leaving with unsaved text asking
//! first; a problem's line taking the caret; a shared file previewed, then added or refused; the cover hiding it;
//! and its registry actions.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::site_editor::{RECHECK_PAUSE, SiteEditor};
use mezzotint_app::sites::SitesSection;
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::download::sites::def::Source;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::Site;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// The docs' kind of example, for the fake site's album pages: SFW, nothing secret.
const ALBUM: &str = r##"format = 1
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

struct Fixture {
    site: Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn fixture() -> Fixture {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "skipSimilar": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    Fixture { site, data, d, _rt: rt }
}

fn sites_dir(f: &Fixture) -> PathBuf {
    f.data.join("mezzotint").join("sites")
}

fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2400.)));
    frame(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    (view, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frame(cx);
}

fn shown(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn dl(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<Downloads> {
    view.read_with(cx, |app, _| app.downloads.clone()).unwrap()
}

fn section(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<SitesSection> {
    view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).sites.clone()
    })
}

fn open_section(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<SitesSection> {
    // the row's action (a new empty library's sidebar grows Sites only with a download's row, M46)
    cx.update(|window, cx| assert!(mezzotint_app::actions::run("app.go_sites", window, cx)));
    frame(cx);
    section(view, cx)
}

fn editor(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<SiteEditor> {
    view.read_with(cx, |app, _| app.site_editor.clone())
        .expect("the editor is open")
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

/// The editor's text replaced as the owner would (all selected, the text pasted over it), then the pause waited
/// out so its check runs.
fn type_text(cx: &mut VisualTestContext, e: &Entity<SiteEditor>, text: &str) {
    let focus = e.read_with(cx, mezzotint_app::site_editor::SiteEditor::text_focus);
    paste(cx, &focus, text);
}

fn type_address(cx: &mut VisualTestContext, e: &Entity<SiteEditor>, url: &str) {
    let state = e.read_with(cx, |e, _| e.address.clone());
    let focus = state.read_with(cx, gpui_kit::Focusable::focus_handle);
    paste(cx, &focus, url);
}

fn paste(cx: &mut VisualTestContext, focus: &gpui_kit::FocusHandle, text: &str) {
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.to_string()));
    let focus = focus.clone();
    cx.update(|window, cx| focus.focus(window, cx));
    let all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    let v = if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" };
    cx.simulate_keystrokes(all);
    cx.simulate_keystrokes(v);
    settle(cx);
}

fn settle(cx: &mut VisualTestContext) {
    frame(cx);
    cx.executor().advance_clock(RECHECK_PAUSE);
    frame(cx);
}

/// The editor's own requests (robots.txt left out).
fn pages(site: &Site) -> usize {
    site.hits().iter().filter(|h| h.path_and_query != "/robots.txt").count()
}

fn title_of(e: &Entity<SiteEditor>, cx: &mut VisualTestContext) -> Option<String> {
    e.read_with(cx, |e, _| e.checked.clone())
        .and_then(|c| c.got.ok())
        .and_then(|t| t.title)
}

fn files(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).map_or_default(|r| {
        r.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    });
    names.sort();
    names
}

/// New definition: the template; the example pasted; the fake site's address; Test.
fn new_tested(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture) -> Entity<SiteEditor> {
    open_section(view, cx);
    click(cx, "sites-new");
    assert_eq!(screen(view, cx), Screen::SiteEditor(None));
    assert!(shown(cx, "site-editor") && shown(cx, "editor-text") && shown(cx, "editor-result"));
    let e = editor(view, cx);
    type_text(cx, &e, ALBUM);
    type_address(cx, &e, &f.site.url("/album/3"));
    assert_eq!(pages(&f.site), 0, "typing asked for nothing");
    click(cx, "editor-test");
    e
}

/// Cmd/Ctrl+[ in the definition editor is still its outdent: only Go back's binding is taken from fields.
#[gpui_kit::test]
fn bracket_key_still_outdents_in_the_editor(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    open_section(&view, cx);
    click(cx, "sites-new");
    let e = editor(&view, cx);
    type_text(cx, &e, "a = 1\n    b = 2");
    let before = e.read_with(cx, |e, cx| e.text.read(cx).value().to_string());
    cx.simulate_keystrokes("secondary-[");
    settle(cx);
    let after = e.read_with(cx, |e, cx| e.text.read(cx).value().to_string());
    assert_eq!(screen(&view, cx), Screen::SiteEditor(None), "no step");
    assert!(
        after.starts_with("a = 1\n") && after.len() < before.len() && after.ends_with("b = 2"),
        "{before:?} -> {after:?}"
    );
}

#[gpui_kit::test]
fn editor_flow(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let e = new_tested(&view, cx, &f);
    let t = e.read_with(cx, |e, _| e.checked.clone()).unwrap().got.unwrap();
    assert_eq!(t.title.as_deref(), Some("Album 3"), "{t:?}");
    assert_eq!(t.pictures, 3);
    assert!(t.first_full.is_some() && t.problem.is_none(), "{t:?}");
    assert!(cx.debug_bounds("editor-title").is_some() && cx.debug_bounds("editor-count").is_some());
    assert!(cx.debug_bounds("editor-full").is_some() && cx.debug_bounds("editor-paging").is_some());
    let asked = pages(&f.site);
    assert!((1..=3).contains(&asked), "{:?}", f.site.hits());
    // another title read: the result follows over the kept pages, and nothing more is asked
    type_text(
        cx,
        &e,
        &ALBUM.replace("{ css = \"h1.title\" }", "{ css = \"a.photo\", attr = \"href\" }"),
    );
    assert_eq!(title_of(&e, cx).as_deref(), Some("/photo/a3-0"));
    assert_eq!(pages(&f.site), asked, "typing asked for nothing");
    // nothing written until Save
    assert_eq!(files(&sites_dir(&f)), Vec::<String>::new());
    click(cx, "editor-save");
    assert_eq!(files(&sites_dir(&f)), ["album-html.toml"]);
    assert!(cx.debug_bounds("editor-said").is_some());
    assert_eq!(
        e.read_with(cx, |e, _| e.path.clone()),
        Some(sites_dir(&f).join("album-html.toml"))
    );
    // saved: leaving doesn't ask, and the Sites list shows it
    click(cx, "editor-close");
    assert_eq!(screen(&view, cx), Screen::Sites);
    let s = section(&view, cx);
    frame(cx);
    let defs = s.read_with(cx, |s, _| s.view.clone().unwrap().defs);
    let mine = defs.iter().position(|d| d.id == "album-html").unwrap();
    assert!(matches!(defs[mine].source, Source::User(_)));
    // its row's Edit opens the file again, and Save writes it in place
    click(cx, ("site-edit", mine));
    assert_eq!(
        screen(&view, cx),
        Screen::SiteEditor(Some(sites_dir(&f).join("album-html.toml")))
    );
    let e = editor(&view, cx);
    type_text(cx, &e, &ALBUM.replace("Album pages", "Album pages, edited"));
    click(cx, "editor-save");
    assert!(!shown(cx, "editor-replace-ask"), "its own file needs no ask");
    assert_eq!(files(&sites_dir(&f)), ["album-html.toml"]);
    let on_disk = std::fs::read_to_string(sites_dir(&f).join("album-html.toml")).unwrap();
    assert!(on_disk.contains("Album pages, edited"));
}

#[gpui_kit::test]
fn save_over_another_file_asks(cx: &mut TestAppContext) {
    let f = fixture();
    std::fs::create_dir_all(sites_dir(&f)).unwrap();
    // a file of that name whose definition has another id: no clash for the validator, a file for the owner
    let theirs = ALBUM.replace("id = \"album-html\"", "id = \"theirs\"");
    std::fs::write(sites_dir(&f).join("album-html.toml"), &theirs).unwrap();
    let (view, cx) = open(cx, &f);
    let e = new_tested(&view, cx, &f);
    let _ = e;
    click(cx, "editor-save");
    assert!(shown(cx, "editor-replace-ask"));
    assert_eq!(
        std::fs::read_to_string(sites_dir(&f).join("album-html.toml")).unwrap(),
        theirs
    );
    click(cx, "editor-replace-cancel");
    assert!(!shown(cx, "editor-replace-ask"));
    click(cx, "editor-save");
    click(cx, "editor-replace");
    assert_eq!(
        std::fs::read_to_string(sites_dir(&f).join("album-html.toml")).unwrap(),
        ALBUM
    );
}

#[gpui_kit::test]
fn edit_a_copy_of_builtin(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let s = open_section(&view, cx);
    let defs = s.read_with(cx, |s, _| s.view.clone().unwrap().defs);
    let i = defs.iter().position(|d| d.id == "lychee").unwrap();
    assert!(!shown(cx, ("site-edit", i)), "a built-in has no Edit, only a copy");
    click(cx, ("site-copy", i));
    assert_eq!(screen(&view, cx), Screen::SiteEditor(None));
    let e = editor(&view, cx);
    let text = e.read_with(cx, |e, cx| e.text.read(cx).value().to_string());
    assert!(text.contains("id = \"lychee-copy\""), "{text}");
    assert!(text.contains("(copy)\""), "{text}");
    // the copy checks clean (a fresh id), and saves as its own file
    let checked = e.read_with(cx, |e, _| e.checked.clone()).unwrap();
    assert!(checked.got.is_ok(), "{checked:?}");
    click(cx, "editor-save");
    assert_eq!(files(&sites_dir(&f)), ["lychee-copy.toml"]);
    // the built-in is untouched
    let engine = dl(&view, cx);
    let (builtin, path) = engine.site_text("lychee").unwrap();
    assert!(path.is_none() && builtin.contains("id = \"lychee\""));
    let defs = engine.sites().defs;
    let builtin = defs.iter().find(|d| d.id == "lychee").unwrap();
    assert_eq!(builtin.source, Source::Builtin);
    assert!(
        defs.iter()
            .any(|d| d.id == "lychee-copy" && matches!(d.source, Source::User(_)))
    );
}

#[gpui_kit::test]
fn unsaved_leave_asks(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    open_section(&view, cx);
    click(cx, "sites-new");
    let e = editor(&view, cx);
    // the template untouched: nothing to lose, so no ask
    click(cx, "editor-close");
    assert_eq!(screen(&view, cx), Screen::Sites);
    click(cx, "sites-new");
    let e2 = editor(&view, cx);
    assert!(e != e2, "a new editor each time");
    type_text(cx, &e2, ALBUM);
    // the sidebar, Esc, the close button: each asks, and Stay keeps the text
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    assert!(matches!(screen(&view, cx), Screen::SiteEditor(_)));
    assert!(shown(cx, "editor-leave-ask"));
    click(cx, "editor-stay");
    assert!(!shown(cx, "editor-leave-ask"));
    cx.update(|window, cx| {
        e2.read(cx).text_focus(cx).focus(window, cx);
    });
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(shown(cx, "editor-leave-ask"), "Esc asks too");
    click(cx, "editor-leave");
    assert_eq!(screen(&view, cx), Screen::Sites, "Leave goes where Esc was going");
    assert!(view.read_with(cx, |app, _| app.site_editor.is_none()));
    assert_eq!(files(&sites_dir(&f)), Vec::<String>::new(), "nothing written");
}

#[gpui_kit::test]
fn error_line_click(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    open_section(&view, cx);
    click(cx, "sites-new");
    let e = editor(&view, cx);
    // an unknown key on line 14, then a header table (a credential's way in)
    let bad = ALBUM.replace("per_page = 7", "per_page = 7\ncolour = \"red\"");
    type_text(cx, &e, &bad);
    let errors = e.read_with(cx, |e, _| e.checked.clone()).unwrap().got.unwrap_err();
    assert_eq!(errors[0].line, Some(14), "{errors:?}");
    assert!(shown(cx, ("editor-error", 0usize)));
    click(cx, ("editor-error", 0usize));
    let at = e.read_with(cx, |e, cx| e.text.read(cx).cursor_position());
    assert_eq!((at.line, at.character), (13, 0));
    let headers = ALBUM.replace("[post]", "[headers]\nreferer = \"x\"\n\n[post]");
    type_text(cx, &e, &headers);
    let errors = e.read_with(cx, |e, _| e.checked.clone()).unwrap().got.unwrap_err();
    assert!(errors[0].message.contains("can't set request headers"), "{errors:?}");
    assert_eq!(pages(&f.site), 0);
}

fn answer_picker(cx: &mut VisualTestContext, file: PathBuf) {
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.files && !options.directories, "a file");
        Some(vec![file])
    });
    frame(cx);
}

#[gpui_kit::test]
fn import_flow(cx: &mut TestAppContext) {
    let f = fixture();
    let shared = f.d.path().join("shared.toml");
    std::fs::write(&shared, ALBUM).unwrap();
    let (view, cx) = open(cx, &f);
    let s = open_section(&view, cx);
    click(cx, "sites-import");
    answer_picker(cx, shared.clone());
    assert!(shown(cx, "import-preview"));
    let p = s.read_with(cx, |s, _| s.import.as_ref().unwrap().preview.clone());
    assert_eq!((p.id.as_str(), p.name.as_str()), ("album-html", "Album pages"));
    assert_eq!(p.hosts, ["127.0.0.1"]);
    assert!(p.problems.is_empty() && p.replaces.is_none(), "{p:?}");
    assert_eq!(
        files(&sites_dir(&f)),
        Vec::<String>::new(),
        "nothing written before Add"
    );
    click(cx, "import-add");
    assert!(!shown(cx, "import-preview"));
    assert_eq!(files(&sites_dir(&f)), ["album-html.toml"]);
    let listed = s.read_with(cx, |s, _| s.view.clone().unwrap().defs);
    assert!(listed.iter().any(|d| d.id == "album-html"));
    // the same file again replaces it: said, and Add asks before writing
    std::fs::write(&shared, ALBUM.replace("Album pages", "Album pages, theirs")).unwrap();
    click(cx, "sites-import");
    answer_picker(cx, shared.clone());
    assert!(cx.debug_bounds("import-replaces").is_some());
    click(cx, "import-add");
    assert!(shown(cx, "import-replace"));
    assert!(
        !std::fs::read_to_string(sites_dir(&f).join("album-html.toml"))
            .unwrap()
            .contains("theirs")
    );
    click(cx, "import-replace");
    assert!(
        std::fs::read_to_string(sites_dir(&f).join("album-html.toml"))
            .unwrap()
            .contains("theirs")
    );
    assert_eq!(files(&sites_dir(&f)), ["album-html.toml"]);
    // a file carrying a credential: its problem shows, and Add adds nothing
    let token = f.d.path().join("token.toml");
    let bad = ALBUM
        .replace("id = \"album-html\"", "id = \"tokened\"")
        .replace("[list]", "[vars]\ntoken = { query = \"t\" }\n\n[list]");
    std::fs::write(&token, bad).unwrap();
    click(cx, "sites-import");
    answer_picker(cx, token);
    assert!(shown(cx, ("import-problem", 0usize)));
    click(cx, "import-add");
    assert!(shown(cx, "import-preview"), "Add is off");
    assert_eq!(files(&sites_dir(&f)), ["album-html.toml"]);
    // Open in editor: its text, unsaved, in the editor
    click(cx, "import-open");
    assert_eq!(screen(&view, cx), Screen::SiteEditor(None));
    let e = editor(&view, cx);
    assert!(e.read_with(cx, |e, cx| e.text.read(cx).value().contains("tokened")));
    // a file not ending in .toml isn't read
    click(cx, "editor-close");
    let s = section(&view, cx);
    let other = f.d.path().join("notes.txt");
    std::fs::write(&other, ALBUM).unwrap();
    click(cx, "sites-import");
    answer_picker(cx, other);
    assert_eq!(
        s.read_with(cx, |s, _| s.problem.clone()).as_deref(),
        Some(mezzotint_app::sites::NOT_TOML)
    );
    assert_eq!(pages(&f.site), 0, "an import reads no address");
}

#[gpui_kit::test]
fn editor_hidden_by_cover(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let e = new_tested(&view, cx, &f);
    let _ = e;
    assert!(shown(cx, "site-editor"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(shown(cx, "cover"));
    for id in ["site-editor", "editor-text", "editor-result", "editor-test"] {
        assert!(!shown(cx, id), "{id} drawn under the cover");
    }
    cx.update(|window, _| {
        let title = window.window_title();
        assert!(!title.contains("Album") && !title.contains("127.0.0.1"), "{title}");
    });
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(shown(cx, "site-editor"), "back as it was, its text kept");
}

fn run(id: &str, cx: &mut VisualTestContext) -> bool {
    let id = id.to_string();
    let ran = cx.update(|window, cx| actions::run(&id, window, cx));
    frame(cx);
    ran
}

#[gpui_kit::test]
fn editor_actions_dispatch(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    // from another screen: New definition opens the editor; Import… goes to Sites and asks for a file
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    assert!(run("sites.import", cx));
    assert_eq!(screen(&view, cx), Screen::Sites);
    let shared = f.d.path().join("shared.toml");
    std::fs::write(&shared, ALBUM).unwrap();
    answer_picker(cx, shared);
    assert!(shown(cx, "import-preview"));
    assert!(run("sites.new", cx));
    assert_eq!(screen(&view, cx), Screen::SiteEditor(None));
    let e = editor(&view, cx);
    assert!(!run("sites.new", cx), "not again over the editor");
    type_text(cx, &e, ALBUM);
    type_address(cx, &e, &f.site.url("/album/3"));
    cx.update(|window, cx| e.read(cx).text_focus(cx).focus(window, cx));
    assert!(run("editor.test", cx));
    assert_eq!(title_of(&e, cx).as_deref(), Some("Album 3"));
    assert!(run("editor.save", cx));
    assert_eq!(files(&sites_dir(&f)), ["album-html.toml"]);
    assert!(run("editor.close", cx));
    assert_eq!(screen(&view, cx), Screen::Sites);
    assert!(!run("editor.save", cx), "only in the editor");
}

#[gpui_kit::test]
fn replace_ask_goes_with_new_text(cx: &mut TestAppContext) {
    let f = fixture();
    std::fs::create_dir_all(sites_dir(&f)).unwrap();
    let theirs = ALBUM.replace("id = \"album-html\"", "id = \"theirs\"");
    std::fs::write(sites_dir(&f).join("album-html.toml"), &theirs).unwrap();
    let (view, cx) = open(cx, &f);
    let e = new_tested(&view, cx, &f);
    click(cx, "editor-save");
    assert!(shown(cx, "editor-replace-ask"));
    // the ask was for that text: other text (another id, so another file) must be saved, and asked, anew
    type_text(cx, &e, &ALBUM.replace("album-html", "album-two"));
    assert!(!shown(cx, "editor-replace-ask"));
    assert!(e.read_with(cx, |e, _| e.replace.is_none()));
    assert_eq!(
        std::fs::read_to_string(sites_dir(&f).join("album-html.toml")).unwrap(),
        theirs
    );
}

#[gpui_kit::test]
fn stale_test_result_dropped(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    open_section(&view, cx);
    click(cx, "sites-new");
    let e = editor(&view, cx);
    type_text(cx, &e, ALBUM);
    type_address(cx, &e, &f.site.url("/album/3"));
    // Test pressed, then the title read changed before its answer: the answer is for the old text, so the kept
    // pages are walked again with the new one
    e.update(cx, SiteEditor::test);
    let other = ALBUM.replace("{ css = \"h1.title\" }", "{ css = \"a.photo\", attr = \"href\" }");
    e.update_in(cx, |e, window, cx| {
        e.text.update(cx, |s, cx| s.set_value(other, window, cx));
    });
    frame(cx);
    assert!(pages(&f.site) > 0, "the Test read the site");
    assert_eq!(title_of(&e, cx).as_deref(), Some("/photo/a3-0"));
    assert!(!e.read_with(cx, |e, _| e.testing));
}

#[gpui_kit::test]
fn save_waits_for_save(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let e = new_tested(&view, cx, &f);
    e.update(cx, |e, cx| {
        e.save(false, cx);
        assert!(e.saving, "a save on its way");
        e.save(false, cx); // waits: no second save
    });
    // typed while the save is on its way: still unsaved after it
    let more = ALBUM.replace("Album pages", "Album pages, more");
    e.update_in(cx, |e, window, cx| {
        e.text.update(cx, |s, cx| s.set_value(more, window, cx));
    });
    frame(cx);
    assert!(!e.read_with(cx, |e, _| e.saving));
    assert_eq!(files(&sites_dir(&f)), ["album-html.toml"]);
    assert!(e.read_with(cx, SiteEditor::unsaved), "the text typed since isn't saved");
}

#[gpui_kit::test]
fn site_actions_wait_under_cheat_sheet(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    view.update(cx, |a, cx| {
        a.cheat_sheet = true;
        cx.notify();
    });
    frame(cx);
    assert!(!run("sites.new", cx), "inert under the cheat-sheet");
    assert_ne!(screen(&view, cx), Screen::SiteEditor(None));
    view.update(cx, |a, cx| {
        a.cheat_sheet = false;
        cx.notify();
    });
    frame(cx);
    assert!(run("sites.new", cx));
    assert_eq!(screen(&view, cx), Screen::SiteEditor(None));
}

#[gpui_kit::test]
fn arrival_keeps_unsaved_editor(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    open_section(&view, cx);
    click(cx, "sites-new");
    let e = editor(&view, cx);
    type_text(cx, &e, ALBUM);
    let a = mezzotint_app::send::Arrival {
        addresses: vec![f.site.url("/g/arrived-2-800-0")],
        ignored: 0,
        open: None,
    };
    view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    frame(cx);
    // not the owner's move: no ask, and the editor stays with its text
    assert!(matches!(screen(&view, cx), Screen::SiteEditor(_)));
    assert!(!shown(cx, "editor-leave-ask"));
    assert!(e.read_with(cx, SiteEditor::unsaved));
}
