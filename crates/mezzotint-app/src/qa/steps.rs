//! The walkthrough scripts' step language (`tools/qa/walks/<task>.walk`, M32 Task 13): one step per line, `#` starts
//! a comment line. `tools/qa/walk.py` runs them on the real window; Task 14's budgets read the same lines in the
//! harness, so this parser is the language's definition and `walk_dsl_parses` holds every script to it.
//!
//! - `open <fixture>`: start the window on a fixture (`plain`, `copies`: `plain` with a gallery of two near copies
//!   from `tools/qa/fixtures/copies`, `visited`: `plain` with a place left in alpha (Home's Continue), `fresh` with
//!   the welcome still up, `keyed`, `keyless`: the keyed library with
//!   its key nowhere, `none`);
//!   first in every script.
//! - `click <id>`, `right-click <id>`: a control by its registry id (`qa::socket`'s `where`), an observed element's id
//!   (`gallery-card-0`), `menu:<row label>` or `label:<accessible name>` (these two may hold spaces).
//! - `key <keys>`: xdotool key names, space-separated (`ctrl+k Return`); each is one key press.
//! - `type <text>`: typed into the focused field: one entry, no clicks.
//! - `clip <text>`: the clipboard set to the text (`$SITE` the fake site), as if copied in another program: no click,
//!   no key (the harness writes the clipboard; `walk.py` uses `xclip`).
//! - `wait <id>`: until the control is drawn (up to 10 s); `expect <id>` / `expect-not <id>`: it is / isn't, now.
//! - `pick <folder>`: the desktop's folder picker, answered with `empty` (a new empty folder), `library` (another
//!   library) `zed-theme` (a file: a Zed theme family written for the tests) or `rebuild-file` (a
//!   rebuild file of one gallery on the fake site, sealed with `correct horse battery`) or `cookies` (a cookies.txt
//!   file of one throwaway cookie) or `eagle` (an Eagle library, core's `tests/common/ways_in.rs` shape): the harness
//!   answers it (`simulate_path_prompt_response`); `walk.py` can't drive the desktop's picker
//!   under Xvfb, so a real walk ends there. One click: the picker's own button.
//! - `launch <name>`: a later launch with a picture file on its command line, as the file manager's "Open with"
//!   (a double-click) starts it: `loose` (the first of three pictures in `tools/qa/fixtures/loose`, copied outside the
//!   library). The harness hands its `file://` line to the window as the socket does; `walk.py` runs `mezzotint <path>`
//!   a second time, which hands off and exits. One click: the file manager's double-click.
//! - `shot <name>`, `note <text>`: a screenshot; what a newcomer is trying to do (the report's narration).
//! - `stall <text>`: where a first-time user would stall here, written down by the script's author.
//!
//! Counting (decision 6): a `click` is one click, each key of a `key` one key; a `type` is one key (an entry).

/// Fixtures `open` knows.
pub const FIXTURES: &[&str] = &["plain", "copies", "visited", "fresh", "keyed", "keyless", "none"];

/// What `launch` opens.
pub const LAUNCHES: &[&str] = &["loose"];

/// Folders `pick` answers the desktop's picker with.
pub const PICKS: &[&str] = &["empty", "library", "zed-theme", "rebuild-file", "cookies", "eagle"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Open(String),
    Click(String),
    RightClick(String),
    Key(Vec<String>),
    Type(String),
    Clip(String),
    Pick(String),
    Launch(String),
    Wait(String),
    Expect(String),
    ExpectNot(String),
    Shot(String),
    Note(String),
    Stall(String),
}

impl Step {
    /// The clicks and keys it costs (decision 6).
    #[must_use]
    pub fn cost(&self) -> (usize, usize) {
        match self {
            Step::Click(_) | Step::RightClick(_) | Step::Pick(_) | Step::Launch(_) => (1, 0),
            Step::Key(keys) => (0, keys.len()),
            Step::Type(_) => (0, 1),
            _ => (0, 0),
        }
    }
}

/// A script's steps, or the first bad line (1-based) and why.
pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(' ').map_or((line, ""), |(w, r)| (w, r.trim()));
        let bad = |why: &str| Err(format!("line {}: {why}: {line}", n + 1));
        if rest.is_empty() {
            return bad("needs an argument");
        }
        // an accessible name or a menu row's label may have spaces; a registry id never does
        let one = |s: &str| s.starts_with("label:") || s.starts_with("menu:") || s.split_whitespace().count() == 1;
        let step = match word {
            "open" if FIXTURES.contains(&rest) => Step::Open(rest.into()),
            "open" => return bad("unknown fixture"),
            "pick" if PICKS.contains(&rest) => Step::Pick(rest.into()),
            "pick" => return bad("unknown folder"),
            "launch" if LAUNCHES.contains(&rest) => Step::Launch(rest.into()),
            "launch" => return bad("unknown launch"),
            "click" | "right-click" | "wait" | "expect" | "expect-not" | "shot" if !one(rest) => {
                return bad("takes one id");
            }
            "click" => Step::Click(rest.into()),
            "right-click" => Step::RightClick(rest.into()),
            "wait" => Step::Wait(rest.into()),
            "expect" => Step::Expect(rest.into()),
            "expect-not" => Step::ExpectNot(rest.into()),
            "shot" => Step::Shot(rest.into()),
            "key" => Step::Key(rest.split_whitespace().map(String::from).collect()),
            "type" => Step::Type(rest.into()),
            "clip" => Step::Clip(rest.into()),
            "note" => Step::Note(rest.into()),
            "stall" => Step::Stall(rest.into()),
            _ => return bad("unknown step"),
        };
        if steps.is_empty() != matches!(step, Step::Open(_)) {
            return bad("`open` comes first, once");
        }
        steps.push(step);
    }
    if steps.is_empty() {
        return Err("no steps".into());
    }
    Ok(steps)
}

/// A script's clicks and keys in all.
#[must_use]
pub fn cost(steps: &[Step]) -> (usize, usize) {
    steps
        .iter()
        .map(Step::cost)
        .fold((0, 0), |(c, k), (a, b)| (c + a, k + b))
}
