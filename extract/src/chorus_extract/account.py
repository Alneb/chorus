"""YouTube asked as an account: a cookies file an administrator uploaded, for when YouTube refuses chorus as
a stranger (DISCOVERY.md §4).

The files are in ``youtube-cookies`` below the cache directory, the only place this process may write:

* ``uploaded.txt``: written and removed by chorusd only (``extract/cookies.rs``). An upload is known by the
  file's modification time (``id`` below), looked at for every request, so it needs no restart;
* ``<id>.session``: the same cookies as YouTube has renewed them since, written here only;
* ``<id>.refused``: empty; YouTube no longer accepts that upload. chorusd shows it;
* ``<id>.uses``: how often a song was asked for with them, and why it failed. chorusd shows it.

There is one session and one lock for all workers. YouTube renews the cookies as they are used, so two
sessions with a copy each would put each other's out of date, and an account asked one song at a time looks
more like a person. The renewed cookies are written to another file and renamed: never half a file.

Their content is a secret: nothing here prints or raises what is in a file, only the kind of an error.
"""

from __future__ import annotations

import contextlib
import json
import os
import re
import sys
import threading
import time
from pathlib import Path
from typing import Any

from . import options
from .protocol import ProtocolError

FOLDER = "youtube-cookies"
UPLOADED = "uploaded.txt"
# After a bot check YouTube goes on refusing strangers for a while: until then, the account is asked first.
STRAIGHT_FOR = 30 * 60
# Seconds a request waits for the one before it: chorusd gives up after 10.
MOST_WAIT = 5
# yt-dlp's warning, when an answer signed the session out.
NO_LONGER_VALID = "cookies are no longer valid"
# Failures kept, the last ones, and characters of a reason.
FAILURES = 5
REASON = 200


def _say(what: str, e: BaseException) -> None:
    print(f"YouTube cookies: {what}: {type(e).__name__}", file=sys.stderr)


def _reason(e: BaseException) -> str:
    """What yt-dlp said of a song, without its own marks and its advice."""
    text = re.sub(r"^(?:ERROR: )?(?:\[[^\]]*\] )?(?:[\w-]{11}: )?", "", str(e)).split(" Use --cookies", 1)[0].strip()
    return (text or type(e).__name__)[:REASON]


class Account:
    def __init__(self, log: options.WarningLog):
        self._log = log
        self._lock = threading.Lock()
        self._ydl: Any = None
        self._id: str | None = None
        self._straight_until: float | None = None

    @staticmethod
    def _folder() -> Path | None:
        cache = options.cache_dir()
        return Path(cache) / FOLDER if cache else None

    def usable(self) -> str | None:
        """The upload there is, unless YouTube no longer accepts it."""
        folder = self._folder()
        if folder is None:
            return None
        try:
            upload = str((folder / UPLOADED).stat().st_mtime_ns)
        except OSError:
            return None
        return None if (folder / f"{upload}.refused").exists() else upload

    def stranger_refused(self, bot: bool) -> None:
        """YouTube refused a stranger: with a bot check, or because this address asks too much."""
        self._straight_until = time.monotonic() + STRAIGHT_FOR if bot else None

    def first(self) -> bool:
        """Whether asking as a stranger is most likely in vain."""
        until = self._straight_until
        return until is not None and time.monotonic() < until

    def ask(self, url: str) -> dict[str, Any] | None:
        """The video's page as the account; ``None`` when there is none to ask as (any more)."""
        if self.usable() is None:
            return None
        if not self._lock.acquire(timeout=MOST_WAIT):
            raise ProtocolError("busy", "another song is being asked for with the YouTube cookies")
        try:
            folder, upload = self._folder(), self.usable()  # it may have changed while waiting
            if folder is None or upload is None:
                self._ydl = self._id = None
                return None
            return self._ask(folder, upload, url)
        finally:
            self._lock.release()

    def _ask(self, folder: Path, upload: str, url: str) -> dict[str, Any] | None:
        self._log.start()
        if self._id != upload or self._ydl is None:
            self._ydl, self._id = self._session(folder, upload), upload
        if self._ydl is None:
            self._refuse(folder, upload)
            self._count(folder, upload, "the cookies file can't be read")
            return None
        info = why = None
        try:
            info = self._ydl.extract_info(url, download=False) or {}
        except Exception as e:
            why = _reason(e)
            if not self._log.said(NO_LONGER_VALID):
                raise
        finally:
            if self._log.said(NO_LONGER_VALID):
                self._refuse(folder, upload)
                why = "YouTube no longer accepts these cookies"
            else:
                self._keep(folder, upload)
            self._count(folder, upload, why)
        return info

    def _count(self, folder: Path, upload: str, why: str | None) -> None:
        """Write one use down; ``why`` it failed, if it did."""
        file = folder / f"{upload}.uses"
        part = folder / f"{upload}.{os.getpid()}.uses.part"
        now = int(time.time() * 1000)
        try:
            # Removed or replaced meanwhile: this use was of cookies nobody has any more.
            if str((folder / UPLOADED).stat().st_mtime_ns) != upload:
                return
            try:
                uses = json.loads(file.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                uses = {"used": 0, "failed": 0, "failures": []}
            uses["used"] += 1
            uses["last_used_at"] = now
            if why is not None:
                uses["failed"] += 1
                uses["failures"] = [{"at": now, "why": why}, *uses["failures"]][:FAILURES]
            with open(os.open(part, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w", encoding="utf-8") as f:
                json.dump(uses, f)
            os.replace(part, file)
        except Exception as e:  # noqa: BLE001 - the song plays all the same
            _say("a use can't be written down", e)
            with contextlib.suppress(OSError):
                part.unlink()

    def _session(self, folder: Path, upload: str) -> Any:
        """A ``YoutubeDL`` with the cookies as they were last renewed, else as they were uploaded.

        It must never be closed: ``close()`` writes the cookies over the file they came from."""
        options.load_yt_dlp()
        import yt_dlp

        for file in (folder / f"{upload}.session", folder / UPLOADED):
            if not file.exists():
                continue
            try:
                ydl = yt_dlp.YoutubeDL({**options.ydl_options(self._log), "cookiefile": str(file)})
                ydl.cookiejar  # noqa: B018 - reads the file now
                return ydl
            except Exception as e:  # noqa: BLE001 - its text may quote the file
                self._log.start()
                _say("the file can't be read", e)
        return None

    def _refuse(self, folder: Path, upload: str) -> None:
        self._ydl = self._id = None
        with contextlib.suppress(OSError):
            (folder / f"{upload}.session").unlink()
        try:
            (folder / f"{upload}.refused").touch(mode=0o600)
        except OSError as e:
            _say("that YouTube no longer accepts them can't be written down", e)

    def _keep(self, folder: Path, upload: str) -> None:
        """Write the cookies down as YouTube renewed them."""
        session = folder / f"{upload}.session"
        part = folder / f"{upload}.{os.getpid()}.part"
        try:
            with contextlib.suppress(FileNotFoundError):
                part.unlink()
            with open(os.open(part, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="utf-8") as f:
                self._ydl.cookiejar.save(f)
            os.replace(part, session)
        except Exception as e:  # noqa: BLE001 - the song plays all the same
            _say("the renewed ones can't be kept", e)
            with contextlib.suppress(OSError):
                part.unlink()
        # Removed or replaced meanwhile: chorusd has tidied up already, so this one is left to us.
        if self.usable() != upload:
            self._ydl = self._id = None
            with contextlib.suppress(OSError):
                session.unlink()
