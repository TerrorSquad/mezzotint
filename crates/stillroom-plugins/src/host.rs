//! `PluginHost` (ADR 0023): the sync API the window uses, one per open library. It checks a plugin is installed,
//! on and undamaged, compiles it once per open (in memory only), hands it handles for its targets, runs one call at
//! a time off the UI thread, and turns the writes it collected into one `Edit` the window applies through
//! `apply_edit` (one call, one undo step). A call that traps, errors or is stopped applies nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use stillroom_core::edits::{Edit, PictureBytes};
use stillroom_core::import::{MAX_PICTURE_BYTES, picture_mime};
use stillroom_core::library::OpenLibrary;

use stillroom_core::download::Stop;
use stillroom_core::download::StopWhy;
use stillroom_core::download::net::HostGrants;
use stillroom_core::download::queue::Downloads;

use crate::caps::{ExportSink, ImportSource, LibraryCaps, NetCaps};
use crate::grants::{GrantsError, Installed};
use crate::manifest::AppliesTo;
use crate::manifest::Manifest;
use crate::permission::Permission;
use crate::runtime::{Call, CallError, Limits, LoadError, Loaded, PictureFrom, Returned, Runtime, Target};
use std::collections::BTreeSet;

/// What a picture action runs on: pictures as (gallery, file), or galleries by folder name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum On {
    Pictures(Vec<(String, String)>),
    Galleries(Vec<String>),
}

/// One run of a plugin the window asks for.
#[derive(Clone, Debug)]
pub enum Run {
    /// One of the manifest's actions.
    Action { action: String, on: On },
    /// One of the manifest's importers on the source the owner picked.
    Import {
        importer: String,
        source: std::path::PathBuf,
    },
    /// One of the manifest's exporters, over these galleries (folder names), into the folder the owner picked.
    Export {
        exporter: String,
        galleries: Vec<String>,
        dest: std::path::PathBuf,
    },
}

/// Why a run gave no edit. Shown in the window; nothing a plugin returns is logged.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// Locked, covered, converting: the host was told to refuse.
    #[error("{0}")]
    Refused(String),
    #[error("that plugin isn't installed")]
    NotInstalled,
    #[error("that plugin is off")]
    Off,
    #[error("Damaged, reinstall")]
    Damaged,
    #[error("the plugin doesn't offer that")]
    NoSuch,
    /// A permission the hook needs isn't granted (a decoder without `decode`).
    #[error("the plugin wasn't allowed to do that")]
    NotGranted,
    /// A target out of the plugins' sight: a hidden gallery picked during a reveal.
    #[error("Not for plugins while revealed")]
    NotShown,
    #[error("the picked source can't be read")]
    Source,
    /// An export folder that is inside the library, or isn't a folder.
    #[error("{0}")]
    Destination(String),
    #[error(transparent)]
    Load(#[from] LoadError),
    #[error(transparent)]
    Call(#[from] CallError),
    #[error("the library: {0}")]
    Library(String),
}

impl From<GrantsError> for HostError {
    fn from(e: GrantsError) -> HostError {
        match e {
            GrantsError::NotInstalled(_) => HostError::NotInstalled,
            GrantsError::Damaged => HostError::Damaged,
            e => HostError::Library(e.to_string()),
        }
    }
}

/// An on plugin as the menus see it: its manifest and what it was granted.
#[derive(Clone, Debug)]
pub struct Offered {
    pub plugin: String,
    pub granted: BTreeSet<Permission>,
    pub manifest: Manifest,
}

/// The plugin host of one open library. Dropping it lets go of the library and every compiled plugin.
pub struct PluginHost {
    lib: Arc<OpenLibrary>,
    runtime: Runtime,
    /// Compiled plugins by id and digest (an update compiles again).
    loaded: Mutex<HashMap<(String, String), Arc<Loaded>>>,
    /// Held for a call: one at a time per library, the rest wait their turn.
    one: Mutex<()>,
    refused: Mutex<Option<String>>,
    /// The engine `net` goes through; without one, `net` is denied.
    downloads: Mutex<Option<Arc<Downloads>>>,
    /// The running call's `net` stop signal: `stop_all` ends a request it waits on (a pause, a slow site), which the
    /// sandbox's epoch can't reach while the host is in the call.
    net_stop: Mutex<Option<Stop>>,
}

impl PluginHost {
    /// A host for `lib`, with its own engine.
    ///
    /// # Errors
    /// When the engine can't start.
    pub fn new(lib: Arc<OpenLibrary>) -> Result<PluginHost, LoadError> {
        Ok(PluginHost {
            lib,
            runtime: Runtime::new()?,
            loaded: Mutex::new(HashMap::new()),
            one: Mutex::new(()),
            refused: Mutex::new(None),
            downloads: Mutex::new(None),
            net_stop: Mutex::new(None),
        })
    }

    #[must_use]
    pub fn library(&self) -> &Arc<OpenLibrary> {
        &self.lib
    }

    /// The engine, for checking a picked file at install.
    #[must_use]
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Stops every running call at once (lock, cover, panic, Cancel): it ends `Stopped` and applies nothing.
    pub fn stop_all(&self) {
        self.runtime.stop_all();
        if let Some(s) = &*self.net_stop.lock().unwrap_or_else(PoisonError::into_inner) {
            s.stop(StopWhy::Stop);
        }
    }

    /// The download engine a granted `net` reaches the network through (`None` when it's gone: lock, close).
    pub fn set_downloads(&self, downloads: Option<Arc<Downloads>>) {
        *self.downloads.lock().unwrap_or_else(PoisonError::into_inner) = downloads;
    }

    /// From now on every call is refused without starting, saying `reason` (`None` lets calls run again).
    pub fn refuse(&self, reason: Option<&str>) {
        *self.refused.lock().unwrap_or_else(PoisonError::into_inner) = reason.map(str::to_owned);
    }

    /// Lets go of a plugin's compiled component (after a remove or an update).
    pub fn forget(&self, id: &str) {
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(i, _), _| i != id);
    }

    /// Runs `run` with the shipped limits for its hook. Blocking: call it off the UI thread.
    ///
    /// # Errors
    /// A [`HostError`] saying why nothing is to be applied.
    pub fn call(&self, plugin: &str, run: Run) -> Result<Option<Edit>, HostError> {
        let hook = match run {
            Run::Action { .. } => crate::runtime::Hook::PictureAction,
            Run::Import { .. } => crate::runtime::Hook::Importer,
            Run::Export { .. } => crate::runtime::Hook::Exporter,
        };
        self.call_with(plugin, run, Limits::for_hook(hook))
    }

    /// `call` with the limits given (tests shrink them).
    ///
    /// # Errors
    /// A [`HostError`] saying why nothing is to be applied.
    pub fn call_with(&self, plugin: &str, run: Run, limits: Limits) -> Result<Option<Edit>, HostError> {
        self.check_refused()?;
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        // a refusal that came while this call waited its turn
        self.check_refused()?;
        // a stop from here on (lock, cover, panic, narrowing, Cancel) drops whatever the call collected
        let stops = self.runtime.stops();
        let installed = Installed::read(&self.lib)?;
        let entry = installed.get(plugin).ok_or(HostError::NotInstalled)?;
        if entry.damage.is_some() {
            return Err(HostError::Damaged);
        }
        if !entry.on {
            return Err(HostError::Off);
        }
        let loaded = self.load(plugin, &entry.digest)?;
        let mut caps = LibraryCaps::new(Arc::clone(&self.lib));
        let downloads = self.downloads.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let net_stop = match downloads {
            Some(dl) if entry.granted.contains(&Permission::Net) => {
                // not a download: it waits while everything is paused, never for the hours, and not past the call
                let stop = Stop::held_to_pause();
                let hosts = HostGrants::new(entry.net_hosts.iter().cloned());
                caps = caps.with_net(NetCaps::new(dl, hosts, stop.clone(), limits.deadline));
                Some(stop)
            }
            _ => None,
        };
        *self.net_stop.lock().unwrap_or_else(PoisonError::into_inner) = net_stop;
        let mut source = None;
        let call = match run {
            Run::Action { action, on } => {
                let Some(a) = loaded.manifest().actions.iter().find(|a| a.id == action) else {
                    return Err(HostError::NoSuch);
                };
                let target = match (a.applies_to, on) {
                    (AppliesTo::Pictures, On::Pictures(list)) => {
                        Target::Pictures(self.picture_handles(&mut caps, &list)?)
                    }
                    (AppliesTo::Galleries, On::Galleries(list)) => {
                        Target::Galleries(self.gallery_handles(&mut caps, &list)?)
                    }
                    _ => return Err(HostError::NoSuch),
                };
                Call::PictureAction { action, target }
            }
            Run::Import { importer, source: pick } => {
                if !loaded.manifest().importers.iter().any(|i| i.id == importer) {
                    return Err(HostError::NoSuch);
                }
                let s = Arc::new(ImportSource::open(&pick).map_err(|_| HostError::Source)?);
                caps = caps.importing(Arc::clone(&s));
                source = Some(s);
                Call::Importer { importer }
            }
            Run::Export {
                exporter,
                galleries,
                dest,
            } => {
                if !loaded.manifest().exporters.iter().any(|e| e.id == exporter) {
                    return Err(HostError::NoSuch);
                }
                if !dest.is_dir() {
                    return Err(HostError::Destination("pick a folder to export into".into()));
                }
                // plain copies never land among the library's sealed files
                if self.lib.holds(&dest) {
                    return Err(HostError::Destination(stillroom_core::export::INSIDE_LIBRARY.into()));
                }
                let galleries = self.gallery_handles(&mut caps, &galleries)?;
                caps = caps.exporting(Arc::new(ExportSink::new(dest)));
                Call::Exporter { exporter, galleries }
            }
        };
        let collected = caps.collected();
        let returned = loaded.call(call, &entry.granted, Box::new(caps), limits);
        *self.net_stop.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let returned = returned?;
        // stopped after it returned but before its writes were handed over: still nothing applied
        if self.runtime.stops() != stops {
            return Err(CallError::Stopped.into());
        }
        self.check_refused()?;
        let mut collected = collected.lock().unwrap_or_else(PoisonError::into_inner);
        if let (Returned::Galleries(galleries), Some(source)) = (returned, source) {
            for g in galleries {
                let pictures = pictures_of(&source, g.pictures);
                collected.push_import(&g.title, &g.tags, pictures);
            }
        }
        let collections = self.lib.collections().map_err(|e| HostError::Library(e.to_string()))?;
        Ok(collected.to_edit(&collections))
    }

    /// One decoder call (`Call::Probe` or `Call::Decode`) into an on, undamaged plugin granted `decode`, with the
    /// decoder's limits. It gets no capability: only the bytes in the call. Refused like every call (locked,
    /// covered, converting), one at a time with the library's other calls. Blocking: call it off the UI thread.
    ///
    /// # Errors
    /// A [`HostError`] saying why there is no answer.
    pub fn decoder_call(&self, plugin: &str, call: Call, limits: Limits) -> Result<Returned, HostError> {
        if call.hook() != crate::runtime::Hook::Decoder {
            return Err(HostError::NoSuch);
        }
        self.check_refused()?;
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_refused()?;
        let stops = self.runtime.stops();
        let installed = Installed::read(&self.lib)?;
        let entry = installed.get(plugin).ok_or(HostError::NotInstalled)?;
        if entry.damage.is_some() {
            return Err(HostError::Damaged);
        }
        if !entry.on {
            return Err(HostError::Off);
        }
        if !entry.granted.contains(&Permission::Decode) {
            return Err(HostError::NotGranted);
        }
        let loaded = self.load(plugin, &entry.digest)?;
        let (Call::Probe { format, .. } | Call::Decode { format, .. }) = &call else {
            return Err(HostError::NoSuch);
        };
        if !loaded.manifest().decoders.iter().any(|d| &d.id == format) {
            return Err(HostError::NoSuch);
        }
        let returned = loaded.call(call, &entry.granted, Box::new(crate::runtime::Nothing), limits)?;
        // a stop or a refusal (lock, cover) while it ran: its pixels are dropped
        if self.runtime.stops() != stops {
            return Err(CallError::Stopped.into());
        }
        self.check_refused()?;
        Ok(returned)
    }

    /// One round of a site plugin's read (ADR 0025): the plugin must be on, undamaged and granted `sites.read`, and
    /// the site one of its manifest's. It reaches nothing in the library: only `net`, when granted, to its granted
    /// hosts under the job's `stop`. Blocking: the download engine calls it off its async threads.
    ///
    /// # Errors
    /// A [`HostError`]: refused, off, gone, damaged, or the call's own end.
    pub fn read_site(
        &self,
        plugin: &str,
        call: Call,
        stop: &Stop,
        limits: Limits,
    ) -> Result<crate::runtime::SiteAnswer, HostError> {
        self.check_refused()?;
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_refused()?;
        let stops = self.runtime.stops();
        let installed = Installed::read(&self.lib)?;
        let entry = installed.get(plugin).ok_or(HostError::NotInstalled)?;
        if entry.damage.is_some() {
            return Err(HostError::Damaged);
        }
        if !entry.on || !entry.granted.contains(&Permission::SitesRead) {
            return Err(HostError::Off);
        }
        let loaded = self.load(plugin, &entry.digest)?;
        let Call::Site { site, .. } = &call else {
            return Err(HostError::NoSuch);
        };
        if !loaded.manifest().sites.iter().any(|s| s.id == *site) {
            return Err(HostError::NoSuch);
        }
        // nothing of the library: `net` alone, when granted, on the job's stop
        let mut grants = BTreeSet::new();
        let mut caps = LibraryCaps::new(Arc::clone(&self.lib));
        let downloads = self.downloads.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(dl) = downloads.filter(|_| entry.granted.contains(&Permission::Net)) {
            grants.insert(Permission::Net);
            let hosts = HostGrants::new(entry.net_hosts.iter().cloned());
            caps = caps.with_net(NetCaps::new(dl, hosts, stop.clone(), limits.deadline));
        }
        let returned = loaded.call(call, &grants, Box::new(caps), limits)?;
        if self.runtime.stops() != stops {
            return Err(CallError::Stopped.into());
        }
        self.check_refused()?;
        match returned {
            Returned::Site(a) => Ok(a),
            _ => Err(HostError::NoSuch),
        }
    }

    /// What the on, undamaged plugins offer, with what each was granted: the menus' plugin rows, **Import from** and
    /// **Export to** are made from it. Blocking (it reads `plugins.json` and each component's manifest).
    ///
    /// # Errors
    /// When `plugins.json` can't be read.
    pub fn offered(&self) -> Result<Vec<Offered>, HostError> {
        let installed = Installed::read(&self.lib)?;
        Ok(installed
            .plugins
            .into_iter()
            .filter(|p| p.on && p.damage.is_none())
            .filter_map(|p| {
                let bytes = Installed::bytes(&self.lib, &p.id).ok()?;
                let manifest = crate::runtime::read_manifest(&bytes).ok()?;
                Some(Offered {
                    plugin: p.id,
                    granted: p.granted,
                    manifest,
                })
            })
            .collect())
    }

    fn check_refused(&self) -> Result<(), HostError> {
        match &*self.refused.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(r) => Err(HostError::Refused(r.clone())),
            None => Ok(()),
        }
    }

    fn load(&self, id: &str, digest: &str) -> Result<Arc<Loaded>, HostError> {
        let key = (id.to_owned(), digest.to_owned());
        if let Some(l) = self.loaded.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return Ok(Arc::clone(l));
        }
        let bytes = Installed::bytes(&self.lib, id)?;
        let loaded = Arc::new(self.runtime.load(&bytes)?);
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, Arc::clone(&loaded));
        Ok(loaded)
    }

    fn in_sight(&self, gallery: &str) -> Result<(), HostError> {
        match self.lib.plugin_in_sight(gallery) {
            Ok(true) => Ok(()),
            Ok(false) => Err(HostError::NotShown),
            Err(e) => Err(HostError::Library(e.to_string())),
        }
    }

    fn picture_handles(&self, caps: &mut LibraryCaps, list: &[(String, String)]) -> Result<Vec<u64>, HostError> {
        list.iter()
            .map(|(g, f)| {
                self.in_sight(g)?;
                Ok(caps.picture_handle(g, f))
            })
            .collect()
    }

    fn gallery_handles(&self, caps: &mut LibraryCaps, list: &[String]) -> Result<Vec<u64>, HostError> {
        list.iter()
            .map(|g| {
                self.in_sight(g)?;
                Ok(caps.gallery_handle(g))
            })
            .collect()
    }
}

/// An importer's pictures as bytes: entries read from the source, produced bytes as they are. One that isn't a
/// picture the library takes, or won't read, is left out (the edit skips what doesn't decode too).
fn pictures_of(source: &ImportSource, from: Vec<PictureFrom>) -> Vec<PictureBytes> {
    from.into_iter()
        .filter_map(|p| match p {
            PictureFrom::Entry(name) => source.read(&name).ok(),
            PictureFrom::Bytes(b) => Some(b),
        })
        .filter(|b| b.len() <= MAX_PICTURE_BYTES && picture_mime(b).is_some())
        .map(PictureBytes::new)
        .collect()
}
