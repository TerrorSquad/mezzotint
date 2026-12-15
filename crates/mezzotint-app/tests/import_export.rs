//! Import a folder and export a gallery from the window (ADR 0016): the Import screen's preview, ticks, mode and
//! toast with its Undo; the Export dialog's warning, shown every time in an encrypted library and never in a plain one.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::export_view::{WARNING, WARNING_SIDECARS};
use mezzotint_core::library::OpenLibrary;
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// Import a folder, chosen in Galleries' More menu (as choosing the row runs it).
fn import(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::ImportFolder), cx));
    frames(cx);
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| texts(window).iter().map(|t| t.text().to_string()).collect())
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> std::sync::Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn png(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(6, 6, image::Rgb([shade, 90, 255 - shade]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// `<root>/Trip` with a picture, and `Day one` and `Day two` with one each.
fn source(root: &Path) -> PathBuf {
    let src = root.join("Trip");
    std::fs::create_dir_all(src.join("Day one")).unwrap();
    std::fs::create_dir_all(src.join("Day two")).unwrap();
    std::fs::write(src.join("a.png"), png(1)).unwrap();
    std::fs::write(src.join("Day one/b.png"), png(2)).unwrap();
    std::fs::write(src.join("Day two/c.png"), png(3)).unwrap();
    src
}

fn answer_picker(cx: &mut VisualTestContext, dir: PathBuf) {
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.directories && !options.files, "folders only");
        Some(vec![dir])
    });
    frames(cx);
}

fn titles(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    let lib = lib(view, cx);
    lib.sync().unwrap();
    let mut t: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.title).collect();
    t.sort();
    t
}

#[gpui_kit::test]
fn import_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let src = source(d.path());
    let (view, cx) = open(cx, &data, d.path(), None);

    import(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Import);
    click(cx, "import-choose");
    answer_picker(cx, src.clone());
    let texts = painted(cx);
    for t in ["Trip", "Day one", "Day two"] {
        assert!(texts.iter().any(|x| x == t), "{t} in the preview: {texts:?}");
    }
    // untick Day one
    click(cx, ("import-row", 1usize));
    click(cx, "import-start");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Made 2 galleries, 2 pictures."));
    assert_eq!(titles(&view, cx), ["Day two", "Trip", "alpha"]);
    assert!(src.join("a.png").exists(), "a copy leaves the folder as it was");

    // the toast's Undo sets the new galleries aside
    click(cx, "toast-undo");
    assert_eq!(titles(&view, cx), ["alpha"]);
    assert_eq!(lib(&view, cx).trash().unwrap().galleries.len(), 2);
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(
        toast.as_deref(),
        Some("Undone: Import 2 galleries"),
        "the undo entry's words"
    );
}

#[gpui_kit::test]
fn import_move_says_so(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let src = source(d.path());
    let (view, cx) = open(cx, &data, d.path(), None);
    import(cx);
    click(cx, "import-choose");
    answer_picker(cx, src.clone());
    click(cx, "import-move");
    assert!(painted(cx).iter().any(|t| t == mezzotint_app::import_view::MOVE_NOTE));
    click(cx, "import-start");
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(
        toast.as_deref(),
        Some("Made 3 galleries, 3 pictures. The originals were removed.")
    );
    assert!(!src.join("a.png").exists() && !src.join("Day two/c.png").exists());
}

/// Opens the export dialog from the galleries' bulk bar for every gallery.
fn export_all(cx: &mut VisualTestContext) {
    // the picks stay after an export, as after Tag…: a second round picks nothing again
    let picking = cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("select-all").is_some()
    });
    if !picking {
        click(cx, "select");
        click(cx, "select-all");
    }
    assert!(common::bulk_more(cx, "Export…"));
}

#[gpui_kit::test]
fn export_warning_every_time(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2), ("beta", 1)]);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let (view, cx) = open(cx, &data, d.path(), Some(K1));
    for round in 1..=2 {
        export_all(cx);
        assert!(painted(cx).iter().any(|t| t == WARNING), "round {round}: the warning");
        click(cx, "export-zip");
        click(cx, "export-choose");
        answer_picker(cx, out.clone());
        assert!(
            std::fs::read_dir(&out).unwrap().count() == (round - 1) * 2,
            "nothing written before Export anyway"
        );
        click(cx, "export-confirm");
        let rows = view.read_with(cx, |a, cx| a.export.as_ref().unwrap().read(cx).rows.clone());
        assert!(
            rows.iter()
                .all(|r| matches!(r, mezzotint_app::export_view::RowState::Done(_))),
            "{rows:?}"
        );
        click(cx, "export-close");
        assert!(view.read_with(cx, |a, _| a.export.is_none()));
    }
    let mut made: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    made.sort();
    assert_eq!(made, ["alpha 2.zip", "alpha.zip", "beta 2.zip", "beta.zip"]);
}

#[gpui_kit::test]
fn export_plain_no_warning(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    // from the gallery's own More menu
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    click(cx, "pictures-more");
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        gpui_kit::test::TestQueryExt::find_all_by_role(&*window, gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some("Export gallery…"))
            .expect("Export gallery… in More")
            .bounds()
            .center()
    });
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(!painted(cx).iter().any(|t| t == WARNING));
    cx.update(|window, _| assert!(window.try_find("export-confirm").is_none()));
    click(cx, "export-choose");
    answer_picker(cx, out.clone());
    let folder = out.join("alpha");
    assert!(folder.is_dir(), "a plain library exports once the folder is chosen");
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    // the fixture's pictures carry only their own file's address, which is no source page: nothing to write for
    // them; the gallery's file is written
    assert_eq!(
        names,
        ["0001.png", "0002.png", "gallery.xmp"],
        "the XMP files are on by default"
    );
}

/// An AVIF with EXIF can't have it taken out: the toast says it was left out, and why, in plain words.
#[gpui_kit::test]
fn import_says_avif_left_out(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let src = d.path().join("Phone");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), png(1)).unwrap();
    let mut avif = b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf".to_vec();
    avif.extend_from_slice(b"Exif\0\0MM\0*GPS camera");
    std::fs::write(src.join("b.avif"), avif).unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    import(cx);
    click(cx, "import-choose");
    answer_picker(cx, src);
    click(cx, "import-start");
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(
        toast.as_deref(),
        Some("Made 1 gallery, 1 picture. 1 was left out: its camera and place details can't be removed.")
    );
}

/// Import a folder is a row of Galleries' More menu, never another toolbar button (the toolbar is full at 1024 px).
#[gpui_kit::test]
fn import_from_more_menu(cx: &mut TestAppContext) {
    assert!(mezzotint_app::actions::GALLERIES_MORE.contains(&"galleries.import"));
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    assert!(cx.update(|window, _| window.try_find("galleries-import").is_none()));
    assert!(view.read_with(cx, |a, cx| {
        a.galleries.as_ref().unwrap().read(cx).available("galleries.import")
    }));
    import(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Import);
}

/// The Export dialog has the keyboard while it shows: Esc closes it, and the grid under it doesn't take that Esc
/// (it used to stay open, Esc leaving the bulk bar under it instead; found by the crawler).
#[gpui_kit::test]
fn export_dialog_takes_esc(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    export_all(cx);
    assert!(view.read_with(cx, |a, _| a.export.is_some()), "the dialog opened");
    let picking = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |a, cx| a.galleries.as_ref().unwrap().read(cx).selecting)
    };
    let before = picking(&view, cx);
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.export.is_none()), "Esc closed it");
    assert_eq!(picking(&view, cx), before, "the grid under it kept its picks");
}

/// The soak (M29) found the Export dialog listing all 499 galleries of a big library without scrolling: Close and
/// Choose where… 26,000 px down, out of the window, so it couldn't be closed by a click. Its galleries scroll in a
/// list of their own; the buttons stay in the window, and Esc still closes it.
#[gpui_kit::test]
fn export_dialog_fits_many_galleries(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..40).map(|i| format!("g{i:02}")).collect();
    let galleries: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = library(d.path(), None, &galleries);
    let (view, cx) = open(cx, &data, d.path(), None);
    export_all(cx);
    frames(cx);
    let window = cx.update(|window, _| window.viewport_size());
    for id in ["export-close", "export-choose"] {
        let b = cx
            .update(|window, cx| {
                window.render_frame(cx);
                window.try_find(id).map(|e| e.bounds())
            })
            .unwrap_or_else(|| panic!("{id} drawn"));
        assert!(b.bottom() <= window.height, "{id} at {b:?}, the window {window:?}");
    }
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.export.is_none()), "Esc closed it");
}

/// Opened from **Export to…**'s chooser ("A folder…"), the dialog has the keyboard too: Esc closes it, not the
/// screen under it (the soak, M29, found Esc going past it).
#[gpui_kit::test]
fn export_from_chooser_takes_esc(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    // from Settings, where nothing is picked: the soak's walk
    view.update(cx, |a, cx| a.go(Screen::Settings, cx));
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::ExportTo), cx));
    frames(cx);
    click(cx, "export-to-folder");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.export.is_some()), "the dialog opened");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.export.is_none()), "Esc closed it");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Settings,
        "and only it"
    );
}

/// The XMP box is on by default, drawn only while Folder is chosen, and ticking it off or choosing ZIP changes
/// what is written.
#[gpui_kit::test]
fn export_dialog_sidecars_box_only_for_folder(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    export_all(cx);
    let drawn = |cx: &mut VisualTestContext| cx.update(|window, _| window.try_find("export-sidecars").is_some());
    assert!(drawn(cx), "Folder is the default");
    let label = cx.update(|window, _| {
        window
            .try_find("export-sidecars")
            .and_then(|e| e.label().map(String::from))
    });
    assert_eq!(
        label.as_deref(),
        Some("Write tags, ratings, notes and sources as XMP files")
    );
    assert!(
        view.read_with(cx, |a, cx| a.export.as_ref().unwrap().read(cx).sidecars),
        "on by default"
    );
    click(cx, "export-sidecars");
    assert!(!view.read_with(cx, |a, cx| a.export.as_ref().unwrap().read(cx).sidecars));
    click(cx, "export-zip");
    assert!(!drawn(cx), "ZIP has none");
    click(cx, "export-cbz");
    assert!(!drawn(cx), "CBZ has none");
    click(cx, "export-folder");
    assert!(drawn(cx));
}

/// An encrypted library's warning also says the XMP files are plain, while the box is ticked and Folder chosen.
#[gpui_kit::test]
fn encrypted_warning_names_sidecars(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (_view, cx) = open(cx, &data, d.path(), Some(K1));
    export_all(cx);
    let says = |cx: &mut VisualTestContext| painted(cx).iter().any(|t| t == WARNING_SIDECARS);
    assert!(says(cx), "ticked, Folder");
    click(cx, "export-sidecars");
    assert!(!says(cx), "unticked");
    click(cx, "export-sidecars");
    assert!(says(cx));
    click(cx, "export-zip");
    assert!(!says(cx), "ZIP writes none");
    assert!(painted(cx).iter().any(|t| t == WARNING), "the plain-copy warning stays");
}

// ---- M48 Task 3: what comes along ----

use common::ways_in::{eagle_library, hydrus_folder};
use mezzotint_app::import_view::{BRING, COPY_ONLY_LINE, EAGLE_LINE};
use mezzotint_core::import::Mode;

fn toast_text(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
        .unwrap_or_default()
}

fn import_view(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
) -> Entity<mezzotint_app::import_view::ImportView> {
    view.read_with(cx, |a, _| a.import.clone()).unwrap()
}

#[gpui_kit::test]
fn import_line_counts_carried(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let src = hydrus_folder(d.path());
    let (view, cx) = open(cx, &data, d.path(), None);
    import(cx);
    click(cx, "import-choose");
    answer_picker(cx, src);
    let texts = painted(cx);
    assert!(
        texts
            .iter()
            .any(|t| t == "Tags, ratings and notes come along for 2 pictures."),
        "{texts:?}"
    );
    click(cx, "import-start");
    assert_eq!(
        toast_text(&view, cx),
        "Made 1 gallery, 2 pictures. Tags and ratings came along for 2 pictures."
    );
}

#[gpui_kit::test]
fn eagle_plan_disables_move(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let lib_dir = eagle_library(d.path());
    let (view, cx) = open(cx, &data, d.path(), None);
    import(cx);
    click(cx, "import-choose");
    answer_picker(cx, lib_dir.clone());
    let texts = painted(cx);
    for line in [EAGLE_LINE, COPY_ONLY_LINE] {
        assert!(texts.iter().any(|t| t == line), "{line}: {texts:?}");
    }
    click(cx, "import-move");
    assert_eq!(
        import_view(&view, cx).read_with(cx, |v, _| v.mode),
        Mode::Copy,
        "Move stays off"
    );
    click(cx, "import-start");
    let said = toast_text(&view, cx);
    assert!(said.starts_with("Made 3 galleries, 4 pictures."), "{said}");
    assert!(said.contains("Tags and ratings came along for 2 pictures."), "{said}");
    assert!(
        said.contains("1 Eagle picture note left out: Mezzotint keeps notes per gallery."),
        "{said}"
    );
    assert!(lib_dir.join("images/ONE.info/one.png").exists(), "copied, never moved");
}

#[gpui_kit::test]
fn bring_switch_only_with_carried(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let plain = source(d.path());
    let src = hydrus_folder(d.path());
    let (view, cx) = open(cx, &data, d.path(), None);
    import(cx);
    click(cx, "import-choose");
    answer_picker(cx, plain);
    let drawn = |cx: &mut VisualTestContext| {
        cx.update(|w, _| mezzotint_app::qa::socket::where_in(w, "import-bring"))
            .is_some()
    };
    assert!(!drawn(cx), "no switch with nothing to bring");
    click(cx, "import-choose");
    answer_picker(cx, src.clone());
    assert!(drawn(cx), "{BRING}");
    assert!(import_view(&view, cx).read_with(cx, |v, _| v.bring), "on by default");
    click(cx, "import-bring");
    assert!(!import_view(&view, cx).read_with(cx, |v, _| v.bring));
    // a new plan turns it on again
    click(cx, "import-choose");
    answer_picker(cx, src);
    assert!(
        import_view(&view, cx).read_with(cx, |v, _| v.bring),
        "on again for a new plan"
    );
    click(cx, "import-bring");
    click(cx, "import-start");
    assert_eq!(toast_text(&view, cx), "Made 1 gallery, 2 pictures.");
    let lib = lib(&view, cx);
    lib.sync().unwrap();
    let g = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == "Hydrus")
        .unwrap();
    assert!(lib.picture_tags(&g.name).unwrap().is_empty(), "nothing brought");
}

/// An Eagle library dropped on the window (M46's drop path) plans as an Eagle library.
#[gpui_kit::test]
fn dropped_eagle_library_plans_as_eagle(cx: &mut TestAppContext) {
    use gpui_kit::{ExternalPaths, FileDropEvent, InputEvent as _};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let lib_dir = eagle_library(d.path());
    let (view, cx) = open(cx, &data, d.path(), None);
    let at = cx.update(|window, _| {
        let size = window.viewport_size();
        gpui_kit::point(size.width * 0.75, size.height * 0.6)
    });
    cx.update(|window, cx| {
        let paths = ExternalPaths(vec![lib_dir].into());
        window.dispatch_event(FileDropEvent::Entered { position: at, paths }.to_platform_input(), cx);
        window.dispatch_event(FileDropEvent::Submit { position: at }.to_platform_input(), cx);
    });
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Import);
    let titles: Vec<String> =
        import_view(&view, cx).read_with(cx, |v, _| v.plan.iter().map(|g| g.title.clone()).collect());
    assert_eq!(titles, ["Trips", "Trips / Beach", "Pictures"]);
    assert!(painted(cx).iter().any(|t| t == EAGLE_LINE));
}

/// A sidecar that won't read is skipped, and the notice counts it.
#[gpui_kit::test]
fn import_counts_unread_tag_files(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let src = d.path().join("Odd");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), png(40)).unwrap();
    std::fs::write(src.join("a.png.xmp"), "<not xml").unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    import(cx);
    click(cx, "import-choose");
    answer_picker(cx, src);
    click(cx, "import-start");
    assert_eq!(
        toast_text(&view, cx),
        "Made 1 gallery, 1 picture. 1 tag file couldn't be read and was skipped."
    );
}
