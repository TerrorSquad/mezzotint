//! Save the source's tags (ADR 0018): `[gallery] tags` and `artist` read every match from the gallery's own page
//! the walk reads anyway (never a page of their own), cleaned; a job's end adds them to `tags.json` through
//! `add_tags` (a union under the index lock) only when the site's switch is on, never replacing the owner's tags.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::job::{Job, JobStatus};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::download::sites::USER_DIR;
use mezzotint_core::download::sites::def::{Source, parse, validate};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::{SEALED_MAGIC, seal};
use mezzotint_core::stored::{read_stored, write_stored};
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

const DEF: &str = r#"format = 1
id = "tagged"
name = "Tagged pages"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/tagged/(?<g>\d+)$']

[gallery]
title = { css = "h1" }
tags = { css = "a.tag" }
artist = [{ css = "span.artist" }]

[list]
url = "{origin}/tagged/{g}"
paging = "none"
css = "img.pic"
full = ["src"]
"#;

const PAGE: &str = r#"<h1>Seven</h1>
<ul><li><a class="tag" href="/t/1">Red  Car</a></li><li><a class="tag" href="/t/2"> Cats </a></li>
<li><a class="tag" href="/t/3">red car</a></li></ul><span class="artist">Ann Example</span>
<div><img class="pic" src="/p/tag-0-800-0.jpeg"><img class="pic" src="/p/tag-1-800-0.png"></div>"#;

fn no_env(_: &str) -> Option<String> {
    None
}

struct E {
    dl: Arc<Downloads>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    key: Option<Key>,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

fn engine(key: Option<&str>) -> E {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    site.set(|k| {
        k.pages.insert("/tagged/7".into(), PAGE.into());
    });
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let parsed = key.map(|k| Key::parse(k).unwrap());
    if let Some(k) = &parsed {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "minFreeMB": 0 });
    write_stored(
        &data.join("test-downloads.json"),
        s.to_string().as_bytes(),
        parsed.as_ref(),
    )
    .unwrap();
    let dir = data.join("mezzotint").join(USER_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tagged.toml"), DEF).unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, key.map(|k| Key::parse(k).unwrap())).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), &env).unwrap();
    assert!(dl.sites().errors.is_empty(), "{:?}", dl.sites().errors);
    E {
        dl,
        lib,
        site,
        data,
        key: parsed,
        _rt: rt,
        _d: d,
    }
}

impl E {
    fn download(&self) -> Job {
        let id = self.dl.add(&[self.site.url("/tagged/7")]).remove(0).unwrap().id;
        assert!(self.dl.wait_idle(Duration::from_secs(60)), "{:?}", self.dl.snapshot());
        let job = self.dl.job(&id).unwrap();
        assert_eq!(job.status, JobStatus::Done, "{job:?}");
        job
    }

    fn tags_file(&self, job: &Job) -> PathBuf {
        self.data
            .join("images")
            .join(job.name.as_ref().unwrap())
            .join("tags.json")
    }

    fn tags(&self, job: &Job) -> Value {
        serde_json::from_slice(&read_stored(&self.tags_file(job), self.key.as_ref()).unwrap()).unwrap()
    }
}

#[test]
fn tags_read_from_page() {
    let e = engine(None);
    let job = e.download();
    assert_eq!(job.definition.as_deref(), Some("tagged"));
    // every match, cleaned (lower case, one space), the same tag once, the artist an ordinary tag after them
    assert_eq!(job.source_tags, ["red car", "cats", "ann example"]);
    // read from the page the walk read anyway: it was asked for once
    assert_eq!(e.site.hits_to("/tagged/7").len(), 1);
}

#[test]
fn validate_refuses_tag_url() {
    for (key, value) in [
        ("tags", r#"{ css = "a.tag", url = "{origin}/tags" }"#),
        (
            "artist",
            r#"[{ css = "a" }, { json = "artist", url = "{origin}/api" }]"#,
        ),
    ] {
        let text = DEF
            .replace("tags = { css = \"a.tag\" }\n", "")
            .replace("artist = [{ css = \"span.artist\" }]\n", "")
            .replace("[gallery]\n", &format!("[gallery]\n{key} = {value}\n"));
        let def = parse(&text, Source::User("t.toml".into())).unwrap();
        let errs = validate(&def, &HashSet::new()).unwrap_err();
        assert!(
            errs.iter()
                .any(|e| e.message.contains(&format!("`{key}`")) && e.message.contains("no `url`")),
            "{key}: {errs:?}"
        );
    }
    let def = parse(DEF, Source::User("t.toml".into())).unwrap();
    assert!(validate(&def, &HashSet::new()).is_ok());
}

#[test]
fn source_tags_off_by_default() {
    let e = engine(None);
    let job = e.download();
    assert_eq!(job.source_tags.len(), 3);
    assert!(!e.tags_file(&job).exists(), "the switch is off: nothing written");
    assert!(e.dl.source_tag_sites().is_empty());
}

#[test]
fn source_tags_union() {
    let e = engine(Some(K1));
    let job = e.download();
    // the owner's own tags, one the site also lists, and an entry another tool wrote
    let mine = json!(["mine", "cats", { "other": 1 }]);
    write_stored(&e.tags_file(&job), mine.to_string().as_bytes(), e.key.as_ref()).unwrap();
    e.dl.set_source_tags("127.0.0.1", true).unwrap();
    assert_eq!(e.dl.source_tag_sites(), HashSet::from(["127.0.0.1".to_string()]));
    let again = e.download();
    assert_eq!(again.name, job.name);
    assert_eq!(
        e.tags(&job),
        json!(["mine", "cats", "red car", "ann example", { "other": 1 }])
    );
    assert!(
        std::fs::read(e.tags_file(&job)).unwrap().starts_with(SEALED_MAGIC),
        "sealed with the key"
    );
    // the library's own view has them
    let all: Vec<String> = e.lib.all_tags().unwrap().into_iter().map(|(t, _)| t).collect();
    assert!(all.contains(&"ann example".to_string()), "{all:?}");
    // a direct add of tags already there writes nothing new
    assert_eq!(e.lib.add_tags(job.name.as_ref().unwrap(), &["Cats".into()]).unwrap(), 0);
    // off again: the key goes
    e.dl.set_source_tags("127.0.0.1", false).unwrap();
    assert!(e.dl.source_tag_sites().is_empty());
}
