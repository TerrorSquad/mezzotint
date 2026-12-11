# Rules

**Rules** (in the sidebar under Automate, or the palette) do the same thing to every gallery that arrives: add tags,
rate it, give it a colour label, add it to a collection, mark it safe, hide it, or run a plugin's action. No rule
deletes or moves anything to the Trash.

**New rule…** opens the editor. **When** says which arrivals it reacts to: a gallery a download or import brings in,
a download finishing, a watched folder finding galleries, or a gallery a plugin made. **Match** is a
[search](searching.md); empty matches every gallery, and **Preview** counts the matches now. **Then** is what it
does.

Each arrival's rules act as one step: the toast names them and Undo takes it all back. A rule acts on a gallery once
a session and never on a hidden one. **Run now** runs a rule over every gallery it matches now. Turn a rule off with
its switch, or **Delete** it.

Rules wait under the cover and during a key change; a lock forgets what was waiting. They run only in the window,
never from the command line.
