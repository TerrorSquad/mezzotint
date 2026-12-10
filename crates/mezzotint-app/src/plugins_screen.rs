//! The Plugins screen (ADR 0023, Galleries › More › **Plugins**, or the palette): the installed plugins, each with
//! its on switch and, opened, every permission it asks for in a plain sentence with **Grant** or **Revoke**, and
//! **Remove** (after asking). **Install from file…** picks a `.wasm` file and shows what it is and what it asks for
//! before anything is written: nothing ticked, and a warning that it isn't signed. A plugin granted `net` reaches
//! only the hosts ticked under **Reach these sites:** (ADR 0025); its detail lists each with **Revoke**, the sites it
//! reads for downloads and the picture formats it reads, and a format an earlier plugin already reads as "also
//! claimed by" (the first installed wins). Its **Directory** tab (`directory_view.rs`) lists the plugin directory's
//! plugins, fetched only on a click, each installed through the same card. Every read and write runs off the UI
//! thread; the screen holds the library's `PluginHost`, let go with the screen and the library.

use crate::chrome;
use crate::directory_view::{self, Directory};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    WeakEntity, Window, div, rems,
};
use mezzotint_core::directory::Entry;
use mezzotint_core::download::queue::Downloads;
use mezzotint_plugins::Permission;
use mezzotint_plugins::decoder_hook::PluginDecoders;
use mezzotint_plugins::grants::{self, GrantsError, Installed, MAX_WASM, Pending};
use mezzotint_plugins::host::PluginHost;
use mezzotint_plugins::manifest::Manifest;
use mezzotint_plugins::runtime::read_manifest;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

/// What the install card says about signing (owner answer: unsigned installs are fine, with a clear warning).
pub const UNSIGNED: &str = "This plugin isn't signed: Mezzotint can't tell who made it or whether it was changed. \
Install it only if you trust where it came from. It can do only what you tick below, and you can take any of it back later.";

/// One plain sentence per permission: what granting it lets the plugin do.
#[must_use]
pub fn sentence(p: Permission) -> &'static str {
    match p {
        Permission::LibraryRead => {
            "Read your galleries' titles, tags, ratings, notes and picture sizes (never hidden galleries, folder names or paths)."
        }
        Permission::PicturesRead => "Read the pictures it is given or finds, as plain pictures.",
        Permission::LibraryWrite => {
            "Tag, rate, retitle and add notes, add new pictures and import galleries; never delete anything. Each run undoes in one step."
        }
        Permission::UiMenu => "Show its actions in the right-click menus and the command palette.",
        Permission::FilesExport => "Write files into a folder you pick when you export.",
        Permission::Net => {
            "Read pages from the sites you tick below, at Mezzotint's own polite pace; never with your cookies or logins."
        }
        Permission::Decode => "Show pictures in formats Mezzotint doesn't read, from the bytes of each one it shows.",
        Permission::SitesRead => {
            "Read the galleries of the sites it names for your downloads; Mezzotint fetches every page and picture itself."
        }
    }
}

/// The install card's heading over the `net` permission's hosts.
pub const REACH: &str = "Reach these sites:";

/// The sites a manifest reads for downloads, one line each: "Album pages (example.org)".
#[must_use]
pub fn site_lines(m: &Manifest) -> Vec<String> {
    m.sites
        .iter()
        .map(|s| format!("{} ({})", s.name, s.hosts.join(", ")))
        .collect()
}

/// The picture formats a manifest reads, one line each: "PPM (.ppm)".
#[must_use]
pub fn format_lines(m: &Manifest) -> Vec<String> {
    m.decoders
        .iter()
        .map(|d| {
            let ext: Vec<String> = d.extensions.iter().map(|e| format!(".{e}")).collect();
            if ext.is_empty() {
                d.name.clone()
            } else {
                format!("{} ({})", d.name, ext.join(", "))
            }
        })
        .collect()
}

/// A format a later plugin claims that an earlier one already reads: "PPM: also claimed by Sample, which reads it".
#[must_use]
pub fn also_claimed_line(format: &str, by: &str) -> String {
    format!("{format}: also claimed by {by}, which reads it (the first installed wins)")
}

/// An installed plugin as the screen shows it.
#[derive(Clone, Debug)]
pub struct Row {
    pub plugin: grants::Plugin,
    /// From its manifest; its id when the manifest doesn't read.
    pub name: String,
    pub description: String,
    /// The sites it reads for downloads (`site_lines`).
    pub sites: Vec<String>,
    /// The picture formats it reads (`format_lines`).
    pub formats: Vec<String>,
    /// Its formats an earlier plugin already reads (`also_claimed_line`): this one never gets them.
    pub also_claimed: Vec<String>,
}

impl Row {
    #[must_use]
    pub fn damaged(&self) -> bool {
        self.plugin.damage.is_some()
    }
}

/// A picked file, checked and waiting for Install: what it asks for, and what the owner ticked.
pub struct Installing {
    pub pending: Pending,
    pub ticked: BTreeSet<Permission>,
    /// The hosts ticked under **Reach these sites:** (reached only with `net` ticked too).
    pub hosts: BTreeSet<String>,
    /// A plugin with its id is installed: Install replaces it, keeping the grants it still asks for.
    pub update: bool,
    /// The directory entry its file was checked against (size, SHA-256, then id, version and permissions); the card
    /// then says it was checked instead of the unsigned warning. None for a picked file.
    pub from: Option<Entry>,
}

/// The screen's two tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Installed,
    Directory,
}

pub struct PluginsView {
    host: Arc<PluginHost>,
    /// None while the list is read; the error's words when it couldn't be.
    pub installed: Option<Result<Vec<Row>, String>>,
    pub installing: Option<Installing>,
    /// The plugin whose permissions are open.
    pub open: Option<String>,
    /// The plugin Remove was pressed on: its confirm shows.
    pub removing: Option<String>,
    /// What went wrong last (a file that isn't a plugin, a write that failed).
    pub problem: Option<String>,
    pub tab: Tab,
    /// The directory's list this session (held by the window, let go at a lock or close).
    pub directory: Entity<Directory>,
    /// `prefs.json` `directory.on`: the owner has checked the directory before (the button reads **Refresh**).
    pub directory_on: bool,
}

impl PluginsView {
    pub fn new(
        host: Arc<PluginHost>,
        directory: Entity<Directory>,
        directory_on: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&directory, |_, _, cx| cx.notify()).detach();
        let mut view = PluginsView {
            host,
            installed: None,
            installing: None,
            open: None,
            removing: None,
            problem: None,
            tab: Tab::Installed,
            directory,
            directory_on,
        };
        view.read(cx);
        view
    }

    #[must_use]
    pub fn host(&self) -> &Arc<PluginHost> {
        &self.host
    }

    /// Reads the installed list (again), with each plugin's name from its manifest, off the UI thread.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { rows(&host) }).await;
            let _ = this.update(cx, |v, cx| {
                v.installed = Some(got);
                // the menus, the palette, Import from and Export to follow what is on and granted
                crate::plugin_menus::refresh(Arc::clone(&v.host), cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The row for `id`, when the list is read.
    #[must_use]
    pub fn row(&self, id: &str) -> Option<&Row> {
        self.installed
            .as_ref()?
            .as_ref()
            .ok()?
            .iter()
            .find(|r| r.plugin.id == id)
    }

    /// **Install from file…**: the file picker, then the picked file checked (`check_file`).
    pub fn pick(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Install this plugin".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(mut paths))) = picked.await else { return };
            let Some(path) = paths.pop() else { return };
            let _ = this.update(cx, |v, cx| v.check_file(path, cx));
        })
        .detach();
    }

    /// Reads the picked file (with the size cap), loads it to check its manifest and imports, and shows the install
    /// card. Nothing is written.
    pub fn check_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        self.problem = None;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                    if size > MAX_WASM as u64 {
                        return Err(GrantsError::TooLarge.to_string());
                    }
                    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                    let pending = grants::install(host.runtime(), bytes).map_err(|e| e.to_string())?;
                    let installed = Installed::read(host.library()).map_err(|e| e.to_string())?;
                    let update = installed.get(&pending.manifest().id).is_some();
                    // an update keeps the grants the new version still asks for; a new plugin starts with none
                    let ticked = pending.carried(&installed);
                    // and the hosts it still asks for; a newly asked one starts unticked
                    let hosts = pending.carried_hosts(&installed);
                    Ok(Installing {
                        pending,
                        ticked,
                        hosts,
                        update,
                        from: None,
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(i) => v.installing = Some(i),
                    Err(e) => v.problem = Some(format!("That file can't be installed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    /// **Check the directory** / **Refresh**: the signed list fetched on the engine's lanes, off the UI thread, and
    /// held in memory. Asks nothing while the directory isn't open in this build.
    pub fn refresh_directory(&mut self, dl: Option<Arc<Downloads>>, cx: &mut Context<Self>) {
        if !directory_view::open() || self.directory.read(cx).fetching {
            return;
        }
        self.directory_on = true;
        let Some(dl) = dl else {
            self.directory.update(cx, |d, cx| {
                d.problem = Some("Downloading hasn't started yet; try again in a moment.".into());
                cx.notify();
            });
            return;
        };
        self.directory.update(cx, |d, cx| {
            d.fetching = true;
            d.problem = None;
            cx.notify();
        });
        let directory = self.directory.downgrade();
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { dl.directory_index() }).await;
            // a lock or close let go of the list meanwhile: nothing lands
            let _ = directory.update(cx, |d, cx| {
                d.fetching = false;
                match got {
                    Ok(index) => d.index = Some(Arc::new(index)),
                    Err(e) => d.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **Install…** / **Update…** on a listed plugin: its file fetched and checked against the entry (size, SHA-256),
    /// loaded like a picked file (manifest, imports), its manifest compared with the entry (id, version,
    /// permissions), then the install card. A mismatch anywhere refuses, and nothing reaches the card.
    pub fn install_from_directory(&mut self, id: &str, dl: Option<Arc<Downloads>>, cx: &mut Context<Self>) {
        let entry = self
            .directory
            .read(cx)
            .index
            .as_ref()
            .and_then(|i| i.plugins.iter().find(|e| e.id == id).cloned());
        let (Some(entry), Some(dl)) = (entry, dl) else { return };
        if self.directory.read(cx).fetching {
            return;
        }
        self.problem = None;
        self.tab = Tab::Installed;
        self.directory.update(cx, |d, cx| {
            d.fetching = true;
            cx.notify();
        });
        let host = Arc::clone(&self.host);
        let directory = self.directory.downgrade();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let bytes = dl.directory_wasm(&entry)?;
                    let pending = grants::install(host.runtime(), bytes)
                        .map_err(|e| e.to_string())?
                        .from_directory();
                    directory_view::matches_entry(pending.manifest(), &entry)?;
                    let installed = Installed::read(host.library()).map_err(|e| e.to_string())?;
                    let update = installed.get(&pending.manifest().id).is_some();
                    let ticked = pending.carried(&installed);
                    let hosts = pending.carried_hosts(&installed);
                    Ok::<_, String>(Installing {
                        pending,
                        ticked,
                        hosts,
                        update,
                        from: Some(entry),
                    })
                })
                .await;
            let _ = directory.update(cx, |d, cx| {
                d.fetching = false;
                cx.notify();
            });
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(i) => v.installing = Some(i),
                    Err(e) => v.problem = Some(format!("That plugin can't be installed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A permission ticked or unticked on the install card.
    pub fn tick(&mut self, p: Permission, on: bool, cx: &mut Context<Self>) {
        if let Some(i) = self.installing.as_mut() {
            if on {
                i.ticked.insert(p);
            } else {
                i.ticked.remove(&p);
            }
            cx.notify();
        }
    }

    /// A host ticked or unticked under **Reach these sites:**.
    pub fn tick_host(&mut self, host: &str, on: bool, cx: &mut Context<Self>) {
        if let Some(i) = self.installing.as_mut() {
            if on {
                i.hosts.insert(host.to_owned());
            } else {
                i.hosts.remove(host);
            }
            cx.notify();
        }
    }

    /// **Install** on the card: written with exactly what was ticked, hosts too.
    pub fn install(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.installing.take() else { return };
        let id = i.pending.manifest().id.clone();
        self.change(cx, move |host| {
            i.pending
                .commit_with_hosts(host.library(), &i.ticked, &i.hosts, i.update)?;
            host.forget(&id);
            Ok(())
        });
    }

    pub fn cancel_install(&mut self, cx: &mut Context<Self>) {
        self.installing = None;
        cx.notify();
    }

    /// Opens or closes a plugin's permissions.
    pub fn toggle_open(&mut self, id: &str, cx: &mut Context<Self>) {
        self.open = if self.open.as_deref() == Some(id) {
            None
        } else {
            Some(id.to_owned())
        };
        self.removing = None;
        cx.notify();
    }

    pub fn set_on(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.change(cx, move |host| grants::set_on(host.library(), &id, on));
    }

    /// Flips a plugin on or off (the `plugins.toggle` action).
    pub fn toggle_on(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(on) = self.row(id).map(|r| r.plugin.on) {
            self.set_on(id, !on, cx);
        }
    }

    pub fn grant(&mut self, id: &str, p: Permission, on: bool, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.change(cx, move |host| {
            if on {
                grants::grant(host.library(), &id, p)
            } else {
                grants::revoke(host.library(), &id, p)
            }
        });
    }

    /// One host granted or taken back (**Grant** / **Revoke** beside it in the plugin's detail).
    pub fn grant_host(&mut self, id: &str, site: &str, on: bool, cx: &mut Context<Self>) {
        let (id, site) = (id.to_owned(), site.to_owned());
        self.change(cx, move |host| {
            if on {
                grants::grant_host(host.library(), &id, &site)
            } else {
                grants::revoke_host(host.library(), &id, &site)
            }
        });
    }

    /// **Remove**: the first press asks; the confirm's Remove removes.
    pub fn ask_remove(&mut self, id: &str, cx: &mut Context<Self>) {
        self.open = Some(id.to_owned());
        self.removing = Some(id.to_owned());
        cx.notify();
    }

    pub fn cancel_remove(&mut self, cx: &mut Context<Self>) {
        self.removing = None;
        cx.notify();
    }

    pub fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.removing.take() else { return };
        self.open = None;
        self.change(cx, move |host| {
            grants::remove(host.library(), &id)?;
            host.forget(&id);
            Ok(())
        });
    }

    /// One write off the UI thread, then the list read again; its error shown.
    fn change(
        &mut self,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Arc<PluginHost>) -> Result<(), GrantsError> + Send + 'static,
    ) {
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move { write(&host).map(|()| rows(&host)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(list) => {
                        v.problem = None;
                        v.installed = Some(list);
                    }
                    Err(e) => v.problem = Some(e.to_string()),
                }
                crate::plugin_menus::refresh(Arc::clone(&v.host), cx);
                cx.notify();
            });
        })
        .detach();
    }
}

/// The installed plugins with their names, sites and formats, in install order.
fn rows(host: &Arc<PluginHost>) -> Result<Vec<Row>, String> {
    let lib = host.library();
    let installed = Installed::read(lib).map_err(|e| e.to_string())?;
    // the routing table of the on decoders: a later claim of a format an earlier plugin reads is shown on the later
    let also = PluginDecoders::new(host).map_or_else(|_| Vec::new(), |d| d.table().also_claimed());
    Ok(installed
        .plugins
        .into_iter()
        .map(|plugin| {
            let manifest = (plugin.damage.is_none())
                .then(|| Installed::bytes(lib, &plugin.id).ok())
                .flatten()
                .and_then(|b| read_manifest(&b).ok());
            let (sites, formats) = manifest
                .as_ref()
                .map_or_else(Default::default, |m| (site_lines(m), format_lines(m)));
            let also_claimed = also
                .iter()
                .filter(|(p, ..)| *p == plugin.id)
                .map(|(_, decoder, by)| {
                    let format = manifest
                        .as_ref()
                        .and_then(|m| m.decoders.iter().find(|d| d.id == *decoder))
                        .map_or(decoder.as_str(), |d| d.name.as_str());
                    also_claimed_line(format, by)
                })
                .collect();
            let (name, description) =
                manifest.map_or_else(|| (plugin.id.clone(), String::new()), |m| (m.name, m.description));
            Row {
                plugin,
                name,
                description,
                sites,
                formats,
                also_claimed,
            }
        })
        .collect())
}

impl PluginsView {
    /// The install card: what the file is, the unsigned warning, each asked permission unticked, then Install.
    fn install_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let i = self.installing.as_ref()?;
        let m = i.pending.manifest();
        let theme = cx.theme().clone();
        let heading = if i.update {
            format!("Update {} to {}?", m.name, m.version)
        } else {
            format!("Install {} {}?", m.name, m.version)
        };
        let mut lines: Vec<AnyElement> = vec![
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(chrome::text(heading))
                .into_any_element(),
        ];
        if !m.description.is_empty() {
            lines.push(chrome::meta(m.description.clone(), cx));
        }
        lines.push(if i.from.is_some() {
            div()
                .id("plugin-checked")
                .p_2()
                .rounded(theme.radius)
                .bg(theme.muted)
                .child(chrome::text(directory_view::CHECKED))
                .test_support()
                .into_any_element()
        } else {
            div()
                .id("plugin-unsigned")
                .p_2()
                .rounded(theme.radius)
                .bg(theme.muted)
                .text_color(theme.danger)
                .child(chrome::text(UNSIGNED))
                .test_support()
                .into_any_element()
        });
        lines.extend(Self::offers(m, cx));
        if m.permissions.is_empty() {
            lines.push(chrome::meta("It asks for nothing.", cx));
        } else {
            lines.push(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(chrome::text("It asks to:"))
                    .into_any_element(),
            );
        }
        for (n, &p) in m.permissions.iter().enumerate() {
            lines.push(
                Checkbox::new(("plugin-ask", n))
                    .checked(i.ticked.contains(&p))
                    .label(sentence(p))
                    .on_click(cx.listener(move |v, on: &bool, _, cx| v.tick(p, *on, cx)))
                    .into_any_element(),
            );
            // the hosts `net` may reach, each its own tick, right under its sentence
            if p == Permission::Net && !m.net_hosts.is_empty() {
                lines.push(Self::host_ticks(m, &i.hosts, cx));
            }
        }
        let verb = if i.update { "Update" } else { "Install" };
        let buttons = chrome::button_row(vec![
            Button::new("plugin-install-cancel")
                .label("Cancel")
                .ghost()
                .small()
                .on_click(cx.listener(|v, _, _, cx| v.cancel_install(cx))),
            Button::new("plugin-install-confirm")
                .label(verb)
                .primary()
                .small()
                .on_click(cx.listener(|v, _, _, cx| v.install(cx))),
        ]);
        Some(
            div()
                .id("plugin-install")
                .flex()
                .flex_col()
                .gap_2()
                .p_4()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .children(lines)
                .child(buttons)
                .test_support()
                .into_any_element(),
        )
    }

    /// The card's lines on what the plugin brings: its actions, importers and exporters, sites and formats.
    fn offers(m: &Manifest, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let what: Vec<String> = m
            .actions
            .iter()
            .map(|a| a.label.clone())
            .chain(m.importers.iter().map(|e| format!("Import from: {}", e.label)))
            .chain(m.exporters.iter().map(|e| format!("Export to: {}", e.label)))
            .collect();
        [
            ("It offers", what),
            ("It reads these sites for your downloads", site_lines(m)),
            ("It reads these picture formats", format_lines(m)),
        ]
        .into_iter()
        .filter(|(_, l)| !l.is_empty())
        .map(|(head, l)| chrome::meta(format!("{head}: {}", l.join(", ")), cx))
        .collect()
    }

    /// **Reach these sites:** and one tick per host the manifest asks `net` for.
    fn host_ticks(m: &Manifest, ticked: &BTreeSet<String>, cx: &mut Context<Self>) -> AnyElement {
        let ticks = m.net_hosts.iter().enumerate().map(|(k, h)| {
            let host = h.clone();
            Checkbox::new(("plugin-host", k))
                .checked(ticked.contains(h))
                .label(h.clone())
                .on_click(cx.listener(move |v, on: &bool, _, cx| v.tick_host(&host, *on, cx)))
                .into_any_element()
        });
        let column = div()
            .id("plugin-hosts")
            .flex()
            .flex_col()
            .gap_1()
            .pl_6()
            .child(chrome::meta(REACH, cx))
            .children(ticks)
            .test_support();
        crate::showme::anchor("plugin-hosts", column).into_any_element()
    }

    /// The detail's host rows: each host the plugin asks `net` for, with **Revoke** (granted) or **Grant**.
    fn host_rows(n: usize, row: &Row, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let damaged = row.damaged();
        row.plugin
            .asked_hosts
            .iter()
            .enumerate()
            .map(|(k, h)| {
                let granted = row.plugin.net_hosts.contains(h);
                let (id, host) = (row.plugin.id.clone(), h.clone());
                let button = if granted {
                    Button::new(("plugin-host-revoke", n * 16 + k))
                        .label("Revoke")
                        .outline()
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(
                                Box::new(crate::actions::RevokeHost {
                                    id: id.clone(),
                                    host: host.clone(),
                                }),
                                cx,
                            );
                        })
                } else {
                    Button::new(("plugin-host-grant", n * 16 + k))
                        .label("Grant")
                        .primary()
                        .on_click(cx.listener(move |v, _, _, cx| v.grant_host(&id, &host, true, cx)))
                };
                let state = match (granted, row.plugin.granted.contains(&Permission::Net)) {
                    (true, true) => "It may read pages here",
                    (true, false) => "Ticked, but reading pages isn't granted",
                    (false, _) => "Not granted",
                };
                chrome::list_row(("plugin-host-row", n * 16 + k), cx)
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(chrome::text(h.clone()))
                            .child(chrome::meta(state, cx)),
                    )
                    .child(div().flex_shrink_0().child(button.small().disabled(damaged)))
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    /// The detail's lines on what the plugin reads: its sites, its formats, and formats another plugin reads first.
    fn reads_rows(n: usize, row: &Row, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if !row.sites.is_empty() {
            out.push(
                chrome::list_row(("plugin-sites", n), cx)
                    .child(chrome::meta(
                        format!("Reads these sites for your downloads: {}", row.sites.join(", ")),
                        cx,
                    ))
                    .test_support()
                    .into_any_element(),
            );
        }
        if !row.formats.is_empty() {
            out.push(
                chrome::list_row(("plugin-formats", n), cx)
                    .child(chrome::meta(
                        format!("Reads these picture formats: {}", row.formats.join(", ")),
                        cx,
                    ))
                    .test_support()
                    .into_any_element(),
            );
        }
        for (k, line) in row.also_claimed.iter().enumerate() {
            out.push(
                chrome::list_row(("plugin-also-claimed", n * 16 + k), cx)
                    .child(chrome::meta(line.clone(), cx))
                    .test_support()
                    .into_any_element(),
            );
        }
        out
    }

    /// One installed plugin: its name and version, its switch, and (open) its permissions and Remove.
    fn plugin_rows(&self, n: usize, row: &Row, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let id = row.plugin.id.clone();
        let damaged = row.damaged();
        let meta = if damaged {
            "Damaged, reinstall".to_string()
        } else if row.description.is_empty() {
            format!("Version {}", row.plugin.version)
        } else {
            format!("Version {} · {}", row.plugin.version, row.description)
        };
        let toggle_id = id.clone();
        let on = Switch::new(("plugin-on", n))
            .checked(row.plugin.on && !damaged)
            .disabled(damaged)
            .accessibility_label(format!("{} on", row.name))
            .on_click(cx.listener(move |v, on: &bool, _, cx| v.set_on(&toggle_id, *on, cx)));
        let open_id = id.clone();
        let expanded = self.open.as_deref() == Some(id.as_str());
        let head = chrome::pressable_row(("plugin-row", n), row.name.clone(), window, cx)
            .aria_expanded(expanded)
            .on_click(cx.listener(move |v, _, _, cx| v.toggle_open(&open_id, cx)))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(chrome::text(row.name.clone())))
                    .child(chrome::meta(meta, cx)),
            )
            .child(div().flex_shrink_0().child(on))
            .test_support()
            .into_any_element();
        let mut out = vec![head];
        if self.open.as_deref() != Some(id.as_str()) {
            return out;
        }
        for (k, &p) in row.plugin.asked.iter().enumerate() {
            let granted = row.plugin.granted.contains(&p);
            let grant_id = id.clone();
            let button = if granted {
                Button::new(("plugin-revoke", n * 16 + k)).label("Revoke").outline()
            } else {
                Button::new(("plugin-grant", n * 16 + k)).label("Grant").primary()
            };
            let button = button
                .small()
                .disabled(damaged)
                .on_click(cx.listener(move |v, _, _, cx| v.grant(&grant_id, p, !granted, cx)));
            out.push(
                chrome::list_row(("plugin-permission", n * 16 + k), cx)
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(chrome::text(sentence(p)))
                            .child(chrome::meta(if granted { "Granted" } else { "Not granted" }, cx)),
                    )
                    .child(div().flex_shrink_0().child(button))
                    .test_support()
                    .into_any_element(),
            );
        }
        out.extend(Self::host_rows(n, row, cx));
        out.extend(Self::reads_rows(n, row, cx));
        out.push(self.foot(n, row, cx));
        out
    }

    /// The detail's last row: **Remove**, or its confirm.
    fn foot(&self, n: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let id = row.plugin.id.clone();
        let remove_id = id.clone();
        let foot = if self.removing.as_deref() == Some(id.as_str()) {
            chrome::list_row(("plugin-remove-ask", n), cx)
                .child(div().flex_1().min_w_0().child(chrome::text(format!(
                    "Remove {}? Its file and its grants go; nothing in your galleries changes.",
                    row.name
                ))))
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .gap_2()
                        .child(
                            Button::new("plugin-remove-cancel")
                                .label("Cancel")
                                .ghost()
                                .small()
                                .on_click(cx.listener(|v, _, _, cx| v.cancel_remove(cx))),
                        )
                        .child(
                            Button::new("plugin-remove-confirm")
                                .label("Remove")
                                .danger()
                                .small()
                                .on_click(cx.listener(|v, _, _, cx| v.remove(cx))),
                        ),
                )
        } else {
            chrome::list_row(("plugin-foot", n), cx).child(div()).child(
                Button::new(("plugin-remove", n))
                    .label("Remove")
                    .outline()
                    .small()
                    .on_click(cx.listener(move |v, _, _, cx| v.ask_remove(&remove_id, cx))),
            )
        };
        foot.test_support().into_any_element()
    }
}

impl PluginsView {
    /// **Installed** and **Directory**, as two buttons, the shown one selected; none while the directory is off in
    /// this build (`directory_view::open`), where the screen is the installed list alone.
    fn tabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !directory_view::open() {
            return None;
        }
        let tab = |id: &'static str, label: &'static str, which: Tab, cx: &mut Context<Self>| {
            crate::chrome::button(id, crate::qa::Kind::Navigates)
                .label(label)
                .small()
                .ghost()
                .selected(self.tab == which)
                .on_click(cx.listener(move |v, _, _, cx| v.show_tab(which, cx)))
        };
        let installed = tab("plugins-tab-installed", "Installed", Tab::Installed, cx);
        let directory = tab("plugins-tab-directory", "Directory", Tab::Directory, cx);
        div()
            .flex()
            .gap_1()
            .child(installed)
            .child(crate::showme::anchor("plugins-directory", directory))
            .into_any_element()
            .into()
    }
}

impl Render for PluginsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let install = Button::new("plugins-install")
            .label("Install from file…")
            .icon(gpui_kit::assets::IconName::Plus)
            .small()
            .outline()
            .on_click(cx.listener(|v, _, _, cx| v.pick(cx)));
        let install = crate::showme::anchor("plugins-install", install).into_any_element();
        let toolbar = chrome::toolbar("Plugins", None, [install], cx);
        let theme = cx.theme().clone();
        let problem = self.problem.clone().map(|p| {
            div()
                .id("plugins-problem")
                .text_color(theme.danger)
                .child(chrome::text(p))
                .test_support()
                .into_any_element()
        });
        let card = self.install_card(cx);
        let tabs = self.tabs(cx);
        let list = match &self.installed {
            _ if self.tab == Tab::Directory && directory_view::open() => self.directory_tab(cx),
            None => crate::screens::message("Reading…"),
            Some(Err(e)) => crate::screens::message(format!("The plugins couldn't be read: {e}")),
            // an empty state like every other screen's: what a plugin is, and where to read more (Install… is on
            // the toolbar above)
            Some(Ok(rows)) if rows.is_empty() => chrome::empty_state(
                gpui_kit::assets::IconName::Puzzle,
                "No plugins yet",
                "A plugin adds picture actions, importers or exporters, reads a site for your downloads or a picture \
                 format; it runs sealed off from your computer and does only what you grant it.",
                [chrome::learn_more("plugins")],
            ),
            Some(Ok(rows)) => {
                let rows = rows.clone();
                let items: Vec<AnyElement> = rows
                    .iter()
                    .enumerate()
                    .flat_map(|(n, r)| self.plugin_rows(n, r, window, cx))
                    .collect();
                chrome::boxed_list(None, items, cx).into_any_element()
            }
        };
        div()
            .id("plugins-screen")
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .child(
                div().id("plugins-body").flex_1().overflow_y_scroll().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .p_4()
                        .max_w(rems(48.))
                        .children(tabs)
                        .children(problem)
                        .children(card)
                        .child(list),
                ),
            )
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::{Permission, sentence};

    #[test]
    fn every_permission_has_a_sentence() {
        for p in Permission::ALL {
            assert!(sentence(p).ends_with('.'), "{p}");
        }
    }
}
