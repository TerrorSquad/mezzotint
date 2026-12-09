# Charter: a live screen-reader pass

By hand, before a release and after a change to a screen's controls (M32 decision 4). The tests
(`tests/qa/a11y.rs`, `focus_visible` in `tests/smoke.rs`) check the accessibility tree GPUI hands to AccessKit;
this pass checks what a person hears from it.

**Setup.** A release build (`mise run app`) on the demo library (`tools/demo-library.sh`), Light theme, then Dark.
macOS: VoiceOver (Cmd-F5), Safari's rotor habits do not apply, use VO-Right / VO-Left and Tab. Linux: Orca
(`orca --replace`, GNOME or any desktop with AT-SPI), Tab and Orca's flat review. Pointer untouched for the whole
pass; 45 minutes; notes as you go (what was said, what you expected).

**Mission.** Do three everyday tasks with the keyboard and the screen reader alone:

1. Open a gallery, open its third picture, star it, go back. Every control should be announced by what it does
   ("Starred, checkbox, checked"; "Sort galleries, combo box"; "Picture 3 of 40, button").
2. Settings: change Light or dark to Dark, Text size to Larger, Font to another family. Each segment of a segmented
   control should say its own word ("Dark, toggle button, pressed"), never "button" alone.
3. Lock the library (encrypted fixture), then unlock it with the typed key: the Locked screen's field, Show
   password, Unlock and Forgot your passphrase? are each announced and reached in that order.

**Look for.**

- A control announced without a name, or only by its role; a name that differs from the words on screen.
- A place Tab does not reach (the listed exceptions: the gallery and picture grids, a tile's star; check whether
  they still hurt), or a Tab order that jumps around the screen.
- Focus you cannot see (the ring missing or too faint, in either theme), or focus lost after closing a dialog
  (it should return to what opened it).
- A dialog that does not announce its title, or Esc that does not close it.
- Anything announced that the window hides: a hidden gallery's title, anything behind quick-hide's cover or the
  Locked screen (these must never be heard).
- The command palette's field: it should be announced as "Command palette"; note what is said.

**Report.** One line per finding: screen, control, what was heard, what was expected, severity (1-4, as the
heuristic review). File severity 3-4 before the milestone merges.
