#!/usr/bin/env python3
"""Smoke test an installed JetFetch executable using an isolated desktop profile."""
import hashlib
import http.server
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import uuid

PAYLOAD = b"JetFetch package smoke test\n" * 65536


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/package.bin":
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(PAYLOAD)))
        self.end_headers()
        self.wfile.write(PAYLOAD)


def windows_reopen(app, binary, env):
    """Close just this installation's main window, then relaunch its profile."""
    import ctypes
    from ctypes import wintypes

    user = ctypes.WinDLL("user32", use_last_error=True)
    enum_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user.EnumWindows.argtypes = [enum_proc, wintypes.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    user.IsWindowVisible.argtypes = [wintypes.HWND]
    user.IsWindow.argtypes = [wintypes.HWND]
    user.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    windows = []

    @enum_proc
    def collect(hwnd, _):
        pid = wintypes.DWORD()
        user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value == app.pid and user.IsWindowVisible(hwnd):
            title = ctypes.create_unicode_buffer(256)
            user.GetWindowTextW(hwnd, title, len(title))
            if title.value == "JetFetch":
                windows.append(hwnd)
        return True

    def wait_for(check, description):
        for _ in range(150):
            if app.poll() is not None:
                raise RuntimeError(f"JetFetch exited during {description}: {app.returncode}")
            if check():
                return
            time.sleep(0.1)
        raise TimeoutError(description)

    wait_for(lambda: user.EnumWindows(collect, 0) and windows, "showing the installed window")
    hwnd, = windows
    if not user.PostMessageW(hwnd, 0x0010, 0, 0):  # WM_CLOSE
        raise ctypes.WinError(ctypes.get_last_error())
    wait_for(lambda: user.IsWindow(hwnd) and not user.IsWindowVisible(hwnd), "hiding to the tray")
    subprocess.run([binary], env=env, check=True, timeout=15)
    wait_for(lambda: user.IsWindowVisible(hwnd), "restoring the original window on relaunch")
    print("Verified Windows close to tray and second-launch restore", flush=True)


def run(binary, root, url):
    profile = root / "profile"
    profile.mkdir()
    record = {
        "id": str(uuid.uuid4()), "url": url, "name": "package.bin", "directory": str(root),
        "sha256": hashlib.sha256(PAYLOAD).hexdigest(), "status": "Active", "done": 0,
        "total": 0, "created": int(time.time())
    }
    library = profile / "library.json"
    library.write_text(json.dumps({"settings": {"directory": str(root)}, "tasks": [record]}))
    env = dict(os.environ, JETFETCH_HOME=str(profile))
    env.pop("ARIA2C", None)
    env.pop("GPUI_KIT_DRIVER", None)
    # Only the app under test should handle this synthetic profile.
    app = subprocess.Popen([binary], env=env)
    try:
        for _ in range(300):
            if app.poll() is not None:
                raise RuntimeError(f"Application exited early with code {app.returncode}")
            task = json.loads(library.read_bytes())["tasks"][0]
            if task["status"] == "Failed":
                raise RuntimeError(task.get("error"))
            if task["status"] == "Complete":
                assert task["id"] == record["id"] and task["finished"] >= task["created"]
                assert (root / "package.bin").read_bytes() == PAYLOAD
                break
            time.sleep(0.1)
        else:
            raise TimeoutError("Packaged application did not restore the download")
        time.sleep(1)
        assert app.poll() is None
        if sys.platform == "linux":
            subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "JetFetch"], check=True)
        elif sys.platform == "win32":
            windows_reopen(app, binary, env)
        print("Verified packaged app, local transfer, SHA-256 and history", flush=True)
    finally:
        if app.poll() is None:
            app.terminate()
        try:
            app.wait(timeout=8)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                run(Path(sys.argv[1]).resolve(strict=True), Path(directory).resolve(),
                    f"http://127.0.0.1:{server.server_port}/package.bin")
            finally:
                server.shutdown()
