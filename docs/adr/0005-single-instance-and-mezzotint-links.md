# 0005. One running window per user, reached through a Unix socket and macOS's open-URL event

- Date: 2026-11-29
- Status: Accepted

## Context

A `mezzotint://send?urls=…` link, opened by the "Send to Mezzotint" bookmarklet, starts Mezzotint through the OS.
So does typing `mezzotint <address>` in a terminal. Either must reach the window already open, not start a second
window with a second download engine on the same library: two engines would each pace a site on their own, which
breaks the rule that one site gets one polite lane. There is no local web server to receive them (one is ruled
out), and any web page can open such a link, so whatever carries it is hostile input.

## Decision

- **A Unix socket in a user-only folder** (`crates/mezzotint-app/src/instance.rs`). On start, `main` first tries to hand
  its arguments to a running instance. If one answers `ok`, it exits before GPUI starts. Otherwise it listens, and a
  listener thread passes what later launches send into the app through a channel.
  - The folder is `MEZZOTINT_RUNTIME_DIR` (a test hook), else `$XDG_RUNTIME_DIR`, else a fallback:
    `<temp>/mezzotint-<uid>` on Linux, `~/Library/Caches/mezzotint` on macOS (its `$TMPDIR` can differ between a Terminal launch and one from
    LaunchServices, and both must find the same socket). Whichever it is, it is made 0700 and refused when it isn't
    ours, isn't 0700 or is a link, or when the socket path would be too long for `sun_path` (104 bytes on macOS). A
    refused folder means no hand-off: the app starts alone with a note on stderr.
  - The socket is 0600. On Linux the peer's uid must be ours. On macOS the peer isn't checked: `getpeereid` has no
    safe binding in the crates used (`unsafe_code` is forbidden), so the 0700 folder is what keeps others out. A message is the line `mezzotint 1`, then one
    argument per line. It is at most 1 MiB and read within 2 s. Anything else is dropped without an answer, and
    messages are never logged. Each connection gets its own thread (at most 16 at once), so one client that stalls
    doesn't hold up the next.
  - A socket file that nobody answers on is left over from a crash, so it is replaced. One that accepts but doesn't
    answer within 2 s is a hung Mezzotint: the new launch says so and exits rather than start beside it.
  - Over D-Bus activation: the socket works the same on Linux and macOS and needs nothing registered. D-Bus is
    Linux-only. Over a TCP port: a port is a local server, reachable by every user and every page that can make a
    request to localhost, and it is ruled out. A source-grep test pins that nothing listens on TCP.
- **A lock on the library as well.** The socket can be unusable (a refused folder) and two launches can both take
  a crash's leftover socket for stale. So whoever opens a library also holds an exclusive advisory lock (`flock`)
  on `<data>/stillroom/lock`, an empty file, for as long as it is open, taken once the key has opened the library. A
  second process that can't take it shows "This library is open in another Mezzotint window" and starts no engine;
  a launch with links and no socket prints that and exits instead of opening a window. A folder that can't take
  locks (some network drives) opens unguarded rather than not at all.
- **macOS's open-URL Apple Event.** LaunchServices sends a `mezzotint://` link to the running `Mezzotint.app` itself.
  GPUI's `Application::on_open_urls` puts it into the same channel as the socket. The socket only matters there for
  command-line launches, and for the rare bundle launch that finds a terminal-started Mezzotint already running.
  That launch has nothing on its command line, so it runs GPUI with no window, forwards the first open-URL event
  over the socket, and quits after it or after 2 s. On Linux GPUI never calls `on_open_urls`: the `.desktop`
  entry's `Exec=mezzotint %u` starts a second process, which hands off through the socket.
- **One per user, not per data folder.** One engine per user keeps the per-host lanes pacing everything that user
  downloads, whichever library it goes into.
- Whatever arrives is parsed by `send::parse_args` and only listed for a click to confirm (`MezzotintApp::receive`).
  It never starts a request on its own.

## Consequences

- A second window on a second library at the same time isn't possible. The one window switches folders instead.
- On Wayland the window may only be marked as wanting attention when an arrival comes, since there is no activation
  token. The arrivals are there when the owner switches to it.
- The accept thread polls every 50 ms, so dropping the listener can stop it without a wake-up connection.
- If Mezzotint is killed, its socket file stays behind until the next start replaces it.
