#!/usr/bin/env python3
"""Run a project's tests through a running RobotRun app, the way its UI does.

    drive-run.py PORT PYTHON [TIMEOUT]

Connects to the app's server on 127.0.0.1:PORT over its WebSocket, selects
the discovered environment whose interpreter is PYTHON (e.g. the project's
.venv/bin/python), waits for
its probe, selects every test, reviews and confirms the run, and waits for it
to end. It fails if the probe fails, the review is refused, or Robot does not
run every planned test; failing tests are fine (the demo has some). Standard
library only: it runs on the systems it checks.
"""
import base64
import json
import os
import socket
import struct
import sys
import time


class Socket:
    """A minimal WebSocket client: text frames, masked, fragments, pings."""

    def __init__(self, port):
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=5)
        key = base64.b64encode(os.urandom(16)).decode()
        self.sock.sendall(
            (
                "GET /ws HTTP/1.1\r\n"
                f"Host: 127.0.0.1:{port}\r\n"
                "Upgrade: websocket\r\nConnection: Upgrade\r\n"
                f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
            ).encode()
        )
        head = b""
        while b"\r\n\r\n" not in head:
            chunk = self.sock.recv(1)
            if not chunk:
                sys.exit("the server closed the connection during the handshake")
            head += chunk
        if b" 101 " not in head.split(b"\r\n", 1)[0]:
            sys.exit(f"WebSocket handshake refused: {head.decode(errors='replace')}")

    def _exact(self, n):
        data = b""
        while len(data) < n:
            chunk = self.sock.recv(n - len(data))
            if not chunk:
                raise ConnectionError("the server closed the connection")
            data += chunk
        return data

    def _frame(self, opcode, payload):
        mask = os.urandom(4)
        n = len(payload)
        if n < 126:
            head = struct.pack("!BB", 0x80 | opcode, 0x80 | n)
        elif n < 1 << 16:
            head = struct.pack("!BBH", 0x80 | opcode, 0x80 | 126, n)
        else:
            head = struct.pack("!BBQ", 0x80 | opcode, 0x80 | 127, n)
        body = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        self.sock.sendall(head + mask + body)

    def send(self, message):
        self._frame(0x1, json.dumps(message).encode())

    def recv(self, timeout):
        """The next text message, parsed; None when nothing came in time."""
        self.sock.settimeout(timeout)
        message = b""
        try:
            while True:
                b0, b1 = self._exact(2)
                n = b1 & 0x7F
                if n == 126:
                    n = struct.unpack("!H", self._exact(2))[0]
                elif n == 127:
                    n = struct.unpack("!Q", self._exact(8))[0]
                payload = self._exact(n)
                opcode = b0 & 0x0F
                if opcode == 0x8:
                    raise ConnectionError("the server closed the WebSocket")
                if opcode == 0x9:
                    self._frame(0xA, payload)
                    continue
                if opcode in (0x0, 0x1):
                    message += payload
                    if b0 & 0x80:
                        return json.loads(message)
        except socket.timeout:
            return None


def main():
    port, python = int(sys.argv[1]), sys.argv[2]
    deadline = time.monotonic() + (float(sys.argv[3]) if len(sys.argv) > 3 else 180)
    ws = Socket(port)
    state = {}

    def command(kind, **fields):
        ws.send({"type": "command", "command": {"kind": kind, **fields}})

    def until(what, check):
        """Read messages, merging state sections, until check(state) is true."""
        while True:
            if check(state):
                return
            left = deadline - time.monotonic()
            if left <= 0:
                print(json.dumps(state.get("environments"), indent=1), file=sys.stderr)
                print(json.dumps(state.get("run"), indent=1), file=sys.stderr)
                sys.exit(f"timed out waiting for {what}")
            message = ws.recv(min(left, 2))
            if message is None:
                continue
            if message.get("type") == "state":
                state.update(message["sections"])
            elif message.get("type") == "toast" and message.get("error"):
                print(f"app: {message['text']}", file=sys.stderr)
            elif message.get("type") == "runEnded":
                state["ended"] = True

    def ours():
        listed = state.get("environments", {}).get("list", [])
        return next((env for env in listed if env["interpreter"] == python), None)

    until("the app's first state", lambda s: "environments" in s and "selection" in s)
    # The app offers the environments its discovery found (a project's .venv,
    # ~/.virtualenvs, conda, ...): PYTHON must be one of them.
    until(f"discovery to list {python}", lambda s: ours() is not None)
    command("selectEnvironment", interpreter=python)
    until(
        f"the probe of {python}",
        lambda s: (ours() or {}).get("probe") in ("ready", "failed"),
    )
    env = ours()
    if env["probe"] == "failed":
        sys.exit(f"the app cannot use {python}: {env['error']}")
    print(f"environment: Python {env['python']}, Robot Framework {env['robot']}")

    command("selectAllMatching")
    command("reviewSelection")
    until("the run review", lambda s: (s.get("dialogs") or {}).get("review"))
    review = state["dialogs"]["review"]
    if not review["ok"]:
        sys.exit(f"the run was refused: {review['error']}")
    print(f"running {review['tests']} tests: {review['command']}")
    command("confirmRun")
    until("the run to start", lambda s: s.get("run", {}).get("active"))
    until("the run to end", lambda s: s.get("ended") and not s["run"]["active"])

    run = state["run"]
    done = run["passed"] + run["failed"] + run["skipped"]
    print(
        f"run ended: {run['verdict']}, {run['passed']} passed, {run['failed']} failed, "
        f"{run['skipped']} skipped of {run['planned']}; exit code {run['exitCode']}"
    )
    if run["resultError"] or run["verdict"] in ("error", "cancelled") or done != run["planned"]:
        sys.exit(f"Robot did not run every test: {run['resultError'] or run['verdict']}")


if __name__ == "__main__":
    main()
