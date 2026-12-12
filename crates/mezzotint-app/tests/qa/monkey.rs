//! The monkey (M32 decision 2, Task 7): seeded walks of clicks, registry actions and keys on the crawl fixture,
//! chosen from what the screen draws and handles now, each step checked as the crawler checks one (no panic, the
//! frames settle, a library change undoes). Steps are recorded by control id, so a replay survives layout changes.
//! A failing walk is cut at its failing step and shrunk with ddmin, each candidate replayed in a fresh process, to
//! `target/qa/monkey-<seed>.walk`: `mise run monkey -- --replay <file>` runs it again.
//!
//! `MEZZOTINT_MONKEY_SEED` (the first seed; else one derived from the test's name), `MEZZOTINT_MONKEY_SEEDS` and
//! `MEZZOTINT_MONKEY_STEPS` (CI: 4 x 300) set the run; `MEZZOTINT_MONKEY_REPLAY=<file>` replays one walk.
//! `MEZZOTINT_MONKEY_DATA=<data folder>` walks that library in place of the fixture (it changes it: give it a copy).
//! `MEZZOTINT_MONKEY_SOAK_MINUTES` makes `monkey_seed` a soak (`mise run soak`, `Soak`).

use super::crawl::{
    HUNG_FRAME, NEVER_CLICK, NEVER_RUN, TRASHED_BY_UNDO, Trail, UNDO_EXEMPT, World, everything, open_world,
    open_world_at, show, trail, trail_forget, trash_free_digest,
};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use mezzotint_app::actions;
use mezzotint_app::qa::walk::{self, Step};
use mezzotint_app::qa::{Control, Kind};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::{RngCore as _, SeedableRng as _};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Controls the monkey doesn't click though the crawler may: GPUI's test platform panics with `unimplemented!` in
/// `open_with_system`, which these call (a platform gap of the test build, not the app's: the real platforms open
/// the file or folder; <https://github.com/zed-industries/zed/issues/67734>).
const PLATFORM_GAPS: &[&str] = &["open-video", "sites-open-folder"];

/// Keys every screen may get besides the registry's bindings.
const PLAIN_KEYS: &[&str] = &["escape", "tab", "enter"];

/// The walks found by earlier long runs, each the minimal one for a bug since fixed: `monkey_replay` replays them.
fn fixtures() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/monkey"))
}

/// A broken check: its kind (what shrinking holds still) and the whole story.
#[derive(Debug, Clone)]
struct Failure {
    kind: String,
    detail: String,
}

pub(super) fn number(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// The first seed: `MEZZOTINT_MONKEY_SEED`, else a hash of `name` (CI's runs are the same every time).
pub(super) fn first_seed(name: &str) -> u64 {
    std::env::var("MEZZOTINT_MONKEY_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| {
            name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
            })
        })
}

/// The controls a step may click now: drawn inside the window, not a field or an anchor, nothing the crawler never
/// clicks, one of each id (menu rows by label).
fn clickable_now(w: &mut World) -> Vec<Control> {
    let size = w.cx.update(|window, _| window.viewport_size());
    let mut out: Vec<Control> = Vec::new();
    for c in everything(w.cx) {
        let inside = c.bounds.is_some_and(|b| {
            let at = b.center();
            at.x >= gpui_kit::px(0.) && at.y >= gpui_kit::px(0.) && at.x <= size.width && at.y <= size.height
        });
        let id = show(&c);
        // a row of the ☰ menu's submenus reaches the walk unnoted (no action), by its label: one that runs a
        // never-run action is known by the registry's label (the 2026-12-08 soak clicked Panic, and walked a
        // covered window for the rest of its five minutes)
        let never = |l: &str| {
            NEVER_RUN
                .iter()
                .any(|(n, _)| actions::find(n).is_some_and(|d| d.label == l))
        };
        if !inside
            || (c.kind == Kind::MenuItem && c.label.as_deref().is_some_and(never))
            || matches!(c.kind, Kind::Field | Kind::Anchor)
            || NEVER_CLICK.iter().any(|(n, _)| id == *n)
            || PLATFORM_GAPS.contains(&id.as_str())
            || c.action.is_some_and(|a| NEVER_RUN.iter().any(|(n, _)| *n == a))
            || out.iter().any(|o| show(o) == id)
        {
            continue;
        }
        out.push(c);
    }
    out
}

/// The step a control is clicked by.
fn step_for(c: &Control) -> Step {
    match c.kind {
        Kind::MenuItem => Step::Menu(c.label.clone().unwrap_or_default()),
        _ => Step::Click(show(c)),
    }
}

/// Keys bound to an action the walk never runs (Quit, Lock, the panic key): never pressed.
fn forbidden_keys() -> Vec<&'static str> {
    actions::ACTIONS
        .iter()
        .filter(|d| NEVER_RUN.iter().any(|(n, _)| *n == d.id))
        .flat_map(|d| d.keys.iter().copied())
        .collect()
}

/// The next step from `rng`: 70 % a control, 20 % a registry action that applies here, 10 % a key.
fn choose(w: &mut World, rng: &mut ChaCha8Rng) -> (Step, Option<Control>) {
    let controls = clickable_now(w);
    let available: Vec<&'static actions::ActionDef> =
        w.cx.update(|window, cx| actions::available(window, cx))
            .into_iter()
            .filter(|d| !NEVER_RUN.iter().any(|(n, _)| *n == d.id))
            .collect();
    let forbidden = forbidden_keys();
    let mut keys: Vec<&'static str> = PLAIN_KEYS.to_vec();
    for d in &available {
        keys.extend(d.keys.iter().copied().filter(|k| !forbidden.contains(k)));
    }
    keys.dedup();
    let roll = rng.next_u32() % 100;
    let pick = |n: usize, rng: &mut ChaCha8Rng| usize::try_from(rng.next_u64() % n as u64).unwrap();
    if roll < 70 && !controls.is_empty() {
        let i = pick(controls.len(), rng);
        (step_for(&controls[i]), Some(controls[i].clone()))
    } else if roll < 90 && !available.is_empty() {
        let i = pick(available.len(), rng);
        (Step::Action(available[i].id.to_string()), None)
    } else {
        let i = pick(keys.len(), rng);
        (Step::Key(keys[i].to_string()), None)
    }
}

/// Does `step`: false when it names nothing on screen now (a replay whose earlier steps a shrink dropped).
fn act(w: &mut World, step: &Step, chosen: Option<Control>) -> bool {
    if let Some(c) = chosen {
        return w.click(&c);
    }
    match step {
        Step::Click(id) => {
            let Some(c) = clickable_now(w)
                .into_iter()
                .find(|c| c.kind != Kind::MenuItem && show(c) == *id)
            else {
                return false;
            };
            w.click(&c)
        }
        Step::Menu(label) => {
            let Some(c) = clickable_now(w)
                .into_iter()
                .find(|c| c.kind == Kind::MenuItem && c.label.as_deref() == Some(label.as_str()))
            else {
                return false;
            };
            w.click(&c)
        }
        Step::Action(id) => {
            trail(format!("run {id}"));
            w.cx.update(|window, cx| actions::run(id, window, cx))
        }
        Step::Key(key) => {
            if forbidden_keys().contains(&key.as_str()) {
                return false;
            }
            // Delete now's dialog: Enter or Space could press its Delete once Tab reached it, and it has no undo
            // (ADR 0029). The walk never confirms it, as it never types Start over's phrase.
            if ["enter", "space"].contains(&key.as_str()) && w.view.read_with(w.cx, |a, _| a.delete_now_ask.is_some()) {
                return false;
            }
            trail(format!("press {key}"));
            w.cx.simulate_keystrokes(key);
            true
        }
    }
}

/// Two frames, each after the work the last one started: enough for a step's own changes to draw. The crawler's
/// four (`frames`) cost twice the time per step, most of the monkey's run.
pub(super) fn settle(cx: &mut gpui_kit::VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            gpui_kit::base::test_support::begin_frame(window);
            window.render_frame(cx);
        });
    }
    cx.run_until_parked();
}

/// The text of a panic's payload.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_string()))
        .unwrap_or_else(|| "a panic without text".into())
}

/// One step and the crawler's checks after it: the frames settle within `HUNG_FRAME`, and a library change is
/// recorded and undone back to the files before it. Ok(false) when the step named nothing on screen. Without
/// `digests` (a soak: digesting 50k pictures twice a step would leave little time for the walk) a step that
/// recorded an undo is undone, unchecked, so the library stays near where it began.
fn checked(w: &mut World, step: &Step, chosen: Option<Control>, digests: bool) -> Result<bool, Failure> {
    let before = digests.then(|| w.digest());
    let top = w.undo_top();
    let started = Instant::now();
    if !act(w, step, chosen) {
        return Ok(false);
    }
    settle(w.cx);
    w.answer_prompts();
    // a click meant for a control under an open menu lands on the menu's row there, Hide now among them (a soak
    // walked the cover for an hour): the cover comes down as a person would take it down, by the same key
    if w.view.read_with(w.cx, |a, _| a.hidden) {
        trail("take quick-hide's cover down");
        w.view.update(w.cx, mezzotint_app::app::MezzotintApp::toggle_hidden);
        settle(w.cx);
    }
    let took = started.elapsed();
    if took > HUNG_FRAME {
        return Err(Failure {
            kind: "hang".into(),
            detail: format!("took {took:?} to settle"),
        });
    }
    if super::still_redrawing(w.cx) {
        return Err(Failure {
            kind: "hang".into(),
            detail: "still redrawing after its frames".into(),
        });
    }
    let Some(before) = before else {
        let now = w.undo_top();
        if now.is_some_and(|n| top.is_none_or(|t| n > t)) {
            w.undo();
        }
        return Ok(true);
    };
    let changed = w.digest();
    if changed == before {
        return Ok(true);
    }
    // a key is exempt as the actions bound to it are
    let mut text = step.to_string();
    if let Step::Key(key) = step {
        for d in actions::ACTIONS.iter().filter(|d| d.keys.contains(&key.as_str())) {
            text.push(' ');
            text.push_str(d.id);
        }
    }
    if UNDO_EXEMPT.iter().any(|(id, _)| text.contains(id)) {
        return Ok(true);
    }
    let now = w.undo_top();
    // the step was itself an undo or a redo (the toast's Undo button): the newest record is an older one, or the
    // same one taken back and redone; checking it with another undo would take back an earlier edit
    if now != top && now.is_none_or(|n| top.is_some_and(|t| n <= t)) {
        return Ok(true);
    }
    let recorded = now != top
        || w.view
            .read_with(w.cx, |a, _| a.toast.as_ref().is_some_and(|t| t.settled.is_some()));
    if !recorded {
        return Err(Failure {
            kind: "no undo recorded".into(),
            detail: format!(
                "changed the library and recorded no undo: {:?}",
                walk::digest_diff(&before, &changed)
            ),
        });
    }
    // a step can record an edit and leave a dialog open (a note written as its field loses the keyboard to New smart
    // folder's dialog): Undo waits while a dialog holds the keyboard, by design, so close it as a person would first
    for _ in 0..3 {
        if !w.view.read_with(w.cx, |a, _| a.dialog_open()) {
            break;
        }
        w.press("escape");
    }
    w.undo();
    // an undone restore trashes the gallery again under a new Trash folder: compare by gallery, as the crawler does
    let left: Vec<String> = walk::digest_diff(&trash_free_digest(before.clone()), &trash_free_digest(w.digest()))
        .into_iter()
        .filter(|l| !l.starts_with(TRASHED_BY_UNDO))
        .collect();
    if left.is_empty() {
        Ok(true)
    } else {
        Err(Failure {
            kind: "undo left a change".into(),
            detail: format!("changed the library and Undo didn't restore it: {left:?}"),
        })
    }
}

/// Where a walk's steps come from: a seed's stream, or a recorded list.
enum Source<'a> {
    Seed(Box<ChaCha8Rng>, usize),
    Replay(&'a [Step]),
}

/// Walks on a fresh crawl fixture (or `MEZZOTINT_MONKEY_DATA`): the steps done (a replay's skipped ones left out)
/// and the first failure, at which the walk stops. A panic is a failure too, caught so its walk can be written and
/// shrunk. A `soak` ends the walk at its time and samples it.
fn run(cx: &mut TestAppContext, mut source: Source, mut soak: Option<&mut Soak>) -> (Vec<Step>, Option<Failure>) {
    let dir = tempfile::tempdir().unwrap();
    let mut w = match std::env::var_os("MEZZOTINT_MONKEY_DATA") {
        Some(data) => open_world_at(cx, dir.path(), PathBuf::from(data), None, true),
        None => open_world(cx, dir.path(), None),
    };
    let mut done = Vec::new();
    let mut failure = None;
    let mut i = 0;
    let mut stuck = 0;
    // `MEZZOTINT_MONKEY_TRACE=1`: each step and where it left the window, for reading a walk by eye
    let trace = std::env::var_os("MEZZOTINT_MONKEY_TRACE").is_some();
    loop {
        let (step, chosen) = match &mut source {
            Source::Seed(rng, n) => {
                if i >= *n || soak.as_deref().is_some_and(|s| Instant::now() >= s.until) {
                    break;
                }
                choose(&mut w, rng)
            }
            Source::Replay(steps) => {
                let Some(s) = steps.get(i) else { break };
                (s.clone(), None)
            }
        };
        i += 1;
        let at = Instant::now();
        let result = catch_unwind(AssertUnwindSafe(|| checked(&mut w, &step, chosen, soak.is_none())));
        if let Some(trapped) = soak
            .as_deref_mut()
            .and_then(|s| s.after(i, &step, at.elapsed(), || format!("{:?}", w.place())))
        {
            done.push(step);
            failure = Some(Failure {
                kind: "trapped".into(),
                detail: trapped,
            });
            break;
        }
        if trace {
            let place = w.place();
            println!("{i:>5} {step:<40} {result:?} -> {place:?}");
        }
        // only Esc, Tab and Enter, step after step: nothing on screen to click and no action applies (a soak once
        // walked a covered window for an hour this way)
        stuck = if matches!(&step, Step::Key(k) if PLAIN_KEYS.contains(&k.as_str())) {
            stuck + 1
        } else {
            0
        };
        if stuck >= 50 && matches!(result, Ok(Ok(_))) {
            failure = Some(Failure {
                kind: "stuck".into(),
                detail: format!("50 steps with nothing to click and no action, at {:?}", w.place()),
            });
            break;
        }
        match result {
            Ok(Ok(false)) => {}
            Ok(Ok(true)) => done.push(step),
            Ok(Err(f)) => {
                done.push(step);
                failure = Some(f);
                break;
            }
            Err(payload) => {
                done.push(step);
                let text = panic_text(payload.as_ref());
                failure = Some(Failure {
                    kind: format!("panic: {}", text.lines().next().unwrap_or_default()),
                    detail: text,
                });
                // the app panicked mid-update: its window isn't used again
                return (done, failure);
            }
        }
    }
    w.cx.update(|window, _| window.remove_window());
    (done, failure)
}

/// `target/qa/`, beside the test binary's build folder.
pub(super) fn qa_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    // the build folder is the one cargo tags (the test binary sits a few folders down, by cargo's layout)
    let target = exe
        .ancestors()
        .find(|d| d.join("CACHEDIR.TAG").is_file())
        .map_or_else(|| PathBuf::from("target"), Path::to_path_buf);
    let dir = target.join("qa");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs one of this binary's tests in a fresh process with `vars` set: whether it passed, and what it printed. A
/// run past `limit` is killed and reported as a hang.
fn elsewhere(test: &str, vars: &[(&str, &std::ffi::OsStr)], out: &Path, limit: Duration) -> (bool, String) {
    let file = std::fs::File::create(out).unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .stdin(Stdio::null())
        // a file, not a pipe: a long walk's output would fill a pipe nobody reads until the end
        .stdout(file)
        .stderr(Stdio::null());
    for (k, v) in vars {
        command.env(k, v);
    }
    let mut child = command.spawn().unwrap();
    let deadline = Instant::now() + limit;
    let passed = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.success();
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return (false, "monkey failure: hang\n".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    (passed, std::fs::read_to_string(out).unwrap_or_default())
}

/// The kind a failed run printed (`monkey failure: <kind>`); a crash before it is a kind of its own.
fn failure_kind(printed: &str) -> String {
    printed
        .lines()
        .find_map(|l| l.strip_prefix("monkey failure: "))
        .unwrap_or("the process died")
        .to_string()
}

/// Replays `steps` in a fresh process (`monkey_replay`), so a panic or a hang can't spoil the next candidate:
/// the failure's kind, or None when it passed.
fn replay_elsewhere(steps: &[Step], file: &Path) -> Option<String> {
    std::fs::write(file, walk::walk_text("a shrinking candidate", steps)).unwrap();
    let out = file.with_extension("out");
    let (passed, printed) = elsewhere(
        "qa::monkey::monkey_replay",
        &[("MEZZOTINT_MONKEY_REPLAY", file.as_os_str())],
        &out,
        Duration::from_secs(300),
    );
    let _ = std::fs::remove_file(&out);
    (!passed).then(|| failure_kind(&printed))
}

/// Shrinks a failing walk to the shortest that still fails the same way, and writes both to `target/qa/`: the
/// message for the test's panic.
fn shrink_and_write(seed: u64, steps: &[Step], failure: &Failure) -> String {
    let dir = qa_dir();
    let full = dir.join(format!("monkey-{seed}.full.walk"));
    std::fs::write(
        &full,
        walk::walk_text(&format!("seed {seed}, failed: {}", failure.kind), steps),
    )
    .unwrap();
    let candidate = dir.join(format!("monkey-{seed}.candidate.walk"));
    let started = Instant::now();
    let mut asked = 0;
    let minimal = walk::ddmin(steps, 200, &mut |s| {
        asked += 1;
        replay_elsewhere(s, &candidate).as_deref() == Some(failure.kind.as_str())
    });
    let _ = std::fs::remove_file(&candidate);
    let out = dir.join(format!("monkey-{seed}.walk"));
    std::fs::write(
        &out,
        walk::walk_text(
            &format!(
                "seed {seed}, failed: {}\nshrunk from {} steps in {asked} replays\nreplay: mise run monkey -- --replay {}",
                failure.kind,
                steps.len(),
                out.display()
            ),
            &minimal,
        ),
    )
    .unwrap();
    format!(
        "monkey seed {seed} failed after {} steps: {}\n{}\nshrunk to {} steps ({asked} replays, {:?}): {}\n{}",
        steps.len(),
        failure.kind,
        failure.detail,
        minimal.len(),
        started.elapsed(),
        out.display(),
        walk::walk_text("", &minimal)
    )
}

/// The CI run (owner answer 2: 4 seeds x 300 steps), and by hand as many as `MEZZOTINT_MONKEY_SEEDS` and
/// `MEZZOTINT_MONKEY_STEPS` say (`mise run monkey`). Each seed walks in its own process (`monkey_seed`), a few at a
/// time: a seed starts from the same state alone as in a run of fifty, so its walk replays and shrinks the same.
/// A failure is shrunk and written before the test fails.
#[test]
fn monkey_ci_seeds() {
    let first = first_seed("monkey_ci_seeds");
    let seeds = number("MEZZOTINT_MONKEY_SEEDS", 4);
    let steps = number("MEZZOTINT_MONKEY_STEPS", 300);
    let at_once = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4));
    let started = Instant::now();
    let dir = qa_dir();
    let todo = std::sync::Mutex::new(first..first + seeds);
    let failed = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(|| {
                loop {
                    let Some(seed) = todo.lock().unwrap().next() else { break };
                    let at = Instant::now();
                    let walk = dir.join(format!("monkey-{seed}.full.walk"));
                    let (seed_text, steps_text) = (seed.to_string(), steps.to_string());
                    let (passed, printed) = elsewhere(
                        "qa::monkey::monkey_seed",
                        &[
                            ("MEZZOTINT_MONKEY_ONE", seed_text.as_ref()),
                            ("MEZZOTINT_MONKEY_STEPS", steps_text.as_ref()),
                            ("MEZZOTINT_MONKEY_OUT", walk.as_os_str()),
                        ],
                        &dir.join(format!("monkey-{seed}.out")),
                        // a 2000-step walk takes about 4 minutes in a debug build
                        Duration::from_secs(60 + steps * 2),
                    );
                    // libtest prints its own "test ... " before the test's first line
                    let line = printed
                        .lines()
                        .find_map(|l| l.find("monkey seed").map(|i| &l[i..]))
                        .unwrap_or_default();
                    println!("{line} ({:?} in all)", at.elapsed());
                    let _ = std::fs::remove_file(dir.join(format!("monkey-{seed}.out")));
                    if passed {
                        let _ = std::fs::remove_file(&walk);
                    } else {
                        failed
                            .lock()
                            .unwrap()
                            .push((seed, failure_kind(&printed), printed, walk));
                    }
                }
            });
        }
    });
    let mut failures = Vec::new();
    for (seed, kind, printed, walk) in failed.into_inner().unwrap() {
        let detail = printed
            .lines()
            .find_map(|l| l.strip_prefix("monkey detail: "))
            .unwrap_or_default()
            .to_string();
        let done = std::fs::read_to_string(&walk)
            .ok()
            .and_then(|t| walk::parse_walk(&t).ok())
            .unwrap_or_default();
        if done.is_empty() {
            failures.push(format!(
                "monkey seed {seed} failed ({kind}) before writing its walk:\n{printed}"
            ));
            continue;
        }
        failures.push(shrink_and_write(seed, &done, &Failure { kind, detail }));
    }
    println!(
        "monkey: {seeds} seeds x {steps} steps, {at_once} at once, in {:?}",
        started.elapsed()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// How far a soak's process may grow from its level after warm-up to the end of the walk (`Soak::verdict`). Set
/// from the 2026-12-08 hour on the 50k bench library (`mise run soak`, seed 1, 160k steps): RSS 176 MB after
/// warm-up, filling caches to a plateau of 210-242 MB from minute 20 on, 221 MB at the end (+45). Switches the walk
/// flips start threads and files that stay until flipped back: Lock when the screen locks' D-Bus watch (+7 threads,
/// +5 fds), Search by look's indexer (+2 threads); threads moved between 8 and 16 and fds between 11 and 17 all hour,
/// never climbing. A leak of 2 MB a minute, or of a thread or file every few minutes, outgrows these.
const SOAK_RSS_MB: u64 = 128;
const SOAK_FDS: u64 = 8;
const SOAK_THREADS: u64 = 10;

/// A field of `/proc/self/status` (`VmRSS` in kB, `Threads`): None off Linux.
fn status(field: &str) -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix(field)?.strip_prefix(':'))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// What a soak samples, each with how far it may grow (`Soak::verdict`).
const HELD: [(&str, u64); 3] = [("rss MB", SOAK_RSS_MB), ("fds", SOAK_FDS), ("threads", SOAK_THREADS)];

/// What the process held at one point of a soak, in `HELD`'s order.
struct Sample {
    step: usize,
    held: [u64; 3],
    place: String,
}

/// Samples in a row at one place that make a soak trapped: a walk takes a thousand steps between samples, and a
/// fifth of them are registry actions (Go to galleries among them), so ten thousand steps without leaving a place
/// is a dead end, not chance.
const TRAPPED: usize = 10;

/// A soak (`MEZZOTINT_MONKEY_SOAK_MINUTES`, `mise run soak`): one walk until `until`, sampling RSS, open file
/// descriptors and threads every `every` steps, with the slowest step and the step that grew RSS most since the
/// last sample (where a leak would show first). The test platform draws no pixels: a step's time is its layout,
/// paint and the work it started, not a GPU frame (`mise run bench` holds frame times).
struct Soak {
    until: Instant,
    started: Instant,
    every: usize,
    samples: Vec<Sample>,
    slowest: (Duration, String),
    rise: (u64, String),
    /// The last step since the sample before that opened files or started threads.
    opened: String,
    /// After the last step: RSS in kB, fds, threads.
    last: [u64; 3],
}

/// RSS in kB, open file descriptors and threads, now.
fn held_now() -> [u64; 3] {
    [
        status("VmRSS").unwrap_or(0),
        std::fs::read_dir("/proc/self/fd").map_or(0, |d| d.count() as u64),
        status("Threads").unwrap_or(0),
    ]
}

impl Soak {
    fn new(minutes: u64, every: usize) -> Self {
        let started = Instant::now();
        println!(
            "soak: step  minutes  rss MB  fds  threads  slowest step  biggest rise of one step  last opening  place"
        );
        Self {
            until: started + Duration::from_secs(minutes * 60),
            started,
            every,
            samples: Vec::new(),
            slowest: (Duration::ZERO, String::new()),
            rise: (0, String::new()),
            opened: String::new(),
            last: held_now(),
        }
    }

    /// Notes one step; every `every` steps a sample, printed. Some(what) when the walk is trapped (`TRAPPED`).
    fn after(&mut self, i: usize, step: &Step, took: Duration, place: impl FnOnce() -> String) -> Option<String> {
        let now = held_now();
        let [rss, fds, threads] = now;
        if took > self.slowest.0 {
            self.slowest = (took, step.to_string());
        }
        if rss.saturating_sub(self.last[0]) > self.rise.0 {
            self.rise = (rss - self.last[0], format!("{i} {step}"));
        }
        if fds > self.last[1] || threads > self.last[2] {
            self.opened = format!(
                "{i} {step} (fds {}->{fds}, threads {}->{threads})",
                self.last[1], self.last[2]
            );
        }
        self.last = now;
        if !i.is_multiple_of(self.every) {
            return None;
        }
        // an hour's trail would fill memory (counted as the app's) and a failure's log: the walk file holds it
        trail_forget();
        let sample = Sample {
            step: i,
            held: [rss / 1024, fds, threads],
            place: place(),
        };
        println!(
            "soak: {i:>5}  {:>6.1}  {:>6}  {fds:>3}  {threads:>7}  {:>5} ms {}  +{} MB at {}  {}  {}",
            self.started.elapsed().as_secs_f64() / 60.,
            rss / 1024,
            self.slowest.0.as_millis(),
            self.slowest.1,
            self.rise.0 / 1024,
            self.rise.1,
            self.opened,
            sample.place
        );
        self.samples.push(sample);
        self.slowest = (Duration::ZERO, String::new());
        self.rise = (0, String::new());
        self.opened.clear();
        let recent = &self.samples[self.samples.len().saturating_sub(TRAPPED)..];
        (recent.len() == TRAPPED && recent.iter().all(|s| s.place == recent[0].place)).then(|| {
            format!(
                "{TRAPPED} samples ({} steps) without leaving {}: a dead end (see the walk file)",
                TRAPPED * self.every,
                recent[0].place
            )
        })
    }

    /// The summary, and whether the process stayed level: the lowest of the last tenth of samples (a leak lifts
    /// even the lowest; a picture held for a moment doesn't) against the sample a tenth of the way in (the warm-up:
    /// the index, the thumbnail cache, GPUI's atlas filling).
    fn verdict(&self) -> Result<(), String> {
        let n = self.samples.len();
        if n < 10 {
            return Err(format!(
                "{n} samples: a soak needs 10 to judge (longer, or a smaller MEZZOTINT_MONKEY_SOAK_EVERY)"
            ));
        }
        let (first, warm, tail) = (&self.samples[0], &self.samples[n / 10], &self.samples[n - n / 10..]);
        let mut wrong = Vec::new();
        for (k, (name, slack)) in HELD.iter().enumerate() {
            let end = tail.iter().map(|s| s.held[k]).min().unwrap();
            let peak = self.samples.iter().map(|s| s.held[k]).max().unwrap();
            let level = warm.held[k];
            println!(
                "soak {name}: start {}, after warm-up (step {}) {level}, end {end}, peak {peak}",
                first.held[k], warm.step
            );
            if end > level + slack {
                wrong.push(format!("{name} grew from {level} to {end} (allowed +{slack})"));
            }
        }
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(wrong.join("; "))
        }
    }
}

/// One seed's walk, run by `monkey_ci_seeds` in a process of its own (`MEZZOTINT_MONKEY_ONE`): the walk done is
/// written to `MEZZOTINT_MONKEY_OUT`, and a failure printed for the parent. Without the variable it does nothing.
/// With `MEZZOTINT_MONKEY_SOAK_MINUTES` it walks for that long instead of a number of steps (`Soak`).
#[gpui_kit::test]
fn monkey_seed(cx: &mut TestAppContext) {
    let Some(seed) = std::env::var("MEZZOTINT_MONKEY_ONE")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    else {
        return;
    };
    let _trail = Trail;
    let minutes = number("MEZZOTINT_MONKEY_SOAK_MINUTES", 0);
    if minutes > 0 && status("VmRSS").is_none() {
        println!("soak: can't measure here (no /proc/self/status: Linux only); skipped");
        return;
    }
    let mut soak = (minutes > 0).then(|| {
        Soak::new(
            minutes,
            usize::try_from(number("MEZZOTINT_MONKEY_SOAK_EVERY", 1000)).unwrap(),
        )
    });
    let steps = if soak.is_some() {
        usize::MAX
    } else {
        usize::try_from(number("MEZZOTINT_MONKEY_STEPS", 300)).unwrap()
    };
    let at = Instant::now();
    let (done, failure) = run(
        cx,
        Source::Seed(Box::new(ChaCha8Rng::seed_from_u64(seed)), steps),
        soak.as_mut(),
    );
    println!("monkey seed {seed}: {} steps in {:?}", done.len(), at.elapsed());
    let verdict = soak.as_ref().map(Soak::verdict);
    if let Some(out) = std::env::var_os("MEZZOTINT_MONKEY_OUT") {
        let heading = failure.as_ref().map_or_else(
            || format!("seed {seed}"),
            |f| format!("seed {seed}, failed: {}", f.kind),
        );
        std::fs::write(out, walk::walk_text(&heading, &done)).unwrap();
    }
    if let Some(f) = failure {
        println!("monkey failure: {}", f.kind);
        println!("monkey detail: {}", f.detail.replace('\n', " "));
        panic!("monkey seed {seed}: {}\n{}", f.kind, f.detail);
    }
    if let Some(Err(e)) = verdict {
        panic!("soak, seed {seed}: {e}");
    }
}

/// `MEZZOTINT_MONKEY_REPLAY=<file>` replays one walk (shrinking's candidates, `mise run monkey -- --replay`);
/// without it, every walk in `tests/fixtures/monkey/` (each the minimal walk of a bug since fixed) passes.
#[gpui_kit::test]
fn monkey_replay(cx: &mut TestAppContext) {
    let _trail = Trail;
    let replaying = std::env::var_os("MEZZOTINT_MONKEY_REPLAY").is_some();
    let files: Vec<PathBuf> = if let Some(f) = std::env::var_os("MEZZOTINT_MONKEY_REPLAY") {
        vec![PathBuf::from(f)]
    } else {
        let mut files: Vec<PathBuf> =
            std::fs::read_dir(fixtures()).map_or_else(|_| Vec::new(), |r| r.flatten().map(|e| e.path()).collect());
        files.retain(|p| p.extension().is_some_and(|e| e == "walk"));
        files.sort();
        files
    };
    for file in files {
        let steps = walk::parse_walk(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let (done, failure) = run(cx, Source::Replay(&steps), None);
        println!("{}: {} of {} steps done", file.display(), done.len(), steps.len());
        if let Some(f) = failure {
            println!("monkey failure: {}", f.kind);
            panic!("{}: {}\n{}", file.display(), f.kind, f.detail);
        }
        // a fixture that skips a step no longer walks where its bug was
        if !replaying {
            assert_eq!(done, steps, "{}: a step named nothing on screen", file.display());
        }
    }
}

/// The same seed walks the same steps, and replaying the recorded walk does each of them again.
#[gpui_kit::test]
fn monkey_replay_is_identical(cx: &mut TestAppContext) {
    let _trail = Trail;
    let seed = first_seed("monkey_replay_is_identical");
    let (one, f1) = run(cx, Source::Seed(Box::new(ChaCha8Rng::seed_from_u64(seed)), 60), None);
    let (two, f2) = run(cx, Source::Seed(Box::new(ChaCha8Rng::seed_from_u64(seed)), 60), None);
    assert!(f1.is_none() && f2.is_none(), "{f1:?} {f2:?}");
    assert_eq!(one, two, "the same seed, the same steps");
    let text = walk::walk_text("recorded", &one);
    let parsed = walk::parse_walk(&text).unwrap();
    assert_eq!(parsed, one, "the text reads back");
    let (again, f3) = run(cx, Source::Replay(&parsed), None);
    assert!(f3.is_none(), "{f3:?}");
    assert_eq!(again, one, "the replay did every step");
}

/// ddmin shrinks a failure planted after step 3 of 200 (it needs steps 0, 1 and 2, in order) to those three.
#[test]
fn shrinker_finds_minimal() {
    let steps: Vec<Step> = (0..200)
        .map(|i| match i % 3 {
            0 => Step::Click(format!("tile-{i}")),
            1 => Step::Action(format!("viewer.a{i}")),
            _ => Step::Key(format!("k{i}")),
        })
        .collect();
    let planted = steps[..3].to_vec();
    let mut asked = 0;
    let minimal = walk::ddmin(&steps, 1000, &mut |s| {
        asked += 1;
        let mut need = planted.iter();
        let mut next = need.next();
        for step in s {
            if Some(step) == next {
                next = need.next();
            }
        }
        next.is_none()
    });
    assert!(minimal.len() <= 3, "{minimal:?}");
    assert_eq!(minimal, planted);
    assert!(asked < 200, "{asked} replays");
}

/// A walk's text reads back as the same steps; a bad line is named.
#[test]
fn walk_text_round_trips() {
    let steps = vec![
        Step::Click("galleries-more".into()),
        Step::Menu("Statistics…".into()),
        Step::Action("viewer.next".into()),
        Step::Key("secondary-1".into()),
    ];
    let text = walk::walk_text("seed 1\nshrunk", &steps);
    assert!(text.starts_with("# seed 1\n# shrunk\n"), "{text}");
    assert_eq!(walk::parse_walk(&text).unwrap(), steps);
    assert!(walk::parse_walk("jump now").unwrap_err().contains("line 1"));
    assert!(walk::parse_walk("click").unwrap_err().contains("needs an argument"));
}

/// A walk can click Settings' Download for Search by look (seed 3016 did, and fetched part of the real model from
/// the internet): the crawler's and the monkey's window asks only a loopback address, which the private-network
/// guard refuses, and the model folder isn't library content to undo.
#[gpui_kit::test]
fn walks_never_fetch_the_model(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let _w = open_world(cx, dir.path(), None);
    let files = mezzotint_core::looks::model::files();
    assert!(!files.is_empty());
    assert!(
        files.iter().all(|f| f.url.starts_with("http://127.0.0.1:")),
        "{:?}",
        files.iter().map(|f| f.url).collect::<Vec<_>>()
    );
    assert!(walk::DIGEST_SKIP.contains(&"mezzotint/models/"));
}
