//! Smart folders on screen (ADR 0017): the sidebar's Smart folders section (drawn only with a library open), and
//! the rule dialog. A folder is a search's text plus Match all or any; the dialog's rule rows are clauses of that
//! text (field, operator, value), and **Edit as text** shows the text itself. Every change is one
//! `Edit::SmartFolders` with the whole new list, so it undoes; the list and rule maths here are pure. A folder made
//! by a search's Save (`MezzotintApp::save_search`) keeps that search's place: all pictures and Starred open their
//! grid with the text in the box (`MezzotintApp::open_smart`), so the dialog offers Match any only for galleries.

use crate::actions::{self, DeleteSmartFolder, NewSmartFolder, OpenSmartFolder, RenameSmartFolder};
use crate::app::{MezzotintApp, Screen};
use crate::chrome;
use crate::look;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, Icon, IndexPath, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div, rems,
};
use mezzotint_core::collections::MAX_NAME;
use mezzotint_core::query::{Clause, Cmp, Term, colour_word, parse};
use mezzotint_core::smart::{MAX_SMART, Match, Place, SmartFolder, new_id};
use std::collections::HashSet;

/// What one rule row asks about: each is one clause of the folder's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleField {
    Tag,
    Site,
    Size,
    Rating,
    Label,
    Added,
    HasNote,
    Unseen,
}

impl RuleField {
    pub const ALL: [RuleField; 8] = [
        RuleField::Tag,
        RuleField::Site,
        RuleField::Size,
        RuleField::Rating,
        RuleField::Label,
        RuleField::Added,
        RuleField::HasNote,
        RuleField::Unseen,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            RuleField::Tag => "Tag",
            RuleField::Site => "Site",
            RuleField::Size => "Size",
            RuleField::Rating => "Rating",
            RuleField::Label => "Colour label",
            RuleField::Added => "Date added",
            RuleField::HasNote => "Has a note",
            RuleField::Unseen => "Unseen",
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.label() == label)
    }

    /// The operators offered, in the select's order.
    #[must_use]
    pub fn ops(self) -> &'static [&'static str] {
        match self {
            RuleField::Tag | RuleField::Site | RuleField::Label => &["is", "is not"],
            RuleField::Size => &["at least", "at most"],
            RuleField::Rating => &["at least", "at most", "exactly"],
            RuleField::Added => &["on or after", "on or before", "in the last (days)"],
            RuleField::HasNote | RuleField::Unseen => &["yes", "no"],
        }
    }

    #[must_use]
    pub fn needs_value(self) -> bool {
        !matches!(self, RuleField::HasNote | RuleField::Unseen)
    }

    fn placeholder(self) -> &'static str {
        match self {
            RuleField::Tag => "beach",
            RuleField::Site => "example.com",
            RuleField::Size => "2mb",
            RuleField::Rating => "0 to 5",
            RuleField::Label => "red, orange, yellow, green, blue, purple, grey",
            RuleField::Added => "2026-11-01, or a number of days",
            RuleField::HasNote | RuleField::Unseen => "",
        }
    }
}

/// One rule: a field, the index of its operator in `ops()`, and the value as typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub field: RuleField,
    pub op: usize,
    pub value: String,
}

impl Rule {
    #[must_use]
    pub fn empty(field: RuleField) -> Self {
        Rule {
            field,
            op: 0,
            value: String::new(),
        }
    }
}

fn quoted(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A rule as a clause of the search text (read back by `parse`; a value it can't take is its error).
#[must_use]
pub fn clause_text(r: &Rule) -> String {
    let v = r.value.trim();
    let not = if r.op == 1 { "-" } else { "" };
    match r.field {
        RuleField::Tag => format!("{not}tag:{}", quoted(v)),
        // a site or a colour is one bare word (a space in one is the parser's error to say)
        RuleField::Site => format!("{not}site:{v}"),
        RuleField::Label => format!("{not}label:{}", v.to_lowercase()),
        RuleField::HasNote => format!("{not}has:note"),
        RuleField::Unseen => format!("{not}unseen"),
        RuleField::Size => format!("size{}{v}", if r.op == 0 { ">=" } else { "<=" }),
        RuleField::Rating => match r.op {
            0 => format!("rating>={v}"),
            1 => format!("rating<={v}"),
            _ => format!("rating:{v}"),
        },
        RuleField::Added => match r.op {
            0 => format!("added>={v}"),
            1 => format!("added<={v}"),
            _ => format!("added:{}d", v.trim_end_matches(['d', 'D'])),
        },
    }
}

/// The rules as the folder's canonical text, or what `parse` says is wrong with them.
/// A value typed for a bare-word field can't add clauses of its own: no spaces, quotes or a leading `-`.
pub fn rules_query(rules: &[Rule]) -> Result<String, String> {
    let bare = |r: &Rule| r.field.needs_value() && r.field != RuleField::Tag;
    let loose = |v: &str| v.contains(char::is_whitespace) || v.contains('"') || v.starts_with('-');
    if rules.iter().any(|r| bare(r) && loose(r.value.trim())) {
        return Err("That value can't have spaces".into());
    }
    let text = rules.iter().map(clause_text).collect::<Vec<_>>().join(" ");
    let q = parse(&text).map_err(|e| sentence(&e.to_string()))?;
    // one clause per row, else a value spilled into another clause
    if q.clauses.len() != rules.len() {
        return Err("That value can't have spaces".into());
    }
    Ok(q.to_string())
}

/// The value after a comparison in a clause's own text: `2mb` of `size>=2mb`.
fn after_op(c: &Clause) -> String {
    let text = c.to_string();
    let at = text.find(['<', '>', '=', ':']).unwrap_or(0);
    text[at..].trim_start_matches(['<', '>', '=', ':']).to_string()
}

/// A clause as a rule row, if a row can show it (`w>1000`, a plain word or `-rating>=3` can't).
#[must_use]
pub fn rule_of(c: &Clause) -> Option<Rule> {
    let op = usize::from(c.not);
    let rule = |field, op, value: String| Some(Rule { field, op, value });
    match (&c.term, c.not) {
        (Term::Tag(t), _) => rule(RuleField::Tag, op, t.clone()),
        (Term::Site(s), _) => rule(RuleField::Site, op, s.clone()),
        (Term::Label(l), _) => rule(RuleField::Label, op, colour_word(*l).into()),
        (Term::HasNote, _) => rule(RuleField::HasNote, op, String::new()),
        (Term::Unseen, _) => rule(RuleField::Unseen, op, String::new()),
        (Term::Size(Cmp::Ge, _), false) => rule(RuleField::Size, 0, after_op(c)),
        (Term::Size(Cmp::Le, _), false) => rule(RuleField::Size, 1, after_op(c)),
        (Term::Rating(Cmp::Ge, n), false) => rule(RuleField::Rating, 0, n.to_string()),
        (Term::Rating(Cmp::Le, n), false) => rule(RuleField::Rating, 1, n.to_string()),
        (Term::Rating(Cmp::Eq, n), false) => rule(RuleField::Rating, 2, n.to_string()),
        (Term::Added(Cmp::Ge, _), false) => rule(RuleField::Added, 0, after_op(c)),
        (Term::Added(Cmp::Le, _), false) => rule(RuleField::Added, 1, after_op(c)),
        (Term::AddedWithin(n), false) => rule(RuleField::Added, 2, n.to_string()),
        _ => None,
    }
}

/// A folder's text as rule rows: none when it doesn't parse or a clause has no row.
#[must_use]
pub fn rules_of(text: &str) -> Option<Vec<Rule>> {
    parse(text).ok()?.clauses.iter().map(rule_of).collect()
}

/// "Tag: can't use that value" from the parser's lower-case words.
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// Why a folder's text holds nothing, when it no longer reads.
#[must_use]
pub fn why_empty(f: &SmartFolder) -> Option<String> {
    parse(&f.query).err().map(|e| sentence(&e.to_string()))
}

/// A name as typed, cleaned: trimmed, at most `MAX_NAME` characters; none when blank.
#[must_use]
pub fn clean_name(raw: &str) -> Option<String> {
    let name: String = raw.trim().chars().take(MAX_NAME).collect();
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// `list` with `f` in place of the folder with its id, or at the end (none past `MAX_SMART`); none when nothing
/// changes.
#[must_use]
pub fn with_folder(list: &[SmartFolder], f: SmartFolder) -> Option<Vec<SmartFolder>> {
    let mut out = list.to_vec();
    match out.iter().position(|x| x.id == f.id) {
        Some(i) if out[i] == f => return None,
        Some(i) => out[i] = f,
        None if out.len() >= MAX_SMART => return None,
        None => out.push(f),
    }
    Some(out)
}

/// The dialog's folder saved into `list` as it is now, not as it was when the dialog opened (so an undo or other
/// change that landed meanwhile stays): a rename takes the folder's rules as they are now, a new folder an id still
/// free. None when nothing changes (or the folder renamed is gone); why not when the list is full.
pub fn saved_into(
    list: &[SmartFolder],
    mut f: SmartFolder,
    new: bool,
    rename_only: bool,
) -> Result<Option<Vec<SmartFolder>>, String> {
    let now = list.iter().find(|x| x.id == f.id);
    if rename_only {
        let Some(now) = now else { return Ok(None) };
        (f.matches, f.query) = (now.matches, now.query.clone());
    }
    if new && now.is_some() {
        let taken: Vec<&str> = list.iter().map(|x| x.id.as_str()).collect();
        f.id = new_id(&taken);
    }
    if list.len() >= MAX_SMART && !list.iter().any(|x| x.id == f.id) {
        return Err(format!("You have the most smart folders there can be ({MAX_SMART})"));
    }
    Ok(with_folder(list, f))
}

/// `list` without folder `id`; none when it isn't there.
#[must_use]
pub fn without(list: &[SmartFolder], id: &str) -> Option<Vec<SmartFolder>> {
    let out: Vec<SmartFolder> = list.iter().filter(|f| f.id != id).cloned().collect();
    (out.len() != list.len()).then_some(out)
}

/// What `Screen::SmartFolder(id)` shows from `list`: that folder, or one holding nothing while the list is unknown
/// or the folder is gone (never every gallery).
#[must_use]
pub fn shown(screen: &Screen, list: Option<&[SmartFolder]>) -> Option<SmartFolder> {
    let Screen::SmartFolder(id) = screen else { return None };
    Some(
        list.and_then(|l| l.iter().find(|f| &f.id == id))
            .cloned()
            .unwrap_or_else(|| SmartFolder {
                id: id.clone(),
                name: "Smart folder".into(),
                matches: Match::Any,
                query: String::new(),
                place: Place::Galleries,
            }),
    )
}

/// The grid's fixed filter on a smart folder's screen: the folder, the galleries it holds now (none until read),
/// and why it holds nothing when its text no longer reads.
#[derive(Debug, Clone, PartialEq)]
pub struct SmartShown {
    pub folder: SmartFolder,
    pub galleries: Option<HashSet<String>>,
    pub why: Option<String>,
}

/// The dialog closed: with the folder saved and its toast words (merged into the list as it is then: `saved_into`),
/// or nothing.
pub struct SmartClosed(pub Option<(String, SmartFolder)>);

type Choice = SelectState<Vec<&'static str>>;

/// A rule row's controls. `key` stays with the row as rows above it go.
pub struct RuleRow {
    pub key: u64,
    pub field: RuleField,
    pub op: usize,
    pub field_select: Entity<Choice>,
    pub op_select: Entity<Choice>,
    pub value: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

/// New smart folder, Edit conditions and Rename: a name, then (not for Rename) Match all or any and the rule rows, or
/// the text itself.
pub struct SmartDialog {
    /// The list as it was when it opened (the folder's fields, a free id); Save merges into the list as it is then.
    list: Vec<SmartFolder>,
    /// The folder edited (none: a new one).
    pub id: Option<String>,
    /// Rename: the name only.
    pub rename_only: bool,
    /// Where the folder runs: only the galleries' join by Match any (a picture grid's box joins by AND).
    pub place: Place,
    pub name: Entity<InputState>,
    pub matches: Match,
    pub rows: Vec<RuleRow>,
    next_key: u64,
    /// **Edit as text** is on: `text` holds the query.
    pub as_text: bool,
    pub text: Entity<InputState>,
    /// What's wrong with the rules, after Save or a switch back to rows.
    pub problem: Option<String>,
    pub back: Option<FocusHandle>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SmartClosed> for SmartDialog {}

impl SmartDialog {
    pub fn new(
        list: Vec<SmartFolder>,
        id: Option<String>,
        rename_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let folder = id.as_ref().and_then(|id| list.iter().find(|f| &f.id == id)).cloned();
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Smart folder name")
                .default_value(folder.as_ref().map_or_default(|f| f.name.clone()))
        });
        let query = folder.as_ref().map_or_default(|f| f.query.clone());
        let text = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("rating>=4 label:red")
                .default_value(query.clone())
        });
        let enter = |v: &mut Self, _: &Entity<InputState>, e: &InputEvent, _: &mut Window, cx: &mut Context<Self>| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                v.save(cx);
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&name, window, enter),
            cx.subscribe_in(&text, window, enter),
        ];
        let mut dialog = SmartDialog {
            list,
            id,
            rename_only,
            place: folder.as_ref().map_or(Place::Galleries, |f| f.place),
            name,
            matches: folder.as_ref().map_or(Match::All, |f| f.matches),
            rows: Vec::new(),
            next_key: 0,
            as_text: false,
            text,
            problem: None,
            back: window.focused(cx),
            _subscriptions: subscriptions,
        };
        if let Some(rules) = rules_of(&query) {
            for r in &rules {
                dialog.add_rule(r, window, cx);
            }
            if dialog.rows.is_empty() && folder.is_none() {
                // a new folder starts with one row to fill
                dialog.add_rule(&Rule::empty(RuleField::Rating), window, cx);
            }
        } else {
            // rows can't show it: the text itself, with why if it doesn't read
            dialog.as_text = true;
            dialog.problem = parse(&query).err().map(|e| sentence(&e.to_string()));
        }
        dialog
    }

    /// Adds a rule row at the end.
    pub fn add_rule(&mut self, rule: &Rule, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.next_key;
        self.next_key += 1;
        let field_at = RuleField::ALL.iter().position(|f| *f == rule.field).unwrap_or(0);
        let field_select = cx.new(|cx| {
            SelectState::new(
                RuleField::ALL.map(RuleField::label).to_vec(),
                Some(IndexPath::new(field_at)),
                window,
                cx,
            )
        });
        let op_select =
            cx.new(|cx| SelectState::new(rule.field.ops().to_vec(), Some(IndexPath::new(rule.op)), window, cx));
        let value = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(rule.field.placeholder())
                .default_value(rule.value.clone())
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &field_select,
                window,
                move |v: &mut Self, _, e: &SelectEvent<Vec<&'static str>>, window, cx| {
                    if let SelectEvent::Confirm(Some(label)) = e
                        && let Some(field) = RuleField::from_label(label)
                    {
                        v.set_field(key, field, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &op_select,
                window,
                move |v: &mut Self, _, e: &SelectEvent<Vec<&'static str>>, _, cx| {
                    if let SelectEvent::Confirm(Some(label)) = e
                        && let Some(row) = v.rows.iter_mut().find(|r| r.key == key)
                    {
                        row.op = row.field.ops().iter().position(|o| o == label).unwrap_or(0);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(&value, window, |v: &mut Self, _, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    v.save(cx);
                }
            }),
        ];
        self.rows.push(RuleRow {
            key,
            field: rule.field,
            op: rule.op.min(rule.field.ops().len() - 1),
            field_select,
            op_select,
            value,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    /// Row `key` asks about `field` now: its operator starts at the first, its value stays.
    pub fn set_field(&mut self, key: u64, field: RuleField, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.rows.iter().position(|r| r.key == key) else {
            return;
        };
        if self.rows[at].field == field {
            return;
        }
        let value = self.rows[at].value.read(cx).value().to_string();
        // a new row in its place (its selects hold the new operators), moved back where it was
        self.add_rule(&Rule { field, op: 0, value }, window, cx);
        let row = self.rows.pop().expect("just added");
        self.rows[at] = row;
        cx.notify();
    }

    pub fn remove_rule(&mut self, key: u64, cx: &mut Context<Self>) {
        self.rows.retain(|r| r.key != key);
        cx.notify();
    }

    pub fn set_matches(&mut self, m: Match, cx: &mut Context<Self>) {
        self.matches = m;
        cx.notify();
    }

    /// The rows as rules.
    #[must_use]
    pub fn rules(&self, cx: &gpui_kit::App) -> Vec<Rule> {
        self.rows
            .iter()
            .map(|r| Rule {
                field: r.field,
                op: r.op,
                value: r.value.read(cx).value().to_string(),
            })
            .collect()
    }

    /// The folder's text as the dialog has it now, or what is wrong with it.
    pub fn query(&self, cx: &gpui_kit::App) -> Result<String, String> {
        if self.as_text {
            let text = self.text.read(cx).value().to_string();
            parse(&text)
                .map(|q| q.to_string())
                .map_err(|e| sentence(&e.to_string()))
        } else {
            rules_query(&self.rules(cx))
        }
    }

    /// **Edit as text** on (the rows' text in the field) or off (the text back as rows, when rows can show it).
    pub fn set_as_text(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.as_text {
            return;
        }
        if on {
            // rows that don't read yet go over as typed: the text shows what's wrong (a row still waiting for its
            // value isn't a clause yet, and would only show a dangling `rating>=`)
            let text = self.query(cx).unwrap_or_else(|_| {
                let rules = self.rules(cx);
                let typed = rules
                    .iter()
                    .filter(|r| !r.field.needs_value() || !r.value.trim().is_empty());
                typed.map(clause_text).collect::<Vec<_>>().join(" ")
            });
            self.text.update(cx, |s, cx| s.set_value(text, window, cx));
            self.as_text = true;
            self.problem = None;
        } else {
            let text = self.text.read(cx).value().to_string();
            let Some(rules) = rules_of(&text) else {
                self.problem = Some(match parse(&text) {
                    Err(e) => sentence(&e.to_string()),
                    Ok(_) => "Some of this can't be shown as conditions: keep editing it as text".into(),
                });
                cx.notify();
                return;
            };
            self.rows.clear();
            for r in &rules {
                self.add_rule(r, window, cx);
            }
            self.as_text = false;
            self.problem = None;
        }
        cx.notify();
    }

    /// Save: the list with the folder as named and ruled, or the problem shown (a blank name, rules that don't
    /// read).
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(name) = clean_name(self.name.read(cx).value().as_ref()) else {
            self.problem = Some("Give it a name".into());
            cx.notify();
            return;
        };
        let old = self
            .id
            .as_ref()
            .and_then(|id| self.list.iter().find(|f| &f.id == id))
            .cloned();
        let (matches, query) = match (&old, self.rename_only) {
            (Some(f), true) => (f.matches, f.query.clone()),
            _ => match self.query(cx) {
                Ok(q) => (self.matches, q),
                Err(e) => {
                    self.problem = Some(e);
                    cx.notify();
                    return;
                }
            },
        };
        let id = self.id.clone().unwrap_or_else(|| {
            let taken: Vec<&str> = self.list.iter().map(|f| f.id.as_str()).collect();
            new_id(&taken)
        });
        let words = match (&old, self.rename_only) {
            (None, _) => "Made a smart folder",
            (Some(_), true) => "Renamed the smart folder",
            (Some(_), false) => "Changed the smart folder's conditions",
        };
        // the place stays where Save made it (a new folder is the galleries')
        let folder = SmartFolder {
            id,
            name,
            matches,
            query,
            place: self.place,
        };
        cx.emit(SmartClosed(Some((words.to_string(), folder))));
    }

    fn key(_: &mut Self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key == "escape" {
            cx.stop_propagation();
            cx.emit(SmartClosed(None));
        }
    }

    /// **Match all** / **Match any** (the chosen one selected) and **Edit as text**.
    fn matching(&self, cx: &mut Context<Self>) -> AnyElement {
        let choice = |id: &'static str, label: &'static str, m: Match, cx: &mut Context<Self>| {
            let b = Button::new(id)
                .label(label)
                .small()
                .on_click(cx.listener(move |v, _, _, cx| v.set_matches(m, cx)));
            // the chosen one shows selected, not primary: primary is the dialog's Save
            b.outline().selected(self.matches == m)
        };
        let galleries = self.place == Place::Galleries;
        div()
            .id("smart-match")
            .flex()
            .gap_1()
            .when(galleries, |d| {
                d.child(choice("smart-match-all", "Match all", Match::All, cx))
                    .child(choice("smart-match-any", "Match any", Match::Any, cx))
            })
            .child(div().flex_1())
            .child(
                Button::new("smart-as-text")
                    .label(if self.as_text {
                        "Edit as conditions"
                    } else {
                        "Edit as text"
                    })
                    .small()
                    .ghost()
                    .on_click(cx.listener(|v, _, window, cx| v.set_as_text(!v.as_text, window, cx))),
            )
            .test_support()
            .into_any_element()
    }

    fn rule_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let key = r.key;
                div()
                    .id(SharedString::from(format!("smart-rule-{i}")))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(rems(9.))
                            .flex_shrink_0()
                            .child(Select::new(&r.field_select).accessibility_label("Field")),
                    )
                    .child(
                        div()
                            .w(rems(9.))
                            .flex_shrink_0()
                            .child(Select::new(&r.op_select).accessibility_label("Comparison")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(r.field.needs_value(), |d| d.child(Input::new(&r.value))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("smart-rule-remove-{i}")))
                            .icon(IconName::Close)
                            .accessibility_label("Remove this condition")
                            .tooltip("Remove this condition")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |v, _, _, cx| v.remove_rule(key, cx))),
                    )
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for SmartDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let heading = match (&self.id, self.rename_only) {
            (None, _) => "New smart folder",
            (Some(_), true) => "Rename smart folder",
            (Some(_), false) => "Edit conditions",
        };
        let matching = self.matching(cx);
        let rules = if self.as_text {
            div()
                .id("smart-text")
                .child(Input::new(&self.text))
                .test_support()
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(self.rule_rows(cx))
                .child(
                    div().flex().child(
                        Button::new("smart-rule-add")
                            .icon(IconName::Plus)
                            .label("Add a condition")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.add_rule(&Rule::empty(RuleField::Tag), window, cx);
                            })),
                    ),
                )
                .into_any_element()
        };
        let problem = self.problem.clone().map(|p| {
            div()
                .id("smart-problem")
                .text_color(theme.danger)
                .child(chrome::text(p))
                .test_support()
        });
        div()
            .id("smart-dialog-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(SmartClosed(None));
                }),
            )
            .flex()
            .items_start()
            .justify_center()
            .pt(rems(6.))
            .child(
                div()
                    .id("smart-dialog")
                    .test_support()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(Self::key))
                    .w(rems(38.))
                    .max_w_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(theme.radius_lg)
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .shadow_lg()
                    .child(chrome::section_title(heading))
                    .child(div().id("smart-name").child(Input::new(&self.name)).test_support())
                    .when(!self.rename_only, |d| d.child(matching).child(rules))
                    .children(problem)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("smart-cancel")
                                    .label("Cancel")
                                    .outline()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SmartClosed(None)))),
                            )
                            .child(
                                Button::new("smart-save")
                                    .label("Save")
                                    .primary()
                                    .on_click(cx.listener(|v, _, _, cx| v.save(cx))),
                            ),
                    ),
            )
    }
}

/// The sidebar's Smart folders section: a heading with `+` (New smart folder), then one row per folder; the row of
/// the folder on screen is marked. Only with a library open and the folders read; never under the cover (the root
/// draws only the cover then).
pub fn section(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    app.library.as_ref()?;
    let list = app.smart_folders.as_deref()?;
    let theme = cx.theme();
    let (hover, ring, active) = (theme.sidebar_accent, theme.ring, theme.list_active);
    let height = look::current(cx).metrics().nav_row;
    let folded = app.prefs.sidebar.is_collapsed("smart");
    let mut rows = Vec::new();
    for (i, f) in list.iter().enumerate() {
        let id = SharedString::from(format!("smart-{i}"));
        let current = match f.place {
            Place::Galleries => *app.here() == Screen::SmartFolder(f.id.clone()),
            Place::Pictures => app.screen == Screen::Search(f.query.clone()),
            // Starred with its text in the box is Starred still
            Place::Starred => false,
        };
        let focus = chrome::keyed_focus(id.clone(), window, cx);
        let (open, menu_id, root) = (f.id.clone(), f.id.clone(), app.root_focus());
        let (rename, delete) = (f.id.clone(), f.id.clone());
        rows.push(
            div()
                .id(id)
                .test_support()
                .track_focus(&focus)
                .tab_index(0)
                // the row's own keys (the menu's actions, bound in this context) act on this row
                .key_context(actions::SMART_FOLDER)
                .on_action(cx.listener(move |app, a: &RenameSmartFolder, window, cx| {
                    let id = if a.id.is_empty() { &rename } else { &a.id };
                    app.open_smart_dialog(Some(id.clone()), true, window, cx);
                }))
                .on_action(cx.listener(move |app, a: &DeleteSmartFolder, _, cx| {
                    let id = if a.id.is_empty() { &delete } else { &a.id };
                    app.delete_smart_folder(id, cx);
                }))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus_visible(move |st| st.border_color(ring))
                .role(Role::Button)
                .aria_label(f.name.clone())
                .aria_selected(current)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .h(height)
                .rounded(chrome::NAV_RADIUS)
                .when(current, |d| d.bg(active).font_weight(FontWeight::MEDIUM))
                .when(!current, |d| d.hover(move |st| st.bg(hover)))
                .on_click(move |_, window, cx| {
                    window.dispatch_action(Box::new(OpenSmartFolder { id: open.clone() }), cx);
                })
                .child(Icon::new(IconName::Funnel).small())
                .child(div().flex_1().min_w_0().truncate().child(f.name.clone()))
                .context_menu(move |menu, _, _| actions::smart_menu(menu, &menu_id, &root))
                .into_any_element(),
        );
    }
    if list.is_empty() {
        rows.push(chrome::sidebar_hint(
            "smart-empty",
            "Galleries that match a search, kept up to date",
            || Box::new(NewSmartFolder),
            cx,
        ));
    }
    let new = crate::showme::anchor(
        "smart-new",
        chrome::action_button("smart-new", "smart.new")
            .ghost()
            .xsmall()
            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewSmartFolder), cx)),
    );
    Some(
        div()
            .id("smart-folders")
            .test_support()
            .flex()
            .flex_col()
            .gap_1()
            .pt_3()
            .child(crate::customise::heading(
                "smart",
                "Smart folders",
                folded,
                Some(new.into_any_element()),
                cx.listener(|app, _, _, cx| app.toggle_section("smart", cx)),
                cx,
            ))
            .children((!folded).then_some(rows).into_iter().flatten())
            .into_any_element(),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Rule, RuleField, rule_of, rules_of, rules_query, with_folder, without};
    use mezzotint_core::query::parse;
    use mezzotint_core::smart::{Match, SmartFolder};

    fn r(field: RuleField, op: usize, value: &str) -> Rule {
        Rule {
            field,
            op,
            value: value.into(),
        }
    }

    #[test]
    fn rules_round_trip() {
        let rules = vec![
            r(RuleField::Tag, 0, "red car"),
            r(RuleField::Site, 1, "example.com"),
            r(RuleField::Size, 0, "2mb"),
            r(RuleField::Rating, 0, "4"),
            r(RuleField::Rating, 2, "5"),
            r(RuleField::Label, 0, "Red"),
            r(RuleField::Added, 0, "2026-11-01"),
            r(RuleField::Added, 2, "7"),
            r(RuleField::HasNote, 0, ""),
            r(RuleField::Unseen, 1, ""),
        ];
        let text = rules_query(&rules).unwrap();
        assert_eq!(
            text,
            "tag:\"red car\" -site:example.com size>=2mb rating>=4 rating:5 label:red added>=2026-11-01 added:7d \
             has:note -unseen"
        );
        let back = rules_of(&text).unwrap();
        assert_eq!(rules_query(&back).unwrap(), text, "rows read back to the same text");
        assert_eq!(back[5].value, "red", "a colour as the text writes it");
        assert!(rules_query(&[r(RuleField::Rating, 0, "nine")]).is_err());
        assert!(
            rules_query(&[r(RuleField::Tag, 0, "")]).is_err(),
            "a rule needs its value"
        );
    }

    #[test]
    fn a_value_adds_no_clause() {
        for rule in [
            r(RuleField::Label, 0, "red rating>=5"),
            r(RuleField::Site, 0, "a b"),
            r(RuleField::Site, 0, "a\"b"),
            r(RuleField::Size, 0, "-2mb"),
            r(RuleField::Added, 2, "7 unseen"),
        ] {
            assert_eq!(rules_query(&[rule]), Err("That value can't have spaces".into()));
        }
        let text = rules_query(&[r(RuleField::Tag, 0, "a\" rating>=5 \"b")]).unwrap();
        assert_eq!(parse(&text).unwrap().clauses.len(), 1, "a tag's value is quoted whole");
        assert_eq!(
            rules_query(&[r(RuleField::Site, 0, " example.com ")]).unwrap(),
            "site:example.com"
        );
    }

    #[test]
    fn rows_only_for_what_they_show() {
        assert!(rules_of("w>1000").is_none());
        assert!(rules_of("beach").is_none(), "a plain word has no row");
        assert!(rules_of("-rating>=3").is_none());
        assert!(rules_of("sitee:x").is_none(), "doesn't parse");
        assert_eq!(rules_of("").unwrap(), Vec::new());
        let c = &parse("size<=500kb").unwrap().clauses[0];
        assert_eq!(rule_of(c).unwrap(), r(RuleField::Size, 1, "500kb"));
    }

    #[test]
    fn list_maths() {
        let f = |id: &str, name: &str| SmartFolder {
            id: id.into(),
            name: name.into(),
            matches: Match::All,
            query: String::new(),
            place: mezzotint_core::smart::Place::Galleries,
        };
        let list = vec![f("aaaaaaaa", "Best")];
        assert!(with_folder(&list, f("aaaaaaaa", "Best")).is_none(), "nothing changes");
        assert_eq!(with_folder(&list, f("aaaaaaaa", "Top")).unwrap()[0].name, "Top");
        assert_eq!(with_folder(&list, f("bbbbbbbb", "New")).unwrap().len(), 2);
        assert_eq!(without(&list, "aaaaaaaa"), Some(Vec::new()));
        assert!(without(&list, "zzzzzzzz").is_none());
    }
}
