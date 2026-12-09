//! Site plugins as the download engine's `SiteHook` port (ADR 0025): the sites of every on, undamaged plugin granted
//! `sites.read`, and each `read` one call through `PluginHost::read_site` (a fresh store, 30 s, 512 MiB). The engine
//! makes every request; this only carries pages in and answers out.

use std::sync::Arc;

use mezzotint_core::download::Stop;
use mezzotint_core::download::sites::hook::{
    GalleryAnswer, HookError, HookPage, PageRequest, PictureRef, PluginSite, SiteAnswer, SiteHook,
};

use crate::host::{HostError, PluginHost};
use crate::permission::Permission;
use crate::runtime::{self, Call, CallError, Limits};

/// The plugin host's site plugins, for `Downloads::set_site_hook`.
pub struct PluginSites {
    host: Arc<PluginHost>,
}

impl PluginSites {
    #[must_use]
    pub fn new(host: Arc<PluginHost>) -> PluginSites {
        PluginSites { host }
    }
}

impl SiteHook for PluginSites {
    fn sites(&self) -> Vec<PluginSite> {
        let Ok(offered) = self.host.offered() else {
            return Vec::new();
        };
        offered
            .into_iter()
            .filter(|o| o.granted.contains(&Permission::SitesRead))
            .flat_map(|o| {
                let m = o.manifest;
                m.sites
                    .iter()
                    .map(|s| {
                        PluginSite::new(
                            (&o.plugin, &m.name, &m.version),
                            &s.id,
                            &s.name,
                            s.hosts.clone(),
                            s.paths.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn read(
        &self,
        site: &PluginSite,
        address: &str,
        pages: Vec<HookPage>,
        stop: &Stop,
    ) -> Result<SiteAnswer, HookError> {
        let call = Call::Site {
            site: site.site.clone(),
            address: address.to_owned(),
            pages: pages.into_iter().map(to_wit).collect(),
        };
        let limits = Limits::for_hook(runtime::Hook::Site);
        match self.host.read_site(&site.plugin, call, stop, limits) {
            Ok(a) => Ok(from_wit(a)),
            Err(HostError::Refused(_) | HostError::Call(CallError::Stopped)) => Err(HookError::Stopped),
            Err(HostError::Call(e @ (CallError::Deadline | CallError::Memory | CallError::Stack))) => {
                Err(HookError::Limit(e.to_string()))
            }
            Err(e) => Err(HookError::Plugin(e.to_string())),
        }
    }
}

fn to_wit(p: HookPage) -> runtime::SitePage {
    runtime::SitePage {
        asked: p.asked,
        got: p.got.map(|f| runtime::SiteFetched {
            url: f.url,
            status: f.status,
            body: f.body,
        }),
    }
}

fn from_wit(a: runtime::SiteAnswer) -> SiteAnswer {
    match a {
        runtime::SiteAnswer::Fetch(asked) => SiteAnswer::Fetch(
            asked
                .into_iter()
                .map(|r| PageRequest {
                    url: r.url,
                    json: r.json,
                })
                .collect(),
        ),
        runtime::SiteAnswer::Gallery(g) => SiteAnswer::Gallery(GalleryAnswer {
            title: g.title,
            tags: g.tags,
            pictures: g
                .pictures
                .into_iter()
                .map(|p| PictureRef {
                    full: p.full,
                    thumb: p.thumb,
                    name: p.name,
                })
                .collect(),
            next: g.next,
        }),
        runtime::SiteAnswer::Listing(l) => SiteAnswer::Listing(l),
    }
}
