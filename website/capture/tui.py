#!/usr/bin/env python3
"""Record the terminal UI on the demo project, as text with its colors.

    python3 tui.py ROBOTRUN_BINARY PROJECT HOME OUT_DIR

Runs the real binary in a pseudo-terminal and reads the screen with pyte
(`pip install pyte`). RobotRun draws with the terminal's 16 colors only, so
the website can show the same recording in its light and its dark theme.

Writes OUT_DIR/cast.json, a session from picking tests to merging runs as the
rows that changed at each moment, with its chapters, and OUT_DIR/scenes.json,
single screens for the documentation.
"""
import fcntl
import html
import json
import os
from pathlib import Path
import pty
import re
import select
import struct
import subprocess
import sys
import termios
import time

import pyte
from pyte.graphics import FG_BG_256

COLUMNS, ROWS = 120, 34
# Not in the website's font: each gets a box of one column, whatever font draws it.
FOREIGN = re.compile("[↷⋈▣▨◐⬢\u2800-\u28ff]")
FRAME = 0.16  # seconds between two recorded frames
NAMES = ["black", "red", "green", "brown", "blue", "magenta", "cyan", "white"]
# pyte names the colors of `ESC[3Xm` and gives those of `ESC[38;5;Xm` as hex.
CODES = {name: index for index, name in enumerate(NAMES)}
CODES.update({color: index for index, color in enumerate(FG_BG_256[:16])})


class Terminal:
    def __init__(self, command, home):
        self.screen = pyte.Screen(COLUMNS, ROWS)
        self.home = re.compile(re.escape(home) + r"([^\s<]*)")
        self.stream = pyte.ByteStream(self.screen)
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
        env = {"PATH": os.environ["PATH"], "HOME": home, "TERM": "xterm-256color", "LANG": "en_US.UTF-8"}
        self.process = subprocess.Popen(command, stdin=slave, stdout=slave, stderr=slave, env=env,
                                        start_new_session=True, close_fds=True)
        os.close(slave)
        self.started = None
        self.frames, self.chapters, self.last = [], [], [None] * ROWS

    def record(self):
        self.started = time.monotonic()

    def now(self):
        return round((time.monotonic() - self.started) * 1000)

    def chapter(self, title):
        self.chapters.append([self.now(), title])

    def frame(self):
        """Append the rows that changed since the last frame."""
        rows = self.rows()
        changed = {y: row for y, row in enumerate(rows) if row != self.last[y]}
        if changed:
            self.frames.append([self.now(), changed])
            self.last = rows

    def read(self, seconds):
        """Let the app run, recording it when `record` was called."""
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            self.pump(min(left, FRAME))
            if self.started:
                self.frame()

    def pump(self, seconds):
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            if select.select([self.master], [], [], left)[0]:
                try:
                    self.stream.feed(os.read(self.master, 65536))
                except OSError:
                    return

    def press(self, keys, wait=0.35):
        for key in keys:
            os.write(self.master, key.encode())
            self.read(0.12)
        self.read(wait)

    def row(self, y):
        """One line as spans: f/b + color number, B bold, D dim, R reversed."""
        spans, last, text = [], None, ""
        for x in range(COLUMNS):
            char = self.screen.buffer[y][x]
            classes = []
            if char.fg != "default":
                classes.append(f"f{CODES[char.fg]}")
            if char.bg != "default":
                classes.append(f"b{CODES[char.bg]}")
            if char.bold:
                classes.append("B")
            if char.reverse:
                classes.append("R")
            style = " ".join(classes)
            if style != last:
                spans.append((last, text))
                last, text = style, ""
            text += char.data
        spans.append((last, text))
        parts = []
        for style, text in spans:
            if text:
                text = html.escape(text, quote=False)
                parts.append(f'<i class="{style}">{text}</i>' if style else text)
        # The recording's own home directory, under a name a reader expects.
        row = self.home.sub(lambda path: f"/home/me{path[1]}".ljust(len(path[0])), "".join(parts))
        return FOREIGN.sub(r"<b>\g<0></b>", row).rstrip()

    def rows(self):
        return [self.row(y) for y in range(ROWS)]

    def shows(self, text):
        return any(text in line for line in self.screen.display)

    def wait_for(self, text, timeout):
        end = time.monotonic() + timeout
        while not self.shows(text):
            if time.monotonic() > end:
                sys.exit(f"never showed {text!r}:\n" + "\n".join(self.screen.display))
            self.read(0.1)


def main():
    binary, project, home, out = sys.argv[1:5]
    config = Path(home) / ".config/robotrun/config.toml"
    config.parent.mkdir(parents=True, exist_ok=True)
    config.write_text('[robot]\nvariables = ["PACE:0.55"]\n', encoding="utf-8")
    scenes = {}
    t = Terminal([binary, project], home)
    try:
        t.wait_for("RF 7", 10)
        t.record()
        t.read(1)

        t.chapter("Pick")
        t.press("jjjjjj", 0.8)
        t.press(" ", 0.5)
        t.press("jj ", 0.8)
        scenes["explorer"] = t.rows()
        t.press("f", 1)
        t.press("jj", 0.4)
        t.press(" ", 1.4)
        scenes["filters"] = t.rows()
        t.press("\x1b", 0.6)
        t.press("a", 0.9)

        t.chapter("Run")
        t.press("r", 1.8)
        scenes["review"] = t.rows()
        t.press("\r", 5)
        scenes["running"] = t.rows()

        t.chapter("Monitor")
        t.press("M", 9)
        scenes["monitor"] = t.rows()
        t.wait_for("FAILED", 40)
        t.read(2)
        scenes["monitor-done"] = t.rows()
        t.press("\x1b", 1)

        t.chapter("Rerun")
        t.press("F", 1.6)
        t.press("\r", 1)
        t.wait_for("6  ✗ 1", 20)
        t.read(1.5)

        t.chapter("Merge")
        t.press("H", 1.5)
        t.press("g", 0.4)
        t.press(" ", 0.5)
        t.press("j", 0.4)
        t.press(" ", 0.9)
        scenes["history"] = t.rows()
        t.press("m", 1.8)
        t.press("\r3", 2.5)
        scenes["merged"] = t.rows()
        t.started = None
        t.press("?", 0.8)
        scenes["help"] = t.rows()
    finally:
        t.process.kill()
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    cast = {"length": t.frames[-1][0], "chapters": t.chapters, "frames": t.frames}
    for name, data in {"cast": cast, "scenes": scenes}.items():
        path = out / f"{name}.json"
        path.write_text(json.dumps(data, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
        print(f"{path}: {path.stat().st_size // 1024} KiB")


if __name__ == "__main__":
    main()
