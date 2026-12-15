#!/usr/bin/env python3
"""The walkthrough driver (M32 Task 13): runs tools/qa/walks/<task>.walk on the real release window under Xvfb.

Started by tools/qa/walk.sh inside xvfb-run. Each control is found by asking the window (`where <id>` over its
single-instance socket, `qa::socket`, test-support builds only): the scripts never hold coordinates. Each task writes
target/qa/<task>-<UTC stamp>/report.md, a PNG per click, key and type, app.log and counts.json (the clicks and keys
Task 14's budgets read). The language is defined by crates/mezzotint-app/src/qa/steps.rs; `walk_dsl_parses` holds
every script to it, and this file follows it.
"""
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

FIXTURES = ("plain", "copies", "visited", "fresh", "keyed", "keyless", "none")
ONE_ID = ("click", "right-click", "wait", "expect", "expect-not", "shot")
WORDS = ONE_ID + ("open", "key", "type", "note", "stall", "pick", "clip", "launch")
PICKS = ("empty", "library", "zed-theme", "rebuild-file", "cookies", "eagle")
LAUNCHES = ("loose",)
# the keyed fixture's key (crates/mezzotint-core/tests/fixtures/library-keyed, K1 in its tests): a throwaway
KEY = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
SETTLE = 0.8


def parse(text):
    steps = []
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        word, _, rest = line.partition(" ")
        rest = rest.strip()
        if word not in WORDS or not rest:
            raise SystemExit(f"walk: line {n}: bad step: {line}")
        if word in ONE_ID and len(rest.split()) != 1 and not rest.startswith(("label:", "menu:")):
            raise SystemExit(f"walk: line {n}: takes one id: {line}")
        if word == "pick" and rest not in PICKS:
            raise SystemExit(f"walk: line {n}: unknown folder: {line}")
        if word == "launch" and rest not in LAUNCHES:
            raise SystemExit(f"walk: line {n}: unknown launch: {line}")
        if (word == "open") != (not steps):
            raise SystemExit(f"walk: line {n}: `open` comes first, once")
        steps.append((word, rest))
    return steps


def cost(word, rest):
    if word in ("click", "right-click", "pick", "launch"):
        return 1, 0
    if word == "key":
        return 0, len(rest.split())
    if word == "type":
        return 0, 1
    return 0, 0


def ask(runtime, *lines):
    """One question over the socket: the window's answer, or '' when it isn't listening yet."""
    msg = ("mezzotint 1\n" + "".join(l + "\n" for l in lines)).encode()
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(3)
            s.connect(os.path.join(runtime, "mezzotint.sock"))
            s.sendall(msg)
            s.shutdown(socket.SHUT_WR)
            out = b""
            while chunk := s.recv(65536):
                out += chunk
            return out.decode()
    except OSError:
        return ""


def where(runtime, ident, wait=0.0):
    end = time.monotonic() + wait
    while True:
        reply = ask(runtime, "where", ident).split()
        if len(reply) == 4:
            x, y, w, h = map(float, reply)
            return int(x + w / 2), int(y + h / 2)
        if time.monotonic() >= end:
            return None
        time.sleep(0.25)


def xdo(*args):
    subprocess.run(["xdotool", *args], check=True)


def shoot(path):
    subprocess.run(["import", "-window", "root", path], check=True)


class Walk:
    def __init__(self, task, script, app, repo, site, out_root, stamp):
        self.task, self.app, self.repo, self.site = task, app, repo, site
        self.steps = parse(open(script).read())
        self.out = os.path.join(out_root, f"{task}-{stamp}")
        os.makedirs(self.out, exist_ok=True)
        self.work = tempfile.mkdtemp(prefix=f"walk-{task}-")
        self.home = os.path.join(self.work, "home")
        self.runtime = os.path.join(self.home, "runtime")
        self.data = os.path.join(self.work, "library")
        self.log = os.path.join(self.out, "app.log")
        self.proc = None
        self.rows, self.stalls = [], []
        self.clicks = self.keys = 0
        self.failed = None
        self.picker = False

    def fixture(self, name):
        os.makedirs(self.runtime, mode=0o700)
        os.makedirs(os.path.join(self.home, "config"))
        open(os.path.join(self.home, "empty.env"), "w").close()
        env = {}
        if name != "none":
            # keyless: the keyed library with its key nowhere (Key needed at start)
            src = "keyed" if name in ("keyed", "keyless") else "plain"
            fixtures = os.path.join(self.repo, "crates/mezzotint-core/tests/fixtures")
            shutil.copytree(os.path.join(fixtures, f"library-{src}"), self.data)
            # each file's time as written (git keeps none), as budgets.rs and core's fixture_library set them: the
            # fixture's pictures are years old, so only what a walk downloads or adds is on New pictures
            with open(os.path.join(fixtures, f"library-{src}.mtimes")) as f:
                for line in f:
                    path, secs = line.rstrip("\n").split("\t")
                    target = os.path.join(self.data, path)
                    if os.path.exists(target):
                        os.utime(target, (float(secs), float(secs)))
            # tiny gaps for the fake site (the reference's defaults are seconds a request)
            with open(os.path.join(self.data, "settings.json"), "w") as f:
                json.dump({"pageDelayMs": 50, "imageDelayMs": 10}, f)
            env["MEZZOTINT_DATA_DIR"] = self.data
        if name == "copies":
            # plain, with a gallery of two near copies for the Duplicates screen
            shutil.copytree(
                os.path.join(self.repo, "tools/qa/fixtures/copies"), os.path.join(self.data, "images", "copies")
            )
        if name in ("plain", "copies", "visited"):
            os.makedirs(os.path.join(self.data, "mezzotint"), exist_ok=True)
            with open(os.path.join(self.data, "mezzotint", "prefs.json"), "w") as f:
                # past the welcome and the first-time hints (hints::HINTS), as an owner who has used it before
                json.dump({"welcomed": True, "hintsSeen": ["downloads", "find", "viewer", "duplicates", "trash"]}, f)
        if name == "visited":
            # a place left in alpha's viewer (Home's Continue), as budgets.rs's VISITED_PLACES
            with open(os.path.join(self.data, "mezzotint", "places.json"), "w") as f:
                json.dump({"galleries": {"alpha": {"file": "ebd65cf2998e.jpg", "mode": "single"}}}, f)
        if name == "keyed":
            env["MEZZOTINT_KEY"] = KEY
        return env

    def start(self, name):
        env = dict(os.environ)
        env.update(
            HOME=self.home,
            XDG_CONFIG_HOME=os.path.join(self.home, "config"),
            XDG_DATA_HOME=os.path.join(self.home, "share"),
            XDG_STATE_HOME=os.path.join(self.home, "state"),
            MEZZOTINT_RUNTIME_DIR=self.runtime,
            MEZZOTINT_ALLOW_PRIVATE_NETWORK="1",
            MEZZOTINT_ENV_FILE=os.path.join(self.home, "empty.env"),
            MEZZOTINT_QA_SOCKET="1",
            RUST_LOG=env.get("RUST_LOG", "warn"),
        )
        env.update(self.fixture(name))
        self.env = env
        log = open(self.log, "ab")
        self.proc = subprocess.Popen([self.app], env=env, stdout=log, stderr=log, start_new_session=True)
        wid = subprocess.run(
            ["timeout", "60", "xdotool", "search", "--sync", "--name", "^Mezzotint$"],
            capture_output=True,
            text=True,
        ).stdout.split()
        if not wid:
            raise RuntimeError("the window never appeared")
        self.wid = wid[0]
        xdo("windowmove", self.wid, "0", "0", "windowsize", self.wid, "1280", "800")
        for _ in range(120):
            if ask(self.runtime, "screen").strip():
                return
            time.sleep(0.25)
        raise RuntimeError("the window never answered on its socket (built without test-support?)")

    def stop(self):
        if self.proc and self.proc.poll() is None:
            os.killpg(self.proc.pid, signal.SIGTERM)
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                os.killpg(self.proc.pid, signal.SIGKILL)
        shutil.rmtree(self.work, ignore_errors=True)

    def log_size(self):
        return os.path.getsize(self.log) if os.path.exists(self.log) else 0

    def warnings_since(self, at):
        if not os.path.exists(self.log):
            return []
        with open(self.log, "rb") as f:
            f.seek(at)
            lines = f.read().decode(errors="replace").splitlines()
        return [l.strip() for l in lines if "WARN" in l or "ERROR" in l or "panicked" in l][:3]

    def step(self, n, word, rest):
        """Runs one step; returns the PNG's name when it took one. Raises on a failed step."""
        # typed text stays out of file names (it may be a key or a passphrase)
        label = "" if word == "type" else "-" + "".join(c if c.isalnum() else "-" for c in rest)[:40]
        png = f"{n:02d}-{word}{label}.png"
        if word == "open":
            self.start(rest)
            time.sleep(2)
        elif word in ("click", "right-click"):
            at = where(self.runtime, rest, wait=5)
            if at is None:
                raise RuntimeError(f"`{rest}` isn't drawn")
            xdo("mousemove", str(at[0]), str(at[1]), "click", "1" if word == "click" else "3")
            time.sleep(SETTLE)
        elif word == "launch":
            # the file manager's "Open with": a second launch with the picture's path, which hands it to the
            # running window over the socket and exits
            folder = os.path.join(self.work, "loose")
            shutil.copytree(os.path.join(self.repo, "tools/qa/fixtures/loose"), folder)
            log = open(self.log, "ab")
            subprocess.run([self.app, os.path.join(folder, "a.png")], env=self.env, stdout=log, stderr=log,
                           timeout=20, check=True)
            time.sleep(SETTLE)
        elif word == "key":
            xdo("key", "--delay", "120", *rest.split())
            time.sleep(SETTLE)
        elif word == "type":
            xdo("type", "--delay", "25", rest.replace("$SITE", self.site))
            time.sleep(SETTLE)
        elif word == "clip":
            # as if copied in another program: xclip serves the clipboard until something else takes it
            subprocess.run(["xclip", "-selection", "clipboard"], input=rest.replace("$SITE", self.site).encode(),
                           check=True)
            return None
        elif word == "wait":
            if where(self.runtime, rest, wait=10) is None:
                raise RuntimeError(f"`{rest}` never appeared in 10 s")
            return None
        elif word in ("expect", "expect-not"):
            time.sleep(0.3)
            drawn = where(self.runtime, rest) is not None
            if drawn != (word == "expect"):
                raise RuntimeError(f"`{rest}` is {'not ' if not drawn else ''}drawn")
            return None
        elif word == "shot":
            png = f"{n:02d}-shot-{rest}.png"
            time.sleep(0.5)
        else:
            return None
        shoot(os.path.join(self.out, png))
        return png

    def run(self):
        began = time.monotonic()
        try:
            for n, (word, rest) in enumerate(self.steps, 1):
                at, t0 = self.log_size(), time.monotonic()
                c, k = cost(word, rest)
                self.clicks += c
                self.keys += k
                if word == "stall":
                    self.stalls.append(rest)
                if word == "pick":
                    # the desktop's folder picker: Xvfb has none to drive, so the walk ends here; the harness
                    # (tests/qa/budgets.rs) answers it and counts the rest of the task
                    self.stalls.append("The desktop's folder picker opens here; the walk ends, the harness goes on.")
                    self.picker = True
                    break
                try:
                    png = self.step(n, word, rest)
                except (RuntimeError, subprocess.CalledProcessError) as e:
                    self.failed = (n, f"{word} {rest}", str(e))
                    png = f"{n:02d}-failed.png"
                    try:
                        shoot(os.path.join(self.out, png))
                    except subprocess.CalledProcessError:
                        png = None
                screen = ask(self.runtime, "screen").strip() if self.proc else ""
                self.rows.append(
                    (n, word, rest, self.clicks, self.keys, time.monotonic() - t0, screen, png,
                     self.warnings_since(at))
                )
                if self.failed:
                    self.controls = ask(self.runtime, "controls")
                    break
        finally:
            self.seconds = time.monotonic() - began
            self.stop()
        self.write()
        return self.failed is None

    def write(self):
        done = ("completed up to the desktop's folder picker" if self.picker else "completed") if not self.failed else f"stopped at step {self.failed[0]} (`{self.failed[1]}`): {self.failed[2]}"
        md = [f"# Walk: {self.task}", "", f"- Result: **{done}**",
              f"- Clicks: **{self.clicks}**, keys: **{self.keys}** (decision 6: a `type` is one key)",
              f"- Time: {self.seconds:.1f} s", "", "## Steps", "",
              "| # | Step | Clicks | Keys | Time (s) | Screen after | Shot | Warnings |",
              "|---|------|--------|------|----------|--------------|------|----------|"]
        for n, word, rest, c, k, t, screen, png, warns in self.rows:
            esc = rest.replace("|", "\\|")
            shot = f"[{png}]({png})" if png else ""
            w = "<br>".join(x.replace("|", "\\|")[:160] for x in warns)
            md.append(f"| {n} | `{word}` {esc} | {c} | {k} | {t:.1f} | {screen} | {shot} | {w} |")
        md += ["", "## Where a first-time user stalls (from the script)", ""]
        md += [f"- {s}" for s in self.stalls] or ["- (none written)"]
        if self.failed:
            md += ["", "## Controls drawn when it stopped", "", "```", getattr(self, "controls", "").strip(), "```"]
        md += ["", "## Where it stalls (review)", "",
               "_Read the PNGs and judge them against the gpui-kit design guides (the QA skill)._", ""]
        with open(os.path.join(self.out, "report.md"), "w") as f:
            f.write("\n".join(md))
        with open(os.path.join(self.out, "counts.json"), "w") as f:
            json.dump({"task": self.task, "clicks": self.clicks, "keys": self.keys,
                       "completed": self.failed is None}, f)


def main():
    app, repo, site, out_root, *tasks = sys.argv[1:]
    stamp = time.strftime("%Y%m%dT%H%M%SZ", time.gmtime())
    walks = os.path.join(repo, "tools/qa/walks")
    if tasks == ["all"] or not tasks:
        tasks = sorted(f[:-5] for f in os.listdir(walks) if f.endswith(".walk"))
    summary = ["| Task | Result | Clicks | Keys | Report |", "|------|--------|--------|------|--------|"]
    ok = True
    for task in tasks:
        w = Walk(task, os.path.join(walks, f"{task}.walk"), app, repo, site, out_root, stamp)
        try:
            passed = w.run()
        except RuntimeError as e:
            w.failed, passed = (0, "open", str(e)), False
            w.write()
        ok &= passed
        result = "completed" if passed else f"stopped at {w.failed[0]}: {w.failed[2]}"
        summary.append(f"| {task} | {result} | {w.clicks} | {w.keys} | {os.path.relpath(w.out, out_root)}/report.md |")
        print(f"walk: {task}: {result} ({w.clicks} clicks, {w.keys} keys) -> {w.out}/report.md", flush=True)
    with open(os.path.join(out_root, f"summary-{stamp}.md"), "w") as f:
        f.write("\n".join(summary) + "\n")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
