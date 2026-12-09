# 0012. One action registry: a static table over GPUI's actions, ids as the stable contract

- Date: 2026-11-29
- Status: Accepted

## Context

Keys lived in a viewer-only table (`keys.rs`), the sidebar and toolbar buttons called methods directly, and nothing
listed what the app can do. Milestone 12 adds Help and a keyboard cheat-sheet; later milestones add a command
palette (M13), editable keys (M22) and plugin actions (M24). Each of those needs the same list of actions, with a
name, a sentence, its keys and a way to run it. Several lists would drift.

## Decision

- **A static table.** `crates/stillroom-app/src/actions.rs` holds `ACTIONS`, one `ActionDef` per user action: `id`,
  `label`, one-sentence `description`, default `keys` (GPUI syntax, `secondary-` for Cmd on macOS and Ctrl
  elsewhere), the key `context` they are bound in, a cheat-sheet `group`, an optional `icon`, and `make`, which
  builds the GPUI action. Plain structs over GPUI's own actions: no trait, no dynamic registry. Key bindings
  (`bindings`), sidebar rows and buttons, and (from M12 on) the cheat-sheet and tooltips read it.
- **Ids are the contract.** An id (`viewer.next`) is saved by M22's keybindings and named by M24's plugins, so a
  rename needs a migration of `prefs.json`. A snapshot test of the id list fails on any rename. Adding an id needs
  nothing.
- **Availability is GPUI's dispatch tree.** An action is available where some element on the focus path handles it
  (`Window::is_action_available`), plus the app-level handlers (Quit, quick-hide). The root view installs the
  library's actions only while a library is open and the cover is down, a screen's actions only on that screen, and
  Help and the cheat-sheet always (static text); the viewer installs its own while it is up. Under the cover the
  root draws no handlers, so only Quit and quick-hide are available. No `when` predicates and no second notion of
  "enabled". The root keeps the keyboard when nothing else has it (or a screen was just left), since GPUI dispatches
  from the focused element up.
- **A click and a key take one path.** Buttons for a registry action dispatch the action rather than calling the
  method.
- **Quick-hide's key stays a setting.** Its entry has no default key; `hide_bindings` binds the owner's choice from
  Settings, and the cheat-sheet shows the live binding. Two key sources for one action would drift.
- **Keys that type.** `?` (the cheat-sheet) is masked in text fields, as the backtick is, so it still types there.
  The mask is read from `app.keys`' own entry, so a changed key stays masked.
- **Esc is an action too.** `app.back` (Esc, bound everywhere) closes the cheat-sheet, else leaves Help. Its
  handler is drawn only while one of them is up, so elsewhere Esc goes on to the screen's own use of it (the
  galleries grid's `galleries.leave_select`, the viewer's `viewer.escape`, a text field's). GPUI matches key bindings
  before it runs key-down listeners, so a root "capture" listener could never see an Esc a focused grid had bound.
- **The cheat-sheet is modal for keys.** While it shows it has the keyboard (its own focus and the `CheatSheet` key
  context), so a grid's bindings don't match under it, and the root draws none of the screen's own actions (Ctrl+F,
  Play all…). The app-wide keys still work and close it: a move to another screen closes it. When it closes, the
  keyboard goes back to what had it before, unless a new screen took it meanwhile. A press outside the card closes
  it and goes no further. Before a library opens it lists only `BEFORE_UNLOCK`, the keys that do something then
  (`library_actions_need_a_library` holds that list to the dispatch tree).
- **Help text names actions, not keys.** Help bodies and What's new write `{key:<action id>}`, filled at render
  with the keys bound now (`fill_keys`); the welcome and empty states call `keys_for`. A test fails on a key
  written out, so a rebind (M22) can't leave help saying the old key.
- **Existing libraries get the welcome, once.** The plan's welcome is for every library that hasn't been welcomed,
  so an owner upgrading from before M12 sees the welcome rather than the M12 What's new; the welcome names Help, so
  nothing is lost. The first open stores the newest What's new date, and the next entry (a later date) reaches them.

- **Leaving for another screen closes the viewer.** F1 (Help), secondary-1/2/3 (Galleries, Starred, Downloads) and
  secondary-comma (Settings) are bound everywhere, the viewer included: they close the viewer and end a slideshow,
  as the sidebar does, rather than open a screen behind it. Going to the screen already shown leaves the keyboard
  where it is (an arrival's Downloads while the owner types in the addresses box keeps the box focused).

### Where the interface differs from the plan

- `bindings(cx)` takes the app: this GPUI resolves `secondary-` to Cmd or Ctrl only through `KeyBinding::load`,
  which needs it; `KeyBinding::new` leaves it unresolved.
- `available(window, &mut App)` and `run` take the app mutably: a window's own `is_action_available` can't see the
  app-level handlers (Quit, quick-hide), so the app is asked too, and that query needs `&mut App`.
- No `pictures.search`: there is no picture search field to focus. The id is free for the day there is one.

## Consequences

- What later milestones add, and not now: M13's palette lists `available()` plus Help topics through
  `app.open_help`, builds the right-click menu from entries, and records undo against ids; M22 saves user bindings in
  `prefs.json` as `{ "<action id>": ["keys"] }` and `bindings` grows an overrides argument; M24's plugin actions
  arrive at run time, so the table becomes `ACTIONS` plus a runtime list (a GPUI global) of entries that dispatch
  one `RunPlugin { id }` action. The `ActionDef` fields are what that list needs; nothing is built for it now.
- Settings controls (switches, segmented choices) are not actions; anything a key, a toolbar button, a menu or the
  palette could run is.
- Every new user action needs a table row, and a test checks every key parses and binds exactly once.
