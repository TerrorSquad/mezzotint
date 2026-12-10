//! Automation rules' core (ADR 0025): `rules.json` (sealed, unknown keys kept, fails closed, an own file a
//! conversion seals, carried by a backup, never brought in by a restore or an import), matching through the one
//! evaluator in the usual view (never a hidden gallery; Safe mode safe only), one batch per event, the loop guards,
//! and the events the engine and the import publish.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::collections::Collection;
use mezzotint_core::download::queue::{Downloads, Env, WatchAction};
use mezzotint_core::edits::{Edit, PictureBytes};
use mezzotint_core::key::{Key, KeyState};
use mezzotint_core::labels::{Colour, Rated};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::query::parse;
use mezzotint_core::rules::events::{BUS_CAP, Bus, Event, How};
use mezzotint_core::rules::plan::{Acted, for_event, run_now};
use mezzotint_core::rules::{Action, MAX_ACTIONS, MAX_RULES, Rule, When};
use mezzotint_core::sealed::{is_sealed, seal};
use mezzotint_core::shown::Shown;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
const FILE: &str = "rules.json";

fn no_env(_: &str) -> Option<String> {
    None
}

fn k(s: &str) -> Key {
    Key::parse(s).unwrap()
}

fn library(keyed: bool) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if keyed { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data.clone(), &no_env, keyed.then(|| k(K1))).unwrap();
    lib.sync().unwrap();
    (d, data, lib)
}

fn now() -> jiff::ZonedDateTime {
    jiff::Timestamp::from_second(1_796_036_400)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
}

fn rule(id: &str, when: &[When], q: &str, actions: Vec<Action>) -> Rule {
    Rule {
        id: id.into(),
        name: format!("Rule {id}"),
        on: true,
        when: when.to_vec(),
        matches: q.into(),
        match_all: true,
        actions,
        created: 1,
    }
}

fn tag(t: &str) -> Action {
    Action::Tag(vec![t.into()])
}

fn own(lib: &OpenLibrary) -> Vec<u8> {
    std::fs::read(lib.paths().own_dir.join(FILE)).unwrap()
}

fn sorted(lib: &OpenLibrary) -> Vec<String> {
    let mut v: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    v.sort();
    v
}

fn added(g: &str) -> Event {
    Event::GalleryAdded {
        gallery: g.into(),
        how: How::Download,
        depth: 0,
    }
}

/// A small PNG of its own colour.
fn png(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(9, 7, image::Rgb([shade, 255 - shade, 40]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn tags_of(lib: &OpenLibrary, g: &str) -> Vec<String> {
    lib.every_gallery()
        .unwrap()
        .into_iter()
        .find(|x| x.name == g)
        .unwrap()
        .tags
}

/// The rules apply and read back; sealed with a key, with nothing in the clear.
#[test]
fn rules_round_trip_sealed() {
    for keyed in [false, true] {
        let (_d, _data, lib) = library(keyed);
        let list = vec![
            rule(
                "rule0001",
                &[When::Added],
                "tag:holiday",
                vec![tag("trip"), Action::Rate(4)],
            ),
            rule(
                "rule0002",
                &[When::DownloadDone, When::Plugin],
                "",
                vec![
                    Action::Label(Colour::Red),
                    Action::Hide,
                    Action::Safe,
                    Action::Collection("coll0001".into()),
                    Action::Plugin {
                        plugin: "tidy".into(),
                        action: "sort".into(),
                    },
                ],
            ),
        ];
        let a = lib.apply(&Edit::Rules(list.clone()), 0).unwrap();
        assert_eq!(a.undo, Edit::Rules(Vec::new()));
        assert_eq!(lib.rules().unwrap(), list);
        let raw = own(&lib);
        assert_eq!(is_sealed(&raw), keyed);
        if keyed {
            for plain in [&b"holiday"[..], b"rule0001", b"rules", b"tidy"] {
                assert!(!raw.windows(plain.len()).any(|w| w == plain), "nothing plain");
            }
        } else {
            let v: Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(v["version"], 1);
            assert_eq!(v["rules"][0]["match"], "tag:holiday");
            assert_eq!(v["rules"][0]["matchAll"], true);
            assert_eq!(v["rules"][1]["when"], json!(["downloadDone", "plugin"]));
        }
        // the caps: more than 100 rules, or 16 actions, are refused whole
        let many: Vec<Rule> = (0..=MAX_RULES)
            .map(|i| rule(&format!("r{i:07}"), &[], "", vec![]))
            .collect();
        assert!(lib.apply(&Edit::Rules(many), 0).is_err());
        let long = rule("rule0003", &[], "", vec![tag("x"); MAX_ACTIONS + 1]);
        assert!(lib.apply(&Edit::Rules(vec![long]), 0).is_err());
        let bad = rule("rule0003", &[], "", vec![Action::Rate(6)]);
        assert!(lib.apply(&Edit::Rules(vec![bad]), 0).is_err());
        assert_eq!(lib.rules().unwrap(), list, "nothing written by a refused edit");
    }
}

/// Fields and rules a later version wrote survive an edit.
#[test]
fn rules_unknown_keys_kept() {
    let (_d, _data, lib) = library(false);
    lib.save_own_json(
        FILE,
        &json!({"version": 1, "future": {"x": 1}, "rules": [
            {"id": "rule0001", "name": "A", "on": true, "when": ["added"], "match": "", "actions": [], "created": 1,
             "colour": "teal"},
            {"id": "rule0002", "name": "Later", "on": true, "when": ["someday"], "actions": [{"delete": true}]}
        ]}),
    )
    .unwrap();
    let mut got = lib.rules().unwrap();
    assert_eq!(got.len(), 1, "the later version's rule doesn't read");
    got[0].name = "B".into();
    lib.apply(&Edit::Rules(got), 0).unwrap();
    let v: Value = serde_json::from_slice(&own(&lib)).unwrap();
    assert_eq!(v["future"], json!({"x": 1}));
    assert_eq!(v["rules"][0]["name"], "B");
    assert_eq!(v["rules"][0]["colour"], "teal", "its own unknown key kept");
    assert_eq!(v["rules"][1]["name"], "Later", "kept where it was");
}

/// A file that won't open (another key, not JSON, the wrong shape) is an error, never no rules; an edit writes
/// nothing over it. A keyed library with a wrong key or none opens nothing.
#[test]
fn rules_unreadable_fails_closed() {
    let (_d, data, lib) = library(true);
    let list = vec![rule("rule0001", &[When::Added], "", vec![tag("x")])];
    write_stored(&lib.paths().own_dir.join(FILE), b"{\"rules\":[]}", Some(&k(K2))).unwrap();
    let before = own(&lib);
    assert!(lib.rules().is_err());
    assert!(lib.apply(&Edit::Rules(list.clone()), 0).is_err());
    assert_eq!(own(&lib), before);
    for bad in [&b"not json"[..], b"[]", b"{\"rules\":{}}"] {
        write_stored(&lib.paths().own_dir.join(FILE), bad, Some(&k(K1))).unwrap();
        assert!(lib.rules().is_err(), "{}", String::from_utf8_lossy(bad));
        assert!(lib.apply(&Edit::Rules(list.clone()), 0).is_err());
    }
    // with a good file, a wrong key or none opens nothing and writes nothing
    lib.apply(&Edit::Rules(Vec::new()), 0).ok();
    write_stored(&lib.paths().own_dir.join(FILE), b"{\"rules\":[]}", Some(&k(K1))).unwrap();
    let before = own(&lib);
    drop(lib);
    for key in [None, Some(k(K2))] {
        let wrong = key.is_some();
        match OpenLibrary::open(data.clone(), &no_env, key) {
            Err(LibraryError::Locked(s)) => {
                assert_eq!(s, if wrong { KeyState::Wrong } else { KeyState::Missing });
            }
            other => panic!("opened: {:?}", other.err()),
        }
        assert_eq!(std::fs::read(data.join("stillroom").join(FILE)).unwrap(), before);
    }
}

/// An Encrypt seals `rules.json` like every own file, and it reads back under the new key.
#[test]
fn rules_in_own_files() {
    use mezzotint_core::convert::{Done, Kind, Progress, begin, finish_commit, resume};
    let (_d, data, lib) = library(false);
    std::fs::remove_dir_all(data.join("images/Not_A_Gallery")).unwrap();
    let list = vec![rule("rule0001", &[When::Added], "tag:holiday", vec![tag("trip")])];
    lib.apply(&Edit::Rules(list.clone()), 0).unwrap();
    drop(lib);
    let new = k(K2);
    begin(&data, &no_env, Kind::Encrypt, None, &new).unwrap();
    assert_eq!(
        resume(&data, &no_env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    finish_commit(&data, &new).unwrap();
    assert!(is_sealed(&std::fs::read(data.join("stillroom").join(FILE)).unwrap()));
    let lib = OpenLibrary::open(data, &no_env, Some(new)).unwrap();
    assert_eq!(lib.rules().unwrap(), list);
}

/// A backup carries the rules; a restore and an import add galleries and never bring rules in.
#[test]
fn rules_not_restored_or_imported() {
    use mezzotint_core::backup::open_backup;
    use mezzotint_core::verify::Progress;
    let (d, _data, lib) = library(false);
    let ours = vec![rule("rule0001", &[When::Added], "", vec![tag("ours")])];
    lib.apply(
        &Edit::Rules(vec![rule("rule0009", &[When::Added], "", vec![tag("backed")])]),
        0,
    )
    .unwrap();
    let dest = d.path().join("backup");
    std::fs::create_dir(&dest).unwrap();
    lib.backup(&dest, &Progress::default()).unwrap().unwrap();
    assert!(dest.join("stillroom").join(FILE).exists(), "in the backup");
    lib.apply(&Edit::Rules(ours.clone()), 0).unwrap();
    let before = own(&lib);
    let g = sorted(&lib).remove(0);
    lib.trash_gallery(&g, 1_800_000_000_000).unwrap();
    lib.sync().unwrap();
    let b = open_backup(&dest, None).unwrap();
    let back = lib
        .restore_backup(&b, std::slice::from_ref(&g), &Progress::default())
        .unwrap();
    assert_eq!(back.galleries.len(), 1);
    assert_eq!(own(&lib), before, "a restore brings no rules");
    // an import of a folder holding a rules.json takes only the pictures
    let src = d.path().join("Holiday");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("a.png"), png(10)).unwrap();
    std::fs::copy(dest.join("stillroom").join(FILE), src.join(FILE)).unwrap();
    let plan = mezzotint_core::import::plan_import(&src).unwrap();
    lib.import(
        &plan,
        mezzotint_core::import::Mode::Copy,
        &mezzotint_core::verify::Progress::default(),
    )
    .unwrap();
    assert_eq!(own(&lib), before, "an import brings no rules");
    assert_eq!(lib.rules().unwrap(), ours);
}

/// A rule matches what `galleries_matching` finds for its query (all) or a smart folder's OR (any); empty matches
/// every gallery shown; a query that no longer parses matches nothing.
#[test]
fn match_uses_galleries_matching() {
    for keyed in [false, true] {
        let (_d, _data, lib) = library(keyed);
        let all = sorted(&lib);
        let (a, b) = (all[0].clone(), all[1].clone());
        lib.apply(&Edit::Ratings(vec![(Rated::Gallery(a.clone()), 5)]), 0)
            .unwrap();
        lib.apply(&Edit::ColourLabels(vec![(b.clone(), Some(Colour::Red))]), 0)
            .unwrap();
        let r = |q: &str, all: bool| {
            let mut r = rule("rule0001", &[When::Added], q, vec![]);
            r.match_all = all;
            lib.rule_matches(&r, None, &now()).unwrap()
        };
        for q in ["rating>=4", "label:red", "-label:red", "rating>=4 label:red"] {
            assert_eq!(
                r(q, true),
                lib.galleries_matching(&parse(q).unwrap(), &now()).unwrap(),
                "{q}"
            );
        }
        assert_eq!(r("rating>=4 label:red", false), HashSet::from([a.clone(), b.clone()]));
        let every: HashSet<String> = all.iter().cloned().collect();
        assert_eq!(r("", true), every);
        assert_eq!(r("", false), every, "an empty match is every gallery, all or any");
        assert!(r("rating:9", true).is_empty());
        // narrowed to the event's galleries
        let mut acted = Acted::new();
        let rules = [rule("rule0001", &[When::Added], "rating>=4", vec![tag("good")])];
        assert!(
            for_event(&rules, &added(&b), &lib, &mut acted, &now())
                .unwrap()
                .is_none()
        );
        assert!(
            for_event(&rules, &added(&a), &lib, &mut acted, &now())
                .unwrap()
                .is_some()
        );
    }
}

/// A hidden gallery is never matched, even with hidden galleries revealed, and Run now leaves it out too.
#[test]
fn hidden_gallery_never_matched() {
    let (_d, _data, lib) = library(false);
    let all = sorted(&lib);
    let h = all[0].clone();
    lib.apply(&Edit::Hide(vec![(h.clone(), true)]), 0).unwrap();
    lib.set_shown(Shown {
        reveal: true,
        safe_only: false,
    });
    assert!(
        lib.galleries().unwrap().iter().any(|g| g.name == h),
        "revealed in the window"
    );
    let rules = [rule("rule0001", &[When::Added, When::DownloadDone], "", vec![tag("x")])];
    let mut acted = Acted::new();
    assert!(
        for_event(&rules, &added(&h), &lib, &mut acted, &now())
            .unwrap()
            .is_none()
    );
    let done = Event::DownloadDone { gallery: h.clone() };
    assert!(for_event(&rules, &done, &lib, &mut acted, &now()).unwrap().is_none());
    let plan = run_now(&rules[0], &lib, &now()).unwrap().unwrap();
    let Edit::Batch(parts) = &plan.edit else { panic!() };
    let Edit::Tags(t) = &parts[0] else { panic!() };
    assert_eq!(t.len(), all.len() - 1);
    assert!(t.iter().all(|(g, _)| *g != h));
}

/// In Safe mode a rule matches only galleries marked safe.
#[test]
fn safe_mode_matches_safe_only() {
    let (_d, _data, lib) = library(false);
    let all = sorted(&lib);
    let (a, b) = (all[0].clone(), all[1].clone());
    lib.apply(&Edit::Safe(vec![(b.clone(), true)]), 0).unwrap();
    lib.set_shown(Shown {
        reveal: false,
        safe_only: true,
    });
    let rules = [rule("rule0001", &[When::Added], "", vec![tag("x")])];
    let mut acted = Acted::new();
    assert!(
        for_event(&rules, &added(&a), &lib, &mut acted, &now())
            .unwrap()
            .is_none()
    );
    assert!(
        for_event(&rules, &added(&b), &lib, &mut acted, &now())
            .unwrap()
            .is_some()
    );
}

/// Every matching rule's actions land as one batch, labelled with their names, and one undo takes it all back.
#[test]
fn one_batch_per_event() {
    for keyed in [false, true] {
        let (_d, _data, lib) = library(keyed);
        let g = sorted(&lib).remove(0);
        lib.apply(
            &Edit::Collections(vec![Collection {
                id: "coll0001".into(),
                name: "Trips".into(),
                galleries: vec![],
            }]),
            0,
        )
        .unwrap();
        let old_tags = tags_of(&lib, &g);
        let mut off = rule("rule0003", &[When::Added], "", vec![Action::Hide]);
        off.on = false;
        let rules = [
            rule("rule0001", &[When::Added], "", vec![tag("Trip"), Action::Rate(4)]),
            rule(
                "rule0002",
                &[When::Added],
                "",
                vec![
                    tag("sea"),
                    Action::Collection("coll0001".into()),
                    Action::Label(Colour::Blue),
                    Action::Plugin {
                        plugin: "tidy".into(),
                        action: "sort".into(),
                    },
                ],
            ),
            off,
            rule("rule0004", &[When::DownloadDone], "", vec![Action::Hide]),
        ];
        let plan = for_event(&rules, &added(&g), &lib, &mut Acted::new(), &now())
            .unwrap()
            .unwrap();
        assert_eq!(plan.label, "Rules: Rule rule0001, Rule rule0002");
        assert_eq!(plan.plugins.len(), 1, "the plugin action beside the batch");
        assert_eq!(plan.plugins[0].gallery, g);
        let Edit::Batch(parts) = &plan.edit else {
            panic!("{:?}", plan.edit)
        };
        assert_eq!(parts.len(), 4, "tags, collection, rating, colour: {parts:?}");
        let applied = lib.apply(&plan.edit, 0).unwrap();
        let tags = tags_of(&lib, &g);
        assert!(
            tags.contains(&"trip".to_string()) || tags.contains(&"Trip".to_string()),
            "{tags:?}"
        );
        assert!(tags.contains(&"sea".to_string()));
        assert_eq!(lib.collections().unwrap()[0].galleries, vec![g.clone()]);
        assert!(
            lib.galleries_matching(&parse("rating:4 label:blue").unwrap(), &now())
                .unwrap()
                .contains(&g)
        );
        assert!(
            !lib.gallery_marks().unwrap().get(&g).is_some_and(|m| m.hide),
            "the off rule did nothing"
        );
        lib.apply(&applied.undo, 0).unwrap();
        assert_eq!(tags_of(&lib, &g), old_tags);
        assert_eq!(lib.collections().unwrap()[0].galleries, Vec::<String>::new());
        assert!(
            !lib.galleries_matching(&parse("rating>=1").unwrap(), &now())
                .unwrap()
                .contains(&g),
            "rating undone"
        );
    }
}

/// Making, changing and deleting rules is an edit: its undo is the list before.
#[test]
fn edit_rules_undoable() {
    let (_d, _data, lib) = library(true);
    let one = vec![rule("rule0001", &[When::Added], "", vec![tag("x")])];
    let first = lib.apply(&Edit::Rules(one.clone()), 0).unwrap();
    let mut two = one.clone();
    two[0].name = "Renamed".into();
    two.push(rule("rule0002", &[When::DownloadDone], "tag:x", vec![Action::Safe]));
    let second = lib.apply(&Edit::Rules(two.clone()), 0).unwrap();
    assert_eq!(second.undo, Edit::Rules(one.clone()));
    let redo = lib.apply(&second.undo, 0).unwrap();
    assert_eq!(lib.rules().unwrap(), one);
    assert_eq!(redo.undo, Edit::Rules(two));
    lib.apply(&first.undo, 0).unwrap();
    assert_eq!(lib.rules().unwrap(), Vec::<Rule>::new());
}

/// No edit publishes an event, a rule's own writes and a plugin's new gallery included: only arrivals do.
#[test]
fn edits_publish_no_event() {
    let (_d, _data, lib) = library(false);
    let bus = Arc::new(Bus::new());
    lib.set_rules_bus(Some(bus.clone()));
    let g = sorted(&lib).remove(0);
    let rules = [rule(
        "rule0001",
        &[When::Added],
        "",
        vec![tag("x"), Action::Rate(3), Action::Hide],
    )];
    let plan = for_event(&rules, &added(&g), &lib, &mut Acted::new(), &now())
        .unwrap()
        .unwrap();
    lib.apply(&plan.edit, 0).unwrap();
    lib.apply(&Edit::Rules(rules.to_vec()), 0).unwrap();
    lib.apply(
        &Edit::Imported {
            title: "From a plugin".into(),
            tags: vec![],
            pictures: vec![PictureBytes::new(png(90))],
        },
        0,
    )
    .unwrap();
    assert_eq!(bus.waiting(), 0, "{:?}", bus.drain());
}

/// A plugin's gallery is heard only by rules listing `plugin`; an event a rule's plugin action caused past depth 1
/// is dropped, and a gallery is acted on once per rule.
#[test]
fn rule_plugin_loop_stops() {
    let (_d, _data, lib) = library(false);
    let g = sorted(&lib).remove(0);
    let act = Action::Plugin {
        plugin: "maker".into(),
        action: "make".into(),
    };
    let rules = [
        rule("rule0001", &[When::Added], "", vec![act.clone()]),
        rule("rule0002", &[When::Plugin], "", vec![act]),
    ];
    let ev = |depth| Event::GalleryAdded {
        gallery: g.clone(),
        how: How::Plugin,
        depth,
    };
    let mut acted = Acted::new();
    assert!(
        for_event(&rules, &ev(2), &lib, &mut acted, &now()).unwrap().is_none(),
        "too deep"
    );
    let plan = for_event(&rules, &ev(1), &lib, &mut acted, &now()).unwrap().unwrap();
    assert_eq!(plan.rules, ["Rule rule0002"], "only the rule that lists plugin");
    assert_eq!(plan.edit, Edit::Batch(vec![]));
    assert!(
        for_event(&rules, &ev(1), &lib, &mut acted, &now()).unwrap().is_none(),
        "once"
    );
    assert!(
        for_event(&rules, &ev(0), &lib, &mut acted, &now()).unwrap().is_none(),
        "once, whatever the depth"
    );
}

/// A gallery heard of twice (added, then its download done) is acted on once per rule; another rule still acts.
#[test]
fn once_per_rule_and_gallery() {
    let (_d, _data, lib) = library(false);
    let g = sorted(&lib).remove(0);
    let both = rule("rule0001", &[When::Added, When::DownloadDone], "", vec![tag("x")]);
    let later = rule("rule0002", &[When::DownloadDone], "", vec![tag("y")]);
    let rules = [both, later];
    let mut acted = Acted::new();
    let first = for_event(&rules, &added(&g), &lib, &mut acted, &now())
        .unwrap()
        .unwrap();
    assert_eq!(first.rules, ["Rule rule0001"]);
    let done = Event::DownloadDone { gallery: g.clone() };
    let second = for_event(&rules, &done, &lib, &mut acted, &now()).unwrap().unwrap();
    assert_eq!(second.rules, ["Rule rule0002"]);
    assert!(for_event(&rules, &done, &lib, &mut acted, &now()).unwrap().is_none());
    // a new session (a new set) acts again; Run now ignores the set
    assert!(
        for_event(&rules, &done, &lib, &mut Acted::new(), &now())
            .unwrap()
            .is_some()
    );
    assert!(run_now(&rules[0], &lib, &now()).unwrap().is_some());
}

/// Past the cap the oldest event goes and is counted as missed.
#[test]
fn bus_overflow_counts_missed() {
    let bus = Bus::new();
    for i in 0..BUS_CAP + 5 {
        bus.publish(added(&format!("g{i}")));
    }
    assert_eq!(bus.missed(), 5);
    let got = bus.drain();
    assert_eq!(got.len(), BUS_CAP);
    assert_eq!(got[0], added("g5"), "the oldest went");
    assert_eq!(bus.waiting(), 0);
}

/// An import publishes one `GalleryAdded { Import }` per gallery it made.
#[test]
fn import_publishes_gallery_added() {
    let (d, _data, lib) = library(false);
    let bus = Arc::new(Bus::new());
    lib.set_rules_bus(Some(bus.clone()));
    let src = d.path().join("Holiday");
    std::fs::create_dir_all(src.join("Day two")).unwrap();
    std::fs::write(src.join("a.png"), png(11)).unwrap();
    std::fs::write(src.join("Day two/b.png"), png(12)).unwrap();
    let plan = mezzotint_core::import::plan_import(&src).unwrap();
    let r = lib
        .import(
            &plan,
            mezzotint_core::import::Mode::Copy,
            &mezzotint_core::verify::Progress::default(),
        )
        .unwrap();
    assert_eq!(r.made.len(), 2);
    let want: Vec<Event> = r
        .made
        .iter()
        .map(|g| Event::GalleryAdded {
            gallery: g.clone(),
            how: How::Import,
            depth: 0,
        })
        .collect();
    assert_eq!(bus.drain(), want);
}

/// The fake site is on the loopback, which the guard lets through only with this.
fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

struct Engine {
    dl: Option<Arc<Downloads>>,
    lib: Arc<OpenLibrary>,
    bus: Arc<Bus>,
    site: mezzotint_fake_site::Site,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(dl) = self.dl.take() {
            dl.shutdown();
        }
    }
}

fn engine() -> Engine {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let start_dir = d.path().join("start");
    std::fs::create_dir_all(data.join("images")).unwrap();
    std::fs::create_dir_all(&start_dir).unwrap();
    let key = k(K1);
    std::fs::write(data.join("key-check"), seal(b"stillroom-key-check-v1", key.content())).unwrap();
    let settings = json!({ "pageDelayMs": 20, "imageDelayMs": 5, "galleriesPerSite": 1 });
    write_stored(
        &data.join("test-downloads.json"),
        settings.to_string().as_bytes(),
        Some(&key),
    )
    .unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, Some(key)).unwrap());
    let bus = Arc::new(Bus::new());
    lib.set_rules_bus(Some(bus.clone()));
    let dl = Downloads::start(lib.clone(), env(), start_dir).unwrap();
    Engine {
        dl: Some(dl),
        lib,
        bus,
        site,
        _rt: rt,
        _d: d,
    }
}

impl Engine {
    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    fn idle(&self) {
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
    }
}

/// A download publishes its new gallery once and its end once.
#[test]
fn download_done_published_once() {
    let e = engine();
    let id = e.dl().add(&[e.site.url("/g/rul-3-800-0")]).remove(0).unwrap().id;
    e.idle();
    let g = e.dl().job(&id).unwrap().name.unwrap();
    assert_eq!(
        e.bus.drain(),
        vec![
            Event::GalleryAdded {
                gallery: g.clone(),
                how: How::Download,
                depth: 0,
            },
            Event::DownloadDone { gallery: g.clone() },
        ]
    );
    assert!(e.bus.drain().is_empty(), "published once");
    assert!(e.lib.paths().images_dir.join(&g).is_dir());
}

/// A watched listing's check publishes the addresses it queued; the baseline queues none and publishes nothing.
#[test]
fn subscription_found_lists_galleries() {
    let e = engine();
    let id = e.dl().watch(&e.site.url("/organizer/10/name"), 24, false).unwrap();
    let check = |e: &Engine| {
        let before = e.dl().watches().into_iter().find(|s| s.id == id).unwrap().last_checked;
        assert!(e.dl().watch_act(&id, WatchAction::CheckNow));
        std::thread::sleep(Duration::from_millis(2));
        let now = jiff::ZonedDateTime::now();
        e.dl().watch_due(&now);
        let deadline = Instant::now() + Duration::from_secs(60);
        while e.dl().watches().into_iter().find(|s| s.id == id).unwrap().last_checked == before
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    check(&e);
    assert!(
        !e.bus
            .drain()
            .iter()
            .any(|x| matches!(x, Event::SubscriptionFound { .. })),
        "the baseline"
    );
    e.site.set(|k| k.grow.organizer = 2);
    check(&e);
    let mut queued: Vec<String> = e.dl().snapshot().into_iter().map(|j| j.url).collect();
    queued.sort();
    assert_eq!(queued.len(), 2, "the two new galleries");
    let found: Vec<Event> = e
        .bus
        .drain()
        .into_iter()
        .filter_map(|x| match x {
            Event::SubscriptionFound {
                subscription,
                mut galleries,
            } => {
                galleries.sort();
                Some(Event::SubscriptionFound {
                    subscription,
                    galleries,
                })
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        found,
        vec![Event::SubscriptionFound {
            subscription: id.clone(),
            galleries: queued,
        }]
    );
}
