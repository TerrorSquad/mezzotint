//! Rules in the window (ADR 0025): the bus handed to the open library, drained on the executor's clock, each event
//! turned into its plan off the UI thread (`rules::plan::for_event`) and applied as one `Edit::Batch` through
//! `apply_edit` (one undo step, with a toast); the plan's plugin actions run after, one call at a time, as if
//! clicked. Nothing acts under quick-hide's cover (the panic key's first step) or while a conversion runs: events
//! wait in memory, on the bus or carried across the conversion's close. A lock or close lets go of the bus and every
//! event on it. The CLI never sets a bus, so it runs no rules.

use crate::app::{MezzotintApp, Screen};
use gpui_kit::{AppContext as _, AsyncApp, Context, Task, WeakEntity};
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::rules::Rule;
use mezzotint_core::rules::events::{Bus, Event};
use mezzotint_core::rules::plan::{Acted, Plan, PluginRun, for_event, run_now};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How often the window looks for events (on the executor's clock).
pub const RULES_POLL: Duration = Duration::from_secs(1);

/// A plugin action a rule asked for, with the pictures it runs on (read off the UI thread with the plan) and the
/// depth of the event that set it off.
#[derive(Debug, Clone)]
pub struct RulePlugin {
    pub run: PluginRun,
    pub pictures: Vec<String>,
    pub depth: u8,
}

/// A plan waiting to be applied: its batch and its plugin actions.
pub struct Planned {
    pub plan: Plan,
    pub plugins: Vec<RulePlugin>,
}

/// The open library's rules machinery; let go with the library.
pub struct RulesRun {
    pub bus: Arc<Bus>,
    acted: Arc<Mutex<Acted>>,
    /// A drain's plans are being worked out off the UI thread.
    working: bool,
    /// Plans worked out, waiting for the cover to come down (or the edit before to finish).
    pub planned: VecDeque<Planned>,
    /// Plugin actions waiting their turn: one plugin call runs at a time.
    pub plugins: VecDeque<RulePlugin>,
    _timer: Task<()>,
}

/// The plan for each of `events`, with its plugin actions' pictures. A plan that can't be worked out (a gallery gone
/// meanwhile, a query that no longer reads) is dropped: rules never guess.
fn plans(rules: &[Rule], events: &[Event], lib: &OpenLibrary, acted: &Mutex<Acted>) -> Vec<Planned> {
    let now = jiff::ZonedDateTime::now();
    let mut acted = acted.lock().unwrap_or_else(PoisonError::into_inner);
    events
        .iter()
        .filter_map(|e| {
            let depth = match e {
                Event::GalleryAdded { depth, .. } => *depth,
                _ => 0,
            };
            let plan = for_event(rules, e, lib, &mut acted, &now).ok().flatten()?;
            Some(with_pictures(plan, depth, lib))
        })
        .collect()
}

fn with_pictures(plan: Plan, depth: u8, lib: &OpenLibrary) -> Planned {
    let plugins = plan
        .plugins
        .iter()
        .map(|run| RulePlugin {
            run: run.clone(),
            pictures: lib
                .pictures(&run.gallery)
                .map_or_else(|_| Vec::new(), |l| l.into_iter().map(|p| p.file).collect()),
            depth,
        })
        .collect();
    Planned { plan, plugins }
}

impl MezzotintApp {
    /// At open: a new bus for the library (with any events carried across a conversion), and its drain's timer.
    pub(crate) fn start_rules(&mut self, lib: &Arc<OpenLibrary>, cx: &mut Context<Self>) {
        let bus = Arc::new(Bus::new());
        for e in self.rules_carried.drain(..) {
            bus.publish(e);
        }
        lib.set_rules_bus(Some(Arc::clone(&bus)));
        let timer = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(RULES_POLL).await;
                if this.update(cx, MezzotintApp::drain_rules).is_err() {
                    return;
                }
            }
        });
        self.rules = Some(RulesRun {
            bus,
            acted: Arc::new(Mutex::new(Acted::new())),
            working: false,
            planned: VecDeque::new(),
            plugins: VecDeque::new(),
            _timer: timer,
        });
        self.load_rules(cx);
    }

    /// At a lock or close: the bus and everything waiting on it go. `carry` keeps what waits for the library's next
    /// open (a conversion closing it).
    pub(crate) fn stop_rules(&mut self, carry: bool) {
        if let Some(lib) = &self.library {
            lib.set_rules_bus(None);
        }
        let run = self.rules.take();
        self.rules_carried.clear();
        if carry && let Some(run) = run {
            self.rules_carried = run.bus.drain();
        }
        self.rule_list = None;
        self.rules_read += 1;
    }

    /// Whether rules wait now: under the cover, locked, closed, opening or converting.
    fn rules_wait(&self) -> bool {
        self.hidden || self.is_locked() || self.library.is_none() || self.busy || self.screen == Screen::Converting
    }

    /// The timer's tick (and a test's): plans waiting are applied, then the next plugin action, then the events on
    /// the bus worked out off the UI thread. Under the cover, or while converting, nothing moves.
    pub fn drain_rules(&mut self, cx: &mut Context<Self>) {
        if self.rules_wait() {
            return;
        }
        let Some(run) = &mut self.rules else { return };
        let planned: Vec<Planned> = run.planned.drain(..).collect();
        for p in planned {
            self.apply_plan(p, cx);
        }
        self.next_rule_plugin(cx);
        let Some(run) = &mut self.rules else { return };
        // a list not read yet (or that won't read: rules don't run) leaves the events waiting, bounded by the bus
        let Some(list) = self.rule_list.clone() else { return };
        if run.working || run.bus.waiting() == 0 {
            return;
        }
        let events = run.bus.drain();
        if list.iter().all(|r| !r.on) {
            return;
        }
        run.working = true;
        let acted = Arc::clone(&run.acted);
        let Some(lib) = self.library.clone() else { return };
        let generation = self.generation();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move { plans(&list, &events, &lib, &acted) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if generation != app.generation() {
                    return;
                }
                if let Some(run) = &mut app.rules {
                    run.working = false;
                    run.planned.extend(got);
                }
                app.drain_rules(cx);
            });
        })
        .detach();
    }

    /// A plan's batch through `apply_edit` (one undo step and its toast), its plugin actions queued.
    fn apply_plan(&mut self, p: Planned, cx: &mut Context<Self>) {
        if !matches!(&p.plan.edit, Edit::Batch(parts) if parts.is_empty()) {
            self.apply_edit_as(p.plan.label.clone(), p.plan.edit, cx);
        }
        if let Some(run) = &mut self.rules {
            run.plugins.extend(p.plugins);
        }
        self.next_rule_plugin(cx);
    }

    /// The next waiting plugin action, when no plugin call runs.
    #[cfg_attr(not(feature = "plugins"), allow(clippy::unused_self, unused_variables))]
    fn next_rule_plugin(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "plugins")]
        {
            if self.plugin_run.is_some() || self.rules_wait() {
                return;
            }
            let Some(next) = self.rules.as_mut().and_then(|r| r.plugins.pop_front()) else {
                return;
            };
            self.run_rule_plugin(next, cx);
        }
        #[cfg(not(feature = "plugins"))]
        if let Some(run) = &mut self.rules {
            run.plugins.clear();
        }
    }

    /// One rule's plugin action on its gallery, as if clicked: only an on plugin granted Menus that offers it; else
    /// skipped, and the toast says so. A gallery it makes reaches the rules one level deeper.
    #[cfg(feature = "plugins")]
    fn run_rule_plugin(&mut self, p: RulePlugin, cx: &mut Context<Self>) {
        use mezzotint_plugins::host::{On, Run};
        use mezzotint_plugins::manifest::AppliesTo;
        let offers = crate::plugin_menus::offers(cx);
        let found = offers
            .iter()
            .filter(|o| o.plugin == p.run.plugin && o.granted.contains(&mezzotint_plugins::Permission::UiMenu))
            .find_map(|o| o.manifest.actions.iter().find(|a| a.id == p.run.action).cloned());
        let Some(a) = found else {
            self.show_toast(
                format!(
                    "A rule's plugin action was skipped: {} is off or offers no such action",
                    p.run.plugin
                ),
                false,
                cx,
            );
            return;
        };
        let on = match a.applies_to {
            AppliesTo::Galleries => On::Galleries(vec![p.run.gallery.clone()]),
            AppliesTo::Pictures => On::Pictures(p.pictures.into_iter().map(|f| (p.run.gallery.clone(), f)).collect()),
        };
        if matches!(&on, On::Pictures(l) if l.is_empty()) {
            return;
        }
        let depth = p.depth.saturating_add(1);
        self.run_plugin_at(
            p.run.plugin,
            Run::Action {
                action: p.run.action,
                on,
            },
            a.label,
            depth,
            cx,
        );
    }

    /// **Run now**: rule `id` over every gallery it matches now, as one batch.
    pub fn run_rule_now(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(rule) = self.rule_list.iter().flatten().find(|r| r.id == id).cloned() else {
            return;
        };
        let Some(lib) = self.library.clone() else { return };
        if self.rules_wait() {
            return;
        }
        let generation = self.generation();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let plan = run_now(&rule, &lib, &jiff::ZonedDateTime::now());
                    plan.map(|p| p.map(|p| with_pictures(p, 0, &lib)))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if generation != app.generation() {
                    return;
                }
                match got {
                    Ok(Some(p)) => app.apply_plan(p, cx),
                    Ok(None) => app.show_toast("The rule matches no galleries now".into(), false, cx),
                    Err(e) => app.show_toast(format!("The rule couldn't run: {e}"), false, cx),
                }
            });
        })
        .detach();
    }

    /// Reads the rules off the UI thread; only the newest read lands. One that won't read stays unknown (rules
    /// don't run, and it is never taken for empty).
    pub fn load_rules(&mut self, cx: &mut Context<Self>) {
        self.rules_read += 1;
        let read = self.rules_read;
        let Some(lib) = self.library.clone() else { return };
        let generation = self.generation();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { lib.rules() }).await;
            let _ = this.update(cx, |app, cx| {
                if generation != app.generation() || app.library.is_none() || read != app.rules_read {
                    return;
                }
                app.rule_list = got.as_ref().ok().cloned();
                if got.as_ref().is_ok_and(|l| !l.is_empty()) {
                    app.grow("nav.rules", cx);
                }
                if let Err(e) = got {
                    app.show_toast(format!("Couldn't read the rules: {e}"), false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Replaces the rules with `list` through an edit (so it undoes), and shows it at once.
    pub fn change_rules(&mut self, label: String, list: Vec<Rule>, cx: &mut Context<Self>) {
        self.rules_read += 1;
        self.rule_list = Some(list.clone());
        // a rule grows its row into a sidebar that grows (M46)
        if !list.is_empty() {
            self.grow("nav.rules", cx);
        }
        self.apply_edit_as(label, Edit::Rules(list), cx);
        cx.notify();
    }

    /// The rule's on/off switch.
    pub fn toggle_rule(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(mut list) = self.rule_list.clone() else { return };
        let Some(r) = list.iter_mut().find(|r| r.id == id) else {
            return;
        };
        r.on = !r.on;
        let words = if r.on {
            "Turned the rule on"
        } else {
            "Turned the rule off"
        };
        self.change_rules(words.into(), list, cx);
    }

    /// **Delete**: the rule goes (it undoes); what it did stays.
    pub fn delete_rule(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(mut list) = self.rule_list.clone() else { return };
        let before = list.len();
        list.retain(|r| r.id != id);
        if list.len() != before {
            self.change_rules("Deleted the rule".into(), list, cx);
        }
    }

    /// Galleries an edit made (a plugin's, or a drop's or paste's) reach the rules as `GalleryAdded { how }`, `depth`
    /// deep.
    pub(crate) fn publish_made_galleries(&self, made: &[String], how: mezzotint_core::rules::events::How, depth: u8) {
        let Some(run) = &self.rules else { return };
        for g in made {
            run.bus.publish(Event::GalleryAdded {
                gallery: g.clone(),
                how,
                depth,
            });
        }
    }
}
