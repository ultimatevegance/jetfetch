#!/usr/bin/env python3
"""Render a local fixture and verify all media outputs without external sites."""
import functools
import http.server
import os
from pathlib import Path
import subprocess
import tempfile
import threading

ROOT = Path(__file__).resolve().parents[1]


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", *args], cwd=work, check=True)


with tempfile.TemporaryDirectory() as directory:
    work = Path(directory)
    ffmpeg("-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=24", "-f", "lavfi", "-i",
           "sine=frequency=700", "-t", "12", "-c:v", "libx264", "-preset", "ultrafast",
           "-g", "48", "-c:a", "aac", "-movflags", "+faststart", "jet.mp4")
    ffmpeg("-i", "jet.mp4", "-map", "0", "-c", "copy", "-f", "hls",
           "-hls_time", "2", "-hls_playlist_type", "vod", "jet.m3u8")
    ffmpeg("-i", "jet.mp4", "-map", "0", "-c", "copy", "-f", "dash", "-seg_duration", "2", "jet.mpd")
    (work / "index.html").write_text(
        '<html><head><title>JetFetch sample</title></head><body><video src="jet.mp4" controls></video></body></html>',
        encoding="utf-8")
    (work / "master.m3u8").write_text(
        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1280x720\njet.m3u8\n", encoding="utf-8")
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=directory)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as http:
        threading.Thread(target=http.serve_forever, daemon=True).start()
        try:
            subprocess.run(["cargo", "test", "--release", "--locked", "local_video_fixture",
                            "--", "--ignored", "--nocapture"], cwd=ROOT, check=True,
                           env=dict(os.environ, JETFETCH_VIDEO_FIXTURE=f"http://127.0.0.1:{http.server_port}"))
        finally:
            http.shutdown()
