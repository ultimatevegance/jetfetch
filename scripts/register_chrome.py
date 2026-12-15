#!/usr/bin/env python3
"""Register JetFetch as a native messaging host for the current user."""
import argparse
import base64
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

HOST = "app.jetfetch.bridge"
ROOT = Path(__file__).resolve().parents[1]
CHROME_KEY = rf"Software\Google\Chrome\NativeMessagingHosts\{HOST}"


def extension_id():
    manifest = json.loads((ROOT / "extension/manifest.json").read_text(encoding="utf-8"))
    digest = hashlib.sha256(base64.b64decode(manifest["key"])).hexdigest()
    return "".join(chr(ord("a") + int(d, 16)) for d in digest[:32])


def host_path():
    if sys.platform == "darwin":
        parent = Path.home() / "Library/Application Support/Google/Chrome"
    elif os.name == "nt":
        parent = Path(os.environ["LOCALAPPDATA"]) / "JetFetch"
    else:
        parent = Path(os.getenv("XDG_CONFIG_HOME", Path.home() / ".config")) / "google-chrome"
    return parent / "NativeMessagingHosts" / f"{HOST}.json"


def register(path, binary):
    binary = binary.resolve()
    if binary.suffix == ".app":
        binary /= "Contents/MacOS/JetFetch"
    if not binary.is_file() or not os.access(binary, os.X_OK):
        raise SystemExit("Select an installed JetFetch executable or .app bundle")
    manifest = dict(name=HOST, description="JetFetch desktop bridge", path=str(binary),
                    type="stdio", allowed_origins=[f"chrome-extension://{extension_id()}/"])
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", delete=False,
                                     encoding="utf-8") as output:
        json.dump(manifest, output, indent=2)
    os.replace(output.name, path)
    if os.name == "nt":
        import winreg
        with winreg.CreateKey(winreg.HKEY_CURRENT_USER, CHROME_KEY) as key:
            winreg.SetValueEx(key, "", 0, winreg.REG_SZ, str(path))


def unregister(path):
    if os.name == "nt":
        import winreg
        try:
            winreg.DeleteKey(winreg.HKEY_CURRENT_USER, CHROME_KEY)
        except FileNotFoundError:
            pass
    path.unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--binary", type=Path)
    action.add_argument("--uninstall", action="store_true")
    args = parser.parse_args()
    path = host_path()
    if path.is_symlink() or (path.exists() and json.loads(path.read_text(encoding="utf-8")).get("name") != HOST):
        raise SystemExit("Refusing to replace a different native host")
    if args.uninstall:
        unregister(path)
        print("Removed", path)
    else:
        register(path, args.binary)
        print("Registered", path)
        print("Load unpacked in Chrome:", ROOT / "extension")
