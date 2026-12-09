//! The docs page on writing site definitions (`docs/sites.md`) and its examples (`docs/sites/examples/`): every
//! example loads as the owner's own file would, the page names every key of the format, every error it quotes is
//! one the validator gives, the examples' shapes run on the fake site, and nothing names gallery-dl or an adult site.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::Stop;
use mezzotint_core::download::cookies::load as load_jar;
use mezzotint_core::download::net::{Net, NetConfig, Timeouts};
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::sites::def::{SiteDef, Source, parse, validate};
use mezzotint_core::download::sites::walk::{full_from_post, items};
use mezzotint_core::download::sites::{USER_DIR, load};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::start;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn page() -> String {
    std::fs::read_to_string(root().join("docs/sites.md")).unwrap()
}

fn examples() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(root().join("docs/sites/examples"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&p).unwrap())
        })
        .collect();
    out.sort();
    out
}

/// The page's fenced blocks of one kind (```toml, ```text), each block's text.
fn fences(text: &str, kind: &str) -> Vec<String> {
    let open = format!("```{kind}");
    let mut out = Vec::new();
    let mut now: Option<String> = None;
    for line in text.lines() {
        match &mut now {
            None if line.trim() == open => now = Some(String::new()),
            Some(block) if line.trim() == "```" => {
                out.push(std::mem::take(block));
                now = None;
            }
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
            None => {}
        }
    }
    out
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn no_key(_: &str) -> Option<String> {
    None
}

fn library() -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data.clone(), &no_key, None).unwrap();
    (d, data, lib)
}

/// Every example, and every whole definition the page shows, loads from the sites folder beside the built-ins with
/// no error, as the owner's own files do.
#[test]
fn examples_validate() {
    let (_d, data, lib) = library();
    let dir = data.join("stillroom").join(USER_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    let mut ids = Vec::new();
    let mut files = examples();
    assert_eq!(files.len(), 2, "{files:?}");
    for (i, block) in fences(&page(), "toml").into_iter().enumerate() {
        if block.starts_with("format = 1") {
            files.push((format!("page-{i}.toml"), block));
        }
    }
    assert!(files.len() >= 3, "the page shows a whole first definition");
    for (name, text) in &files {
        std::fs::write(dir.join(name), text).unwrap();
        let def = parse(text, Source::User(dir.join(name))).unwrap_or_else(|e| panic!("{e}"));
        ids.push(def.id);
    }
    let reg = load(&lib, &Value::Null);
    assert!(reg.errors().is_empty(), "{:?}", reg.errors());
    for id in &ids {
        assert!(reg.get(id).is_some(), "{id} didn't load");
    }
}

/// The keys `SiteDef` takes at the top and in each table, as serde itself lists them for an unknown key: a list
/// that can't drift from the struct.
fn format_keys() -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for text in [
        "zzz = 1",
        "[detect]\nzzz = 1",
        "[vars.x]\nzzz = 1",
        "[gallery]\nzzz = 1",
        "[list]\nzzz = 1",
        "[post]\nzzz = 1",
        "[listing]\nzzz = 1",
        "[pace]\nzzz = 1",
    ] {
        let e = toml::from_str::<SiteDef>(text).unwrap_err().to_string();
        // "expected one of `a`, `b`", or "expected `title`" for a table of one key
        let expected = e.split("expected").nth(1).unwrap_or_else(|| panic!("{text}: {e}"));
        let found: Vec<String> = expected.split('`').skip(1).step_by(2).map(String::from).collect();
        assert!(!found.is_empty(), "{text}: {e}");
        keys.extend(found);
    }
    keys
}

#[test]
fn docs_names_every_key() {
    let page = page();
    let keys = format_keys();
    assert!(keys.len() > 30, "{keys:?}");
    // a table is named as the file writes it, `[list]`
    let missing: Vec<&String> = keys
        .iter()
        .filter(|k| !page.contains(&format!("`{k}`")) && !page.contains(&format!("`[{k}]`")))
        .collect();
    assert!(missing.is_empty(), "docs/sites.md doesn't name {missing:?}");
}

const BASE: &str = r#"format = 1
id = "example-photos"
name = "Example photos"
kind = "site"
hosts = ["photos.example.org"]
paths = ['^/album/(?<album>\d+)$']

[list]
url = "{origin}/api/album/{album}?page={page}"
json = ["photos[*]"]
full = ["file_url"]
"#;

/// What the validator says about `text` (named `bad.toml`), one line per problem.
fn errors_of(text: &str) -> Vec<String> {
    let path = PathBuf::from("bad.toml");
    match parse(text, Source::User(path)) {
        Err(e) => vec![e.to_string()],
        Ok(def) => match validate(&def, &HashSet::new()) {
            Ok(()) => Vec::new(),
            Err(v) => v.iter().map(ToString::to_string).collect(),
        },
    }
}

/// Every error line the validator gives for a set of bad definitions: the Task 1 table's (its snapshot) and the
/// ones the page's "What is refused" section quotes.
fn produced() -> HashSet<String> {
    let mut out: HashSet<String> = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/it__sites_def__validation_errors_table.snap"),
    )
    .unwrap()
    .lines()
    .filter(|l| l.contains(".toml"))
    .map(String::from)
    .collect();
    let url = "{origin}/api/album/{album}?page={page}";
    let mutations: Vec<String> = vec![
        BASE.replace("full = [\"file_url\"]", "full = [\"file_url\"]\napi_key = \"x\""),
        BASE.replace(url, "{origin}/api/album/{album}?page={page}&api_key=1"),
        format!("{BASE}\n[headers]\nUser-Agent = \"x\"\n"),
        BASE.replace(url, "https://me:pw@photos.example.org/api/album/{album}?page={page}"),
        BASE.replace(url, "https://other.example.net/api/album/{album}?page={page}"),
        BASE.replace(url, "http://photos.example.org/api/album/{album}?page={page}"),
        BASE.replace(url, "https://photos.example.org:8443/api/album/{album}?page={page}"),
        BASE.replace(url, "{origin}.example.net/api/album/{album}?page={page}"),
        BASE.replace(url, "{origin}/api/album/{item.id}?page={page}"),
        BASE.replace("kind = \"site\"", "kind = \"site\"\nmethod = \"POST\""),
        BASE.replace("full = [\"file_url\"]", "full = [\"file_url\"]\nend_status = [500]"),
        BASE.replace("full = [\"file_url\"]\n", ""),
        BASE.replace("kind = \"site\"", "kind = \"site\"\nfallback = \"nothing-here\""),
        BASE.replace("[list]", "[list]\nper_page = 5000"),
        BASE.replace("[list]", "[list]\nmax_pages = 500"),
        BASE.replace("kind = \"site\"", "kind = \"family\""),
        BASE.replace("{page}\"", "{page}\"\npaging = \"offset\""),
        format!("{BASE}\n[listing]\ncss = \"a\"\n"),
        BASE.replace("[list]", "[pace]\npage_delay_ms = 1000\nfallback = \"other\"\n\n[list]"),
    ];
    for m in &mutations {
        let got = errors_of(m);
        assert!(!got.is_empty(), "no error for:\n{m}");
        out.extend(got);
    }
    out
}

#[test]
fn docs_error_texts_current() {
    let produced = produced();
    let quoted: Vec<String> = fences(&page(), "text")
        .iter()
        .flat_map(|b| b.lines().map(String::from).collect::<Vec<_>>())
        .filter(|l| l.contains(".toml"))
        .collect();
    assert!(quoted.len() >= 8, "the page quotes the refusals: {quoted:?}");
    let stale: Vec<&String> = quoted.iter().filter(|q| !produced.contains(*q)).collect();
    let mut all: Vec<&String> = produced.iter().collect();
    all.sort();
    assert!(
        stale.is_empty(),
        "quoted but not produced: {stale:#?}\nproduced: {all:#?}"
    );
}

fn local_only(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn half() -> f64 {
    0.5
}

fn net(d: &tempfile::TempDir) -> Net {
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let settings = json!({ "pageDelayMs": 0, "imageDelayMs": 0 });
    write_stored(&data.join("settings.json"), settings.to_string().as_bytes(), None).unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = read_settings(lib.paths(), None, &no_env).unwrap();
    let jar = Arc::new(load_jar(&lib, &no_env, d.path(), 1_700_000_000_000.0).unwrap());
    Net::new(NetConfig {
        allow: local_only,
        timeouts: Timeouts::default(),
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar,
        random: half,
    })
    .unwrap()
}

/// An example pointed at the fake site: its hosts made `127.0.0.1`, its absolute API host made `{origin}`, its
/// pace hint dropped (the shape is under test, not the pace), and validated again.
fn pointed_at_fake(name: &str, api: Option<&str>) -> SiteDef {
    let (_, text) = examples().into_iter().find(|(n, _)| n == name).unwrap();
    let mut text: String = text
        .lines()
        .map(|l| {
            if l.starts_with("hosts = ") {
                "hosts = [\"127.0.0.1\"]"
            } else if l.starts_with("page_delay_ms") {
                ""
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if let Some(api) = api {
        text = text.replace(api, "{origin}");
    }
    let def = parse(&text, Source::Builtin).unwrap();
    validate(&def, &HashSet::new()).unwrap();
    def
}

/// Each example's shape, on a fake site answering as the real one does (here the Met's search pages and object
/// JSON; below, a Commons category page and its file pages): the paging ends where it should, each picture's full
/// size comes from its own page, and the smaller copies beside it are never asked for. No internet needed.
#[tokio::test]
async fn example_style_runs_on_fake_site() {
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    let client = net(&d);
    let stop = Stop::new();

    // The Met: 103 results, 100 a page, so two search pages (the second short) and nothing more
    let search = "/public/collection/v1.1/search?hasImages=true&q=sunflowers";
    let ids: Vec<u32> = (1..=103).collect();
    site.set(|k| {
        k.pages.insert(
            format!("{search}&offset=0&limit=100"),
            json!({ "total": 103, "objectIDs": ids[..100] }).to_string(),
        );
        k.pages.insert(
            format!("{search}&offset=100&limit=100"),
            json!({ "total": 103, "objectIDs": ids[100..] }).to_string(),
        );
        k.pages.insert(
            "/public/collection/v1/objects/1".into(),
            json!({ "objectID": 1, "primaryImage": "/p/met-1-800-0.jpeg", "primaryImageSmall": "/small/met-1.jpg" })
                .to_string(),
        );
        // not open access: no full size, never the small copy
        k.pages.insert(
            "/public/collection/v1/objects/2".into(),
            json!({ "objectID": 2, "primaryImage": "", "primaryImageSmall": "/small/met-2.jpg" }).to_string(),
        );
    });
    let met = pointed_at_fake(
        "met-open-access-search.toml",
        Some("https://collectionapi.metmuseum.org"),
    );
    let address = site.url("/art/collection/search?q=sunflowers");
    let batch = items(&client, &met, &address, &stop).await.unwrap();
    assert_eq!(batch.items.len(), 103);
    assert_eq!(batch.title.as_deref(), Some("sunflowers"));
    assert!(
        batch
            .items
            .iter()
            .all(|i| i.variants.is_empty() && i.shown_on.is_some())
    );
    let searched = site
        .hits()
        .iter()
        .filter(|h| h.path_and_query.starts_with("/public/collection/v1.1/search"))
        .count();
    assert_eq!(searched, 2);
    let first = batch.items[0].shown_on.clone().unwrap();
    assert_eq!(first, site.url("/public/collection/v1/objects/1"));
    let full = full_from_post(&client, &met, &address, &first, &stop).await.unwrap();
    assert_eq!(full, [site.url("/p/met-1-800-0.jpeg")]);
    let second = batch.items[1].shown_on.clone().unwrap();
    let none = full_from_post(&client, &met, &address, &second, &stop).await.unwrap();
    assert_eq!(none, Vec::<String>::new());
}

/// The Commons example on a fake category page and its file pages.
#[tokio::test]
async fn commons_example_runs_on_fake_site() {
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    let client = net(&d);
    let stop = Stop::new();
    // Commons: the category page's gallery boxes (not the other file links on it), each file's original upload
    let box_of = |i: u32| {
        format!(
            r#"<li class="gallerybox"><div class="thumb"><span><a href="/wiki/File:Sunset_{i}.jpg" class="mw-file-description"><img src="/thumb/120px-Sunset_{i}.jpg"></a></span></div><div class="gallerytext"><a href="/wiki/File:Sunset_{i}.jpg" class="galleryfilename">Sunset {i}.jpg</a></div></li>"#
        )
    };
    let category = format!(
        r#"<html><body><h1 id="firstHeading"><span class="mw-page-title-namespace">Category</span>:<span class="mw-page-title-main">Sunsets</span></h1><a href="/wiki/File:Disambig.svg" class="mw-file-description"><img src="/thumb/30px-Disambig.svg.png"></a><ul class="gallery">{}{}{}</ul><a href="/w/index.php?title=Category:Sunsets&amp;filefrom=X">next page</a></body></html>"#,
        box_of(0),
        box_of(1),
        box_of(2)
    );
    site.set(|k| {
        k.pages.insert("/wiki/Category:Sunsets".into(), category.clone());
        for i in 0..3 {
            k.pages.insert(
                format!("/wiki/File:Sunset_{i}.jpg"),
                format!(
                    r#"<html><body><div class="fullImageLink" id="file"><a href="/p/commons-{i}-800-0.jpeg"><img src="/thumb/960px-Sunset_{i}.jpg"></a></div><div class="fullMedia"><bdi dir="ltr"><a href="/p/commons-{i}-800-0.jpeg" class="internal">Original file</a></bdi></div></body></html>"#
                ),
            );
        }
    });
    let commons = pointed_at_fake("wikimedia-commons-category.toml", None);
    let address = site.url("/wiki/Category:Sunsets");
    let batch = items(&client, &commons, &address, &stop).await.unwrap();
    assert_eq!(batch.title.as_deref(), Some("Sunsets"));
    assert_eq!(batch.items.len(), 3);
    assert_eq!(
        site.hits_to("/wiki/Category:Sunsets").len(),
        1,
        "read once, title and files"
    );
    assert_eq!(batch.items[0].thumb, Some(site.url("/thumb/120px-Sunset_0.jpg")));
    for (i, item) in batch.items.iter().enumerate() {
        let page = item.shown_on.clone().unwrap();
        assert_eq!(page, site.url(&format!("/wiki/File:Sunset_{i}.jpg")));
        let full = full_from_post(&client, &commons, &address, &page, &stop).await.unwrap();
        assert_eq!(full, [site.url(&format!("/p/commons-{i}-800-0.jpeg"))]);
    }
    let asked: Vec<String> = site.hits().into_iter().map(|h| h.path_and_query).collect();
    assert!(
        asked
            .iter()
            .all(|p| !p.starts_with("/thumb/") && !p.starts_with("/small/") && !p.starts_with("/w/")),
        "{asked:?}"
    );
}

/// Names that must appear nowhere in the definitions code or the docs on definitions: gallery-dl's own and its
/// extractor module words. Adult site names are kept as SHA-256 digests so they aren't in the repo either.
const GPL_DOWNLOADER: [&str; 4] = ["gallery-dl", "gallery_dl", "extractor", "galleryextractor"];
const DENIED: [&str; 24] = [
    "4d9128c239659d26be113a172390894cde5f0718d2eec4e2186673b0e775f4e4",
    "b5d9c4172f29c5b797383a1012d3cbb843430c0c22f013423c644a55622f5c0d",
    "a84dee6258e6f990d2d9dff3f662507b787c4b36ab7d8f6843affa6a0374ed13",
    "db39009fdacb951e965a64b8e46960134c153a6fb4a38dad59f4b5ec9c05a597",
    "110e53f01476b1946b6202e98d5e4bcd675efec1db53642819f0d8d60cf1cdb8",
    "4b17dcf4f097f8bfeb6a3955a73ca7af362cebed87a40d653d505010da7bc673",
    "796ee3d0b91c9715472cb5f982ee27c51fedfe5c6dd77502d1d82d423d9436b6",
    "c9e0722471824271a978b29e43c90aff8fe31eaf937044a72973c825d7b1fd98",
    "f3b45d7946d5e06b8e1c6ce99720ec910fe7753c5650560bdbbbdea8b6fe7e05",
    "fea5d9b662eba57303089e64b0decb4acfa93e43b928d03bd2ba71a1a68c65b5",
    "204f1fa1226da5ae4c102929565a31ddca1a0dc8f518012929d5cfd9cfeabbcc",
    "6ccffa4977d4246ed9de8ad27693e9802b50d105aae43730d06f1dc840ca6df5",
    "662b52ed224d12ee237ce85d9714cc9200e83cf03777f4b2d05b2ab35cba32a8",
    "aa496eeb12218bf79325d8f2b10ab7435c63d75adf6909157684cffe62980033",
    "7613a5e08da06f0bcded1e43112ce3228d537125ceff4cdd6784998698da1225",
    "c51ddae026f6003ed3fbe959d98046a11f341a3aee8c0fa56636d92d2ced42b9",
    "d516dbecbf6a8cb4d28185bdd60f8faf9c0ceb8e8eabfb987206795e87281310",
    "687b447cee878b1f4e6c655ed606a593229bc7351b43daef7297b798aaa2ba88",
    "c57cfbea4dff810f127c34f5c185fa2cb4c3d110de43439889be4178a782fdb9",
    "dd860a73cd0f5b349f06f3e34dc0e5f20a0e4d11cda585d4a4f91c152d5adcc7",
    "18e83c59149db7b472adcdaa651eccf501540b9f72d4b8c7d9cf597712037ff0",
    "2e66065e4b5a707ff8bcd9bc1a97bb2511192cf08c3fb80c1989f984152afcb7",
    "0291345eb46503ab8d9767d48916e233b0b1b05a42073bd5c95d9ad692b9d3b9",
    "72e2d7cadcf1a42f8312c4c0979cf87330d632927a22eb6d5981ce1b24ecbb40",
];

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            files_under(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// The words of a text as a site name could be written: runs of letters, digits and `-`, and their `-` parts.
fn words(text: &str) -> HashSet<String> {
    let lower = text.to_lowercase();
    let mut out = HashSet::new();
    for w in lower.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        if w.is_empty() {
            continue;
        }
        out.insert(w.to_string());
        out.extend(w.split('-').filter(|p| !p.is_empty()).map(String::from));
    }
    out
}

fn digest(s: &str) -> String {
    use std::fmt::Write;
    Sha256::digest(s.as_bytes()).iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[test]
fn no_gallery_dl_strings() {
    let root = root();
    let mut files = Vec::new();
    files_under(&root.join("crates/mezzotint-core/src/download/sites"), &mut files);
    files_under(&root.join("docs/sites"), &mut files);
    files.push(root.join("docs/sites.md"));
    let denied: HashSet<&str> = DENIED.into();
    assert!(files.len() > 15, "{files:?}");
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let lower = text.to_lowercase();
        for name in GPL_DOWNLOADER {
            assert!(!lower.contains(name), "{} mentions {name}", f.display());
        }
        let hit: Vec<String> = words(&text)
            .into_iter()
            .filter(|w| denied.contains(digest(w).as_str()))
            .collect();
        assert!(
            hit.is_empty(),
            "{} names a site on the deny list ({} words)",
            f.display(),
            hit.len()
        );
    }
    // the check itself works: a digest of a word it finds
    assert!(words("Visit www.Example-Site.org/x").contains("example"));
    assert_eq!(
        digest("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
