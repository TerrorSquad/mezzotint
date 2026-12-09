//! Decoder plugins (M25, ADR 0025 decision 3): core's `Decoders` port filled from a `PluginHost`. The routing table
//! is made once from the on, undamaged plugins granted `decode`, in install order (made again when plugins change);
//! a decode asks the plugin's `probe` and then its `decode`, through the host (one call at a time, refused while
//! locked, covered or converting), and core holds the answer to `MAX_PIXELS` / `MAX_ALLOC` before building
//! anything. The port holds the host weakly: the library holds the port, and a lock must let both go.

use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use mezzotint_core::decoders::{self, Claim, DecodeError, Decoded, Decoders, Magic, Route, Table};

use crate::host::{HostError, PluginHost};
use crate::permission::Permission;
use crate::runtime::{Call, CallError, Hook, Limits, Returned};

/// The decoders of one host's plugins.
pub struct PluginDecoders {
    host: Weak<PluginHost>,
    table: Table,
    limits: Limits,
}

impl PluginDecoders {
    /// The routing table of `host`'s on plugins granted `decode`. Blocking (it reads `plugins.json`).
    ///
    /// # Errors
    /// When `plugins.json` can't be read.
    pub fn new(host: &Arc<PluginHost>) -> Result<PluginDecoders, HostError> {
        let claims = host
            .offered()?
            .into_iter()
            .filter(|o| o.granted.contains(&Permission::Decode))
            .flat_map(|o| {
                let plugin_name = o.manifest.name.clone();
                let plugin = o.plugin.clone();
                o.manifest.decoders.into_iter().map(move |d| Claim {
                    plugin: plugin.clone(),
                    plugin_name: plugin_name.clone(),
                    decoder: d.id,
                    extensions: d.extensions,
                    magic: d
                        .magic
                        .iter()
                        .filter_map(|m| {
                            Some(Magic {
                                offset: m.offset,
                                bytes: m.bytes()?,
                            })
                        })
                        .collect(),
                })
            })
            .collect();
        Ok(PluginDecoders {
            host: Arc::downgrade(host),
            table: Table::new(claims),
            limits: Limits::for_hook(Hook::Decoder),
        })
    }

    /// The same decoders with other limits (tests shrink the deadline).
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> PluginDecoders {
        self.limits = limits;
        self
    }

    /// The routing table, for the Plugins screen ("also claimed by").
    #[must_use]
    pub fn table(&self) -> &Table {
        &self.table
    }
}

fn why(e: HostError) -> DecodeError {
    match e {
        HostError::Refused(r) => DecodeError::Refused(r),
        HostError::Call(CallError::Plugin(said)) => DecodeError::Failed(said),
        HostError::NotInstalled | HostError::Off | HostError::NotGranted | HostError::Damaged => {
            DecodeError::Refused(e.to_string())
        }
        e => DecodeError::Failed(e.to_string()),
    }
}

impl Decoders for PluginDecoders {
    fn route(&self, name: &str, head: &[u8]) -> Option<Route> {
        self.table.route(name, head)
    }

    fn extensions(&self) -> BTreeSet<String> {
        self.table.extensions()
    }

    fn call(&self, route: &Route, bytes: &[u8], max_side: Option<u32>) -> Result<Decoded, DecodeError> {
        let host = self
            .host
            .upgrade()
            .ok_or_else(|| DecodeError::Refused("plugins are closed".into()))?;
        let probe = Call::Probe {
            format: route.decoder.clone(),
            head: decoders::head(bytes).to_vec(),
        };
        match host.decoder_call(&route.plugin, probe, self.limits).map_err(why)? {
            Returned::Probed(true) => {}
            _ => return Err(DecodeError::Declined),
        }
        let decode = Call::Decode {
            format: route.decoder.clone(),
            bytes: bytes.to_vec(),
            max_side,
        };
        match host.decoder_call(&route.plugin, decode, self.limits).map_err(why)? {
            Returned::Image(i) => Ok(Decoded {
                width: i.width,
                height: i.height,
                rgba: i.rgba,
            }),
            _ => Err(DecodeError::Failed("the plugin gave no picture".into())),
        }
    }
}
