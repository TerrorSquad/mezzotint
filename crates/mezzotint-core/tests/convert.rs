//! Encrypting a plain library and changing a key (ADR 0016): what the library means is kept (every picture's plain
//! bytes, every JSON file with the names mapped, every title), a stop anywhere resumes to the same end, nothing plain
//! is left, and a half-converted library is never opened.
#![allow(clippy::unwrap_used, clippy::case_sensitive_file_extension_comparisons)]

use crate::common;

use mezzotint_core::convert::{
    ConvertError, Done, KEY_CHECK_NEXT, Kind, Progress, begin, begin_with, finish_commit, in_progress, journal_path,
    next_key_fits,
};
use mezzotint_core::download::archive::{Archive, archive_ids};
use mezzotint_core::download::favourites::state::file_name as favourite_file;
use mezzotint_core::download::job::job_id;
use mezzotint_core::download::watch::watch_id;
use mezzotint_core::key::{Key, KeyState, key_state};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::ports::list_pages::list_page_of;
use mezzotint_core::sealed::SEALED_MAGIC;
use mezzotint_core::stored::{read_stored, write_stored};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
const K3: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const JOB_URL: &str = "https://example.com/alpha";
const SUB_URL: &str = "https://example.com/watched";
const FAV_URL: &str = "https://www.example.com/showfavorites.php?userid=1&folderid=2";

fn k(s: &str) -> Key {
    Key::parse(s).unwrap()
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn address(i: u32) -> String {
    format!("https://archive.test/full/pic{i}.jpg")
}

/// A fixture library copy (`plain`, or `keyed` under K1) with own files beside it: prefs, a job naming the first
/// gallery and one of its pictures, a subscription the job reports to, a favourites folder, collections, a partial
/// download, the owner's site definition, a model and three archive records.
fn library(name: &str) -> (tempfile::TempDir, PathBuf, Option<Key>) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(name, &data);
    if name == "plain" {
        // an encryption refuses a folder it can't give an id (`plain_named_folders_refused`)
        std::fs::remove_dir_all(data.join("images/Not_A_Gallery")).unwrap();
    }
    let key = (name == "keyed").then(|| k(K1));
    let key = key.as_ref();
    let (gallery, picture) = first_picture(&data, key);
    let own = data.join("mezzotint");
    for sub in ["jobs", "favourites", "partial", "sites", "models"] {
        std::fs::create_dir_all(own.join(sub)).unwrap();
    }
    let w = |p: PathBuf, v: &Value| write_stored(&p, v.to_string().as_bytes(), key).unwrap();
    w(own.join("prefs.json"), &json!({"appearance": {"theme": "dark"}}));
    let job = job_id(JOB_URL, "#g", "", key);
    w(
        own.join(format!("jobs/{job}.json")),
        &json!({"id": job, "url": JOB_URL, "selector": "#g", "slideshowSelector": "", "name": gallery,
            "watch": watch_id(SUB_URL, key), "items": [{"file": picture, "status": "done"}]}),
    );
    w(
        own.join("subscriptions.json"),
        &json!([{"id": watch_id(SUB_URL, key), "url": SUB_URL, "kind": "gallery"}]),
    );
    let fav = favourite_file(FAV_URL, list_page_of(FAV_URL).unwrap(), key).unwrap();
    w(own.join("favourites").join(fav), &json!({"url": FAV_URL, "photos": {}}));
    w(
        data.join("collections.json"),
        &json!([{"id": "c1", "name": "Mine", "galleries": [gallery]}]),
    );
    // a video of several sealed chunks, streamed through, never held whole
    let video: Vec<u8> = (0..200_000u32).map(|i| u8::try_from(i % 251).unwrap()).collect();
    let vname = format!("{}.mp4", mezzotint_core::key::content_id(&video, key));
    write_stored(&data.join("images").join(&gallery).join(vname), &video, key).unwrap();
    // files later milestones added: near copies marked "not the same" (picture names)
    w(own.join("not-same.json"), &json!({"pairs": [[picture, picture]]}));
    w(
        own.join("site-health.json"),
        &json!({"sites": {"example.com": {"ok": 1, "recent": [{"at": 1}]}}}),
    );
    // a site's sign-in cookies: an encryption seals them
    w(
        own.join("cookies.json"),
        &json!({"example.com": {"cookies": [{"name": "sid", "value": "secret-cookie"}]}}),
    );
    std::fs::write(own.join("partial/abc.part"), b"half a picture").unwrap();
    std::fs::write(own.join("sites/mine.toml"), b"# the owner's own\n").unwrap();
    std::fs::write(own.join("models/m.onnx"), b"weights").unwrap();
    {
        let lib = OpenLibrary::open(data.clone(), &no_env, key.map(|_| k(K1))).unwrap();
        let mut a = Archive::open(&lib).unwrap();
        for i in 1..=3 {
            a.record(&archive_ids([address(i).as_str()]), key);
        }
        a.flush(&lib).unwrap();
    }
    (d, data, key.map(|_| k(K1)))
}

/// The first live gallery folder (by name) and its first picture.
fn first_picture(data: &Path, key: Option<&Key>) -> (String, String) {
    let _ = key;
    let mut dirs: Vec<_> = std::fs::read_dir(data.join("images"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
        .collect();
    dirs.sort();
    for g in dirs {
        let mut files: Vec<_> = std::fs::read_dir(data.join("images").join(&g))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.len() == 16 || n.len() == 17)
            .collect();
        files.sort();
        if let Some(f) = files.into_iter().next() {
            return (g, f);
        }
    }
    panic!("no picture");
}

fn sha(bytes: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(bytes).iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn is_picture(n: &str) -> bool {
    let b = n.strip_suffix(".deleted").unwrap_or(n).as_bytes();
    (16..=17).contains(&b.len()) && b[..12].iter().all(u8::is_ascii_hexdigit) && b[12] == b'.'
}

fn replace(v: &mut Value, map: &BTreeMap<String, String>) {
    match v {
        Value::String(s) => {
            if let Some(n) = map.get(s.as_str()) {
                s.clone_from(n);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| replace(x, map)),
        Value::Object(o) => {
            let old = std::mem::take(o);
            for (k, mut x) in old {
                replace(&mut x, map);
                o.insert(map.get(&k).cloned().unwrap_or(k), x);
            }
        }
        _ => {}
    }
}

fn all_files(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if e.file_type().unwrap().is_dir() {
            all_files(&e.path(), base, out);
        } else {
            out.push(e.path().strip_prefix(base).unwrap().to_string_lossy().into_owned());
        }
    }
    out.sort();
}

/// A gallery as it means: each file by its content (pictures by their plain bytes' digest), JSON parsed with the
/// picture names put as those digests, and the title (`gallery.json` `title`, else the folder name).
fn gallery_meaning(dir: &Path, folder: &str, key: Option<&Key>) -> Value {
    let mut files = Vec::new();
    all_files(dir, dir, &mut files);
    let mut names = BTreeMap::new();
    for f in files.iter().filter(|f| !f.contains('/') && is_picture(f)) {
        let id = format!("pic:{}", sha(&read_stored(&dir.join(f), key).unwrap()));
        let base = f.strip_suffix(".deleted").unwrap_or(f);
        names.insert(base.to_string(), id.clone());
        names.insert(f.clone(), if base == f { id } else { format!("{id}.deleted") });
    }
    let mut out = BTreeMap::new();
    for f in &files {
        let plain = read_stored(&dir.join(f), key).unwrap();
        let path: Vec<String> = f
            .split('/')
            .map(|p| names.get(p).cloned().unwrap_or(p.into()))
            .collect();
        let mut v = if f.ends_with(".json") {
            serde_json::from_slice(&plain).unwrap_or_else(|_| json!(sha(&plain)))
        } else {
            json!(sha(&plain))
        };
        replace(&mut v, &names);
        out.insert(path.join("/"), v);
    }
    let mut meta = out.remove("gallery.json").unwrap_or(json!({}));
    let title = meta
        .get("title")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map_or_else(|| folder.to_string(), String::from);
    meta["title"] = title.clone().into();
    out.insert("gallery.json".into(), meta);
    json!({"title": title, "files": out})
}

/// Every gallery (and trashed one) by its title.
fn meaning(data: &Path, key: Option<&Key>) -> BTreeMap<String, Value> {
    let images = data.join("images");
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(&images).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n == ".trash" {
            for t in std::fs::read_dir(e.path()).unwrap().flatten() {
                let tn = t.file_name().to_string_lossy().into_owned();
                let (ms, name) = tn.split_once('-').unwrap();
                let m = gallery_meaning(&t.path(), name, key);
                out.insert(format!("trash:{ms}:{}", m["title"].as_str().unwrap()), m);
            }
        } else if !n.starts_with('.') {
            let m = gallery_meaning(&e.path(), &n, key);
            out.insert(format!("live:{}", m["title"].as_str().unwrap()), m);
        }
    }
    out
}

/// Gallery folder name to its title, for the own files that name galleries.
fn titles(data: &Path, key: Option<&Key>) -> BTreeMap<String, String> {
    std::fs::read_dir(data.join("images"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .map(|n| {
            let meta: Value = read_stored(&data.join("images").join(&n).join("gallery.json"), key)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or(json!({}));
            let t = meta.get("title").and_then(Value::as_str).unwrap_or(&n).to_string();
            (n, format!("gallery:{t}"))
        })
        .collect()
}

/// Mezzotint's own files and collections, read with `key`, galleries named by title.
fn own_meaning(data: &Path, key: Option<&Key>) -> BTreeMap<String, Value> {
    let t = titles(data, key);
    let mut files = Vec::new();
    all_files(&data.join("mezzotint"), &data.join("mezzotint"), &mut files);
    // the archive's digests are under a fresh random key each encryption: checked apart (`archive_kept_*`)
    files.retain(|f| !f.starts_with("index.db") && !f.starts_with("archive/"));
    files.push("../collections.json".into());
    files
        .into_iter()
        .map(|f| {
            let plain = read_stored(&data.join("mezzotint").join(&f), key).unwrap();
            let mut v = serde_json::from_slice(&plain).unwrap_or_else(|_| json!(sha(&plain)));
            replace(&mut v, &t);
            (f, v)
        })
        .collect()
}

/// `convert::resume`, then (as the window does once the new key is in its places) `finish_commit`.
fn resume(
    data: &Path,
    env: mezzotint_core::convert::Env<'_>,
    old: Option<&Key>,
    new: &Key,
    p: &Progress,
) -> Result<Done, ConvertError> {
    let done = mezzotint_core::convert::resume(data, env, old, new, p)?;
    if done == Done::Finished {
        finish_commit(data, new)?;
    }
    Ok(done)
}

fn run(data: &Path, kind: Kind, old: Option<&Key>, new: &Key) {
    begin(data, &no_env, kind, old, new).unwrap();
    assert_eq!(
        resume(data, &no_env, old, new, &Progress::default()).unwrap(),
        Done::Finished
    );
}

fn opens(data: &Path, key: Option<Key>) -> Result<OpenLibrary, LibraryError> {
    OpenLibrary::open(data.to_path_buf(), &no_env, key)
}

#[test]
fn encrypt_plain_library() {
    let (_d, data, _) = library("plain");
    let before = meaning(&data, None);
    let new = k(K2);
    run(&data, Kind::Encrypt, None, &new);
    assert_eq!(key_state(&data, Some(&new)), KeyState::Ok);
    assert!(matches!(
        opens(&data, None),
        Err(LibraryError::Locked(KeyState::Missing))
    ));
    assert!(matches!(
        opens(&data, Some(k(K1))),
        Err(LibraryError::Locked(KeyState::Wrong))
    ));
    let lib = opens(&data, Some(k(K2))).unwrap();
    lib.sync().unwrap();
    assert_eq!(meaning(&data, Some(&new)), before);
    let galleries = lib.galleries().unwrap();
    assert!(galleries.iter().any(|g| g.title == "Beta Gallery"));
    assert!(galleries.iter().any(|g| g.title == "alpha" && g.count > 0));
    for g in &galleries {
        assert_eq!(g.name.len(), 10, "{} is an id", g.name);
    }
    assert!(!data.join(KEY_CHECK_NEXT).exists() && !journal_path(&data).exists());
    assert_eq!(in_progress(&data), None);
}

#[test]
fn conversion_keeps_save_times() {
    // a picture's save time is what Newest first sorts by: the converted copies keep the originals'
    let (_d, data, _) = library("plain");
    let times = |key: Option<&str>| -> Vec<std::time::SystemTime> {
        let lib = opens(&data, key.map(k)).unwrap();
        lib.sync().unwrap();
        let mut t: Vec<_> = lib
            .galleries()
            .unwrap()
            .iter()
            .flat_map(|g| lib.pictures(&g.name).unwrap())
            .map(|p| {
                let dir = data.join("images");
                std::fs::read_dir(&dir)
                    .unwrap()
                    .flatten()
                    .map(|e| e.path().join(&p.file))
                    .find(|f| f.exists())
                    .and_then(|f| std::fs::metadata(f).ok())
                    .and_then(|m| m.modified().ok())
                    .unwrap()
            })
            .collect();
        t.sort();
        t
    };
    // older and distinct times, so a copy stamped now would show
    let images = data.join("images");
    let mut n = 0u64;
    for g in std::fs::read_dir(&images)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
    {
        for f in std::fs::read_dir(g.path()).unwrap().flatten() {
            if is_picture(&f.file_name().to_string_lossy()) {
                n += 1;
                let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000 + n * 60);
                std::fs::File::options()
                    .write(true)
                    .open(f.path())
                    .unwrap()
                    .set_modified(t)
                    .unwrap();
            }
        }
    }
    assert!(n > 1);
    let before = times(None);
    let new = k(K2);
    run(&data, Kind::Encrypt, None, &new);
    assert_eq!(times(Some(K2)), before);
}

#[test]
fn rotate_keyed_library() {
    let (_d, data, old) = library("keyed");
    let before = meaning(&data, old.as_ref());
    let before_own = own_meaning(&data, old.as_ref());
    let new = k(K2);
    run(&data, Kind::Rotate, old.as_ref(), &new);
    assert!(matches!(
        opens(&data, Some(k(K1))),
        Err(LibraryError::Locked(KeyState::Wrong))
    ));
    opens(&data, Some(k(K2))).unwrap().sync().unwrap();
    assert_eq!(meaning(&data, Some(&new)), before);
    // own files keep their meaning; job and favourites names follow the key
    let after_own = own_meaning(&data, Some(&new));
    let job = format!("jobs/{}.json", job_id(JOB_URL, "#g", "", Some(&new)));
    assert_eq!(after_own["prefs.json"], before_own["prefs.json"]);
    assert_eq!(
        after_own[&job]["name"],
        before_own[&format!("jobs/{}.json", job_id(JOB_URL, "#g", "", old.as_ref()))]["name"]
    );
    assert_eq!(after_own["../collections.json"], before_own["../collections.json"]);
}

/// Steps `shard`, `shard + SHARDS`, … up to the last: the shards of one kind together stop at every step.
fn resume_at_every_step(name: &str, kind: Kind, shard: usize) {
    let (_d, src, old) = library(name);
    if kind == Kind::Rotate {
        // a folder a rotation keeps, whose name is another gallery's plus `.old`: entries under `.converting` are
        // named by journal position, so its build never meets that gallery's kept original
        let (first, _) = first_picture(&src, old.as_ref());
        let odd = src.join("images").join(format!("{first}.old"));
        std::fs::create_dir(&odd).unwrap();
        write_stored(&odd.join("note.txt"), b"mine", old.as_ref()).unwrap();
    }
    let new = k(K3);
    // the uninterrupted run
    let whole = tempfile::tempdir().unwrap();
    copy(&src, whole.path());
    run(whole.path(), kind, old.as_ref(), &new);
    let (want, want_own) = (meaning(whole.path(), Some(&new)), own_meaning(whole.path(), Some(&new)));
    for n in (shard..).step_by(SHARDS) {
        let t = tempfile::tempdir().unwrap();
        copy(&src, t.path());
        begin(t.path(), &no_env, kind, old.as_ref(), &new).unwrap();
        let p = Progress::default();
        p.stop_at.store(n, Ordering::SeqCst);
        if resume(t.path(), &no_env, old.as_ref(), &new, &p).unwrap() == Done::Finished {
            assert!(n > 20, "stopped at every one of {n} steps");
            break;
        }
        assert!(
            matches!(opens(t.path(), Some(k(K3))), Err(LibraryError::Converting)),
            "step {n}"
        );
        assert!(matches!(
            opens(t.path(), old.as_ref().map(|_| k(K1))),
            Err(LibraryError::Converting)
        ));
        assert_eq!(in_progress(t.path()), Some(kind));
        assert_eq!(
            resume(t.path(), &no_env, old.as_ref(), &new, &Progress::default()).unwrap(),
            Done::Finished,
            "step {n}"
        );
        assert_eq!(meaning(t.path(), Some(&new)), want, "step {n}");
        assert_eq!(own_meaning(t.path(), Some(&new)), want_own, "step {n}");
        assert!(!t.path().join("images/.converting").exists(), "step {n}");
    }
}

/// How many tests a stop-at-every-step loop is split into: each its own process under nextest, side by side.
const SHARDS: usize = 8;

/// One test per shard of the steps: `resume_at_every_step_encrypt::steps_3` stops at steps 3, 11, 19, …
macro_rules! step_shards {
    ($module:ident, $body:expr) => {
        mod $module {
            #[allow(unused_imports)]
            use super::*;
            step_shards!(@each $body; steps_1 1, steps_2 2, steps_3 3, steps_4 4, steps_5 5, steps_6 6, steps_7 7, steps_8 8);
        }
    };
    (@each $body:expr; $($name:ident $n:literal),*) => {
        $(
            #[test]
            fn $name() {
                ($body)($n);
            }
        )*
    };
}

step_shards!(resume_at_every_step_encrypt, |n| resume_at_every_step(
    "plain",
    Kind::Encrypt,
    n
));
step_shards!(resume_at_every_step_rotate, |n| resume_at_every_step(
    "keyed",
    Kind::Rotate,
    n
));

#[test]
fn step_shards_cover_every_step() {
    let mut steps: Vec<usize> = (1..=SHARDS).flat_map(|s| (s..200).step_by(SHARDS)).collect();
    steps.sort_unstable();
    assert_eq!(steps, (1..200).collect::<Vec<_>>());
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

fn snapshot(data: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    all_files(data, data, &mut files);
    files
        .into_iter()
        .map(|f| (f.clone(), std::fs::read(data.join(&f)).unwrap()))
        .collect()
}

#[test]
fn open_refused_while_converting() {
    let (_d, data, old) = library("keyed");
    begin(&data, &no_env, Kind::Rotate, old.as_ref(), &k(K2)).unwrap();
    let before = snapshot(&data);
    for key in [Some(k(K1)), Some(k(K2)), None] {
        assert!(matches!(opens(&data, key), Err(LibraryError::Converting)));
    }
    assert!(matches!(
        mezzotint_core::paths::Library::locate(data.clone(), &no_env, Some(&k(K1))),
        Err(LibraryError::Converting)
    ));
    assert_eq!(snapshot(&data), before, "nothing written");
    // and a second conversion doesn't start
    assert!(matches!(
        begin(&data, &no_env, Kind::Rotate, Some(&k(K1)), &k(K3)),
        Err(ConvertError::InProgress)
    ));
}

#[test]
fn begin_refusals() {
    let (_d, plain, _) = library("plain");
    assert!(matches!(
        begin(&plain, &no_env, Kind::Rotate, Some(&k(K1)), &k(K2)),
        Err(ConvertError::Locked)
    ));
    let (_e, keyed, _) = library("keyed");
    assert!(matches!(
        begin(&keyed, &no_env, Kind::Encrypt, None, &k(K2)),
        Err(ConvertError::AlreadyEncrypted)
    ));
    assert!(matches!(
        begin(&keyed, &no_env, Kind::Rotate, Some(&k(K3)), &k(K2)),
        Err(ConvertError::Locked)
    ));
    assert!(!keyed.join(KEY_CHECK_NEXT).exists() && !journal_path(&keyed).exists());
    assert!(matches!(
        resume(&keyed, &no_env, Some(&k(K1)), &k(K2), &Progress::default()),
        Err(ConvertError::NotConverting)
    ));
}

#[test]
fn nothing_plain_left() {
    let (_d, data, _) = library("plain");
    let thumbs_before: Vec<_> = std::fs::read_dir(data.join("thumbs")).unwrap().flatten().collect();
    assert!(!thumbs_before.is_empty());
    // the index holds the looks table (each picture's colours and vector by its plain name): dropped whole, so no
    // plain name outlives the encryption; the indexer looks again
    {
        let lib = opens(&data, None).unwrap();
        lib.sync().unwrap();
        // where a gallery was left (ADR 0020): sealed like every own file
        let places = mezzotint_core::places::PlaceWriter::default();
        let file = lib.pictures("alpha").unwrap()[0].file.clone();
        places.set(
            "alpha",
            &mezzotint_core::places::Place {
                file,
                mode: mezzotint_core::places::ViewMode::Strip,
            },
        );
        places.flush(&lib).unwrap();
    }
    assert!(data.join("mezzotint/index.db").exists());
    // each gallery's own view and the imported themes, as the window writes them
    std::fs::write(data.join("mezzotint/views.json"), r#"{"galleries":{}}"#).unwrap();
    std::fs::write(data.join("mezzotint/themes.json"), r#"{"themes":[]}"#).unwrap();
    // blurred galleries and their faces (ADR 0038)
    std::fs::write(
        data.join("mezzotint/face-blur.json"),
        r#"{"galleries":{"alpha":{"pictures":{}}}}"#,
    )
    .unwrap();
    // an installed plugin and its grants (ADR 0023)
    std::fs::create_dir(data.join("mezzotint/plugins")).unwrap();
    std::fs::write(data.join("mezzotint/plugins/tidy.wasm"), b"\0asm").unwrap();
    std::fs::write(data.join("mezzotint/plugins.json"), r#"{"plugins":[]}"#).unwrap();
    // the automation rules (ADR 0025)
    std::fs::write(data.join("mezzotint/rules.json"), r#"{"version":1,"rules":[]}"#).unwrap();
    // the rebuild file's folder and derived key (ADR 0031)
    std::fs::write(data.join("mezzotint/rebuild.json"), r#"{"dir":"/elsewhere"}"#).unwrap();
    // every address worked with (ADR 0035)
    std::fs::write(
        data.join("mezzotint/history.json"),
        r#"{"v":1,"entries":[{"url":"https://example.org/g/1","kind":"gallery","at":1,"outcome":{"is":"queued"},"gallery":"alpha"}]}"#,
    )
    .unwrap();
    run(&data, Kind::Encrypt, None, &k(K2));
    assert!(
        !data.join("mezzotint/index.db").exists(),
        "the index and its looks dropped"
    );
    let mut files = Vec::new();
    all_files(&data.join("images"), &data, &mut files);
    all_files(&data.join("mezzotint"), &data, &mut files);
    files.push("collections.json".into());
    for f in [
        "mezzotint/not-same.json",
        "mezzotint/site-health.json",
        "mezzotint/places.json",
        "mezzotint/views.json",
        "mezzotint/face-blur.json",
        "mezzotint/themes.json",
        "mezzotint/plugins/tidy.wasm",
        "mezzotint/plugins.json",
        "mezzotint/rules.json",
        "mezzotint/rebuild.json",
        "mezzotint/history.json",
        "mezzotint/cookies.json",
    ] {
        assert!(files.iter().any(|x| x == f), "{f} is in the fixture");
    }
    // the library's id is no secret and names its keychain entries before a key is known
    let exempt = [
        "mezzotint/index.db",
        "mezzotint/models/",
        "mezzotint/sites/mine.toml",
        "mezzotint/library-id.json",
    ];
    let mut checked = 0;
    for f in files {
        if exempt.iter().any(|e| f.starts_with(e)) {
            continue;
        }
        let head = std::fs::read(data.join(&f)).unwrap();
        assert!(head.starts_with(SEALED_MAGIC), "{f} is plain");
        checked += 1;
    }
    assert!(checked > 20);
    assert!(
        read_stored(&data.join("collections.json"), None).is_err(),
        "collections sealed"
    );
    assert!(
        std::fs::read_dir(data.join("thumbs")).unwrap().next().is_none(),
        "thumbnails dropped"
    );
    assert!(!data.join("images/.converting").exists());
    assert!(
        std::fs::read_dir(data.join("mezzotint/partial"))
            .unwrap()
            .next()
            .is_none(),
        "partial emptied"
    );
    assert_eq!(
        std::fs::read(data.join("mezzotint/sites/mine.toml")).unwrap(),
        b"# the owner's own\n"
    );
}

/// Installed plugins (ADR 0023): the component and its list are sealed again under the new key, each meaning the
/// same, and the old key opens neither.
#[test]
fn plugins_resealed_on_rotate() {
    let (_d, data, old) = library("keyed");
    let wasm = b"\0asm a component, byte for byte".to_vec();
    let list = serde_json::json!({ "plugins": [{ "id": "tidy", "on": true, "granted": ["library.read"] }] });
    {
        let lib = opens(&data, old.as_ref().map(|k| Key::parse(&k.to_text()).unwrap())).unwrap();
        lib.write_plugin_file("tidy", &wasm).unwrap();
        lib.save_own_json("plugins.json", &list).unwrap();
    }
    let new = k(K2);
    run(&data, Kind::Rotate, old.as_ref(), &new);
    let (file, json) = (
        data.join("mezzotint/plugins/tidy.wasm"),
        data.join("mezzotint/plugins.json"),
    );
    for f in [&file, &json] {
        assert!(std::fs::read(f).unwrap().starts_with(SEALED_MAGIC), "{f:?} sealed");
        assert!(
            read_stored(f, old.as_ref()).is_err(),
            "{f:?}: the old key opens nothing"
        );
    }
    assert_eq!(read_stored(&file, Some(&new)).unwrap(), wasm);
    let back: Value = serde_json::from_slice(&read_stored(&json, Some(&new)).unwrap()).unwrap();
    assert_eq!(back, list);
    let lib = opens(&data, Some(k(K2))).unwrap();
    assert_eq!(lib.read_plugin_file("tidy").unwrap(), Some(wasm));
}

/// A purge stopped between renaming a due gallery and deleting it leaves `.trash/.purging-<entry>`: an Encrypt
/// finishes that deletion instead of refusing its plain name, and nothing of it is left.
/// Near copies marked "not the same" name pictures: their names follow the new content ids.
#[test]
fn not_same_names_follow_the_key() {
    let (_d, data, _) = library("plain");
    let new = k(K2);
    run(&data, Kind::Encrypt, None, &new);
    let v: Value =
        serde_json::from_slice(&read_stored(&data.join("mezzotint/not-same.json"), Some(&new)).unwrap()).unwrap();
    let name = v["pairs"][0][0].as_str().unwrap().to_string();
    let mut files = Vec::new();
    all_files(&data.join("images"), &data, &mut files);
    assert!(
        files.iter().any(|f| f.ends_with(&format!("/{name}"))),
        "{name} names a picture"
    );
}

#[test]
fn leftover_purging_never_blocks_encrypt() {
    let (_d, data, _) = library("plain");
    let left = data.join("images/.trash/.purging-1700000000000-old-one");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("0123456789ab.jpg"), b"plain picture").unwrap();
    assert!(mezzotint_core::convert::check(&data, &no_env, Kind::Encrypt, None).is_ok());
    run(&data, Kind::Encrypt, None, &k(K2));
    assert!(!left.exists(), "the due gallery is gone");
    let mut files = Vec::new();
    all_files(&data.join("images"), &data, &mut files);
    assert!(!files.iter().any(|f| f.contains("purging")), "{files:?}");
}

/// Stops at steps `shard`, `shard + SHARDS`, … (all of them with `SHARDS` 1); `true` once a stop fell between a
/// gallery's swap and its journal line, and with `until_kept` it returns there.
fn old_removed_at(shard: usize, shards: usize, until_kept: bool) -> bool {
    let (_d, src, _) = library("plain");
    let new = k(K2);
    let mut seen_kept = false;
    for n in (shard..200).step_by(shards) {
        let t = tempfile::tempdir().unwrap();
        copy(&src, t.path());
        begin(t.path(), &no_env, Kind::Encrypt, None, &new).unwrap();
        let p = Progress::default();
        p.stop_at.store(n, Ordering::SeqCst);
        if resume(t.path(), &no_env, None, &new, &p).unwrap() == Done::Finished {
            break;
        }
        let conv = t.path().join("images/.converting");
        let journal: Value = serde_json::from_slice(&std::fs::read(journal_path(t.path())).unwrap()).unwrap();
        let by_slot: Vec<String> = journal["galleries"].as_object().unwrap().keys().cloned().collect();
        let done: Vec<String> = journal["done"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        for e in std::fs::read_dir(&conv).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(slot) = name.strip_suffix(".old") else {
                continue;
            };
            // named by the gallery's place in the journal
            let g = by_slot[slot.parse::<usize>().unwrap()].clone();
            // the original is whole: every file as it was, plain
            let mut want = Vec::new();
            all_files(&src.join("images").join(&g), &src.join("images").join(&g), &mut want);
            let mut have = Vec::new();
            all_files(&e.path(), &e.path(), &mut have);
            assert_eq!(have, want, "step {n}: {g}'s original kept whole");
            if !done.contains(&g) {
                seen_kept = true;
                assert!(!t.path().join("images").join(&g).exists());
            }
        }
        resume(t.path(), &no_env, None, &new, &Progress::default()).unwrap();
        assert!(!conv.exists(), "step {n}: removed once recorded");
        if until_kept && seen_kept {
            break;
        }
    }
    seen_kept
}

step_shards!(old_removed_only_after_commit, |n| old_removed_at(n, SHARDS, false));

/// The shards together try every step; this one walks them in order to the first stop between a swap and its
/// journal line, so the case the shards check is known to be met.
#[test]
fn old_removed_stop_between_swap_and_journal_tried() {
    assert!(
        old_removed_at(1, 1, true),
        "a stop between the swap and the journal line was tried"
    );
}

#[test]
fn trash_and_deleted_converted() {
    let (_d, data, _) = library("plain");
    let new = k(K2);
    run(&data, Kind::Encrypt, None, &new);
    let images = data.join("images");
    // the trashed gallery: a new id after its time, its title the old name, its picture readable
    let trashed: Vec<_> = std::fs::read_dir(images.join(".trash")).unwrap().flatten().collect();
    assert_eq!(trashed.len(), 1);
    let tn = trashed[0].file_name().to_string_lossy().into_owned();
    let (ms, id) = tn.split_once('-').unwrap();
    assert_eq!((ms, id.len()), ("1700000000000", 10));
    let meta: Value =
        serde_json::from_slice(&read_stored(&trashed[0].path().join("gallery.json"), Some(&new)).unwrap()).unwrap();
    assert_eq!(meta["title"], "old");
    // the set-aside picture: renamed with `.deleted` kept, its record follows, and it restores
    let lib = opens(&data, Some(k(K2))).unwrap();
    lib.sync().unwrap();
    let alpha = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == "alpha")
        .unwrap()
        .name;
    let dir = images.join(&alpha);
    let deleted: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".deleted"))
        .collect();
    assert_eq!(deleted.len(), 1);
    let file = deleted[0].strip_suffix(".deleted").unwrap().to_string();
    let rec: Value = serde_json::from_slice(&read_stored(&dir.join("deleted.json"), Some(&new)).unwrap()).unwrap();
    assert!(rec.get(&file).is_some(), "deleted.json names the new file");
    let before = lib.pictures(&alpha).unwrap().len();
    std::fs::rename(dir.join(&deleted[0]), dir.join(&file)).unwrap();
    lib.sync_gallery(&alpha).unwrap();
    let after = lib.pictures(&alpha).unwrap();
    assert_eq!(after.len(), before + 1);
    assert!(lib.picture_bytes(&alpha, &file).is_ok());
}

#[test]
fn folder_refs_mapped() {
    let (_d, data, _) = library("plain");
    let new = k(K2);
    run(&data, Kind::Encrypt, None, &new);
    let lib = opens(&data, Some(k(K2))).unwrap();
    lib.sync().unwrap();
    let alpha = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == "alpha")
        .unwrap();
    let read = |p: PathBuf| -> Value { serde_json::from_slice(&read_stored(&p, Some(&new)).unwrap()).unwrap() };
    // collections
    let cols = read(data.join("collections.json"));
    assert_eq!(cols[0]["galleries"], json!([alpha.name]));
    // the job: renamed under the new key, its gallery and its picture follow, its subscription by its new id
    let job_name = job_id(JOB_URL, "#g", "", Some(&new));
    let job = read(data.join(format!("mezzotint/jobs/{job_name}.json")));
    assert_eq!(job["id"], job_name);
    assert_eq!(job["name"], alpha.name);
    assert_eq!(job["watch"], watch_id(SUB_URL, Some(&new)));
    let file = job["items"][0]["file"].as_str().unwrap().to_string();
    assert!(
        lib.picture_bytes(&alpha.name, &file).is_ok(),
        "the job's picture name follows"
    );
    assert!(
        !data
            .join(format!("mezzotint/jobs/{}.json", job_id(JOB_URL, "#g", "", None)))
            .exists()
    );
    assert_eq!(std::fs::read_dir(data.join("mezzotint/jobs")).unwrap().count(), 1);
    // the subscription and the favourites folder: named again under the new key
    let subs = read(data.join("mezzotint/subscriptions.json"));
    assert_eq!(subs[0]["id"], watch_id(SUB_URL, Some(&new)));
    let fav = favourite_file(FAV_URL, list_page_of(FAV_URL).unwrap(), Some(&new)).unwrap();
    assert_eq!(read(data.join("mezzotint/favourites").join(&fav))["url"], FAV_URL);
    assert_eq!(std::fs::read_dir(data.join("mezzotint/favourites")).unwrap().count(), 1);
}

#[test]
fn archive_kept_across_conversions() {
    // encrypt, then rotate: every record saved before still stops a download
    let (_d, data, _) = library("plain");
    let ids = |i: u32| archive_ids([address(i).as_str()]);
    run(&data, Kind::Encrypt, None, &k(K2));
    {
        let lib = opens(&data, Some(k(K2))).unwrap();
        let mut a = Archive::open(&lib).unwrap();
        a.import(&lib).unwrap();
        assert!((1..=3).all(|i| a.has_any(&ids(i), Some(&k(K2)))), "plain records kept");
        assert!(!a.has_any(&ids(9), Some(&k(K2))));
        a.record(&ids(4), Some(&k(K2)));
        a.flush(&lib).unwrap();
    }
    run(&data, Kind::Rotate, Some(&k(K2)), &k(K3));
    let lib = opens(&data, Some(k(K3))).unwrap();
    let mut a = Archive::open(&lib).unwrap();
    a.import(&lib).unwrap();
    assert!(
        (1..=4).all(|i| a.has_any(&ids(i), Some(&k(K3)))),
        "kept through a new key"
    );
    assert!(!a.has_any(&ids(9), Some(&k(K3))));
}

#[test]
fn archive_kept_rotating_a_library_without_its_own_key() {
    let (_d, data, old) = library("keyed");
    let ids = |i: u32| archive_ids([address(i).as_str()]);
    run(&data, Kind::Rotate, old.as_ref(), &k(K2));
    let lib = opens(&data, Some(k(K2))).unwrap();
    let mut a = Archive::open(&lib).unwrap();
    a.import(&lib).unwrap();
    assert!((1..=3).all(|i| a.has_any(&ids(i), Some(&k(K2)))));
}

#[test]
fn space_refused() {
    let (_d, data, old) = library("keyed");
    let before = snapshot(&data);
    let e = begin_with(&data, &no_env, Kind::Rotate, old.as_ref(), &k(K2), &|_| Ok(1000)).unwrap_err();
    assert!(
        matches!(e, ConvertError::Space { free: 1000, need } if need > 100_000_000),
        "{e:?}"
    );
    assert_eq!(snapshot(&data), before, "nothing written");
}

#[test]
fn wrong_next_key_refused() {
    let (_d, data, old) = library("keyed");
    begin(&data, &no_env, Kind::Rotate, old.as_ref(), &k(K2)).unwrap();
    assert!(next_key_fits(&data, &k(K2)) && !next_key_fits(&data, &k(K3)));
    let before = snapshot(&data);
    assert!(matches!(
        resume(&data, &no_env, old.as_ref(), &k(K3), &Progress::default()),
        Err(ConvertError::KeyMismatch)
    ));
    // the old key as the new one is refused too
    assert!(matches!(
        resume(&data, &no_env, old.as_ref(), &k(K1), &Progress::default()),
        Err(ConvertError::KeyMismatch)
    ));
    assert_eq!(snapshot(&data), before);
    assert_eq!(
        resume(&data, &no_env, old.as_ref(), &k(K2), &Progress::default()).unwrap(),
        Done::Finished
    );
}

/// `MEZZOTINT_BENCH_DATA=<a copy of the 50k library> cargo nextest run -p mezzotint-core --test convert --run-ignored
/// only --release --no-capture bench_convert_50k`: it rotates (keyed) or encrypts (plain) that copy in place.
#[test]
#[ignore = "needs MEZZOTINT_BENCH_DATA (a copy: it is converted in place)"]
fn bench_convert_50k() {
    let data = PathBuf::from(std::env::var("MEZZOTINT_BENCH_DATA").expect("MEZZOTINT_BENCH_DATA"));
    let old = std::env::var("MEZZOTINT_KEY").ok().map(|s| k(&s));
    let new = Key::generate();
    let kind = if old.is_some() { Kind::Rotate } else { Kind::Encrypt };
    let t = std::time::Instant::now();
    begin(&data, &no_env, kind, old.as_ref(), &new).unwrap();
    let p = Progress::default();
    assert_eq!(resume(&data, &no_env, old.as_ref(), &new, &p).unwrap(), Done::Finished);
    let secs = t.elapsed().as_secs_f64();
    let lib = opens(&data, Some(Key::parse(&new.to_text()).unwrap())).unwrap();
    let n: usize = lib
        .sync()
        .map(|_| ())
        .and_then(|()| lib.galleries())
        .unwrap()
        .iter()
        .map(|g| g.count)
        .sum();
    #[allow(clippy::cast_precision_loss)] // a rate to print
    let rate = n as f64 / secs;
    println!("converted {n} pictures in {secs:.1} s: {rate:.0} pictures/s");
}

#[cfg(unix)]
#[test]
fn symlink_refused() {
    let (_d, data, _) = library("plain");
    let outside = data.parent().unwrap().join("outside.jpg");
    std::fs::write(&outside, b"not the library's").unwrap();
    std::os::unix::fs::symlink(&outside, data.join("images/alpha/aaaaaaaaaaaa.jpg")).unwrap();
    assert!(matches!(
        begin(&data, &no_env, Kind::Encrypt, None, &k(K2)),
        Err(ConvertError::Symlink)
    ));
    assert!(!journal_path(&data).exists());
    assert_eq!(std::fs::read(&outside).unwrap(), b"not the library's");
}

#[cfg(unix)]
#[test]
fn symlink_at_the_top_refused() {
    for file in [false, true] {
        let (_d, data, _) = library("plain");
        let outside = data.parent().unwrap().join("outside");
        if file {
            std::fs::write(&outside, b"not the library's").unwrap();
        } else {
            std::fs::create_dir(&outside).unwrap();
            std::fs::write(outside.join("aaaaaaaaaaaa.jpg"), b"not the library's").unwrap();
        }
        let before = snapshot(&data);
        std::os::unix::fs::symlink(&outside, data.join("images/linked")).unwrap();
        assert!(
            matches!(
                begin(&data, &no_env, Kind::Encrypt, None, &k(K2)),
                Err(ConvertError::Symlink)
            ),
            "a linked {} at the top",
            if file { "file" } else { "folder" }
        );
        assert!(!journal_path(&data).exists());
        std::fs::remove_file(data.join("images/linked")).unwrap();
        assert_eq!(snapshot(&data), before, "nothing changed");
    }
}

#[test]
fn unknown_entries_refused_and_listed() {
    let (_d, data, _) = library("plain");
    std::fs::write(data.join("images/notes.txt"), b"mine").unwrap();
    std::fs::create_dir(data.join("images/.hidden")).unwrap();
    std::fs::write(data.join("images/.trash/stray.jpg"), b"x").unwrap();
    let before = snapshot(&data);
    let e = begin(&data, &no_env, Kind::Encrypt, None, &k(K2)).unwrap_err();
    let ConvertError::Unknown(mut names) = e else {
        panic!("{e:?}")
    };
    names.sort();
    assert_eq!(names, [".hidden", ".trash/stray.jpg", "notes.txt"]);
    assert!(!e_display_names(&names), "the message itself names nothing");
    assert!(!journal_path(&data).exists());
    assert_eq!(snapshot(&data), before);
    // checked the same way before anything is written anywhere
    assert!(matches!(
        mezzotint_core::convert::check(&data, &no_env, Kind::Encrypt, None),
        Err(ConvertError::Unknown(_))
    ));
}

fn e_display_names(names: &[String]) -> bool {
    let msg = ConvertError::Unknown(names.to_vec()).to_string();
    names.iter().any(|n| msg.contains(n.as_str()))
}

/// The galleries folder the environment names is the one converted, never `<data>/images`.
#[test]
fn custom_folders_converted() {
    let (d, data, _) = library("plain");
    let pics = d.path().join("elsewhere");
    std::fs::rename(data.join("images"), &pics).unwrap();
    std::fs::create_dir(data.join("images")).unwrap();
    let thumbs = d.path().join("thumbs-elsewhere");
    std::fs::rename(data.join("thumbs"), &thumbs).unwrap();
    let (pics_s, thumbs_s) = (pics.to_str().unwrap().to_string(), thumbs.to_str().unwrap().to_string());
    let env = move |n: &str| match n {
        "MEZZOTINT_IMAGES_DIR" => Some(pics_s.clone()),
        "THUMBS_DIR" => Some(thumbs_s.clone()),
        _ => None,
    };
    let asked = std::sync::Mutex::new(Vec::new());
    let new = k(K2);
    begin_with(&data, &env, Kind::Encrypt, None, &new, &|p| {
        asked.lock().unwrap().push(p.to_path_buf());
        Ok(u64::MAX)
    })
    .unwrap();
    assert_eq!(
        *asked.lock().unwrap(),
        std::slice::from_ref(&pics),
        "free space on the galleries' drive"
    );
    assert_eq!(
        resume(&data, &env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    let mut files = Vec::new();
    all_files(&pics, &pics, &mut files);
    assert!(files.len() > 10);
    for f in files {
        assert!(
            std::fs::read(pics.join(&f)).unwrap().starts_with(SEALED_MAGIC),
            "{f} is plain"
        );
    }
    assert!(
        std::fs::read_dir(&thumbs).unwrap().next().is_none(),
        "the custom thumbnails emptied"
    );
    assert!(
        std::fs::read_dir(data.join("images")).unwrap().next().is_none(),
        "the default folder untouched"
    );
}

#[test]
fn every_thumbnail_goes() {
    let (_d, data, _) = library("plain");
    for t in [
        "gone-gallery/x.webp",
        ".trash-ish/y@2x.webp",
        "alpha/z@lqip.webp",
        "alpha/z.avif",
        "alpha/.DS_Store",
        "beta/Thumbs.db",
        "empty/.z.webp.1.2.tmp",
        ".DS_Store",
    ] {
        let p = data.join("thumbs").join(t);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"plain thumbnail").unwrap();
    }
    run(&data, Kind::Encrypt, None, &k(K2));
    assert!(std::fs::read_dir(data.join("thumbs")).unwrap().next().is_none());
}

/// A thumbnails folder shared with something else (`THUMBS_DIR=~/cache`): an encryption refuses before anything
/// changes, listing what isn't Mezzotint's, and never removes it.
#[test]
fn foreign_thumbnails_refused_and_kept() {
    let (d, data, _) = library("plain");
    let cache = d.path().join("cache");
    std::fs::create_dir_all(cache.join("alpha")).unwrap();
    std::fs::write(cache.join("alpha/aaaaaaaaaaaa.webp"), b"a thumbnail").unwrap();
    std::fs::create_dir_all(cache.join("fontconfig")).unwrap();
    std::fs::write(cache.join("fontconfig/cache-7"), b"someone else's").unwrap();
    std::fs::write(cache.join("notes.txt"), b"mine").unwrap();
    let c = cache.to_str().unwrap().to_string();
    let env = move |n: &str| (n == "THUMBS_DIR").then(|| c.clone());
    let e = begin(&data, &env, Kind::Encrypt, None, &k(K2)).unwrap_err();
    match e {
        ConvertError::UnknownThumbs(names) => assert_eq!(names, ["fontconfig", "notes.txt"]),
        e => panic!("{e}"),
    }
    assert!(!journal_path(&data).exists());
    // the owner moves them out; what Mezzotint made goes, and only that
    std::fs::remove_file(cache.join("notes.txt")).unwrap();
    std::fs::rename(cache.join("fontconfig"), d.path().join("fontconfig")).unwrap();
    begin(&data, &env, Kind::Encrypt, None, &k(K2)).unwrap();
    // something new turns up in a gallery's thumbnails folder mid-run: left, with its folder
    std::fs::write(cache.join("alpha/readme"), b"not a thumbnail").unwrap();
    assert_eq!(
        resume(&data, &env, None, &k(K2), &Progress::default()).unwrap(),
        Done::Finished
    );
    assert!(!cache.join("alpha/aaaaaaaaaaaa.webp").exists());
    assert_eq!(std::fs::read(cache.join("alpha/readme")).unwrap(), b"not a thumbnail");
}

/// A link among Mezzotint's own files is refused before anything changes; one inside a folder the conversion
/// leaves alone (a linked shared model) never stops it.
#[cfg(unix)]
#[test]
fn own_folder_links_checked_first() {
    let (d, data, _) = library("plain");
    let models = data.join("mezzotint/models");
    std::fs::remove_dir_all(&models).unwrap();
    std::fs::create_dir_all(d.path().join("shared-models")).unwrap();
    std::os::unix::fs::symlink(d.path().join("shared-models"), &models).unwrap();
    let outside = d.path().join("outside.json");
    std::fs::write(&outside, b"{}").unwrap();
    std::os::unix::fs::symlink(&outside, data.join("mezzotint/jobs/linked.json")).unwrap();
    assert!(matches!(
        mezzotint_core::convert::check(&data, &no_env, Kind::Encrypt, None),
        Err(ConvertError::Symlink)
    ));
    assert!(matches!(
        begin(&data, &no_env, Kind::Encrypt, None, &k(K2)),
        Err(ConvertError::Symlink)
    ));
    assert!(!journal_path(&data).exists() && !data.join(KEY_CHECK_NEXT).exists());
    std::fs::remove_file(data.join("mezzotint/jobs/linked.json")).unwrap();
    run(&data, Kind::Encrypt, None, &k(K2));
    assert!(std::fs::symlink_metadata(&models).unwrap().file_type().is_symlink());
}

#[test]
fn thumbs_overlapping_the_library_refused() {
    let (_d, data, _) = library("plain");
    let images = data.join("images").to_str().unwrap().to_string();
    let env = move |n: &str| (n == "THUMBS_DIR").then(|| images.clone());
    assert!(matches!(
        begin(&data, &env, Kind::Encrypt, None, &k(K2)),
        Err(ConvertError::ThumbsOverlap)
    ));
    let d = data.to_str().unwrap().to_string();
    let env = move |n: &str| (n == "THUMBS_DIR").then(|| d.clone());
    assert!(matches!(
        begin(&data, &env, Kind::Encrypt, None, &k(K2)),
        Err(ConvertError::ThumbsOverlap)
    ));
    assert!(!journal_path(&data).exists());
}

/// A plain own file Mezzotint doesn't list (the window's lock) is left exactly as it is, the same file.
#[cfg(unix)]
#[test]
fn unlisted_plain_own_files_untouched() {
    use std::os::unix::fs::MetadataExt;
    let (_d, data, _) = library("plain");
    let lock = data.join("mezzotint/lock");
    std::fs::write(&lock, b"").unwrap();
    std::fs::write(data.join("mezzotint/marker"), b"plain by design").unwrap();
    let inode = std::fs::metadata(&lock).unwrap().ino();
    run(&data, Kind::Encrypt, None, &k(K2));
    assert_eq!(
        std::fs::metadata(&lock).unwrap().ino(),
        inode,
        "the lock is the same file"
    );
    assert_eq!(std::fs::read(&lock).unwrap(), b"");
    assert_eq!(
        std::fs::read(data.join("mezzotint/marker")).unwrap(),
        b"plain by design"
    );
}

/// A picture and an own file that no key opened before the rotation are carried over as they are and listed; the
/// rotation finishes.
#[test]
fn unreadable_files_carried_over() {
    let (_d, data, old) = library("keyed");
    let (gallery, _) = first_picture(&data, old.as_ref());
    let bad = "abcdefabcdef.jpg";
    write_stored(&data.join("images").join(&gallery).join(bad), b"damaged", Some(&k(K3))).unwrap();
    let bad_bytes = std::fs::read(data.join("images").join(&gallery).join(bad)).unwrap();
    write_stored(&data.join("mezzotint/prefs.json"), b"{}", Some(&k(K3))).unwrap();
    let prefs = std::fs::read(data.join("mezzotint/prefs.json")).unwrap();
    begin(&data, &no_env, Kind::Rotate, old.as_ref(), &k(K2)).unwrap();
    let p = Progress::default();
    // stopped after the first steps, then carried on: the list survives the stop
    p.stop_at.store(3, Ordering::SeqCst);
    let _ = resume(&data, &no_env, old.as_ref(), &k(K2), &p).unwrap();
    let p = Progress::default();
    assert_eq!(
        resume(&data, &no_env, old.as_ref(), &k(K2), &p).unwrap(),
        Done::Finished
    );
    let list = p.unreadable();
    assert!(list.contains(&format!("{gallery}/{bad}")), "{list:?}");
    assert!(list.contains(&"mezzotint/prefs.json".to_string()), "{list:?}");
    assert_eq!(
        std::fs::read(data.join("images").join(&gallery).join(bad)).unwrap(),
        bad_bytes
    );
    assert_eq!(std::fs::read(data.join("mezzotint/prefs.json")).unwrap(), prefs);
    assert!(opens(&data, Some(k(K2))).is_ok());
}

#[test]
fn next_key_fits_in_the_commit_window() {
    let (_d, data, old) = library("keyed");
    begin(&data, &no_env, Kind::Rotate, old.as_ref(), &k(K2)).unwrap();
    // as a crash right after the commit's rename leaves it: journal still there, key-check the new one
    std::fs::rename(data.join(KEY_CHECK_NEXT), data.join("key-check")).unwrap();
    assert!(next_key_fits(&data, &k(K2)), "the new key is still recognised");
    assert!(!next_key_fits(&data, &k(K1)));
}

#[test]
fn journal_done_must_be_in_its_map() {
    let (_d, data, old) = library("keyed");
    begin(&data, &no_env, Kind::Rotate, old.as_ref(), &k(K2)).unwrap();
    let path = journal_path(&data);
    let mut j: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    j["done"] = json!(["not-a-gallery"]);
    std::fs::write(&path, j.to_string()).unwrap();
    assert!(matches!(
        resume(&data, &no_env, old.as_ref(), &k(K2), &Progress::default()),
        Err(ConvertError::Journal)
    ));
}

#[test]
fn plain_named_folders_refused() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library("plain", &data);
    std::fs::create_dir_all(data.join("images/.trash/no-time")).unwrap();
    let before = snapshot(&data);
    let e = begin(&data, &no_env, Kind::Encrypt, None, &k(K2)).unwrap_err();
    let ConvertError::Unknown(mut names) = e else {
        panic!("{e:?}")
    };
    names.sort();
    assert_eq!(names, [".trash/no-time", "Not_A_Gallery"]);
    assert_eq!(snapshot(&data), before, "nothing written");
    // a rotation keeps such a folder's name (the library is encrypted already): not refused
    let (_k, keyed, old) = library("keyed");
    assert!(keyed.join("images/Not_A_Gallery").is_dir());
    run(&keyed, Kind::Rotate, old.as_ref(), &k(K2));
}

#[test]
fn commit_keeps_the_journal_until_finished() {
    let (_d, data, _) = library("plain");
    let new = k(K2);
    begin(&data, &no_env, Kind::Encrypt, None, &new).unwrap();
    assert!(
        matches!(finish_commit(&data, &new), Err(ConvertError::NotConverting)),
        "not before the commit"
    );
    let done = mezzotint_core::convert::resume(&data, &no_env, None, &new, &Progress::default()).unwrap();
    assert_eq!(done, Done::Finished);
    assert!(journal_path(&data).exists() && !data.join(KEY_CHECK_NEXT).exists());
    assert_eq!(key_state(&data, Some(&new)), KeyState::Ok, "committed");
    assert!(
        matches!(opens(&data, Some(k(K2))), Err(LibraryError::Converting)),
        "still the Converting screen"
    );
    assert_eq!(in_progress(&data), Some(Kind::Encrypt));
    assert!(
        next_key_fits(&data, &new),
        "the new key is found again after a crash here"
    );
    // a crash here: resume again finds only the commit's end left
    assert_eq!(
        mezzotint_core::convert::resume(&data, &no_env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    assert!(
        matches!(finish_commit(&data, &k(K3)), Err(ConvertError::NotConverting)),
        "not with another key"
    );
    finish_commit(&data, &new).unwrap();
    assert!(!journal_path(&data).exists());
    opens(&data, Some(k(K2))).unwrap();
}

#[test]
fn lost_next_check_written_again() {
    // lost right after begin: nothing is sealed yet, so the key given from now on is the key
    let (_d, data, _) = library("plain");
    begin(&data, &no_env, Kind::Encrypt, None, &k(K2)).unwrap();
    std::fs::remove_file(data.join(KEY_CHECK_NEXT)).unwrap();
    assert_eq!(
        resume(&data, &no_env, None, &k(K3), &Progress::default()).unwrap(),
        Done::Finished
    );
    opens(&data, Some(k(K3))).unwrap();

    // lost after a gallery was swapped in: only the key it was sealed with carries on
    let (_d, data, _) = library("plain");
    begin(&data, &no_env, Kind::Encrypt, None, &k(K2)).unwrap();
    let p = Progress::default();
    p.stop_at.store(12, Ordering::SeqCst);
    assert_eq!(
        mezzotint_core::convert::resume(&data, &no_env, None, &k(K2), &p).unwrap(),
        Done::Stopped
    );
    let journal: Value = serde_json::from_slice(&std::fs::read(journal_path(&data)).unwrap()).unwrap();
    assert!(
        !journal["done"].as_array().unwrap().is_empty(),
        "a gallery was recorded"
    );
    std::fs::remove_file(data.join(KEY_CHECK_NEXT)).unwrap();
    assert!(matches!(
        resume(&data, &no_env, None, &k(K3), &Progress::default()),
        Err(ConvertError::KeyMismatch)
    ));
    assert!(!data.join(KEY_CHECK_NEXT).exists(), "nothing written for a wrong key");
    assert_eq!(
        resume(&data, &no_env, None, &k(K2), &Progress::default()).unwrap(),
        Done::Finished
    );
    opens(&data, Some(k(K2))).unwrap();
}

/// The child side of `killed_mid_run_resumes`: encrypts the library `MEZZOTINT_TEST_CONVERT_DATA` names until the
/// parent kills it. Does nothing when run on its own.
#[test]
#[ignore = "run only as killed_mid_run_resumes's child process"]
fn convert_child() {
    let Ok(data) = std::env::var("MEZZOTINT_TEST_CONVERT_DATA") else {
        return;
    };
    let data = PathBuf::from(data);
    let new = k(K2);
    begin(&data, &no_env, Kind::Encrypt, None, &new).unwrap();
    mezzotint_core::convert::resume(&data, &no_env, None, &new, &Progress::default()).unwrap();
}

/// A real crash, not a graceful stop: a child process encrypting the library is killed (SIGKILL) partway through
/// the galleries, wherever it happens to be (mid-write, mid-rename); a resume then finishes, every picture is there
/// under the new key, and nothing plain is left.
#[cfg(unix)]
#[test]
fn killed_mid_run_resumes() {
    let (_d, data, _) = library("plain");
    // enough galleries that the kill lands while they are being converted
    for g in 0..40 {
        let dir = data.join(format!("images/bulk{g:03}"));
        std::fs::create_dir_all(&dir).unwrap();
        for p in 0..4u32 {
            let bytes: Vec<u8> = (0..32_768u32)
                .map(|i| ((i.wrapping_mul(31) ^ (g * 7 + p)) % 256).to_le_bytes()[0])
                .collect();
            let name = format!("{}.jpg", mezzotint_core::key::content_id(&bytes, None));
            std::fs::write(dir.join(name), &bytes).unwrap();
        }
    }
    let count = |key: Option<Key>| -> usize {
        let lib = opens(&data, key).unwrap();
        lib.sync().unwrap();
        lib.galleries().unwrap().iter().map(|g| g.count).sum()
    };
    let before = count(None);
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["convert::convert_child", "--exact", "--ignored", "--nocapture"])
        .env("MEZZOTINT_TEST_CONVERT_DATA", &data)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let journal = journal_path(&data);
    let t = std::time::Instant::now();
    loop {
        let done = std::fs::read(&journal)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["done"].as_array().map(Vec::len))
            .unwrap_or(0);
        if done >= 2 {
            break;
        }
        assert!(
            child.try_wait().unwrap().is_none(),
            "the child finished before the kill"
        );
        assert!(t.elapsed().as_secs() < 60, "the child never got going");
        std::thread::yield_now();
    }
    child.kill().unwrap();
    let status = child.wait().unwrap();
    assert!(!status.success(), "killed, not finished");
    assert!(in_progress(&data).is_some(), "the journal says it is unfinished");
    assert!(matches!(opens(&data, Some(k(K2))), Err(LibraryError::Converting)));
    let new = k(K2);
    assert_eq!(
        resume(&data, &no_env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    assert_eq!(count(Some(k(K2))), before, "every picture is there");
    let mut files = Vec::new();
    all_files(&data.join("images"), &data, &mut files);
    for f in files {
        assert!(
            std::fs::read(data.join(&f)).unwrap().starts_with(SEALED_MAGIC),
            "{f} is plain"
        );
    }
}

/// The organising files (ADR 0014) are sealed under the new key with their picture names mapped: tags, picture tags,
/// a note, a cover, an order and collections, in an encryption and a key change.
#[test]
fn organising_files_converted() {
    use mezzotint_core::edits::Edit;
    for (name, kind, new) in [("plain", Kind::Encrypt, K2), ("keyed", Kind::Rotate, K3)] {
        let (_d, data, old) = library(name);
        let (gallery, picture) = first_picture(&data, old.as_ref());
        {
            let lib = opens(&data, (name == "keyed").then(|| k(K1))).unwrap();
            lib.sync().unwrap();
            for e in [
                Edit::Tags(vec![(gallery.clone(), vec!["beach".into()])]),
                Edit::PictureTags(vec![(gallery.clone(), picture.clone(), vec!["sun".into()])]),
                Edit::Note(gallery.clone(), "a summer".into()),
                Edit::Cover(gallery.clone(), Some(picture.clone())),
                Edit::Order(gallery.clone(), vec![picture.clone()]),
            ] {
                lib.apply(&e, 0).unwrap();
            }
        }
        let before = meaning(&data, old.as_ref());
        let own = own_meaning(&data, old.as_ref()).remove("../collections.json");
        let new = k(new);
        run(&data, kind, old.as_ref(), &new);
        assert_eq!(meaning(&data, Some(&new)), before, "{name}");
        assert_eq!(
            own_meaning(&data, Some(&new)).remove("../collections.json"),
            own,
            "{name}: collections.json"
        );
        let lib = opens(&data, Some(new)).unwrap();
        lib.sync().unwrap();
        let g = lib.galleries().unwrap().into_iter().find(|g| g.note.is_some()).unwrap();
        let dir = data.join("images").join(&g.name);
        for f in ["tags.json", "picture-tags.json", "note.txt", "cover.json", "order.json"] {
            let bytes = std::fs::read(dir.join(f)).unwrap();
            assert!(bytes.starts_with(SEALED_MAGIC), "{name}: {f} sealed");
        }
        assert!(
            std::fs::read(data.join("collections.json"))
                .unwrap()
                .starts_with(SEALED_MAGIC)
        );
        assert_eq!(g.tags, ["beach"]);
    }
}

/// A purge's tombstone goes through an Encrypt with the rest of deleted.json: sealed under the new key, still naming
/// the picture gallery.json records, so Repair still leaves it away.
#[test]
fn tombstones_follow_the_key() {
    let (_d, data, _) = library("plain");
    let alpha = data.join("images/alpha");
    std::fs::remove_file(alpha.join("40a397f48f6b.png")).unwrap();
    std::fs::write(
        alpha.join("deleted.json"),
        json!({ "40a397f48f6b.png": { "purged": 1_800_000_000_000u64 } }).to_string(),
    )
    .unwrap();
    let new = k(K2);
    run(&data, Kind::Encrypt, None, &new);
    let lib = opens(&data, Some(k(K2))).unwrap();
    lib.sync().unwrap();
    let g = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == "alpha")
        .unwrap()
        .name;
    let dir = data.join("images").join(&g);
    let raw = std::fs::read(dir.join("deleted.json")).unwrap();
    assert!(raw.starts_with(SEALED_MAGIC), "sealed under the new key");
    let purged = lib.purged(&g).unwrap();
    let meta: Value = serde_json::from_slice(&read_stored(&dir.join("gallery.json"), Some(&new)).unwrap()).unwrap();
    let recorded: Vec<&str> = meta["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["file"].as_str())
        .collect();
    assert_eq!(purged.len(), 1, "{purged:?}");
    let name = purged.iter().next().unwrap();
    assert!(
        recorded.contains(&name.as_str()),
        "{name} still names gallery.json's picture: {recorded:?}"
    );
    assert!(!dir.join(name).exists());
}

/// A kill inside `write_atomic` can leave an empty `.<slot>.json.<pid>.<n>.tmp` in `convert-names`; it is no rename
/// list, and a resume goes on past it (and clears it) instead of stopping on it for ever.
#[test]
fn resume_past_a_half_written_temp_file() {
    let (_d, data, _) = library("plain");
    let new = k(K3);
    begin(&data, &no_env, Kind::Encrypt, None, &new).unwrap();
    let names = data.join("mezzotint/convert-names");
    std::fs::create_dir_all(&names).unwrap();
    std::fs::write(names.join(".0.json.1.0.tmp"), b"").unwrap();
    // what isn't a temp of ours stays (checked in `own`'s `clears_only_shaped_temps`: the commit removes the folder)
    std::fs::write(names.join("keep.txt"), b"x").unwrap();
    assert_eq!(
        resume(&data, &no_env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    assert!(opens(&data, Some(new)).is_ok());
}

/// A library made by Start a new library has no galleries or thumbnails folder yet.
#[test]
fn encrypt_library_with_no_galleries_folder() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    assert!(mezzotint_core::convert::check(&data, &no_env, Kind::Encrypt, None).is_ok());
    let new = k(K2);
    run(&data, Kind::Encrypt, None, &new);
    assert_eq!(key_state(&data, Some(&new)), KeyState::Ok);
    let lib = opens(&data, Some(k(K2))).unwrap();
    assert_eq!(lib.galleries().unwrap().len(), 0);
}
