# 0003. The window is GPUI through gpui-kit 0.11, with uniform_list grids and GPUI's keychain

- Date: 2026-11-29
- Status: Accepted

## Context

Mezzotint needs a native window on Linux and macOS that stays smooth on a 50k-picture library, hides what's on
screen, and can keep the library key somewhere safer than a `.env`. Zed's GPUI renders on the GPU (wgpu/Vulkan on
Linux, Metal on macOS) and has virtualised lists, but upstream is a git dependency that moves with Zed. A spike on
2026-11-29 built and ran a 6000-tile grid, a background image decode, headless screenshots (lavapipe) and the real
window under Xvfb with it.

## Decision

- The app crate `crates/mezzotint-app` depends on `gpui-kit = "0.11.0"` from crates.io only. It pins GPUI as
  `gpui-pre =0.3.14` (Zed's GPUI republished) and brings gpui-component (buttons, inputs). The app imports through
  `gpui_kit::…`, never lists `gpui` itself, and doesn't turn on `gpui-fast`.
- Grids are GPUI's `uniform_list` of fixed-height rows of N tiles, not gpui-component's variable-size virtual list:
  tiles are uniform, only visible rows are built, and the visible range goes straight to the thumbnail scheduler.
- The key can live in the system keychain through GPUI's own `read_credentials` / `write_credentials` (oo7 / Secret
  Service on Linux, Keychain on macOS), already in the dependency tree: no `keyring` crate. The entry is URL
  `mezzotint://library-key/<library id>` (per library since ADR 0016), username `MEZZOTINT_KEY`. It is read only when env and `.env` give no key and the library is
  encrypted (`<data>/key-check` exists), so a plain library never prompts the keychain; it is written only from the
  Key needed screen after the key opens `key-check`. mezzotint-core stays GUI- and keychain-free.

## Consequences

- A big first build (about 90 s, a 10 GB `target/`): the dev profile keeps line tables only for our code.
- Linux builds need fontconfig and xcb/xkbcommon headers; CI installs them, plus lavapipe and Xvfb to render
  without a display.
- GPUI's test platform answers the keychain with nothing, so keychain precedence is tested as a pure function.
- We follow gpui-kit's releases rather than Zed's main branch; moving to upstream GPUI later is a dependency change.
