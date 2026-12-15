#!/usr/bin/env python3
"""Interrupt an installed desktop build twice, then verify recovery and local history."""
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import threading
import time
import uuid


MIB = 1024 * 1024
DATA = hashlib.shake_256(b"JetFetch history fixture").digest(36 * MIB)
SHA256 = hashlib.sha256(DATA).hexdigest()
ARCHIVED = 10_000


class Server(http.server.ThreadingHTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.launch = 0
        self.requests = []
        self.sent = [0] * 4
        self.lock = threading.Lock()


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        server = self.server
        launch = server.launch
        header = self.headers.get("Range")
        server.requests.append((launch, self.path, header))
        if self.path != "/payload.bin":
            self.send_error(404)
            return
        start, end = 0, len(DATA) - 1
        if header:
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", header)
            if not match:
                self.send_error(416)
                return
            start, end = int(match[1]), int(match[2] or end)
        if not 0 <= start <= end < len(DATA):
            self.send_error(416)
            return
        self.send_response(206 if header else 200)
        self.send_header("Accept-Ranges", "bytes")
        if header:
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(DATA)}")
        self.send_header("Content-Length", str(end - start + 1))
        self.send_header("Content-Type", "application/octet-stream")
        self.end_headers()
        try:
            for offset in range(start, end + 1, 32768):
                block = DATA[offset:min(end + 1, offset + 32768)]
                self.wfile.write(block)
                with server.lock:
                    server.sent[launch] += len(block)
                # Leave enough time to interrupt two incomplete transfers.
                time.sleep(0.018 if launch < 2 else 0.003)
        except (BrokenPipeError, ConnectionResetError):
            pass


def child_pids(pid):
    result = subprocess.run(["pgrep", "-P", str(pid)], capture_output=True, text=True)
    return [int(child) for child in result.stdout.split()]


def interrupt(app):
    # Signal only the process created here. aria2 should stop itself when its parent exits.
    children = child_pids(app.pid)
    app.terminate()
    try:
        app.wait(timeout=8)
    except subprocess.TimeoutExpired:
        app.kill()
        app.wait()
        raise
    for child in children:
        for _ in range(180):
            try:
                os.kill(child, 0)
            except ProcessLookupError:
                break
            time.sleep(0.1)
        else:
            raise RuntimeError("Download helper outlived the interrupted application")


def exercise(binary, server, root):
    profile, files = root / "Test profile", root / "Downloads"
    profile.mkdir()
    files.mkdir()
    database = profile / "library.json"
    now = int(time.time())

    def row(name, state, age=0):
        # Old records have no finished field.
        return {
            "id": str(uuid.uuid4()), "name": name, "directory": str(files),
            "url": f"http://127.0.0.1:{server.server_port}/{name}",
            "status": state, "created": now - age * 86400, "done": 0, "total": 0,
            "sha256": SHA256 if name == "payload.bin" else None,
        }

    tasks = [row("payload.bin", "Active"), row("missing.txt", "Queued"), row("later.mp4", "Paused")]
    tasks.extend(row(f"archive-{n:05d}.pdf", "Complete", 181 + n % 7) for n in range(ARCHIVED))
    ids = [task["id"] for task in tasks]
    settings = {"directory": str(files), "connections": 2}
    database.write_text(json.dumps({"settings": settings, "tasks": tasks}), encoding="utf-8")
    env = dict(os.environ, JETFETCH_HOME=str(profile), TMPDIR=str(root))
    for key in ("ARIA2C", "GPUI_KIT_DRIVER"):
        env.pop(key, None)

    def read():
        live = json.loads(database.read_bytes())["tasks"]
        assert [task["id"] for task in live] == ids
        assert live[2]["status"] == "Paused"
        assert all(task["status"] == "Complete" for task in live[3:])
        return live

    failure = None
    completed = None
    for launch in range(4):
        server.launch = launch
        app = subprocess.Popen([binary], env=env)
        try:
            start = time.monotonic()
            while time.monotonic() - start < 45:
                time.sleep(0.2)
                assert app.poll() is None, app.returncode
                live = read()
                active = live[0]
                if active["status"] == "Failed":
                    raise RuntimeError(active.get("error"))
                if live[1]["status"] != "Failed":
                    continue
                if launch < 2:
                    if server.sent[launch] > 5 * MIB and time.monotonic() - start > 2:
                        assert active["status"] == "Active"
                        break
                elif active["status"] == "Complete" and time.monotonic() - start > 1 and child_pids(app.pid):
                    break
            else:
                raise TimeoutError(f"Launch {launch + 1} stalled after {server.sent[launch]} bytes")
            failure = failure or live[1]
            assert live[1] == failure and failure["finished"] >= failure["created"]
            if launch >= 2:
                completed = completed or active
                assert active == completed and active["finished"] >= active["created"]
                assert active["done"] == len(DATA)
                assert hashlib.sha256((files / "payload.bin").read_bytes()).hexdigest() == SHA256
            print(f"Launch {launch + 1} received {server.sent[launch]} bytes", flush=True)
        finally:
            interrupt(app)
        read()

    assert not any(i == 3 or path not in {"/missing.txt", "/payload.bin"} for i, path, _ in server.requests)
    assert sum(path == "/missing.txt" for _, path, _ in server.requests) == 1
    assert all(any(i == launch and header for i, _, header in server.requests) for launch in (1, 2))
    assert server.sent[2] < len(DATA)
    assert list(files.iterdir()) == [files / "payload.bin"]
    print(f"Verified Range resume, SHA-256, pause, failure and {ARCHIVED} old records after four launches")


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.platform not in ("darwin", "linux"):
        sys.exit("Usage on macOS or Linux: python3 scripts/test_restart.py PATH_TO_JETFETCH_EXECUTABLE")
    with tempfile.TemporaryDirectory() as directory, Server() as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exercise(Path(sys.argv[1]).resolve(strict=True), server, Path(directory).resolve())
        finally:
            server.shutdown()
