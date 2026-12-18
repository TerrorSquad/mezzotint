# 0004. Downloads use reqwest with rustls on tokio, with the private-network guard at name resolution

- Date: 2026-11-29
- Status: Accepted

## Context

Mezzotint downloads galleries politely: per-host lanes with jittered
gaps, robots.txt, Retry-After, a guard that never lets a download reach a private network, two clocks (for an
answer to start, then between bytes) and a Stop that takes effect at once. Hundreds of pictures can wait in lanes
at the same time, and a slow picture must be allowed to take as long as it takes while bytes keep coming.

## Decision

- The engine in `mezzotint-core` owns a small tokio runtime and one `reqwest` client (`default-features = false`,
  `rustls-no-provider` + `http2`). rustls runs on the `ring` provider, installed when the client is built, and
  checks certificates against the system's roots through rustls-platform-verifier. No native-tls, no webpki-roots,
  no aws-lc-rs. The app never sees tokio: it calls a sync API and reads snapshots.
- ureq was rejected: its reads block, so a Stop can't interrupt a stalled read; it has a whole-body timeout but no
  idle timeout per read; and every request queued in a lane would need its own thread.
- Only `crates/mezzotint-core/src/download/net.rs` names `reqwest` (a source-grep test pins it). Everything else uses
  `Net::polite_get` / `fetch_page`, `Response` and `NetError`.
- Redirects are followed by hand (`redirect::Policy::none()`), so every hop is checked: a thumbnail address is
  refused, an IP-literal host is checked against the guard, the cookie jar adds its headers and keeps Set-Cookie.
- The private-network guard runs at name resolution: a custom resolver looks the name up and refuses it when any
  address isn't public (loopback, private, link-local, CGNAT, multicast and reserved ranges). The connection then uses exactly the addresses that were
  checked, which closes the gap a look-up-then-fetch check leaves for a name that changes in between (DNS
  rebinding). IP literals skip resolution, so each hop checks them itself. `no_proxy()` keeps a proxy from
  resolving names on our behalf. `MEZZOTINT_ALLOW_PRIVATE_NETWORK=1` turns the guard off for LAN use.
- The User-Agent names Mezzotint, and robots.txt groups for the token `mezzotint` (else `*`) apply.

## Consequences

- tokio and the TLS stack add to the build; `ring` (since 2026-12-18 aws-lc) needs a C compiler, which the build already needs.
- Network behaviour is tested against a hand-written HTTP/1.1 fake site (`crates/mezzotint-fake-site`), which can cut
  a body, stall and record every request, in real time with tiny gaps.
- The ring provider is installed process-wide; if something else installed a provider first, that one is used.

## Amended 2026-12-18

rustls runs on the `aws-lc-rs` provider with `prefer-post-quantum`, not `ring`: rustls 0.23.49 deprecated `ring`'s
provider because it has no post-quantum key exchange, and Mezzotint's traffic (which galleries it fetches) is worth
keeping unreadable to a recording decrypted later. Connections offer X25519MLKEM768 first and fall back to X25519 where
a site has nothing newer. aws-lc builds with the C compiler the build already needs (SQLCipher); its licences (ISC,
Apache-2.0, MIT, BSD-3-Clause) are on cargo-deny's list. `ring` is no longer built for either shipped target.
