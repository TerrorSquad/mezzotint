//! The Rules screen (Galleries › More › **Rules**, or the palette; ADR 0025): the automation rules, each with its
//! on/off switch, **Run now**, **Edit** and **Delete**, and the rule editor: a name, **When** (which arrivals),
//! **Match** (a search's text, all or any of its clauses, with **Preview**) and **Then** (what to do). No action
//! deletes, sets aside or trashes. Every change is one `Edit::Rules` with the whole new list (`RulesChanged`), so
//! it undoes; on/off, Run now and Delete are registry actions the app runs.

use crate::actions::{self, DeleteRule, RunRuleNow, ToggleRule};
use crate::chrome;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    WeakEntity, Window, div, rems,
};
use mezzotint_core::collections::Collection;
use mezzotint_core::labels::Colour;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::query::{MAX_QUERY, colour_word, parse};
use mezzotint_core::rules::{Action, MAX_RULES, Rule, When};
use mezzotint_core::smart::new_id;
use mezzotint_core::text::plural;
use std::sync::Arc;

/// The list changed (a rule saved): its words for the toast and the undo entry, and the whole new list.
pub struct RulesChanged(pub String, pub Vec<Rule>);

/// **When**'s choices, in the order shown.
pub const WHENS: [(When, &str); 4] = [
    (When::Added, "A gallery arrives"),
    (When::DownloadDone, "A download finishes"),
    (When::SubscriptionFound, "A watched folder finds galleries"),
    (When::Plugin, "A plugin makes a gallery"),
];

const COLOURS: [Colour; 7] = [
    Colour::Red,
    Colour::Orange,
    Colour::Yellow,
    Colour::Green,
    Colour::Blue,
    Colour::Purple,
    Colour::Grey,
];

/// A rule's one-line summary under its name: when, what it matches, what it does.
#[must_use]
pub fn summary(r: &Rule) -> String {
    let when: Vec<&str> = WHENS
        .iter()
        .filter(|(w, _)| r.when.contains(w))
        .map(|(_, l)| *l)
        .collect();
    let when = if when.is_empty() {
        "Never".to_string()
    } else {
        when.join(" or ")
    };
    let matches = if r.matches.trim().is_empty() {
        "every gallery".to_string()
    } else {
        format!("{} ({})", r.matches.trim(), if r.match_all { "all" } else { "any" })
    };
    let then: Vec<String> = r.actions.iter().map(action_words).collect();
    let then = if then.is_empty() {
        "nothing".to_string()
    } else {
        then.join(", ")
    };
    format!("{when} · {matches} · {then}")
}

fn action_words(a: &Action) -> String {
    match a {
        Action::Tag(t) => format!("tag {}", t.join(", ")),
        Action::Collection(_) => "add to a collection".into(),
        Action::Rate(n) => format!("rate {}", plural(usize::from(*n), "star", "stars")),
        Action::Label(c) => format!("label {}", colour_word(*c)),
        Action::Hide => "hide".into(),
        Action::Safe => "mark as safe".into(),
        Action::Plugin { action, .. } => format!("plugin: {action}"),
    }
}

/// `list` with `rule` in its place (a new one at the end); `None` when a new one would go past `MAX_RULES`.
#[must_use]
pub fn with_rule(list: &[Rule], rule: Rule) -> Option<Vec<Rule>> {
    let mut list = list.to_vec();
    if let Some(at) = list.iter().position(|r| r.id == rule.id) {
        list[at] = rule;
    } else if list.len() >= MAX_RULES {
        return None;
    } else {
        list.push(rule);
    }
    Some(list)
}

/// The tags typed, split at commas, blanks dropped.
#[must_use]
pub fn tags_of(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// The rule editor's fields.
pub struct Editor {
    /// The rule edited (none: a new one).
    pub id: Option<String>,
    created: u64,
    pub name: Entity<InputState>,
    pub query: Entity<InputState>,
    pub tags: Entity<InputState>,
    pub when: Vec<When>,
    pub match_all: bool,
    pub rating: Option<u8>,
    pub colour: Option<Colour>,
    pub collection: Option<String>,
    pub hide: bool,
    pub safe: bool,
    /// (plugin, action)
    pub plugin: Option<(String, String)>,
    /// What **Preview** found: how many galleries match now, or why it can't say.
    pub preview: Option<Result<usize, String>>,
    pub problem: Option<String>,
}

pub struct RulesView {
    lib: Arc<OpenLibrary>,
    /// The rules as the app holds them (set each frame); `None` until read.
    pub list: Option<Vec<Rule>>,
    /// Events dropped for room since the library opened.
    pub missed: u64,
    pub editor: Option<Editor>,
    pub collections: Vec<Collection>,
    /// (plugin, action, "Plugin: label") the on plugins offer, for **Then**'s plugin choice.
    pub plugin_actions: Vec<(String, String, String)>,
    previews: u64,
}

impl EventEmitter<RulesChanged> for RulesView {}

impl RulesView {
    pub fn new(lib: Arc<OpenLibrary>) -> Self {
        RulesView {
            lib,
            list: None,
            missed: 0,
            editor: None,
            collections: Vec::new(),
            plugin_actions: Vec::new(),
            previews: 0,
        }
    }

    /// Opens the editor on rule `id` (none: a new rule, on, for arriving galleries).
    pub fn edit(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let rule = id
            .and_then(|id| self.list.iter().flatten().find(|r| r.id == id))
            .cloned();
        let input = |text: String, hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(text))
        };
        let r = rule.clone().unwrap_or(Rule {
            id: String::new(),
            name: String::new(),
            on: true,
            when: vec![When::Added],
            matches: String::new(),
            match_all: true,
            actions: Vec::new(),
            created: 0,
        });
        let mut e = Editor {
            id: rule.map(|r| r.id),
            created: r.created,
            name: input(r.name.clone(), "Rule name", window, cx),
            query: input(r.matches.clone(), "site:example.org rating>=4", window, cx),
            tags: input(String::new(), "Tags to add, with commas", window, cx),
            when: r.when.clone(),
            match_all: r.match_all,
            rating: None,
            colour: None,
            collection: None,
            hide: false,
            safe: false,
            plugin: None,
            preview: None,
            problem: None,
        };
        let mut tags = Vec::new();
        for a in &r.actions {
            match a {
                Action::Tag(t) => tags.extend(t.iter().cloned()),
                Action::Collection(c) => e.collection = Some(c.clone()),
                Action::Rate(n) => e.rating = Some(*n),
                Action::Label(c) => e.colour = Some(*c),
                Action::Hide => e.hide = true,
                Action::Safe => e.safe = true,
                Action::Plugin { plugin, action } => e.plugin = Some((plugin.clone(), action.clone())),
            }
        }
        let tags = tags.join(", ");
        e.tags.update(cx, |s, cx| s.set_value(tags, window, cx));
        self.editor = Some(e);
        self.read_collections(cx);
        cx.notify();
    }

    fn read_collections(&mut self, cx: &mut Context<Self>) {
        let lib = Arc::clone(&self.lib);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { lib.collections() }).await;
            let _ = this.update(cx, |v, cx| {
                v.collections = got.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    /// The rule as the editor has it, or what's wrong with it.
    pub fn rule(&self, cx: &App) -> Result<Rule, String> {
        let e = self.editor.as_ref().ok_or_else(String::new)?;
        let name = e.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return Err("Give it a name".into());
        }
        let matches = e.query.read(cx).value().trim().to_string();
        if matches.chars().count() > MAX_QUERY {
            return Err("The search is too long".into());
        }
        if let Err(err) = parse(&matches) {
            return Err(format!("The search doesn't read: {err}"));
        }
        let mut actions = Vec::new();
        let tags = tags_of(e.tags.read(cx).value().as_ref());
        if !tags.is_empty() {
            actions.push(Action::Tag(tags));
        }
        actions.extend(e.collection.clone().map(Action::Collection));
        actions.extend(e.rating.map(Action::Rate));
        actions.extend(e.colour.map(Action::Label));
        if e.safe {
            actions.push(Action::Safe);
        }
        if e.hide {
            actions.push(Action::Hide);
        }
        actions.extend(
            e.plugin
                .clone()
                .map(|(plugin, action)| Action::Plugin { plugin, action }),
        );
        if actions.is_empty() {
            return Err("Choose something for it to do".into());
        }
        let list = self.list.as_deref().unwrap_or_default();
        let id = e.id.clone().unwrap_or_else(|| {
            let taken: Vec<&str> = list.iter().map(|r| r.id.as_str()).collect();
            new_id(&taken)
        });
        let on = list.iter().find(|r| r.id == id).is_none_or(|r| r.on);
        let created = if e.created > 0 {
            e.created
        } else {
            crate::undo::now_ms()
        };
        Ok(Rule {
            id,
            name,
            on,
            when: WHENS.iter().map(|(w, _)| *w).filter(|w| e.when.contains(w)).collect(),
            matches,
            match_all: e.match_all,
            actions,
            created,
        })
    }

    /// Whether the rule editor shows (its toolbar's Back closes it).
    #[must_use]
    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    /// Back to the list, nothing saved: Cancel's and the toolbar's Back.
    pub fn close_editor(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        cx.notify();
    }

    /// **Save**: the list with the rule in it (`RulesChanged`), or the problem shown.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let got = self.rule(cx).and_then(|rule| {
            let new = self.editor.as_ref().is_some_and(|e| e.id.is_none());
            with_rule(self.list.as_deref().unwrap_or_default(), rule)
                .map(|list| (new, list))
                .ok_or_else(|| format!("At most {MAX_RULES} rules"))
        });
        match got {
            Ok((new, list)) => {
                let words = if new { "Made a rule" } else { "Changed the rule" };
                self.editor = None;
                cx.emit(RulesChanged(words.into(), list));
            }
            Err(p) => {
                if let Some(e) = &mut self.editor {
                    e.problem = Some(p);
                }
            }
        }
        cx.notify();
    }

    /// **Preview**: how many galleries the rule's **Match** finds now (in the usual view, never a hidden one).
    pub fn preview(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.editor else { return };
        let matches = e.query.read(cx).value().trim().to_string();
        let rule = Rule {
            id: "preview0".into(),
            name: String::new(),
            on: true,
            when: Vec::new(),
            matches,
            match_all: e.match_all,
            actions: Vec::new(),
            created: 0,
        };
        if let Err(err) = parse(&rule.matches) {
            if let Some(e) = &mut self.editor {
                e.preview = Some(Err(format!("The search doesn't read: {err}")));
            }
            cx.notify();
            return;
        }
        self.previews += 1;
        let at = self.previews;
        let lib = Arc::clone(&self.lib);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    lib.rule_matches(&rule, None, &jiff::ZonedDateTime::now())
                        .map(|m| m.len())
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if at == v.previews
                    && let Some(e) = &mut v.editor
                {
                    e.preview = Some(got);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn rows(list: &[Rule], cx: &mut Context<Self>) -> Vec<AnyElement> {
        list.iter()
            .enumerate()
            .map(|(n, r)| {
                let (toggle, run, delete, edit) = (r.id.clone(), r.id.clone(), r.id.clone(), r.id.clone());
                chrome::list_row(("rule", n), cx)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(r.name.clone()))
                            .child(chrome::meta(summary(r), cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                Switch::new(("rule-on", n))
                                    .checked(r.on)
                                    .small()
                                    .accessibility_label(format!("{} on", r.name))
                                    .on_click(move |_, window, cx| {
                                        let id = toggle.clone();
                                        window.dispatch_action(Box::new(ToggleRule { id }), cx);
                                    }),
                            )
                            .child(
                                chrome::row_action(("rule-run", n), "Run now").on_click(move |_, window, cx| {
                                    let id = run.clone();
                                    window.dispatch_action(Box::new(RunRuleNow { id }), cx);
                                }),
                            )
                            .child(
                                chrome::row_action(("rule-edit", n), "Edit…")
                                    .on_click(cx.listener(move |v, _, window, cx| v.edit(Some(&edit), window, cx))),
                            )
                            .child(chrome::action_button(("rule-delete", n), "rules.delete").on_click(
                                move |_, window, cx| {
                                    let id = delete.clone();
                                    window.dispatch_action(Box::new(DeleteRule { id }), cx);
                                },
                            )),
                    )
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    fn list_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = match &self.list {
            None => return crate::screens::message("Reading…"),
            Some(l) => l.clone(),
        };
        let missed = (self.missed > 0).then(|| {
            chrome::meta(
                format!(
                    "{} arrived faster than rules could keep up and went unseen",
                    plural(
                        usize::try_from(self.missed).unwrap_or(usize::MAX),
                        "gallery",
                        "galleries"
                    )
                ),
                cx,
            )
        });
        let body = if list.is_empty() {
            chrome::empty_state(
                IconName::Repeat,
                "No rules yet",
                "A rule tags, rates, labels, files or hides galleries as they arrive: when a download or import \
                 brings one in that matches its search.",
                [crate::chrome::button("rules-empty-new", crate::qa::Kind::Button)
                    .label("New rule…")
                    .outline()
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(actions::NewRule), cx))],
            )
        } else {
            let rows = Self::rows(&list, cx);
            chrome::boxed_list(None, rows, cx).into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(missed)
            .child(body)
            .into_any_element()
    }

    fn choice(id: impl Into<gpui_kit::ElementId>, label: impl Into<SharedString>, on: bool) -> Button {
        // the chosen one shows selected, not primary: primary is the editor's Save
        Button::new(id).label(label).small().outline().selected(on)
    }

    fn field(label: &'static str, control: impl IntoElement) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(chrome::section_title(label))
            .child(control)
            .into_any_element()
    }

    fn line(label: &'static str, controls: Vec<AnyElement>, cx: &App) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(div().w(rems(7.)).flex_shrink_0().child(chrome::meta(label, cx)))
            .children(controls)
            .into_any_element()
    }

    #[allow(clippy::too_many_lines)] // the editor's fields, top to bottom
    fn editor_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(e) = &self.editor else {
            return div().into_any_element();
        };
        let theme = cx.theme().clone();
        let whens: Vec<AnyElement> = WHENS
            .iter()
            .enumerate()
            .map(|(n, (w, label))| {
                let w = *w;
                Self::choice(("rule-when", n), *label, e.when.contains(&w))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(e) = &mut v.editor {
                            if let Some(at) = e.when.iter().position(|x| *x == w) {
                                e.when.remove(at);
                            } else {
                                e.when.push(w);
                            }
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let set = |f: fn(&mut Editor)| {
            cx.listener(
                move |v: &mut Self, _: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    if let Some(e) = &mut v.editor {
                        f(e);
                    }
                    cx.notify();
                },
            )
        };
        let preview = e.preview.as_ref().map(|p| match p {
            Ok(n) => format!("Matches {} now", plural(*n, "gallery", "galleries")),
            Err(err) => err.clone(),
        });
        let matching = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().id("rule-match").child(Input::new(&e.query)).test_support())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Self::choice("rule-match-all", "Match all", e.match_all).on_click(set(|e| e.match_all = true)),
                    )
                    .child(
                        Self::choice("rule-match-any", "Match any", !e.match_all)
                            .on_click(set(|e| e.match_all = false)),
                    )
                    .child(div().flex_1())
                    .children(preview.map(|p| chrome::meta(p, cx)))
                    .child(
                        Button::new("rule-preview")
                            .label("Preview")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|v, _, _, cx| v.preview(cx))),
                    ),
            );
        let mut ratings = vec![
            Self::choice("rule-rate-none", "None", e.rating.is_none())
                .on_click(set(|e| e.rating = None))
                .into_any_element(),
        ];
        for n in 1..=5u8 {
            ratings.push(
                Self::choice(("rule-rate", usize::from(n)), n.to_string(), e.rating == Some(n))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(e) = &mut v.editor {
                            e.rating = Some(n);
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let mut colours = vec![
            Self::choice("rule-colour-none", "None", e.colour.is_none())
                .on_click(set(|e| e.colour = None))
                .into_any_element(),
        ];
        for (n, c) in COLOURS.iter().enumerate() {
            let c = *c;
            colours.push(
                Self::choice(("rule-colour", n), colour_word(c), e.colour == Some(c))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(e) = &mut v.editor {
                            e.colour = Some(c);
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let mut collections = vec![
            Self::choice("rule-collection-none", "None", e.collection.is_none())
                .on_click(set(|e| e.collection = None))
                .into_any_element(),
        ];
        for (n, c) in self.collections.iter().enumerate() {
            let id = c.id.clone();
            let on = e.collection.as_deref() == Some(id.as_str());
            collections.push(
                Self::choice(("rule-collection", n), c.name.clone(), on)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(e) = &mut v.editor {
                            e.collection = Some(id.clone());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let marks = vec![
            Self::choice("rule-safe", "Mark as safe", e.safe)
                .on_click(set(|e| e.safe = !e.safe))
                .into_any_element(),
            Self::choice("rule-hide", "Hide", e.hide)
                .on_click(set(|e| e.hide = !e.hide))
                .into_any_element(),
        ];
        let mut then = vec![
            Self::line(
                "Add tags",
                vec![
                    div()
                        .id("rule-tags")
                        .flex_1()
                        .min_w(rems(12.))
                        .child(Input::new(&e.tags))
                        .test_support()
                        .into_any_element(),
                ],
                cx,
            ),
            Self::line("Rate", ratings, cx),
            Self::line("Colour label", colours, cx),
            Self::line("Collection", collections, cx),
            Self::line("Marks", marks, cx),
        ];
        if !self.plugin_actions.is_empty() || e.plugin.is_some() {
            let mut plugins = vec![
                Self::choice("rule-plugin-none", "None", e.plugin.is_none())
                    .on_click(set(|e| e.plugin = None))
                    .into_any_element(),
            ];
            for (n, (p, a, label)) in self.plugin_actions.iter().enumerate() {
                let pick = (p.clone(), a.clone());
                let on = e.plugin.as_ref() == Some(&pick);
                plugins.push(
                    Self::choice(("rule-plugin", n), label.clone(), on)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            if let Some(e) = &mut v.editor {
                                e.plugin = Some(pick.clone());
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            then.push(Self::line("Plugin action", plugins, cx));
        }
        let problem = e.problem.clone().map(|p| {
            div()
                .id("rule-problem")
                .text_color(theme.danger)
                .child(chrome::text(p))
                .test_support()
        });
        div()
            .id("rule-editor")
            .flex()
            .flex_col()
            .gap_4()
            .child(div().id("rule-name").child(Input::new(&e.name)).test_support())
            .child(Self::field("When", div().flex().flex_wrap().gap_1().children(whens)))
            .child(Self::field("Match", matching))
            .child(Self::field("Then", div().flex().flex_col().gap_2().children(then)))
            .children(problem)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("rule-cancel")
                            .label("Cancel")
                            .outline()
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.editor = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("rule-save")
                            .label("Save")
                            .primary()
                            .on_click(cx.listener(|v, _, _, cx| v.save(cx))),
                    ),
            )
            .test_support()
            .into_any_element()
    }
}

impl Render for RulesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, body) = match &self.editor {
            Some(e) => (
                if e.id.is_some() { "Edit rule" } else { "New rule" },
                self.editor_body(cx),
            ),
            None => ("Rules", self.list_body(cx)),
        };
        let new = crate::showme::anchor(
            "rules-new",
            Button::new("rules-new")
                .label("New rule…")
                .icon(IconName::Plus)
                .small()
                .outline()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(actions::NewRule), cx)),
        )
        .into_any_element();
        let toolbar = chrome::toolbar(title, None, self.editor.is_none().then_some(new), cx);
        div()
            .id("rules-screen")
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .child(
                div().id("rules-body").flex_1().overflow_y_scroll().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .p_4()
                        .max_w(rems(48.))
                        .child(crate::showme::anchor("rules", div().child(body))),
                ),
            )
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::{summary, tags_of, with_rule};
    use mezzotint_core::rules::{Action, MAX_RULES, Rule, When};

    fn rule(id: &str) -> Rule {
        Rule {
            id: id.into(),
            name: "Arrivals".into(),
            on: true,
            when: vec![When::Added],
            matches: "site:example.org".into(),
            match_all: true,
            actions: vec![Action::Tag(vec!["new".into()]), Action::Rate(4)],
            created: 1,
        }
    }

    #[test]
    fn list_maths() {
        let one = with_rule(&[], rule("aaaaaaaa")).unwrap();
        assert_eq!(one.len(), 1);
        let mut changed = rule("aaaaaaaa");
        changed.name = "Other".into();
        let still = with_rule(&one, changed).unwrap();
        assert_eq!(still.len(), 1);
        assert_eq!(still[0].name, "Other");
        let full: Vec<Rule> = (0..MAX_RULES).map(|n| rule(&format!("{n:08}"))).collect();
        assert!(with_rule(&full, rule("zzzzzzzz")).is_none());
        assert_eq!(tags_of(" a, ,b "), ["a", "b"]);
    }

    #[test]
    fn summary_says_when_match_then() {
        assert_eq!(
            summary(&rule("aaaaaaaa")),
            "A gallery arrives · site:example.org (all) · tag new, rate 4 stars"
        );
    }
}
