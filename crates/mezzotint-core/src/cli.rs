//! The library from the command line (docs/cli.md). Reads work beside a running Mezzotint; `tag` and a download run
//! here refuse while another Mezzotint holds the library's lock (exit 4). `download` hands its addresses to the
//! running Mezzotint, where they wait for a click like every arrival (ADR 0005: one engine per user); with none
//! running it downloads them itself, holding the lock, unless Pause everything is on (exit 3).
//!
//! The data folder is --data, else `MEZZOTINT_DATA_DIR` or `DATA_DIR`, else the one the window opened last. The key
//! comes from `MEZZOTINT_KEY`, `MEZZOTINT_ENV_FILE` or a .env beside the data folder, or with --key-stdin from one
//! line of stdin: the key text or the library's passphrase. A key is never an argument and never printed.

use crate::download::job::JobStatus;
use crate::download::own_prefs;
use crate::download::queue::{Downloads, Env};
use crate::edits::Edit;
use crate::export::Format;
use crate::gallery::{GallerySummary, size_label};
use crate::instance::{self, HandOff};
use crate::key::{Key, find_key};
use crate::library::OpenLibrary;
use crate::organise::{clean_tags, split_tags};
use crate::passphrase;
use crate::paths::{OWN_DIR, data_dir_from_env, remembered_data_dir};
use crate::query_sql::PictureScope;
use crate::send::parse_args;
use crate::verify::Progress;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

const USAGE: &str = "usage: mezzotint-cli [--data DIR] [--json] [--key-stdin] <command>
  ls                                     every gallery: title, pictures, size
  show <gallery>                         its pictures in gallery order
  search <query>... [--pictures]         the galleries (or pictures) a search matches
  tags <gallery>                         its tags
  tag <gallery>... [--add a,b] [--remove c]
                                         change tags (not while Mezzotint has the library open)
  export <gallery>... --to DIR           copy galleries out as plain folders
  download <address>...                  hand to the running Mezzotint (it waits for your click there),
                                         else download here until done
A gallery is its folder name or its title. --key-stdin reads the key, or the passphrase, from stdin.
More in docs/cli.md.";

/// The most stdin a key or passphrase line is read from; a line that fills it is refused as too long.
const MAX_KEY_LINE: usize = 4096;

/// Why a command ended without doing its work; each has its exit code.
enum Fail {
    Usage(String),
    Failed(String),
    Paused,
    Busy,
}

impl Fail {
    fn code(&self) -> u8 {
        match self {
            Fail::Failed(_) => 1,
            Fail::Usage(_) => 2,
            Fail::Paused => 3,
            Fail::Busy => 4,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Fail::Failed(_) => "failed",
            Fail::Usage(_) => "usage",
            Fail::Paused => "paused",
            Fail::Busy => "busy",
        }
    }

    fn message(&self) -> String {
        match self {
            Fail::Usage(m) | Fail::Failed(m) => m.clone(),
            Fail::Paused => "Everything paused in Mezzotint: resume it there to download".into(),
            // the holder may be the window or another mezzotint-cli run: this end can't tell which
            Fail::Busy => "Another Mezzotint has this library open (the app, or mezzotint-cli downloading)".into(),
        }
    }
}

fn usage(m: impl Into<String>) -> Fail {
    Fail::Usage(m.into())
}

/// Library and engine errors: none of them carries a key or a passphrase.
impl<E: std::error::Error> From<E> for Fail {
    fn from(e: E) -> Self {
        Fail::Failed(e.to_string())
    }
}

/// What a command printed, and whether it all went (a download with a job not done: exit 1).
struct Out {
    text: String,
    json: Value,
    ok: bool,
}

fn done(text: String, json: Value) -> Out {
    Out { text, json, ok: true }
}

/// Runs the command line on `args` (without the program's name). The window's own program calls it when started as
/// `mezzotint-cli` (a symlink or the archive's script), so a release ships one program, not two copies of the library.
pub fn main(args: &[OsString]) -> ExitCode {
    // the parse decides what is an option, so `--add --json` is a mistake, not JSON out; a line that doesn't parse
    // still answers in JSON when it asks for it
    let parsed = parse(args);
    let json = parsed
        .as_ref()
        .map_or_else(|_| args.iter().any(|a| a == "--json"), |a| a.json);
    if parsed.as_ref().is_ok_and(|a| a.help) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match parsed.and_then(|a| run(&a)) {
        Ok(out) => {
            if json {
                println!("{}", out.json);
            } else {
                print!("{}", out.text);
            }
            if out.ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(e) => {
            if json {
                println!("{}", json!({ "error": { "kind": e.kind(), "message": e.message() } }));
            } else if matches!(e, Fail::Usage(_)) {
                eprintln!("mezzotint-cli: {}\n{USAGE}", e.message());
            } else {
                eprintln!("mezzotint-cli: {}", e.message());
            }
            ExitCode::from(e.code())
        }
    }
}

/// The arguments: the options taken out (each at most once), the words left in order.
// the flags are independent options
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
struct Args {
    json: bool,
    help: bool,
    data: Option<PathBuf>,
    key_stdin: bool,
    pictures: bool,
    add: Option<String>,
    remove: Option<String>,
    to: Option<PathBuf>,
    words: Vec<String>,
}

fn parse(args: &[OsString]) -> Result<Args, Fail> {
    let text = |a: &OsString| {
        a.to_str()
            .map(str::to_owned)
            .ok_or_else(|| usage("an argument isn't valid text"))
    };
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let arg = text(arg)?;
        let mut value = |taken: bool| {
            if taken {
                return Err(usage(format!("{arg} is given twice")));
            }
            // an option where the value should be (`--add --json`) is a forgotten value
            let v = text(it.next().ok_or_else(|| usage(format!("{arg} needs a value")))?)?;
            if v.starts_with("--") {
                return Err(usage(format!("{arg} needs a value")));
            }
            Ok(v)
        };
        match arg.as_str() {
            "--data" => a.data = Some(PathBuf::from(value(false)?)),
            "--add" => a.add = Some(value(a.add.is_some())?),
            "--remove" => a.remove = Some(value(a.remove.is_some())?),
            "--to" => a.to = Some(PathBuf::from(value(a.to.is_some())?)),
            "--json" => a.json = true,
            "--help" | "-h" => a.help = true,
            "--key-stdin" => a.key_stdin = true,
            "--pictures" => a.pictures = true,
            flag if flag.starts_with("--") => return Err(usage(format!("unknown option {flag}"))),
            _ => a.words.push(arg),
        }
    }
    Ok(a)
}

/// The command and its arguments as `USAGE` has them, else `Usage`.
fn check(a: &Args) -> Result<(&str, Vec<&str>), Fail> {
    let Some((command, rest)) = a.words.split_first() else {
        return Err(usage("no command"));
    };
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let options: &[&str] = match command.as_str() {
        "search" => &["pictures"],
        "tag" => &["add", "remove"],
        "export" => &["to"],
        "ls" | "show" | "tags" | "download" => &[],
        other => return Err(usage(format!("no command {other}"))),
    };
    let given = [
        ("pictures", a.pictures),
        ("add", a.add.is_some()),
        ("remove", a.remove.is_some()),
        ("to", a.to.is_some()),
    ];
    if let Some((name, _)) = given.iter().find(|(n, on)| *on && !options.contains(n)) {
        return Err(usage(format!("{command} takes no --{name}")));
    }
    match (command.as_str(), rest.len()) {
        ("ls", 0) | ("show" | "tags", 1) | ("search" | "tag" | "export" | "download", 1..) => {}
        _ => return Err(usage(format!("{command}: wrong arguments"))),
    }
    if command == "tag" && a.add.is_none() && a.remove.is_none() {
        return Err(usage("tag needs --add or --remove"));
    }
    if command == "export" && a.to.is_none() {
        return Err(usage("export needs --to DIR"));
    }
    Ok((command, rest))
}

fn run(a: &Args) -> Result<Out, Fail> {
    let (command, rest) = check(a)?;
    // a download that is handed off needs no library: it finds the folder only when it runs here
    if command == "download" {
        return download(a, &rest);
    }
    let lib = open(a, data_dir(a)?)?;
    match command {
        "ls" => Ok(listing(&lib.galleries()?)),
        "show" => show(&lib, rest[0]),
        "search" => search(&lib, &rest.join(" "), a.pictures),
        "tags" => {
            let galleries = lib.galleries()?;
            let g = find(&galleries, rest[0])?;
            let text = g.tags.iter().flat_map(|t| [t.as_str(), "\n"]).collect();
            Ok(done(text, json!({ "gallery": g.name, "tags": g.tags })))
        }
        "tag" => tag(&lib, &rest, a),
        _ => export(&lib, &rest, a.to.as_deref().unwrap_or(Path::new("."))),
    }
}

/// --data, else the environment's, else the one the window opened last.
fn data_dir(a: &Args) -> Result<PathBuf, Fail> {
    let env = |k: &str| std::env::var(k).ok();
    a.data
        .clone()
        .or_else(|| data_dir_from_env(&env))
        .or_else(|| remembered_data_dir(&env))
        .ok_or_else(|| usage("no library: pass --data DIR or set MEZZOTINT_DATA_DIR"))
}

/// The library, opened with the key and synced. A sealed library with no key or a wrong one opens nothing.
fn open(a: &Args, data: PathBuf) -> Result<OpenLibrary, Fail> {
    let env = |k: &str| std::env::var(k).ok();
    let key = if a.key_stdin {
        Some(key_from_stdin(&data)?)
    } else {
        find_key(&env, data.parent())
    };
    let lib = OpenLibrary::open(data, &env, key)?;
    if lib.key_unused() {
        eprintln!("mezzotint-cli: a key is set but this library isn't encrypted; it is used without the key");
    }
    lib.sync()?;
    // the window's view (ADR 0019): hidden galleries left out, and with the marks unreadable none listed at all,
    // which shouldn't pass for an empty library
    if lib.marks_unknown() {
        eprintln!("mezzotint-cli: the list of hidden galleries didn't open, so no gallery shows until it does");
    }
    Ok(lib)
}

/// A terminal's echo turned off for as long as this lives, then back as it was.
struct NoEcho(rustix::termios::Termios);

impl NoEcho {
    /// None when stdin isn't a terminal (a pipe, a file) or its modes can't be changed.
    fn start() -> Option<NoEcho> {
        use rustix::termios::{LocalModes, OptionalActions, isatty, tcgetattr, tcsetattr};
        let stdin = std::io::stdin();
        if !isatty(&stdin) {
            return None;
        }
        let was = tcgetattr(&stdin).ok()?;
        let mut quiet = was.clone();
        quiet.local_modes.remove(LocalModes::ECHO);
        tcsetattr(&stdin, OptionalActions::Now, &quiet).ok()?;
        Some(NoEcho(was))
    }
}

impl Drop for NoEcho {
    // ponytail: Ctrl-C while it waits kills the process before this runs, leaving echo off in that terminal until
    // `stty echo`; a signal handler would need more than this tool's size warrants
    fn drop(&mut self) {
        let _ = rustix::termios::tcsetattr(std::io::stdin(), rustix::termios::OptionalActions::Now, &self.0);
    }
}

/// One line of stdin, to its newline (a key typed at a terminal needs no Ctrl-D), not shown at a terminal. Read
/// straight from the file descriptor into a buffer sized once and wiped when dropped: std's stdin would keep a copy
/// in its process-long buffer. Returns the buffer and the line's length.
fn key_line() -> Result<(Zeroizing<Vec<u8>>, usize), Fail> {
    let stdin = std::io::stdin();
    let quiet = NoEcho::start();
    if quiet.is_some() {
        eprintln!("mezzotint-cli: type the passphrase or recovery key, then Enter (it isn't shown)");
    }
    let mut buf = Zeroizing::new(vec![0u8; MAX_KEY_LINE]);
    let mut len = 0;
    loop {
        if len == buf.len() {
            return Err(Fail::Failed("the key line is too long".into()));
        }
        match rustix::io::read(&stdin, &mut buf[len..]) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(i) = buf[len..len + n].iter().position(|&b| b == b'\n') {
                    len += i;
                    break;
                }
                len += n;
            }
            Err(rustix::io::Errno::INTR) => {}
            Err(_) => return Err(Fail::Failed("stdin didn't read".into())),
        }
    }
    if quiet.is_some() {
        // the Enter wasn't echoed either
        eprintln!();
    }
    Ok((buf, len))
}

/// The first line of stdin: the key text, else the passphrase when the library has one. Neither is ever echoed.
fn key_from_stdin(data: &Path) -> Result<Key, Fail> {
    let (raw, len) = key_line()?;
    let line = raw[..len].strip_suffix(b"\r").unwrap_or(&raw[..len]);
    let line = std::str::from_utf8(line).map_err(|_| Fail::Failed("the key line on stdin isn't text".into()))?;
    if line.is_empty() {
        return Err(Fail::Failed("no key on stdin".into()));
    }
    if let Ok(k) = Key::parse(line) {
        return Ok(k);
    }
    if passphrase::has_passphrase(&data.join(OWN_DIR)) {
        return Ok(passphrase::unlock(data, line)?);
    }
    Err(Fail::Failed(
        "stdin held no recovery key, and this library has no passphrase".into(),
    ))
}

/// A gallery by folder name, else by title.
fn find<'a>(galleries: &'a [GallerySummary], wanted: &str) -> Result<&'a GallerySummary, Fail> {
    galleries
        .iter()
        .find(|g| g.name == wanted)
        .or_else(|| galleries.iter().find(|g| g.title == wanted))
        .ok_or_else(|| Fail::Failed(format!("no gallery {wanted}")))
}

fn listing(galleries: &[GallerySummary]) -> Out {
    let mut text = String::new();
    for g in galleries {
        let _ = writeln!(text, "{}\t{} pictures\t{}", g.title, g.count, size_label(g.bytes));
    }
    let rows: Vec<Value> = galleries
        .iter()
        .map(|g| json!({ "name": g.name, "title": g.title, "pictures": g.count, "bytes": g.bytes }))
        .collect();
    done(text, json!({ "galleries": rows }))
}

fn show(lib: &OpenLibrary, wanted: &str) -> Result<Out, Fail> {
    let galleries = lib.galleries()?;
    let g = find(&galleries, wanted)?;
    let pictures = lib.pictures(&g.name)?;
    let mut text = String::new();
    for p in &pictures {
        let dims = match (p.width, p.height) {
            (Some(w), Some(h)) => format!("{w}x{h}"),
            _ => "?".to_string(),
        };
        let star = if p.starred { " starred" } else { "" };
        let _ = writeln!(text, "{}\t{dims}\t{}{star}", p.file, size_label(p.bytes));
    }
    let rows: Vec<Value> = pictures
        .iter()
        .map(
            |p| json!({ "file": p.file, "width": p.width, "height": p.height, "bytes": p.bytes, "starred": p.starred }),
        )
        .collect();
    Ok(done(text, json!({ "gallery": g.name, "pictures": rows })))
}

/// Through the grids' own evaluator (`galleries_matching` / `pictures_matching`); a query that doesn't parse is
/// the caller's mistake.
fn search(lib: &OpenLibrary, text: &str, pictures: bool) -> Result<Out, Fail> {
    let q = crate::query::parse(text).map_err(|e| usage(e.to_string()))?;
    let now = jiff::ZonedDateTime::now();
    if pictures {
        let found = lib.pictures_matching(&PictureScope::Library, &q, &now)?;
        let text = found
            .iter()
            .flat_map(|(g, f)| [g.as_str(), "\t", f.as_str(), "\n"])
            .collect();
        let rows: Vec<Value> = found.iter().map(|(g, f)| json!({ "gallery": g, "file": f })).collect();
        return Ok(done(text, json!({ "pictures": rows })));
    }
    let matching = lib.galleries_matching(&q, &now)?;
    let mut galleries = lib.galleries()?;
    galleries.retain(|g| matching.contains(&g.name));
    Ok(listing(&galleries))
}

/// The library's lock, for a write: another Mezzotint holding it is `Busy`. Taken only once the key opened it.
fn lock(lib: &OpenLibrary) -> Result<Option<std::fs::File>, Fail> {
    instance::lock_library(&lib.paths().data_dir).map_err(|_| Fail::Busy)
}

/// One `Edit::Tags` through `OpenLibrary::apply`, as the window's tag editor writes.
fn tag(lib: &OpenLibrary, names: &[&str], a: &Args) -> Result<Out, Fail> {
    let _held = lock(lib)?;
    let galleries = lib.galleries()?;
    let chosen = names
        .iter()
        .map(|n| find(&galleries, n))
        .collect::<Result<Vec<_>, _>>()?;
    let add = split_tags(a.add.as_deref().unwrap_or_default());
    let remove = split_tags(a.remove.as_deref().unwrap_or_default());
    let items = chosen
        .iter()
        .map(|g| {
            let kept = g.tags.iter().filter(|t| !remove.contains(t)).chain(&add);
            (g.name.clone(), clean_tags(kept.map(String::as_str)))
        })
        .collect();
    let now_ms = u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap_or_default();
    if let Some(e) = lib.apply(&Edit::Tags(items), now_ms)?.stopped {
        return Err(e.into());
    }
    let after = lib.galleries()?;
    let mut text = String::new();
    let mut rows = Vec::new();
    for g in chosen {
        let tags = &find(&after, &g.name)?.tags;
        let _ = writeln!(text, "{}\t{}", g.name, tags.join(", "));
        rows.push(json!({ "gallery": g.name, "tags": tags }));
    }
    Ok(done(text, json!({ "tagged": rows })))
}

/// The window's exporter, as folders; it only reads the library, so it works beside a running Mezzotint.
fn export(lib: &OpenLibrary, names: &[&str], to: &Path) -> Result<Out, Fail> {
    let galleries = lib.galleries()?;
    let chosen = names
        .iter()
        .map(|n| find(&galleries, n))
        .collect::<Result<Vec<_>, _>>()?;
    let mut text = String::new();
    let mut rows = Vec::new();
    for g in chosen {
        let made = lib.export(&g.name, to, Format::Folder, false, &Progress::default())?;
        let files = lib.pictures(&g.name)?.len();
        let _ = writeln!(text, "{}\t{files} pictures\t{}", g.name, made.display());
        rows.push(json!({ "gallery": g.name, "files": files }));
    }
    Ok(done(text, json!({ "exported": rows })))
}

/// Hands the addresses to the running Mezzotint; with none running, downloads them here under the library's lock.
fn download(a: &Args, words: &[&str]) -> Result<Out, Fail> {
    let words: Vec<String> = words.iter().map(|w| (*w).to_string()).collect();
    let mut arrival = parse_args(&words);
    // a picture file opens only in the window, from its own command line: here it is dropped and counted
    if arrival.open.take().is_some() {
        arrival.ignored += 1;
    }
    if arrival.addresses.is_empty() {
        return Err(usage(format!("no http or https address ({} ignored)", arrival.ignored)));
    }
    let env = |k: &str| std::env::var(k).ok();
    match instance::runtime_dir(&env) {
        Ok(dir) => match instance::hand_off(&dir, &arrival.addresses) {
            HandOff::Delivered => {
                // what one message carries: the rest didn't fit and weren't sent
                let n = instance::message(&arrival.addresses).1;
                let ignored = arrival.ignored + arrival.addresses.len() - n;
                let text = format!(
                    "{n} handed to the running Mezzotint, which downloads into the library it has open: confirm them there ({ignored} ignored)\n"
                );
                return Ok(done(text, json!({ "handedOff": n, "ignored": ignored })));
            }
            HandOff::NoAnswer => {
                return Err(Fail::Failed(
                    "Mezzotint is already running but didn't answer; close it and try again".into(),
                ));
            }
            HandOff::NotRunning => {}
        },
        // no socket folder: the library's lock still keeps this from being a second engine on it
        Err(e) => eprintln!("mezzotint-cli: no running Mezzotint can be reached: {e}"),
    }
    let lib = Arc::new(open(a, data_dir(a)?)?);
    let _held = lock(&lib)?;
    // read before the engine starts: a paused engine holds its queue, so waiting for it would never end
    if own_prefs::read(&lib)?.pause_all {
        return Err(Fail::Paused);
    }
    let engine_env: Env = Arc::new(|k: &str| std::env::var(k).ok());
    let dl = Downloads::start(lib, &engine_env)?;
    let added = dl.add(&arrival.addresses);
    if dl.outside_hours() {
        eprintln!("mezzotint-cli: waiting for the download hours set in Mezzotint");
    }
    // ponytail: waits as long as the downloads take, the hours too; Ctrl-C ends it and the next run carries on
    while !dl.wait_idle(Duration::from_secs(60)) {}
    let jobs = dl.snapshot();
    dl.shutdown();
    let mut ok = true;
    let mut text = String::new();
    let mut rows = Vec::new();
    for (address, added) in arrival.addresses.iter().zip(added) {
        let job = added.map(|added| jobs.iter().find(|j| j.id == added.id).cloned());
        let (status, pictures, failed, why) = match job {
            Err(why) => ("failed", 0, 0, Some(why)),
            Ok(None) => ("failed", 0, 0, Some("it was let go before it ended".into())),
            Ok(Some(j)) => {
                let status = match j.status {
                    JobStatus::Done => "done",
                    JobStatus::Failed => "failed",
                    // a big download waits for a yes in the window; the CLI never gives it
                    JobStatus::Stopped if j.confirm.is_some() => "confirm",
                    JobStatus::Stopped => "stopped",
                    JobStatus::Queued | JobStatus::Running => "waiting",
                };
                // the job's own error (never a cookie or a key), else what its status means
                let why = j.error.or_else(|| {
                    Some(match status {
                        "confirm" => "a big download: Mezzotint asks for a yes first".into(),
                        "stopped" => "stopped".into(),
                        "waiting" => "not started when the run ended".into(),
                        _ => return None,
                    })
                });
                (status, j.counts.saved, j.counts.failed, why)
            }
        };
        ok &= status == "done";
        let tab = why.as_ref().map_or_else(String::new, |w| format!("\t{w}"));
        let _ = writeln!(text, "{address}\t{status}\t{pictures} saved\t{failed} failed{tab}");
        rows.push(
            json!({ "address": address, "status": status, "pictures": pictures, "failed": failed, "reason": why }),
        );
    }
    Ok(Out {
        text,
        json: json!({ "jobs": rows, "ignored": arrival.ignored }),
        ok,
    })
}
