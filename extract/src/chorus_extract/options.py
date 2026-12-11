"""The one place yt-dlp's options are built (coldstore's rule: one command builder).

Every ``YoutubeDL`` in the sidecar comes from :func:`ydl_options`, so a policy (no downloads, no
playlists, the JS runtime, the cache directory, the timeouts) can't differ between two call
sites. The settings come from the environment chorusd sets when it spawns the sidecar
(chorus-providers ``extract::Launch``):

* ``CHORUS_EXTRACT_CACHE``: the only writable directory (yt-dlp's player cache lives here);
* ``CHORUS_EXTRACT_JS``: the JS runtimes yt-dlp may use for YouTube's challenges, in order of
  preference, comma-separated (default ``quickjs,deno``: the owner's rule is QuickJS, the smallest
  runtime with no network of its own; deno is yt-dlp's default and the fallback where QuickJS
  isn't installed).

PO tokens are not configured (owner, 2026-12-08: not needed by default).
"""

from __future__ import annotations

import os
import shutil
import threading
from typing import Any

# yt-dlp's runtime keys, and the executable each looks for on PATH.
JS_EXECUTABLES = {"quickjs": "qjs", "deno": "deno", "node": "node", "bun": "bun"}
DEFAULT_JS = "quickjs,deno"


class WarningLog:
    """A yt-dlp ``logger`` that keeps each request's WARNING and ERROR lines as data.

    yt-dlp calls one logger object from whichever thread runs the extraction; each worker thread
    owns its ``YoutubeDL``, so a thread-local list holds exactly the current request's lines.
    """

    def __init__(self) -> None:
        self._local = threading.local()

    def start(self) -> None:
        self._local.lines = []

    def take(self) -> list[str]:
        lines = getattr(self._local, "lines", [])
        self._local.lines = []
        return lines

    def _keep(self, msg: str) -> None:
        lines = getattr(self._local, "lines", None)
        if lines is not None and len(lines) < 50:
            lines.append(msg.strip()[:500])

    # yt-dlp's logger interface.
    def debug(self, msg: str) -> None:
        # yt-dlp routes info lines through `debug` with a "[debug] " prefix only when verbose.
        pass

    def info(self, msg: str) -> None:
        pass

    def warning(self, msg: str) -> None:
        self._keep(msg if msg.startswith("WARNING") else f"WARNING: {msg}")

    def error(self, msg: str) -> None:
        self._keep(msg if msg.startswith("ERROR") else f"ERROR: {msg}")


def cache_dir() -> str | None:
    return os.environ.get("CHORUS_EXTRACT_CACHE") or None


def js_preference() -> list[str]:
    raw = os.environ.get("CHORUS_EXTRACT_JS") or DEFAULT_JS
    return [n.strip() for n in raw.split(",") if n.strip() in JS_EXECUTABLES]


def js_available() -> list[str]:
    """The preferred runtimes whose executable is on PATH, in preference order."""
    return [n for n in js_preference() if shutil.which(JS_EXECUTABLES[n])]


def ydl_options(log: WarningLog) -> dict[str, Any]:
    """The options of every ``YoutubeDL`` the sidecar makes."""
    runtimes = js_available() or js_preference()
    opts: dict[str, Any] = {
        "logger": log,
        "quiet": True,
        "no_warnings": False,
        "noprogress": True,
        # Metadata and URLs only: chorusd fetches the bytes (DISCOVERY.md §2).
        "skip_download": True,
        "simulate": True,
        "noplaylist": True,
        # Opus 251 first (served untouched), then any audio-only format, then anything.
        "format": "bestaudio[acodec=opus]/bestaudio/best",
        "socket_timeout": 8,
        "retries": 1,
        "extractor_retries": 1,
        "color": {"stdout": "never", "stderr": "never"},
        # The first runtime found wins; yt-dlp tries them in the order given.
        "js_runtimes": {name: {} for name in runtimes},
        # Never fetch solver code from npm or GitHub at run time: the yt-dlp-ejs package is pinned.
        "remote_components": [],
    }
    cache = cache_dir()
    opts["cachedir"] = os.path.join(cache, "yt-dlp") if cache else False
    return opts
