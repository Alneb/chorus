"""The one place yt-dlp's options are built (coldstore's rule: one command builder).

Every ``YoutubeDL`` in the sidecar comes from :func:`ydl_options`, so a policy (no downloads, no
playlists, the JS runtime, the cache directory, the timeouts) can't differ between two call
sites. The settings come from the environment chorusd sets when it spawns the sidecar
(chorus-providers ``extract::Launch``):

* ``CHORUS_EXTRACT_CACHE``: the only writable directory (yt-dlp's player cache lives here, and the YouTube
  cookies an administrator uploaded, ``account.py``);
* ``CHORUS_EXTRACT_JS``: the JS runtimes yt-dlp may use for YouTube's challenges, in order of
  preference, comma-separated (default ``deno,quickjs``: as measured,
  deno resolves ~3x faster; QuickJS, the smallest runtime, is the fallback).

PO tokens are not configured (owner, 2026-12-08: not needed by default).
"""

from __future__ import annotations

import json
import os
import shutil
import sys
import threading
from typing import Any

# yt-dlp's runtime keys, and the executable each looks for on PATH.
JS_EXECUTABLES = {"quickjs": "qjs", "deno": "deno", "node": "node", "bun": "bun"}
DEFAULT_JS = "deno,quickjs"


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

    def said(self, text: str) -> bool:
        """Whether a line of the current request has `text`."""
        return any(text in line for line in getattr(self._local, "lines", []))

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


_loading = threading.Lock()


def load_yt_dlp() -> None:
    """Import yt-dlp in one thread at a time. At the start the handshake and every worker want it at once, each
    beginning at another of its modules; Python sees their import locks cross and fails them all."""
    with _loading:
        import yt_dlp
        import yt_dlp.extractor.youtube  # noqa: F401


def look_up_clients() -> list[dict[str, Any]]:
    """How yt-dlp introduces itself to YouTube as each of its light clients, for an app that asks by itself
    (docs/design/CLIENT-LOOKUPS.md). Read from the running yt-dlp, so its updates reach the apps the day
    they reach this server. Only a client that one plain request serves: no JavaScript, no PO token, no account.
    """
    try:
        load_yt_dlp()
        from yt_dlp.extractor.youtube import YoutubeIE
        from yt_dlp.extractor.youtube._base import INNERTUBE_CLIENTS, StreamingProtocol

        out = []
        for name in YoutubeIE._DEFAULT_JSLESS_CLIENTS:  # noqa: SLF001
            c = INNERTUBE_CLIENTS[name]
            if (
                c["REQUIRE_JS_PLAYER"]
                or c["REQUIRE_AUTH"]
                or c["PLAYER_PO_TOKEN_POLICY"].required
                or c["GVS_PO_TOKEN_POLICY"][StreamingProtocol.HTTPS].required
            ):
                continue
            out.append(
                {
                    "name_id": c["INNERTUBE_CONTEXT_CLIENT_NAME"],
                    "host": c["INNERTUBE_HOST"],
                    "context": json.loads(json.dumps(c["INNERTUBE_CONTEXT"])),
                    "params": c["PLAYER_PARAMS"],
                }
            )
        return out
    except Exception as e:  # noqa: BLE001 - yt-dlp's inside changed: the apps then ask this server, as before
        print(f"no clients for the apps: {type(e).__name__}: {e}"[:300], file=sys.stderr)
        return []


def light_youtube_args() -> dict[str, list[str]]:
    """yt-dlp's arguments for asking YouTube only as the clients that need no JavaScript.

    Its default asks several clients and solves a challenge for each song: six requests and ~2.7 s,
    against two requests and ~1 s here (2026-12-16). Which clients those are is yt-dlp's own list, so
    its updates keep it right (no client lasts: ``android_vr`` was the one until August 2026). Without
    the list, ``default``: whatever yt-dlp does by itself. A client it doesn't know, it ignores.
    """
    try:
        from yt_dlp.extractor.youtube import YoutubeIE

        clients = [c for c in YoutubeIE._DEFAULT_JSLESS_CLIENTS if isinstance(c, str)]  # noqa: SLF001
    except (ImportError, AttributeError, TypeError):
        clients = []
    # The HLS list is one more request, for formats chorus never picks here.
    return {"player_client": clients or ["default"], "skip": ["hls"]}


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
