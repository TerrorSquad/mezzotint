//! The sandbox (ADR 0023): one wasmtime engine, components checked at load against only the interfaces we offer,
//! and each call in a fresh `Store` bounded by a deadline, a memory cap and a stack cap.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use wasmtime::component::{Component, HasSelf, InstancePre, Linker};
use wasmtime::{Config, Engine, ResourceLimiter, Store, Trap, UpdateDeadline};

use crate::manifest::{self, Manifest, ManifestError, Undeclared};
use crate::permission::{self, Permission};

mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "plugin-decoder",
    });
}

pub use bindings::exports::stillroom::plugin::decoder::Image;
pub use bindings::exports::stillroom::plugin::importer::{NewGallery, PictureFrom};
pub use bindings::exports::stillroom::plugin::picture_action::Target;
use bindings::exports::stillroom::plugin::{decoder, exporter, importer, picture_action, site};
pub use bindings::stillroom::plugin::library::{GalleryInfo, PictureInfo};
pub use bindings::stillroom::plugin::types::{Error, Gallery, Picture};
use bindings::stillroom::plugin::{r#export, r#import, library, net, pictures, types, write};
pub use r#import::Entry;
pub use net::{FetchKind, NetError, Page as NetPage};
pub use site::{Fetched as SiteFetched, GalleryAnswer, Page as SitePage, PageRequest, PictureRef, SiteAnswer};

/// How often the ticker bumps the epoch while a call runs: the grain of every deadline.
pub const TICK: Duration = Duration::from_millis(50);
/// A site plugin's deadline per `read` (ADR 0025).
pub const SITE_DEADLINE: Duration = Duration::from_secs(30);
/// A picture action's deadline.
pub const ACTION_DEADLINE: Duration = Duration::from_secs(30);
/// A decoder's deadline, per call (a probe or a decode).
pub const DECODE_DEADLINE: Duration = Duration::from_secs(30);
/// An importer's or exporter's deadline: they read many pictures.
pub const BULK_DEADLINE: Duration = Duration::from_mins(10);
/// Linear memory per call (owner answer: room for an upscale of a large picture).
pub const MEMORY_CAP: usize = 512 << 20;
/// The wasm stack.
pub const STACK_CAP: usize = 1 << 20;
/// Table elements per call.
pub const TABLE_ELEMENTS: usize = 10_000;
/// Core instances per call. A component made by `wasm-tools component new` holds its module plus small shim and
/// fixup modules for the imports that pass lists, so one isn't enough; this bounds them all the same.
pub const INSTANCES: usize = 8;
/// Tables per call: the module's own and the shim's.
pub const TABLES: usize = 4;
/// Linear memories per call.
pub const MEMORIES: usize = 1;

/// The bounds of one call. `Limits::default()` is the shipped one; tests shrink the deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub deadline: Duration,
    pub memory: usize,
}

impl Limits {
    /// The bounds for a hook: a picture action gets 30 s, an importer or exporter 10 min.
    #[must_use]
    pub fn for_hook(hook: Hook) -> Limits {
        let deadline = match hook {
            Hook::PictureAction => ACTION_DEADLINE,
            Hook::Site => SITE_DEADLINE,
            Hook::Importer | Hook::Exporter => BULK_DEADLINE,
            Hook::Decoder => DECODE_DEADLINE,
        };
        Limits {
            deadline,
            memory: MEMORY_CAP,
        }
    }
}

/// The hooks a plugin may export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hook {
    PictureAction,
    Importer,
    Exporter,
    /// M25: a picture's bytes to RGBA.
    Decoder,
    Site,
}

impl Hook {
    pub const ALL: [Hook; 5] = [
        Hook::PictureAction,
        Hook::Importer,
        Hook::Exporter,
        Hook::Decoder,
        Hook::Site,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Hook::PictureAction => "picture-action",
            Hook::Importer => "importer",
            Hook::Exporter => "exporter",
            Hook::Decoder => "decoder",
            Hook::Site => "site",
        }
    }
}

/// One call into a plugin.
#[derive(Clone, Debug)]
pub enum Call {
    PictureAction {
        action: String,
        target: Target,
    },
    Importer {
        importer: String,
    },
    Exporter {
        exporter: String,
        galleries: Vec<Gallery>,
    },
    /// Whether the decoder `format` reads a picture starting with `head`.
    Probe {
        format: String,
        head: Vec<u8>,
    },
    /// The picture's pixels from the decoder `format`.
    Decode {
        format: String,
        bytes: Vec<u8>,
        max_side: Option<u32>,
    },
    /// One round of a site read: the manifest's site id, the address and the pages the last answer asked for.
    Site {
        site: String,
        address: String,
        pages: Vec<SitePage>,
    },
}

impl Call {
    #[must_use]
    pub fn hook(&self) -> Hook {
        match self {
            Call::PictureAction { .. } => Hook::PictureAction,
            Call::Importer { .. } => Hook::Importer,
            Call::Exporter { .. } => Hook::Exporter,
            Call::Probe { .. } | Call::Decode { .. } => Hook::Decoder,
            Call::Site { .. } => Hook::Site,
        }
    }
}

/// What a call returned when it ended cleanly.
#[derive(Clone, Debug)]
pub enum Returned {
    Done,
    Galleries(Vec<NewGallery>),
    /// A probe's answer.
    Probed(bool),
    /// A decode's pixels, unchecked: the caller holds them to its caps before building anything.
    Image(Image),
    Site(SiteAnswer),
}

/// Why a component was refused at load (install). Nothing from inside the component but an interface name.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("this isn't a Mezzotint plugin (no stillroom-plugin section)")]
    NoManifest,
    #[error("the file isn't a WebAssembly component")]
    NotComponent,
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error(transparent)]
    Import(#[from] Undeclared),
    /// A hook in a version this build doesn't know.
    #[error("made for a newer Mezzotint (it offers {0})")]
    NewerHook(String),
    #[error("the plugin doesn't load: {0}")]
    Compile(String),
}

/// Why a call ended without a result. Its collected writes are dropped.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CallError {
    #[error("the plugin doesn't offer that")]
    NoHook,
    #[error("the plugin took too long")]
    Deadline,
    #[error("the plugin was stopped")]
    Stopped,
    #[error("the plugin asked for more memory than it may have")]
    Memory,
    #[error("the plugin ran out of stack")]
    Stack,
    #[error("the plugin failed")]
    Trap,
    /// The hook's own error: shown in the window, never logged.
    #[error("the plugin said: {0}")]
    Plugin(String),
}

/// What a plugin can reach through the interfaces it imports, once the permission is granted. The host's library
/// side (M24 Task 5) implements it; every method left alone refuses. A plugin never gets a trap for an ungranted or
/// unimplemented capability, only `Error::Denied`.
#[allow(unused_variables, clippy::missing_errors_doc)]
pub trait Capabilities: Send {
    fn galleries(&mut self, query: String) -> Result<Vec<GalleryInfo>, Error> {
        Err(Error::Denied)
    }
    fn describe_gallery(&mut self, handle: Gallery) -> Result<GalleryInfo, Error> {
        Err(Error::Denied)
    }
    fn describe_picture(&mut self, handle: Picture) -> Result<PictureInfo, Error> {
        Err(Error::Denied)
    }
    fn pictures(&mut self, handle: Gallery) -> Result<Vec<PictureInfo>, Error> {
        Err(Error::Denied)
    }
    fn read_picture(&mut self, handle: Picture) -> Result<Vec<u8>, Error> {
        Err(Error::Denied)
    }
    fn set_tags(&mut self, handle: Gallery, tags: Vec<String>) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn set_picture_tags(&mut self, handle: Picture, tags: Vec<String>) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn set_note(&mut self, handle: Gallery, note: String) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn set_title(&mut self, handle: Gallery, title: String) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn add_to_collection(&mut self, handle: Gallery, collection: String) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn rate(&mut self, handle: Picture, stars: u8) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn add_picture(&mut self, handle: Gallery, bytes: Vec<u8>, name_hint: String) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn new_gallery(&mut self, title: String) -> Result<Gallery, Error> {
        Err(Error::Denied)
    }
    fn export_write(&mut self, name: String, bytes: Vec<u8>) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn import_entries(&mut self) -> Result<Vec<Entry>, Error> {
        Err(Error::Denied)
    }
    fn import_read(&mut self, name: String) -> Result<Vec<u8>, Error> {
        Err(Error::Denied)
    }
    fn net_get(&mut self, url: String, kind: FetchKind) -> Result<NetPage, NetError> {
        Err(NetError::Denied)
    }
}

/// Reaches nothing: every capability refuses.
pub struct Nothing;
impl Capabilities for Nothing {}

/// Shared by the runtime and its ticker: how many calls run, and the stop generation.
struct Shared {
    running: Mutex<usize>,
    wake: Condvar,
    stops: AtomicU64,
    alive: AtomicUsize,
}

/// The engine every plugin compiles on. Dropping it ends the ticker thread.
pub struct Runtime {
    engine: Engine,
    linker: Linker<State>,
    shared: Arc<Shared>,
}

impl Runtime {
    /// The engine: component model, epoch interruption, a 1 MiB wasm stack, no WASI and no compiled cache.
    pub fn new() -> Result<Runtime, LoadError> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.epoch_interruption(true);
        config.max_wasm_stack(STACK_CAP);
        let engine = Engine::new(&config).map_err(|e| LoadError::Compile(e.to_string()))?;
        let mut linker = Linker::<State>::new(&engine);
        bindings::PluginDecoder::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s)
            .map_err(|e| LoadError::Compile(e.to_string()))?;
        let shared = Arc::new(Shared {
            running: Mutex::new(0),
            wake: Condvar::new(),
            stops: AtomicU64::new(0),
            alive: AtomicUsize::new(1),
        });
        let ticker = Arc::clone(&shared);
        let tick_engine = engine.clone();
        // A host thread with real time: it bounds a sandbox, not the UI. It sleeps on the condvar while no call runs.
        thread::Builder::new()
            .name("plugin-epoch".into())
            .spawn(move || tick(&ticker, &tick_engine))
            .map_err(|e| LoadError::Compile(e.to_string()))?;
        Ok(Runtime { engine, linker, shared })
    }

    /// Reads the manifest, compiles the component and checks every import against what we offer and what the
    /// manifest declares. Bad input is an error, never a panic.
    pub fn load(&self, bytes: &[u8]) -> Result<Loaded, LoadError> {
        let manifest = Manifest::parse(manifest_section(bytes)?)?;
        let component = Component::new(&self.engine, bytes).map_err(|e| LoadError::Compile(e.to_string()))?;
        let ty = component.component_type();
        let imports: Vec<String> = ty.imports(&self.engine).map(|(name, _)| name.to_owned()).collect();
        let names: Vec<&str> = imports.iter().map(String::as_str).collect();
        manifest.imports_allowed(&names)?;
        for (name, _) in ty.exports(&self.engine) {
            let ours = Hook::ALL.into_iter().any(|h| permission::qualified(h.as_str()) == name);
            if !ours && name.starts_with(&format!("{}/", permission::PACKAGE)) {
                return Err(LoadError::NewerHook(name.to_owned()));
            }
        }
        // The linker defines only our interfaces: anything else the component imports fails here.
        let pre = self
            .linker
            .instantiate_pre(&component)
            .map_err(|e| LoadError::Compile(e.to_string()))?;
        let action = picture_action::GuestIndices::new(&pre).ok();
        let importer = importer::GuestIndices::new(&pre).ok();
        let exporter = exporter::GuestIndices::new(&pre).ok();
        let decoder = decoder::GuestIndices::new(&pre).ok();
        let site = site::GuestIndices::new(&pre).ok();
        Ok(Loaded {
            manifest,
            pre,
            action,
            importer,
            exporter,
            decoder,
            site,
            shared: Arc::clone(&self.shared),
        })
    }

    /// How many calls run now.
    #[must_use]
    pub fn running(&self) -> usize {
        *self.shared.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many stops there have been: a call that sees it change while it runs was stopped.
    #[must_use]
    pub fn stops(&self) -> u64 {
        self.shared.stops.load(Ordering::SeqCst)
    }

    /// Stops every running call at once: lock, cover, panic, Cancel. A stopped call returns `CallError::Stopped`.
    pub fn stop_all(&self) {
        self.shared.stops.fetch_add(1, Ordering::SeqCst);
        self.engine.increment_epoch();
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.shared.alive.store(0, Ordering::SeqCst);
        self.shared.wake.notify_all();
    }
}

fn tick(shared: &Shared, engine: &Engine) {
    loop {
        {
            let mut running = shared.running.lock().unwrap_or_else(PoisonError::into_inner);
            while *running == 0 && shared.alive.load(Ordering::SeqCst) != 0 {
                running = shared.wake.wait(running).unwrap_or_else(PoisonError::into_inner);
            }
        }
        if shared.alive.load(Ordering::SeqCst) == 0 {
            return;
        }
        engine.increment_epoch();
        thread::sleep(TICK);
    }
}

/// A component's manifest alone, read without compiling it: what the Plugins screen names an installed plugin by.
///
/// # Errors
/// When the bytes aren't a component or carry no readable manifest.
pub fn read_manifest(bytes: &[u8]) -> Result<Manifest, LoadError> {
    Ok(Manifest::parse(manifest_section(bytes)?)?)
}

/// The `stillroom-plugin` custom section of a component (top level only).
fn manifest_section(bytes: &[u8]) -> Result<&[u8], LoadError> {
    use wasmparser::{Encoding, Parser, Payload};
    let mut found = None;
    // parse_all walks nested modules and components too: each opens with a Version and closes with an End.
    let mut depth = 0usize;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(|_| LoadError::NotComponent)? {
            Payload::Version { encoding, .. } => {
                if depth == 0 && encoding != Encoding::Component {
                    return Err(LoadError::NotComponent);
                }
                depth += 1;
            }
            Payload::End(_) => depth = depth.saturating_sub(1),
            Payload::CustomSection(c) if depth == 1 && c.name() == manifest::SECTION => {
                found.get_or_insert(c.data());
            }
            _ => {}
        }
    }
    found.ok_or(LoadError::NoManifest)
}

/// A compiled plugin, kept in memory per open library (never on disk: `Component::deserialize` is `unsafe`).
pub struct Loaded {
    manifest: Manifest,
    pre: InstancePre<State>,
    action: Option<picture_action::GuestIndices>,
    importer: Option<importer::GuestIndices>,
    exporter: Option<exporter::GuestIndices>,
    decoder: Option<decoder::GuestIndices>,
    site: Option<site::GuestIndices>,
    shared: Arc<Shared>,
}

impl Loaded {
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Whether the plugin exports `hook`.
    #[must_use]
    pub fn offers(&self, hook: Hook) -> bool {
        match hook {
            Hook::PictureAction => self.action.is_some(),
            Hook::Importer => self.importer.is_some(),
            Hook::Exporter => self.exporter.is_some(),
            Hook::Decoder => self.decoder.is_some(),
            Hook::Site => self.site.is_some(),
        }
    }

    /// One call in a fresh store and instance: nothing survives it. Blocking; run it off the UI thread.
    pub fn call(
        &self,
        call: Call,
        grants: &BTreeSet<Permission>,
        caps: Box<dyn Capabilities>,
        limits: Limits,
    ) -> Result<Returned, CallError> {
        if !self.offers(call.hook()) {
            return Err(CallError::NoHook);
        }
        let state = State {
            grants: grants.clone(),
            caps,
            limiter: Limiter { memory: limits.memory },
        };
        let mut store = Store::new(self.pre.engine(), state);
        store.limiter(|s| &mut s.limiter);
        let stops_at_start = self.shared.stops.load(Ordering::SeqCst);
        let shared = Arc::clone(&self.shared);
        let ends = Instant::now() + limits.deadline;
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(move |_| {
            if shared.stops.load(Ordering::SeqCst) != stops_at_start {
                return Err(wasmtime::Error::new(Ended::Stopped));
            }
            if Instant::now() >= ends {
                return Err(wasmtime::Error::new(Ended::Deadline));
            }
            Ok(UpdateDeadline::Continue(1))
        });
        let _running = Running::start(&self.shared);
        // A stop that landed before this call began still counts for the libraries that asked for it; a call starts
        // only when the host lets it, so here only stops during the call matter.
        let result = self.run(&mut store, call);
        match result {
            Ok(r) => r,
            Err(e) => Err(classify(&e)),
        }
    }

    fn run(&self, store: &mut Store<State>, call: Call) -> wasmtime::Result<Result<Returned, CallError>> {
        let instance = self.pre.instantiate(&mut *store)?;
        let said = |r: Result<(), String>| r.map(|()| Returned::Done).map_err(CallError::Plugin);
        Ok(match call {
            Call::PictureAction { action, target } => {
                let guest = self.action.as_ref().ok_or_else(|| wasmtime::format_err!("no hook"))?;
                said(
                    guest
                        .load(&mut *store, &instance)?
                        .call_run(&mut *store, &action, &target)?,
                )
            }
            Call::Importer { importer } => {
                let guest = self.importer.as_ref().ok_or_else(|| wasmtime::format_err!("no hook"))?;
                guest
                    .load(&mut *store, &instance)?
                    .call_run(&mut *store, &importer)?
                    .map(Returned::Galleries)
                    .map_err(CallError::Plugin)
            }
            Call::Exporter { exporter, galleries } => {
                let guest = self.exporter.as_ref().ok_or_else(|| wasmtime::format_err!("no hook"))?;
                said(
                    guest
                        .load(&mut *store, &instance)?
                        .call_run(&mut *store, &exporter, &galleries)?,
                )
            }
            Call::Probe { format, head } => {
                let guest = self.decoder.as_ref().ok_or_else(|| wasmtime::format_err!("no hook"))?;
                Ok(Returned::Probed(guest.load(&mut *store, &instance)?.call_probe(
                    &mut *store,
                    &format,
                    &head,
                )?))
            }
            Call::Decode {
                format,
                bytes,
                max_side,
            } => {
                let guest = self.decoder.as_ref().ok_or_else(|| wasmtime::format_err!("no hook"))?;
                guest
                    .load(&mut *store, &instance)?
                    .call_decode(&mut *store, &format, &bytes, max_side)?
                    .map(Returned::Image)
                    .map_err(CallError::Plugin)
            }
            Call::Site { site, address, pages } => {
                let guest = self.site.as_ref().ok_or_else(|| wasmtime::format_err!("no hook"))?;
                guest
                    .load(&mut *store, &instance)?
                    .call_read(&mut *store, &site, &address, &pages)?
                    .map(Returned::Site)
                    .map_err(CallError::Plugin)
            }
        })
    }
}

/// How the epoch callback or the limiter ended a call.
#[derive(Debug, thiserror::Error)]
enum Ended {
    #[error("deadline")]
    Deadline,
    #[error("stopped")]
    Stopped,
    #[error("memory")]
    Memory,
}

fn classify(e: &wasmtime::Error) -> CallError {
    if let Some(ended) = e.downcast_ref::<Ended>() {
        return match ended {
            Ended::Deadline => CallError::Deadline,
            Ended::Stopped => CallError::Stopped,
            Ended::Memory => CallError::Memory,
        };
    }
    match e.downcast_ref::<Trap>() {
        Some(Trap::StackOverflow) => CallError::Stack,
        _ => CallError::Trap,
    }
}

/// Counts a running call for the ticker while it lives.
struct Running<'a>(&'a Shared);

impl<'a> Running<'a> {
    fn start(shared: &'a Shared) -> Running<'a> {
        *shared.running.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        shared.wake.notify_all();
        Running(shared)
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        *self.0.running.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
    }
}

/// The caps of one store. Growing past the memory cap ends the call (not a failed `memory.grow` the plugin could
/// carry on from), so the owner sees why.
struct Limiter {
    memory: usize,
}

impl ResourceLimiter for Limiter {
    fn memory_growing(&mut self, _current: usize, desired: usize, _maximum: Option<usize>) -> wasmtime::Result<bool> {
        if desired > self.memory {
            return Err(wasmtime::Error::new(Ended::Memory));
        }
        Ok(true)
    }

    fn table_growing(&mut self, _current: usize, desired: usize, _maximum: Option<usize>) -> wasmtime::Result<bool> {
        Ok(desired <= TABLE_ELEMENTS)
    }

    fn instances(&self) -> usize {
        INSTANCES
    }

    fn tables(&self) -> usize {
        TABLES
    }

    fn memories(&self) -> usize {
        MEMORIES
    }
}

/// One call's store data: what was granted and what it can reach.
struct State {
    grants: BTreeSet<Permission>,
    caps: Box<dyn Capabilities>,
    limiter: Limiter,
}

impl State {
    fn granted(&self, p: Permission) -> Result<(), Error> {
        if self.grants.contains(&p) {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }
}

impl types::Host for State {}

impl library::Host for State {
    fn galleries(&mut self, query: String) -> Result<Vec<GalleryInfo>, Error> {
        self.granted(Permission::LibraryRead)?;
        self.caps.galleries(query)
    }
    fn describe_gallery(&mut self, handle: Gallery) -> Result<GalleryInfo, Error> {
        self.granted(Permission::LibraryRead)?;
        self.caps.describe_gallery(handle)
    }
    fn describe_picture(&mut self, handle: Picture) -> Result<PictureInfo, Error> {
        self.granted(Permission::LibraryRead)?;
        self.caps.describe_picture(handle)
    }
    fn pictures(&mut self, handle: Gallery) -> Result<Vec<PictureInfo>, Error> {
        self.granted(Permission::LibraryRead)?;
        self.caps.pictures(handle)
    }
}

impl pictures::Host for State {
    fn read(&mut self, handle: Picture) -> Result<Vec<u8>, Error> {
        self.granted(Permission::PicturesRead)?;
        self.caps.read_picture(handle)
    }
}

impl write::Host for State {
    fn set_tags(&mut self, handle: Gallery, tags: Vec<String>) -> Result<(), Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.set_tags(handle, tags)
    }
    fn set_picture_tags(&mut self, handle: Picture, tags: Vec<String>) -> Result<(), Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.set_picture_tags(handle, tags)
    }
    fn set_note(&mut self, handle: Gallery, note: String) -> Result<(), Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.set_note(handle, note)
    }
    fn set_title(&mut self, handle: Gallery, title: String) -> Result<(), Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.set_title(handle, title)
    }
    fn add_to_collection(&mut self, handle: Gallery, collection: String) -> Result<(), Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.add_to_collection(handle, collection)
    }
    fn rate(&mut self, handle: Picture, stars: u8) -> Result<(), Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.rate(handle, stars)
    }
    fn add_picture(&mut self, handle: Gallery, bytes: Vec<u8>, name_hint: String) -> Result<(), Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.add_picture(handle, bytes, name_hint)
    }
    fn new_gallery(&mut self, title: String) -> Result<Gallery, Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.new_gallery(title)
    }
}

impl r#export::Host for State {
    fn write(&mut self, name: String, bytes: Vec<u8>) -> Result<(), Error> {
        self.granted(Permission::FilesExport)?;
        self.caps.export_write(name, bytes)
    }
}

impl r#import::Host for State {
    fn entries(&mut self) -> Result<Vec<Entry>, Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.import_entries()
    }
    fn read(&mut self, name: String) -> Result<Vec<u8>, Error> {
        self.granted(Permission::LibraryWrite)?;
        self.caps.import_read(name)
    }
}

impl net::Host for State {
    fn get(&mut self, url: String, kind: FetchKind) -> Result<NetPage, NetError> {
        if !self.grants.contains(&Permission::Net) {
            return Err(NetError::Denied);
        }
        self.caps.net_get(url, kind)
    }
}
