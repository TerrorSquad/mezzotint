#!/usr/bin/env bash
# Summarises a dev build's usage diary (crates/stillroom-app/src/diary.rs): actions per screen, how they were
# started, the undo rate, the most-undone actions, dialogs closed without acting and the slowest steps.
# usage: tools/qa/diary.sh [diary files...]   (default: every day in the diary's folder)
set -euo pipefail

command -v jq >/dev/null || { echo "diary.sh needs jq" >&2; exit 1; }

if [ $# -eq 0 ]; then
  if [ "$(uname)" = Darwin ]; then
    dir="$HOME/Library/Logs/Stillroom/diary"
  else
    dir="${XDG_STATE_HOME:-$HOME/.local/state}/stillroom/diary"
  fi
  shopt -s nullglob
  set -- "$dir"/*.jsonl
  [ $# -gt 0 ] || { echo "no diary in $dir (a dev build with --features diary and STILLROOM_DIARY=1 writes one)" >&2; exit 1; }
fi

cat "$@" | jq -rs '
  def pct(a; b): if b == 0 then "0%" else "\((a * 1000 / b | round) / 10)%" end;
  . as $all
  | [$all[] | select(.ev == "action")] as $acts
  | ($all | to_entries) as $idx
  | "Actions per screen",
    ($acts | group_by(.screen) | map({s: .[0].screen, n: length}) | sort_by(-.n)[]
      | "  \(.s): \(.n)"),
    "",
    "Started from",
    ($acts | group_by(.from) | map("  \(.[0].from): \(length)")[]),
    "",
    ([$all[] | select(.ev == "edit")] | length) as $edits
    | ([$all[] | select(.ev == "undo")] | length) as $undos
    | "Undo rate: \($undos) undos for \($edits) edits (\(pct($undos; $edits)))",
    "",
    "Most undone (the action before each undo)",
    ([$idx[] | select(.value.ev == "undo") | .key as $k
       | [$idx[:$k][] | select(.value.ev == "action" and .value.id != "edit.undo")] | last | .value.id // "?"]
      | group_by(.) | map({id: .[0], n: length}) | sort_by(-.n)[:10][] | "  \(.id): \(.n)"),
    "",
    "Dialogs closed without acting",
    ([$all[] | select(.ev == "dialog-close")] | group_by(.dialog)
      | map({d: .[0].dialog, n: length, idle: (map(select(.acted == false)) | length)})[]
      | "  \(.d): \(.idle) of \(.n) (\(pct(.idle; .n)))"),
    "Esc presses: \([$all[] | select(.ev == "escape")] | length)",
    "",
    "Slowest steps (the wait before an action, under 10 minutes)",
    ($acts | map(select(.gap_s < 600)) | sort_by(-.gap_s)[:10][]
      | "  \(.gap_s)s before \(.id) on \(.screen) (\(.from))")
'
