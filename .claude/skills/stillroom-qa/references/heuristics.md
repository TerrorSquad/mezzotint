# Heuristics

## Desktop heuristics (every charter, every review)

| Heuristic | Check | Tool that covers part of it |
|---|---|---|
| Focus and keyboard reach | Every control reachable by Tab, the order follows the screen, focus always visible in both themes, focus returns to the trigger when an overlay closes | `tab_reaches_everything`, `focus_visible` |
| Esc everywhere | Esc closes the topmost surface (dialog, chooser, menu, popover, the filter bar's field) and only that; it never loses typed text silently | crawler (`Place` restored), `overlays_hold_navigation_keys` |
| Undo | Every library change undoes (`edits::Edit` through `apply_edit`); the toast names what undoes; undo dropped on lock and quit is said where it matters | crawler `tree_digest`, model tests |
| Empty states | Each list and grid with nothing in it says what goes there and offers the next step (one primary button) | smoke `empty-*` shots |
| Error states | Plain words, what happened and what to do; never codes, paths of the library, jargon or "e.g."; the reason, not only counts | fault tests (`io_words_are_plain`); runtime strings are by eye |
| Loading states | Work longer than a frame shows progress and can be left; the window never hangs (`HUNG_FRAME`) | crawler, `slow_disk_keeps_frames_under_budget` |
| Cover, lock and panic | Nothing of the library under quick-hide's cover, the Locked screen, or after the panic key: no titles, thumbnails, toasts, clipboard | `model_lock_drops_undo_and_reveal`, smoke `hidden`, `locked`; the privacy tour |
| Zoom and Larger text at 1024 px | Toolbars keep their actions, titles truncate last and keep meaning, nothing overlaps or scrolls sideways | `galleries_toolbar_fits_at_larger_text`, smoke `zoom-150` |
| Light and dark | Both themes readable; no hard-coded colour; the viewer, slideshow and details always dark | contrast tests, smoke `*-dark` |
| Linux and macOS menus | The Mac menu bar's commands exist on Linux too (the More menu, the palette); keys show the system's modifier | `nothing_buried_*`, `everything_in_palette` |
| Reach | An action is at most 3 clicks (or 2 and a key) from where it applies | `nothing_buried_*` |
| Copy | Sentence case, verb-first buttons, `…` for a dialog, the project's words (picture, gallery, Trash, star, folder) | copy lint |

## Nielsen's ten heuristics, with Stillroom examples

Score each screen 0-4 per heuristic (only problems get written down).

1. **Visibility of system status**: a download's progress and outcome, the library's lock state, a search still
   running, Pause downloads on.
2. **Match between system and the real world**: picture not image, Trash not purge, no `STILLROOM_KEY` or HTTP
   codes in front of a newcomer, a key shown as a keycap.
3. **User control and freedom**: Undo, Esc, Cancel, Back; leaving a slideshow; restoring from the Trash.
4. **Consistency and standards**: one word per thing, the same button order (Cancel then the action), the same
   place for a screen's main action, platform conventions.
5. **Error prevention**: a destructive action looks destructive and asks with its object named; a Move-import says
   the originals go; a disabled button says why.
6. **Recognition rather than recall**: actions visible or in the palette and menus; filter chips instead of query
   syntax; keys shown beside commands.
7. **Flexibility and efficiency of use**: keys for frequent actions, the palette, saved searches, smart folders,
   rules.
8. **Aesthetic and minimalist design**: one primary button per surface, scarce colour and badges, no explanation
   repeated on every row.
9. **Help users recognise, diagnose and recover from errors**: the reason in plain words and the next step (Retry,
   Open settings), not counts alone.
10. **Help and documentation**: `?` links to the right topic, Show me, empty states pointing at Help.

## The gpui-kit design guides

Load the `gpui-kit-design-guides` skill and use its "Design review checklist" (task clear, actions keep their
promise, hierarchy restrained, do less, exact structure, component system, every state and constraint, a real
window) plus "Interface language" and "Interaction states". Cite the section a finding breaks.

## What screenshots can't show

Focus order, motion, timing, hover, sound from a screen reader, how long a step takes. Say so in the review, and
cover them with a walkthrough report or a charter instead.
