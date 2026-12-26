"""The JSON-lines protocol: typed requests in, one answer line per request out.

A request is one line ``{"id": <int>, "kind": "<kind>", ...fields}``. The answer is one line,
either ``{"id", "ok": {...}, "warnings": [...]}`` or ``{"id", "err": {"class", "message"},
"warnings": [...]}``. The Rust side mirrors this as a ``Request`` and a ``Response`` enum
(chorus-providers ``extract::protocol``), so an unknown kind is a compile error there and a typed
``bad_request`` here.

Error classes (the Rust ``ExtractError`` maps them one to one):

* ``bad_request``: the request itself is wrong (unknown kind, a malformed id); never retried;
* ``not_found``: the provider says the thing doesn't exist (a removed video);
* ``unavailable``: the provider couldn't be reached or refused for now; retried later;
* ``extractor``: yt-dlp or ytmusicapi failed in a way that smells like breakage (a changed page);
  the supervisor counts it toward ``Broken`` health;
* ``internal``: a bug here;
* ``busy``: the request waited out its deadline in this process's queue and never ran: nothing
  was asked of the provider, so no provider's breaker counts it.

A request line may carry ``deadline_ms``, the time chorusd will wait for it: a worker that picks
it up later answers ``busy`` instead of running it (nobody waits for that answer any more). A
worker that does start one first writes ``{"id", "started": true}``, so chorusd can tell a
request that ran too long (the provider's fault) from one that waited in the queue (ours).

``version`` and ``ping`` are answered on the reader thread, never behind busy workers: ``ping``
reports the workers' load, so chorusd can tell a loaded process from one whose workers are stuck.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from typing import Literal, Union

# A YouTube video id: 11 characters of the URL-safe base64 alphabet.
VIDEO_ID = re.compile(r"^[A-Za-z0-9_-]{11}$")
# A YouTube Music browse id (an album `MPREb_…`, a playlist `OLAK5uy_…`) or a channel id (`UC…`):
# URL-safe characters only, bounded, so it can't smuggle a path or a URL.
BROWSE_ID = re.compile(r"^[A-Za-z0-9_-]{2,64}$")

ErrorClass = Literal["bad_request", "not_found", "unavailable", "extractor", "internal", "busy"]


class ProtocolError(Exception):
    """A failure with its class; the loop turns it into an ``err`` answer."""

    def __init__(self, cls: ErrorClass, message: str):
        super().__init__(message)
        self.cls = cls
        self.message = message


# A SoundCloud id (a track's, an album's, a user's: a positive integer, as text) and a Bandcamp track page.
SOUNDCLOUD_ID = re.compile(r"^[1-9][0-9]{0,19}$")
BANDCAMP_TRACK = re.compile(r"^https://[A-Za-z0-9.-]{1,253}/track/[A-Za-z0-9_-]+$")

# The providers the sidecar serves. YouTube Music and YouTube share video ids; SoundCloud has
# numeric track ids; Bandcamp has item URLs (B2).
Provider = Literal["ytmusic", "youtube", "soundcloud", "bandcamp"]
PROVIDERS = ("ytmusic", "youtube", "soundcloud", "bandcamp")
# Providers whose streams are named by an ``item`` (``resolve_item``), not a video id.
ItemProvider = Literal["soundcloud", "bandcamp"]
ITEM_SHAPES = {"soundcloud": SOUNDCLOUD_ID, "bandcamp": BANDCAMP_TRACK}

# Providers whose albums and artists have pages here, with the shape of a page's id.
PageProvider = Literal["ytmusic", "soundcloud"]
PAGE_SHAPES = {"ytmusic": BROWSE_ID, "soundcloud": SOUNDCLOUD_ID}

# What a search asks for. YouTube Music always asks a *filtered* page (unfiltered
# song rows lack album and duration); YouTube only has videos.
# SoundCloud has ``tracks``, ``albums`` and ``artists``.
SearchScope = Literal["songs", "albums", "artists", "videos", "tracks"]
SCOPES = ("songs", "albums", "artists", "videos", "tracks")

MAX_LIMIT = 50


@dataclass(frozen=True)
class Search:
    provider: Provider
    query: str
    scope: SearchScope
    limit: int


@dataclass(frozen=True)
class Resolve:
    provider: Provider
    video_id: str
    # Whether YouTube may be asked with the uploaded cookies when it refuses a stranger: a person asked.
    cookies: bool = False


@dataclass(frozen=True)
class TryCookies:
    """Whether YouTube accepts the cookies uploaded just now, asked of one video."""

    video_id: str


@dataclass(frozen=True)
class ResolveItem:
    """A SoundCloud track id or a Bandcamp track page, through yt-dlp."""

    provider: ItemProvider
    item: str


@dataclass(frozen=True)
class Album:
    browse_id: str
    provider: PageProvider = "ytmusic"


@dataclass(frozen=True)
class Artist:
    channel_id: str
    provider: PageProvider = "ytmusic"


@dataclass(frozen=True)
class Watch:
    video_id: str
    limit: int


@dataclass(frozen=True)
class Health:
    pass


@dataclass(frozen=True)
class Version:
    pass


@dataclass(frozen=True)
class Ping:
    """The workers' load (``__main__.Load``), answered on the reader thread."""


Request = Union[Search, Resolve, TryCookies, ResolveItem, Album, Artist, Watch, Health, Version, Ping]

# The longest ``deadline_ms`` taken (chorusd's longest deadline is 15 s).
MAX_DEADLINE_MS = 10 * 60 * 1000


def _str(obj: dict, key: str) -> str:
    v = obj.get(key)
    if not isinstance(v, str):
        raise ProtocolError("bad_request", f"`{key}` must be a string")
    return v


def _limit(obj: dict, default: int) -> int:
    v = obj.get("limit", default)
    if not isinstance(v, int) or isinstance(v, bool) or not 1 <= v <= MAX_LIMIT:
        raise ProtocolError("bad_request", f"`limit` must be an integer in 1..={MAX_LIMIT}")
    return v


def _provider(obj: dict) -> Provider:
    p = _str(obj, "provider")
    if p not in PROVIDERS:
        raise ProtocolError("bad_request", f"unknown provider `{p}`")
    return p  # type: ignore[return-value]


def _page(obj: dict, key: str) -> tuple[str, PageProvider]:
    """A page's id and its provider: YouTube Music when the request names none."""
    provider = _provider(obj) if "provider" in obj else "ytmusic"
    if provider not in PAGE_SHAPES:
        raise ProtocolError("bad_request", f"{provider} has no pages here")
    return _id(obj, key, PAGE_SHAPES[provider]), provider  # type: ignore[return-value]


def _id(obj: dict, key: str, shape: re.Pattern[str]) -> str:
    v = _str(obj, key)
    if not shape.match(v):
        raise ProtocolError("bad_request", f"`{key}` is not a valid id")
    return v


def parse(obj: object) -> tuple[int, Request]:
    """The request id and the typed request. Raises ``ProtocolError`` (with the id when known)."""
    if not isinstance(obj, dict):
        raise ProtocolError("bad_request", "a request must be a JSON object")
    rid = obj.get("id")
    if not isinstance(rid, int) or isinstance(rid, bool) or rid < 0:
        raise ProtocolError("bad_request", "`id` must be a non-negative integer")
    kind = obj.get("kind")
    try:
        if kind == "search":
            q = _str(obj, "query").strip()
            if not q or len(q) > 300:
                raise ProtocolError("bad_request", "`query` must be 1..300 characters")
            scope = _str(obj, "scope")
            if scope not in SCOPES:
                raise ProtocolError("bad_request", f"unknown scope `{scope}`")
            provider = _provider(obj)
            if provider == "youtube" and scope != "videos":
                raise ProtocolError("bad_request", "YouTube search has only the `videos` scope")
            if (scope == "tracks" and provider != "soundcloud") or (
                provider == "soundcloud" and scope not in ("tracks", "albums", "artists")
            ):
                raise ProtocolError("bad_request", "SoundCloud has `tracks` (its own scope), `albums` and `artists`")
            if provider == "bandcamp":
                raise ProtocolError("bad_request", "Bandcamp is searched by chorusd itself")
            return rid, Search(provider, q, scope, _limit(obj, 20))  # type: ignore[arg-type]
        if kind == "resolve":
            provider = _provider(obj)
            if provider in ITEM_SHAPES:
                raise ProtocolError("bad_request", f"{provider} streams are resolved with `resolve_item`")
            cookies = obj.get("cookies", False)
            if not isinstance(cookies, bool):
                raise ProtocolError("bad_request", "`cookies` must be true or false")
            return rid, Resolve(provider, _id(obj, "video_id", VIDEO_ID), cookies)
        if kind == "try_cookies":
            return rid, TryCookies(_id(obj, "video_id", VIDEO_ID))
        if kind == "resolve_item":
            provider = _provider(obj)
            if provider not in ITEM_SHAPES:
                raise ProtocolError("bad_request", f"{provider} streams are resolved with `resolve`")
            return rid, ResolveItem(provider, _id(obj, "item", ITEM_SHAPES[provider]))  # type: ignore[arg-type]
        if kind == "album":
            return rid, Album(*_page(obj, "browse_id"))
        if kind == "artist":
            return rid, Artist(*_page(obj, "channel_id"))
        if kind == "watch":
            return rid, Watch(_id(obj, "video_id", VIDEO_ID), _limit(obj, 25))
        if kind == "health":
            return rid, Health()
        if kind == "version":
            return rid, Version()
        if kind == "ping":
            return rid, Ping()
    except ProtocolError as e:
        e.request_id = rid  # type: ignore[attr-defined]
        raise
    err = ProtocolError("bad_request", f"unknown kind `{kind}`")
    err.request_id = rid  # type: ignore[attr-defined]
    raise err


def deadline_ms(obj: dict) -> int | None:
    """The request's ``deadline_ms`` (how long chorusd waits for it), when it carries one."""
    v = obj.get("deadline_ms")
    if v is None:
        return None
    if not isinstance(v, int) or isinstance(v, bool) or not 0 < v <= MAX_DEADLINE_MS:
        err = ProtocolError("bad_request", f"`deadline_ms` must be an integer in 1..={MAX_DEADLINE_MS}")
        err.request_id = obj.get("id")  # type: ignore[attr-defined]
        raise err
    return v
