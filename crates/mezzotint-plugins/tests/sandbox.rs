//! The sandbox (M24 Task 2): deadlines, the stop switch, the memory and stack caps, refused imports and a fresh
//! store per call. The plugins are hand-written components (`wat`); none needs a toolchain.

use std::collections::BTreeSet;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use mezzotint_plugins::Undeclared;
use mezzotint_plugins::runtime::{Call, CallError, Limits, LoadError, Loaded, MEMORY_CAP, Nothing, Runtime, Target};

const MANIFEST: &str = r#"id = \"t\"\nname = \"Test\"\nversion = \"0.1.0\"\n"#;

/// A component exporting `picture-action` at `version`, whose core `run` executes `body` and then returns ok, or
/// the error "again" when `body` leaves 1 in `$fail`. `extra` adds core module fields; `imports` component imports.
fn component(version: &str, imports: &str, body: &str, extra: &str) -> Vec<u8> {
    let text = format!(
        r#"(component
  (@custom "mezzotint-plugin" "{MANIFEST}")
  {imports}
  (core module $m
    (memory (export "mem") 1)
    (data (i32.const 512) "again")
    (global $bump (mut i32) (i32.const 4096))
    (global $fail (mut i32) (i32.const 0))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (local $at i32)
      (local.set $at (global.get $bump))
      (global.set $bump (i32.and (i32.add (i32.add (global.get $bump) (local.get 3)) (i32.const 7)) (i32.const -8)))
      (local.get $at))
    (func (export "run") (param i32 i32 i32 i32 i32) (result i32)
      {body}
      (if (i32.eq (global.get $fail) (i32.const 1))
        (then
          (i32.store8 (i32.const 16) (i32.const 1))
          (i32.store (i32.const 20) (i32.const 512))
          (i32.store (i32.const 24) (i32.const 5))
          (return (i32.const 16))))
      (i32.store8 (i32.const 16) (i32.const 0))
      (i32.const 16))
    {extra}
  )
  (core instance $i (instantiate $m))
  (type $target (variant (case "pictures" (list u64)) (case "galleries" (list u64))))
  (func $run (param "action" string) (param "target" $target) (result (result (error string)))
    (canon lift (core func $i "run") (memory (core memory $i "mem")) (realloc (core func $i "realloc"))))
  (instance $hook
    (export "target" (type $target))
    (export "run" (func $run)))
  (export "mezzotint:plugin/picture-action@{version}" (instance $hook))
)"#
    );
    wat::parse_str(text).expect("the test component parses")
}

fn plugin(body: &str, extra: &str) -> Vec<u8> {
    component("0.1.0", "", body, extra)
}

fn act() -> Call {
    Call::PictureAction {
        action: "go".into(),
        target: Target::Pictures(vec![1, 2]),
    }
}

fn run(loaded: &Loaded, limits: Limits) -> Result<(), CallError> {
    loaded
        .call(act(), &BTreeSet::new(), Box::new(Nothing), limits)
        .map(|_| ())
}

fn short(deadline: Duration) -> Limits {
    Limits {
        deadline,
        memory: MEMORY_CAP,
    }
}

const SPIN: &str = "(loop $l (br $l))";

#[test]
fn a_plain_call_returns() {
    let rt = Runtime::new().expect("runtime");
    let loaded = rt.load(&plugin("", "")).expect("loads");
    assert_eq!(loaded.manifest().id, "t");
    run(&loaded, short(Duration::from_secs(5))).expect("ok");
}

#[test]
fn spin_is_interrupted() {
    let rt = Runtime::new().expect("runtime");
    let loaded = rt.load(&plugin(SPIN, "")).expect("loads");
    assert_eq!(
        run(&loaded, short(Duration::from_millis(200))),
        Err(CallError::Deadline)
    );
}

#[test]
fn stop_all_interrupts_every_call() {
    let rt = Arc::new(Runtime::new().expect("runtime"));
    let loaded = Arc::new(rt.load(&plugin(SPIN, "")).expect("loads"));
    let calls: Vec<_> = (0..2)
        .map(|_| {
            let loaded = Arc::clone(&loaded);
            // Far past the test's life: only the stop can end these.
            thread::spawn(move || run(&loaded, short(Duration::from_secs(3600))))
        })
        .collect();
    while rt.running() < 2 {
        thread::yield_now();
    }
    rt.stop_all();
    for call in calls {
        assert_eq!(call.join().expect("joins"), Err(CallError::Stopped));
    }
    // A call after the stop runs as usual.
    let fine = rt.load(&plugin("", "")).expect("loads");
    run(&fine, short(Duration::from_secs(5))).expect("ok after a stop");
}

#[test]
fn memory_is_capped() {
    let rt = Runtime::new().expect("runtime");
    let pages = |bytes: usize| bytes / 65536;
    // Growing to exactly the cap is allowed...
    let to_cap = format!("(drop (memory.grow (i32.const {})))", pages(MEMORY_CAP) - 1);
    let loaded = rt.load(&plugin(&to_cap, "")).expect("loads");
    run(&loaded, short(Duration::from_secs(30))).expect("up to the cap");
    // ...one page past it ends the call, so the owner sees why.
    let past = format!("(drop (memory.grow (i32.const {})))", pages(MEMORY_CAP));
    let loaded = rt.load(&plugin(&past, "")).expect("loads");
    assert_eq!(run(&loaded, short(Duration::from_secs(30))), Err(CallError::Memory));
}

#[test]
fn deep_recursion_traps() {
    let rt = Runtime::new().expect("runtime");
    let deep = "(func $down (param i32) (result i32) (call $down (i32.add (local.get 0) (i32.const 1))))";
    let loaded = rt
        .load(&plugin("(drop (call $down (i32.const 0)))", deep))
        .expect("loads");
    assert_eq!(run(&loaded, short(Duration::from_secs(30))), Err(CallError::Stack));
}

#[test]
fn wasi_import_refused() {
    let rt = Runtime::new().expect("runtime");
    let wasi = r#"(import "wasi:filesystem/types@0.2.0" (instance))"#;
    let err = rt.load(&component("0.1.0", wasi, "", "")).err().expect("refused");
    assert!(
        matches!(&err, LoadError::Import(Undeclared::NotOffered(name)) if name == "wasi:filesystem/types@0.2.0"),
        "{err:?}"
    );
    assert!(
        err.to_string().contains("wasi:filesystem"),
        "named in the message: {err}"
    );
}

#[test]
fn no_state_between_calls() {
    let rt = Runtime::new().expect("runtime");
    // Counts its calls in a global and fails from the second on: it never sees a second one.
    let count = "(global.set $calls (i32.add (global.get $calls) (i32.const 1)))
      (if (i32.gt_u (global.get $calls) (i32.const 1)) (then (global.set $fail (i32.const 1))))";
    let loaded = rt
        .load(&plugin(count, "(global $calls (mut i32) (i32.const 0))"))
        .expect("loads");
    for _ in 0..3 {
        run(&loaded, short(Duration::from_secs(5))).expect("a fresh store each time");
    }
    // The same body with the global kept would fail: the check itself works.
    let twice = format!("{count}\n{count}");
    let loaded = rt
        .load(&plugin(&twice, "(global $calls (mut i32) (i32.const 0))"))
        .expect("loads");
    assert_eq!(
        run(&loaded, short(Duration::from_secs(5))),
        Err(CallError::Plugin("again".into()))
    );
}

#[test]
fn unknown_hook_version_refused() {
    let rt = Runtime::new().expect("runtime");
    let err = rt.load(&component("0.2.0", "", "", "")).err().expect("refused");
    assert!(matches!(err, LoadError::NewerHook(_)), "{err:?}");
    assert!(err.to_string().contains("newer Mezzotint"), "{err}");
    // An import of one of our interfaces in a version this build doesn't know is refused the same way.
    let newer = r#"(import "mezzotint:plugin/library@0.2.0" (instance))"#;
    let err = rt.load(&component("0.1.0", newer, "", "")).err().expect("refused");
    assert!(matches!(err, LoadError::Import(Undeclared::Newer(_))), "{err:?}");
}

#[test]
fn not_a_plugin_refused() {
    let rt = Runtime::new().expect("runtime");
    assert!(matches!(rt.load(b"\0asm junk"), Err(LoadError::NotComponent)));
    let core = wat::parse_str("(module)").expect("parses");
    assert!(matches!(rt.load(&core), Err(LoadError::NotComponent)));
    let bare = wat::parse_str("(component)").expect("parses");
    assert!(matches!(rt.load(&bare), Err(LoadError::NoManifest)));
    // A manifest under any other section name (a plugin built for an earlier interface) is no manifest at all:
    // the same plain refusal, nothing read from it.
    let other = wat::parse_str(format!(r#"(component (@custom "plugin" "{MANIFEST}"))"#)).expect("parses");
    let err = rt.load(&other).err().expect("refused");
    assert!(matches!(err, LoadError::NoManifest), "{err:?}");
    assert_eq!(
        err.to_string(),
        "this isn't a Mezzotint plugin (no mezzotint-plugin section)"
    );
}

/// wasmtime and cranelift are "Apache-2.0 WITH LLVM-exception": deny.toml must allow it for the tree to pass.
#[test]
fn deny_allows_wasmtime() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let deny = std::fs::read_to_string(format!("{root}/deny.toml")).expect("deny.toml");
    assert!(
        deny.contains("\"Apache-2.0 WITH LLVM-exception\""),
        "deny.toml allows the expression"
    );
    let Ok(out) = Command::new("cargo")
        .args(["deny", "check", "licenses"])
        .current_dir(root)
        .output()
    else {
        return;
    };
    let installed = out.status.success() || !String::from_utf8_lossy(&out.stderr).contains("no such command");
    if std::env::var_os("CI").is_some() || installed {
        assert!(
            out.status.success(),
            "cargo deny check licenses: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
