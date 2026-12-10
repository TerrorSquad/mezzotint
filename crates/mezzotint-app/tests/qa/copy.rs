//! The copy lint (M32 decision 7): one list of rules over every word the window shows. It reads the registry's
//! labels and descriptions, every noted control's label (the control registry joined with each screen's
//! accessibility snapshot, Galleries' More menu too), Help's titles, bodies and bold labels, `WHATS_NEW` and the
//! tours' titles and steps (`tours::TOURS`).
//!
//! The rules, each a test:
//! - `copy_sentence_case`: a label or title starts with a capital and the rest is lower case, unless a word is in
//!   `PROPER` (names, and the screens and sections the copy names as places) or starts a new sentence.
//! - `copy_ellipsis_for_dialogs`: an action that opens a dialog or a picker (`ActionDef::opens_dialog`) ends in
//!   `…`, one that acts at once does not, a noted control running an action reads as the action does, and nothing
//!   anywhere writes `...`.
//! - `copy_verb_first`: a button or menu row starts with a verb (`VERBS`), or is a place, a mode or a step the
//!   vocabulary keeps as a noun (`NOUN_OK`, each with its reason).
//! - `copy_no_banned_words`: none of `BANNED` (whole word, any case), except where `ALLOWED` names the place and why.
//! - `copy_one_word_per_thing`: picture, gallery, Trash, star and folder, never their synonyms (`SYNONYMS`), with
//!   the same `ALLOWED` exceptions.
//!
//! Keys written out in Help are `keys_named_from_registry`'s job (tests/help.rs), not repeated here.

use super::*;
use mezzotint_app::actions::ACTIONS;
use mezzotint_app::help::{self, TOPICS, WHATS_NEW};

/// One text the window shows, and where it was read: messages name the place, and `ALLOWED` matches on it.
#[derive(Debug, Clone)]
struct Text {
    /// "action:viewer.next", "control:galleries:Button:…", "help:archive", "whats-new:2026-12-09".
    place: String,
    words: String,
    /// A label or title (sentence case applies) rather than prose.
    label: bool,
    /// A button or menu row (the verb rule applies).
    button: bool,
    /// The registry action a noted control runs.
    action: Option<&'static str>,
}

/// Words that keep their capital mid-label: names, formats, platforms, and the screens and sections the copy names
/// as places (Help bolds them). Multi-word entries match as a phrase.
const PROPER: &[&str] = &[
    "Mezzotint",
    "I",
    "Mac",
    "macOS",
    "Linux",
    "Dock",
    "AccessKit",
    "WebP",
    "JPEG",
    "PNG",
    "GIF",
    "APNG",
    "ZIP",
    "CBZ",
    // sizes on Settings › Downloads' choices (Largest video, Keep free on the disk, Bigger than)
    "MB",
    "GB",
    "Ken Burns",
    "Galleries",
    "Starred",
    "Downloads",
    "Settings",
    "Help",
    "Trash",
    "Duplicates",
    "Statistics",
    "Rules",
    "Plugins",
    "Collections",
    "Smart folders",
    // Settings' page, which Needs attention's Open Sign-ins goes to
    "Sign-ins",
    "Sites and site definitions",
    "Viewer & Slideshow",
];

/// First words that make a button or menu row a verb.
const VERBS: &[&str] = &[
    "Add", "Apply", "Back", "Blur", "Cancel", "Change", "Check", "Choose", "Clear", "Close", "Collapse", "Compare",
    "Continue", "Copy", "Delete", "Dismiss", "Done", "Download", "Edit", "Empty", "Export", "Fade", "Fetch", "Find",
    "Flip", "Fold", "Forget", "Go", "Hide", "Import", "Install", "Keep", "Learn", "Lock", "Mark", "Merge", "Move",
    "New", "Open", "Paste", "Pause", "Pick", "Play", "Quit", "Rate", "Redo", "Remove", "Rename", "Repair", "Reset",
    "Restore", "Retry", "Reveal", "Revoke", "Rotate", "Run", "Save", "Scroll", "Search", "Select", "Send", "Set",
    "Show", "Skip", "Split", "Star", "Start", "Stop", "Surprise", "Switch", "Tag", "Take", "Test", "Turn", "Undo",
    "Unhide", "Unmark", "Unstar", "Upscale", "Use", "Watch", "Zoom",
];

/// Buttons and rows that keep a noun: places the sidebar and menus go to, on/off modes named by the state they turn
/// on, the viewer's steps named by where they land, and menu buttons.
const NOUN_OK: &[(&str, &str)] = &[
    ("Galleries", "a place"),
    ("Starred", "a place"),
    ("Downloads", "a place"),
    ("Settings", "a place"),
    ("Help", "a place"),
    ("Trash", "a place"),
    ("History", "a place"),
    ("Log", "a place"),
    ("Duplicates", "a place"),
    ("Statistics", "a place"),
    ("Rules", "a place"),
    ("Plugins", "a place"),
    ("Plugin directory", "a place: the Plugins screen's tab"),
    ("Keyboard shortcuts", "a place: the cheat-sheet"),
    ("Slideshow", "a popover: the slideshow's settings"),
    ("Filter", "on/off: the filter bar"),
    ("More", "a menu button"),
    ("Menu", "a menu button: the ☰ at the sidebar's foot on Linux"),
    ("Options", "a menu button"),
    ("Details", "on/off: a download's list of pictures that didn't arrive"),
    ("Picture menu", "a menu"),
    ("Plugin actions", "a menu"),
    ("Starred only", "on/off"),
    ("Blur thumbnails", "on/off"),
    ("Full screen", "on/off"),
    ("Sidebar", "on/off"),
    ("Loop", "on/off"),
    ("Shuffle", "on/off"),
    ("Safe mode", "on/off"),
    ("Picture details", "on/off: the details panel"),
    ("Split", "on/off: Compare's split"),
    ("Panic", "the panic key's name"),
    ("Actual size", "a zoom step, as desktop apps name it"),
    ("Fit, fill or 1:1", "cycles the fit"),
    ("Side by side or overlay", "cycles Compare's mode"),
    ("Play or pause", "one key, two states"),
    ("Close or go back", "Escape's two meanings"),
    ("Previous picture", "a step"),
    ("Next picture", "a step"),
    ("First picture", "a step"),
    ("Last picture", "a step"),
    ("Previous gallery", "a step"),
    ("Next gallery", "a step"),
    ("Previous frame", "a step"),
    ("Next frame", "a step"),
    ("Previous pair", "a step: the Duplicates strip"),
    ("Next pair", "a step: the Duplicates strip"),
    ("Next transition", "a step"),
    ("Next order", "a step"),
    ("Next view", "a step"),
    ("Faster", "a step"),
    ("Slower", "a step"),
    ("More like this", "the look search's usual name"),
    ("Not the same", "Duplicates' answer for a pair"),
    (
        "I saved it",
        "the owner's answer on Encrypt's recovery key step (M34 plan, decision 2)",
    ),
];

/// Banned words, whole word and any case, with what to write instead.
pub(super) const BANNED: &[(&str, &str)] = &[
    ("set aside", "Move to Trash"),
    ("delete", "Move to Trash (for a move the Trash undoes)"),
    ("deleted", "moved to the Trash"),
    ("purge", "empty"),
    ("invalid", "isn't valid, and why"),
    ("error code", "say what went wrong"),
    ("abort", "stop"),
    ("execute", "run"),
    ("terminate", "stop"),
    ("enter a", "type"),
    ("click here", "name the control"),
    ("please", "(leave it out)"),
    ("simply", "(leave it out)"),
    ("just", "(leave it out)"),
    ("easily", "(leave it out)"),
    ("obviously", "(leave it out)"),
    ("user", "you"),
    ("utilise", "use"),
    ("functionality", "feature"),
    ("e.g.", "for example"),
    ("i.e.", "that is"),
    ("ID", "name"),
    ("hash", "(say what it does)"),
    ("digest", "(say what it does)"),
    ("HMAC", "(say what it does)"),
    ("HKDF", "(say what it does)"),
    ("nonce", "(say what it does)"),
    ("SQLCipher", "(say what it does)"),
    ("tokio", "(say what it does)"),
    ("wasm", "(say what it does)"),
    ("repo", "(name the place)"),
    ("config", "settings"),
    ("!", "(a full stop)"),
];

/// One word for one thing: the synonym, the word to use.
const SYNONYMS: &[(&str, &str)] = &[
    ("image", "picture"),
    ("images", "pictures"),
    ("photo", "picture"),
    ("photos", "pictures"),
    ("album", "gallery"),
    ("albums", "galleries"),
    ("bin", "Trash"),
    ("favourite", "star"),
    ("favorite", "star"),
    ("favorites", "starred"),
    ("directory", "folder"),
    ("directories", "folders"),
    // M31 decision 4: an address, never a URL; the library, never the data folder (but Settings › About's row)
    ("URL", "address"),
    ("URLs", "addresses"),
    ("data folder", "library"),
    // M34 (ADR 0016, amended 2026-12-22): the key a person keeps is the recovery key; the passphrase opens the library
    ("library key", "recovery key"),
];

/// Names that hold a banned word or a synonym, taken out before the check: they are what the thing is called.
const NAMES: &[&str] = &["Touch ID", "image boards", "plugin directory"];

/// Where a banned word or a synonym is the right one: (place prefix, word, why).
const ALLOWED: &[(&str, &str, &str)] = &[
    // a collection, smart folder or rule is removed (undo brings it back): nothing goes to the Trash
    (
        "action:collections.delete",
        "delete",
        "removes a collection, its galleries stay",
    ),
    (
        "action:smart.delete",
        "delete",
        "removes a smart folder, its galleries stay",
    ),
    ("action:rules.delete", "delete", "removes a rule"),
    ("help:collections", "delete", "removes a collection"),
    ("help:smart-folders", "delete", "removes a smart folder"),
    ("help:rules", "delete", "removes a rule; Help names the Delete button"),
    (
        "help:start-over",
        "delete",
        "Start over's own tick and button, which remove pictures for good (ADR 0028): no Trash",
    ),
    ("whats-new:2026-12-02", "delete", "removes a saved search"),
    (
        "help:encryption",
        "delete",
        "Key needed's Delete this library…, which removes a library whose key is lost for good (ADR 0028 amended \
         2026-12-22): no Trash",
    ),
    // Delete now… and Empty the Trash… delete for good what waits in the Trash (ADR 0029): there is no Trash after it
    (
        "action:trash.",
        "delete",
        "Delete now… and Empty the Trash… delete for good, from the Trash itself",
    ),
    (
        "help:trash",
        "delete",
        "Delete now… on the Trash screen deletes for good, the topic names it",
    ),
    (
        "help:trash",
        "deleted",
        "a picture deleted for good from the Trash, which Repair never fetches again",
    ),
    (
        "whats-new:2026-12-09",
        "delete",
        "the line that announced Delete now…, which deletes for good",
    ),
    // the archive's pictures are gone from the library for good, which is its subject; its switch says so
    ("help:archive", "deleted", "pictures gone for good, the topic's subject"),
    (
        "control:help:Row:Name(\"help-topic-archive\")",
        "deleted",
        "the archive topic's title",
    ),
    (
        "help:backup",
        "deleted",
        "files at a backup's destination, which backup never removes",
    ),
    (
        "whats-new:2026-12-09",
        "set aside",
        "the line that announced the rename to Move to Trash",
    ),
    (
        "action:plugins.install",
        "wasm",
        "the plugin file's extension, which the picker shows",
    ),
    // the plugin directory is a list of plugins online, not a folder
    ("action:plugins.", "directory", "the plugin directory"),
    ("control:plugins:", "directory", "the Plugins screen's Directory tab"),
    ("help:plugin", "directory", "the plugin directory"),
    (
        "whats-new:2026-12-09",
        "directory",
        "the Plugins screen's Directory tab",
    ),
    (
        "control:help:Row:Name(\"help-topic-plugin-directory\")",
        "directory",
        "the plugin directory",
    ),
];

fn text(place: String, text: &str, label: bool, button: bool) -> Text {
    Text {
        place,
        words: text.into(),
        label,
        button,
        action: None,
    }
}

/// Every text the lint reads: the registry, the noted controls of every screen an open library reaches and of
/// Galleries' More menu, Help and What's new.
fn texts(cx: &mut TestAppContext) -> Vec<Text> {
    let mut out = Vec::new();
    for a in ACTIONS {
        out.push(text(format!("action:{}", a.id), a.label, true, true));
        out.push(text(
            format!("action:{}:description", a.id),
            a.description,
            false,
            false,
        ));
    }
    for t in TOPICS {
        out.push(text(format!("help:{}:title", t.id), t.title, true, false));
        out.push(text(format!("help:{}", t.id), t.body, false, false));
        for l in help::labels(t.body) {
            out.push(text(format!("help:{}:label", t.id), l, true, false));
        }
    }
    for w in WHATS_NEW {
        for l in w.lines {
            out.push(text(format!("whats-new:{}", w.date), l, false, false));
        }
    }
    // the tours' cards: titles as labels, the rest as prose, like Help
    for t in mezzotint_app::tours::TOURS {
        out.push(text(format!("tour:{}:title", t.id), t.title, true, false));
        out.push(text(format!("tour:{}", t.id), t.blurb, false, false));
        for s in t.steps {
            out.push(text(format!("tour:{}:{}:title", t.id, s.anchor), s.title, true, false));
            out.push(text(format!("tour:{}:{}", t.id, s.anchor), s.body, false, false));
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, dir.path());
    let mut screens: Vec<(&str, Vec<Control>)> = Vec::new();
    for screen in library_routes() {
        let name = qa::screen_name(&screen);
        go(&view, cx, screen);
        screens.push((name, controls(cx)));
    }
    go(&view, cx, Screen::Galleries);
    click(cx, "galleries-more");
    screens.push(("galleries-more", controls(cx)));
    for (screen, list) in screens {
        for c in list {
            if matches!(c.kind, Kind::Anchor | Kind::Field) {
                continue;
            }
            // named by what they hold (a gallery's title, a picture's place), not copy of ours
            let id = format!("{}", c.id);
            if ["gallery-card", "picture-tile", "picture-star"]
                .iter()
                .any(|p| id.contains(p))
            {
                continue;
            }
            let Some(label) = c.label else { continue };
            out.push(Text {
                place: format!("control:{screen}:{:?}:{:?}", c.kind, c.id),
                button: matches!(c.kind, Kind::Button | Kind::MenuItem),
                label: true,
                words: label,
                action: c.action,
            });
        }
    }
    assert!(out.iter().any(|t| t.place.starts_with("control:")), "no controls read");
    out
}

fn allowed(place: &str, word: &str) -> bool {
    ALLOWED
        .iter()
        .any(|&(p, w, _)| place.starts_with(p) && w.eq_ignore_ascii_case(word))
}

fn report(rule: &str, mut found: Vec<String>) {
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "{rule}: {} found\n{}", found.len(), found.join("\n"));
}

/// A label's words that break sentence case: a lower-case start, or a capital mid-sentence outside `PROPER`.
fn sentence_case_breaks(label: &str) -> Vec<String> {
    let mut rest = format!(" {label} ");
    for p in PROPER.iter().filter(|p| p.contains(' ')) {
        rest = rest.replace(&format!(" {p}"), " Mezzotint");
    }
    let mut bad = Vec::new();
    let mut starts = true;
    for word in rest.split_whitespace() {
        // "I've" is "I"
        let core = word.trim_matches(|c: char| !c.is_alphanumeric());
        let core = core.split('\'').next().unwrap_or(core);
        if core.is_empty() {
            continue;
        }
        let first = core.chars().next().unwrap();
        if starts && first.is_lowercase() {
            bad.push(format!("starts lower case: {core}"));
        } else if !starts && first.is_uppercase() && !PROPER.contains(&core) {
            bad.push(core.to_string());
        }
        starts = word.ends_with(['.', ':', '?']);
    }
    bad
}

#[test]
fn sentence_case_rule() {
    assert_eq!(sentence_case_breaks("Move to new gallery…"), Vec::<String>::new());
    assert_eq!(sentence_case_breaks("Collapse Smart folders"), Vec::<String>::new());
    assert_eq!(sentence_case_breaks("Help: The Trash"), Vec::<String>::new());
    assert_eq!(sentence_case_breaks("Move To Trash"), ["To"]);
    assert_eq!(sentence_case_breaks("play all"), ["starts lower case: play"]);
    assert!(has_word("Please wait", "please") && !has_word("pleased", "please"));
    assert!(has_word("an ID here", "ID") && !has_word("an id", "ID"));
    assert_eq!(sentence_case_breaks("Clear what I've seen"), Vec::<String>::new());
}

#[gpui_kit::test]
fn copy_sentence_case(cx: &mut TestAppContext) {
    let found = texts(cx)
        .into_iter()
        .filter(|t| t.label)
        .filter_map(|t| {
            let bad = sentence_case_breaks(&t.words);
            (!bad.is_empty()).then(|| format!("{}: \"{}\": {}", t.place, t.words, bad.join(", ")))
        })
        .collect();
    report("not sentence case", found);
}

#[gpui_kit::test]
fn copy_ellipsis_for_dialogs(cx: &mut TestAppContext) {
    let mut found = Vec::new();
    for a in ACTIONS.iter().filter(|a| a.opens_dialog != a.label.ends_with('…')) {
        found.push(format!(
            "action:{}: \"{}\" (opens_dialog {})",
            a.id, a.label, a.opens_dialog
        ));
    }
    for t in texts(cx) {
        if t.words.contains("...") {
            found.push(format!("{}: \"...\", not \"…\"", t.place));
        }
        if let Some(def) = t.action.and_then(|id| ACTIONS.iter().find(|a| a.id == id))
            && t.button
            && def.opens_dialog != t.words.ends_with('…')
        {
            found.push(format!(
                "{}: \"{}\" runs {} (opens_dialog {})",
                t.place, t.words, def.id, def.opens_dialog
            ));
        }
    }
    report("ellipsis", found);
}

#[gpui_kit::test]
fn copy_verb_first(cx: &mut TestAppContext) {
    let found = texts(cx)
        .into_iter()
        .filter(|t| t.button)
        .filter(|t| {
            let first = t.words.split_whitespace().next().unwrap_or("").trim_end_matches('…');
            !VERBS.contains(&first) && !NOUN_OK.iter().any(|(n, _)| *n == t.words)
        })
        .map(|t| format!("{}: \"{}\"", t.place, t.words))
        .collect();
    report("not verb-first", found);
}

/// `word` as a whole word, any case (`ID` only in capitals).
fn word_pattern(word: &str) -> regex::Regex {
    let case = if word == "ID" { "" } else { "(?i)" };
    let pattern = if word == "!" {
        "!".to_string()
    } else {
        format!(r"{case}(^|[^\w-]){}($|[^\w-])", regex::escape(word))
    };
    regex::Regex::new(&pattern).unwrap()
}

pub(super) fn has_word(text: &str, word: &str) -> bool {
    word_pattern(word).is_match(text)
}

fn words_found(list: &[(&str, &str)], cx: &mut TestAppContext) -> Vec<String> {
    let patterns: Vec<_> = list.iter().map(|&(w, i)| (w, i, word_pattern(w))).collect();
    // code spans, link targets and {key:…} placeholders aren't copy
    let code = regex::Regex::new(r"`[^`]*`|\]\([^)]*\)|\{key:[^}]*\}").unwrap();
    let names: Vec<_> = NAMES
        .iter()
        .map(|n| regex::Regex::new(&format!("(?i){}", regex::escape(n))).unwrap())
        .collect();
    let mut found = Vec::new();
    for t in texts(cx) {
        let mut prose = code.replace_all(&t.words, " ").into_owned();
        for name in &names {
            prose = name.replace_all(&prose, " ").into_owned();
        }
        for (word, instead, pattern) in &patterns {
            if pattern.is_match(&prose) && !allowed(&t.place, word) {
                found.push(format!("{}: \"{word}\" (write {instead})", t.place));
            }
        }
    }
    found
}

#[gpui_kit::test]
fn copy_no_banned_words(cx: &mut TestAppContext) {
    report("banned words", words_found(BANNED, cx));
}

#[gpui_kit::test]
fn copy_one_word_per_thing(cx: &mut TestAppContext) {
    report("one word per thing", words_found(SYNONYMS, cx));
}
