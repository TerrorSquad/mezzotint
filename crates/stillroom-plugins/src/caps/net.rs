//! `net` (ADR 0025): a plugin's one way to the network, and it isn't its own. Every `get` goes to
//! `Downloads::plugin_get`, which runs `Net::plugin_get` on the engine's runtime: the same lanes, gaps, robots.txt,
//! Retry-After, speed limit and private-network guard as any page, only to the hosts the owner granted, without the
//! cookie jar. This crate names no network crate (`plugins_name_no_network_crate`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use stillroom_core::download::Stop;
use stillroom_core::download::net::{HostGrants, PluginNetError};
use stillroom_core::download::queue::Downloads;

use crate::runtime::{FetchKind, NetError, NetPage};

/// One call's side of `net`: the engine, the granted hosts, the call's stop signal and when its deadline falls.
pub struct NetCaps {
    downloads: Arc<Downloads>,
    hosts: HostGrants,
    stop: Stop,
    ends: Instant,
}

impl NetCaps {
    /// `stop` says what a request waits for: a download job's (`Stop::held_to_hours`) or a picture action's
    /// (`Stop::held_to_pause`). Nothing waits past `deadline` from now, the plugin's own call deadline.
    #[must_use]
    pub fn new(downloads: Arc<Downloads>, hosts: HostGrants, stop: Stop, deadline: Duration) -> NetCaps {
        NetCaps {
            downloads,
            hosts,
            stop,
            ends: Instant::now() + deadline,
        }
    }

    pub(crate) fn get(&self, url: &str, kind: FetchKind) -> Result<NetPage, NetError> {
        let left = self.ends.saturating_duration_since(Instant::now());
        if left.is_zero() || self.stop.is_stopped() {
            return Err(NetError::Stopped);
        }
        let json = matches!(kind, FetchKind::Json);
        let page = self
            .downloads
            .plugin_get(url, &self.hosts, json, &self.stop, left)
            .map_err(|e| match e {
                PluginNetError::Denied => NetError::Denied,
                PluginNetError::Refused => NetError::Refused,
                PluginNetError::TooLarge => NetError::TooLarge,
                PluginNetError::Timeout => NetError::Timeout,
                PluginNetError::Stopped => NetError::Stopped,
                PluginNetError::Failed => NetError::Failed,
            })?;
        Ok(NetPage {
            url: page.url,
            status: page.status,
            content_type: page.content_type,
            body: page.body,
        })
    }
}
