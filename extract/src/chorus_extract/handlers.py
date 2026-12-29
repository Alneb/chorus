"""One function per request kind. Each returns the ``ok`` object or raises ``ProtocolError``.

Per worker thread: one ``YoutubeDL`` (built by ``options.ydl_options``) and one ``YTMusic()``
without auth, made on first use and kept, because building them costs more than a search
(a persistent ``YoutubeDL`` resolves in 2.1-3.1 s against 3.1-3.7 s per CLI call).
"""

from __future__ import annotations

import functools
import json
import platform
import re
import sys
import threading
import urllib.parse
from importlib.metadata import PackageNotFoundError, version
from typing import Any

from . import PROTOCOL_VERSION, account, items, options
from .protocol import (
    Album,
    Artist,
    Health,
    ProtocolError,
    Request,
    Resolve,
    ResolveItem,
    Search,
    Version,
    Watch,
    TryCookies,
)

LOG = options.WarningLog()
ACCOUNT = account.Account(LOG)
_local = threading.local()

# What yt-dlp's and ytmusicapi's errors mean, by their texts (lower case), asked in this order.
# YouTube turns this address or session away: nothing is wrong with the song or with yt-dlp. First,
# because the rate limit's text also reads like a missing video ("This content isn't available").
REFUSED = (
    "not a bot",
    "rate-limited by youtube",
    "isn't available, try again later",
    "captcha",
    "too many requests",
)
# This thing can't be had here, whoever asks and whenever: an answer, not a failure. An age check
# reads "Sign in to confirm your age", which was once taken for the bot check and paused YouTube.
GONE = (
    "drm protected",  # SoundCloud's label tracks: playable only in its own apps
    "video unavailable",
    "this video is unavailable",
    "this video is not available",
    "private video",
    "has been removed",
    "this video has been terminated",
    "does not exist",
    "account associated with this video has been terminated",
    "confirm your age",
    "age-restricted",
    "inappropriate for some users",
    "members-only",
    "join this channel",
    "requires payment",
    "in your country",
    "live event will begin",
    "premieres in",
)
# The network, where no status says it.
NETWORK = (
    "timed out",
    "connection reset",
    "connection refused",
    "temporary failure in name resolution",
    "network is unreachable",
)
# "HTTP Error 503: …" (yt-dlp) and "Server returned HTTP 503: …" (ytmusicapi).
STATUS = re.compile(r"\bhttp(?: ?error)? (\d{3})\b")
# Seconds a YouTube Music page may take: less than chorusd waits (10 s), so a worker is never held by
# an answer nobody waits for (ytmusicapi's own limit is 30 s).
YTMUSIC_TIMEOUT = 8


def _ydl():
    ydl = getattr(_local, "ydl", None)
    if ydl is None:
        options.load_yt_dlp()
        import yt_dlp

        ydl = yt_dlp.YoutubeDL(options.ydl_options(LOG))
        _local.ydl = ydl
    return ydl


def _ytm():
    ytm = getattr(_local, "ytm", None)
    if ytm is None:
        import requests
        from ytmusicapi import YTMusic

        session = requests.Session()
        session.request = functools.partial(session.request, timeout=YTMUSIC_TIMEOUT)
        # No auth: the owner has no YouTube Music account (DISCOVERY.md A7).
        ytm = YTMusic(requests_session=session)
        _local.ytm = ytm
    return ytm


def warm() -> None:
    """Build this thread's YoutubeDL and YTMusic now, before any request needs them: after a restart
    every worker was cold, and cold requests on a loaded machine ran past their deadlines, which
    looked like a hang and restarted it again. A failure here is the first request's to report."""
    try:
        _ydl()
        _ytm()
    except Exception as e:  # noqa: BLE001 - logged; the request that needs it says what broke
        print(f"warm-up: {type(e).__name__}: {e}"[:300], file=sys.stderr)


def _chain(e: BaseException) -> list[BaseException]:
    """`e` and what it wraps: yt-dlp keeps the cause in ``exc_info`` or ``cause``."""
    out: list[BaseException] = []
    todo: list[Any] = [e]
    while todo and len(out) < 10:
        x = todo.pop(0)
        if not isinstance(x, BaseException) or any(x is o for o in out):
            continue
        out.append(x)
        todo += [(getattr(x, "exc_info", None) or (None, None))[1], getattr(x, "cause", None), x.__cause__]
    return out


def _text(e: BaseException) -> str:
    return str(e).lower().replace("\u2019", "'")


def refused(e: BaseException) -> bool:
    """YouTube turned this session away (its bot check, its rate limit)."""
    return any(s in _text(e) for s in REFUSED)


def bot_check(e: BaseException) -> bool:
    """Whether YouTube wants a sign-in to believe that a person asks."""
    return "not a bot" in _text(e)


def _network(e: BaseException) -> bool:
    """The service wasn't reached, or answered something that isn't its API (a block page)."""
    kinds: tuple[type[BaseException], ...] = (TimeoutError, ConnectionError, json.JSONDecodeError)
    try:  # without importing them at module load
        import requests
        from yt_dlp.networking.exceptions import TransportError

        kinds += (requests.ConnectionError, requests.Timeout, TransportError)
    except ImportError:  # pragma: no cover - both are pinned dependencies
        pass
    return isinstance(e, kinds)


def classify(e: BaseException) -> ProtocolError:
    """A provider-side exception as a protocol error with its class."""
    if isinstance(e, ProtocolError):
        return e
    text, said = _text(e), str(e)[:300]
    if refused(e):
        return ProtocolError("unavailable", said)
    if any(s in text for s in GONE):
        return ProtocolError("not_found", said)
    if status := STATUS.search(text):
        code = int(status[1])
        if code in (404, 410):
            return ProtocolError("not_found", said)
        if code in (408, 429) or code >= 500:
            return ProtocolError("unavailable", said)
        # 400, 401, 403: it no longer takes what yt-dlp sends, which is breakage.
    elif any(s in text for s in NETWORK) or any(_network(x) for x in _chain(e)):
        return ProtocolError("unavailable", said)
    # Anything else (a KeyError from a changed page, an ExtractorError…) smells like breakage.
    return ProtocolError("extractor", f"{type(e).__name__}: {said}")


def _pkg(name: str) -> str | None:
    try:
        return version(name)
    except PackageNotFoundError:
        return None


def versions() -> dict[str, Any]:
    return {
        "protocol": PROTOCOL_VERSION,
        "python": platform.python_version(),
        "yt_dlp": _pkg("yt-dlp"),
        "ytmusicapi": _pkg("ytmusicapi"),
        "yt_dlp_ejs": _pkg("yt-dlp-ejs"),
        "js_runtimes": options.js_available(),
        "look_up_clients": options.look_up_clients(),
    }


def health() -> dict[str, Any]:
    """Offline self-checks only (the canary is what talks to the providers)."""
    v = versions()
    problems = []
    for pkg in ("yt_dlp", "ytmusicapi", "yt_dlp_ejs"):
        if not v[pkg]:
            problems.append(f"{pkg} is not installed")
    if not v["js_runtimes"]:
        problems.append(
            "no JS runtime found (wanted: "
            + ", ".join(options.js_preference())
            + "): YouTube's challenges can't be solved"
        )
    try:
        _ydl()
        _ytm()
    except Exception as e:  # noqa: BLE001 - reported as data
        problems.append(f"can't build the extractors: {type(e).__name__}: {e}")
    return {**v, "problems": problems}


# SoundCloud's own API, the one yt-dlp's ``scsearch`` calls. Its raw rows say whether a track
# is playable (DRM, 30 s previews) and carry the label's credits; yt-dlp's flat entries don't.
SOUNDCLOUD_API = "https://api-v2.soundcloud.com/"
# The most rows, and the most tracks named by their ids, that one request may ask for.
MAX_ROWS_ASKED = 50
# The songs of an album are read up to this many: five requests at most.
MAX_ALBUM_TRACKS = 200


def _soundcloud(path: str, **query: Any) -> Any:
    """A raw api-v2 answer through yt-dlp's SoundCloud extractor, which owns the client id (scraped
    from soundcloud.com's scripts, cached, refreshed on 401/403). Its ``_call_api`` is internal
    to yt-dlp: a change there shows as an ``extractor`` error and the canary catches it."""
    ie = _ydl().get_info_extractor("SoundcloudSearch")
    ie.initialize()
    return ie._call_api(  # noqa: SLF001 - see the docstring
        SOUNDCLOUD_API + path, path, query=query, headers=getattr(ie, "_HEADERS", None) or {}, note=f"Asking for {path}"
    )


def _collection(page: Any) -> list[Any]:
    rows = page.get("collection") if isinstance(page, dict) else page
    return rows if isinstance(rows, list) else []


SOUNDCLOUD_ROWS = {
    "tracks": ("search/tracks", items.soundcloud_track),
    "albums": ("search/albums", items.soundcloud_album),
    "artists": ("search/users", items.soundcloud_user),
}


def soundcloud_search(r: Search) -> dict[str, Any]:
    path, row = SOUNDCLOUD_ROWS[r.scope]
    # Ask for more than wanted: unplayable (DRM, preview) rows and accounts of listeners are dropped.
    want = min(MAX_ROWS_ASKED, r.limit * 2)
    rows = _collection(_soundcloud(path, q=r.query, limit=want, offset=0, linked_partitioning=1))
    return {"items": items.compact([row(t) for t in rows])[: r.limit]}


def soundcloud_album(r: Album) -> dict[str, Any]:
    a = _soundcloud(f"playlists/{r.browse_id}", representation="full")
    head = items.soundcloud_album(a)
    if not head:
        raise ProtocolError("not_found", "SoundCloud has no such album, or none of it plays here")
    listed = [t for t in a.get("tracks") or [] if isinstance(t, dict) and t.get("id")][:MAX_ALBUM_TRACKS]
    # Only the first few come whole; the rest are ids, and are asked for together.
    whole = {t["id"]: t for t in listed if t.get("title")}
    bare = [t["id"] for t in listed if t["id"] not in whole]
    for i in range(0, len(bare), MAX_ROWS_ASKED):
        ids = ",".join(str(n) for n in bare[i : i + MAX_ROWS_ASKED])
        whole.update({t["id"]: t for t in _collection(_soundcloud("tracks", ids=ids)) if t.get("id")})
    tracks = []
    for n, t in enumerate(listed, start=1):
        it = items.soundcloud_track(whole.get(t["id"]))
        if it:
            tracks.append({**it, "album": {"name": head["title"], "id": head["id"]}, "track": n})
    return {
        "title": head["title"],
        "artists": head["artists"],
        "year": head["year"],
        "album_type": head["album_type"],
        "thumbnail": head["thumbnail"] or (tracks[0]["thumbnail"] if tracks else None),
        "tracks": tracks,
    }


def soundcloud_artist(r: Artist) -> dict[str, Any]:
    u = _soundcloud(f"users/{r.channel_id}")
    if not isinstance(u, dict) or not u.get("username"):
        raise ProtocolError("not_found", "SoundCloud has no such user")

    def rows(what: str, row) -> list[dict[str, Any]]:
        page = _soundcloud(f"users/{r.channel_id}/{what}", limit=MAX_ROWS_ASKED)
        return items.compact([row(x) for x in _collection(page)])

    records = rows("albums", items.soundcloud_album)
    single = ("single", "ep")
    return {
        "name": u["username"],
        "thumbnail": items.soundcloud_picture(u.get("avatar_url")),
        "songs": rows("toptracks", items.soundcloud_track),
        "albums": [a for a in records if (a["album_type"] or "").lower() not in single],
        "singles": [a for a in records if (a["album_type"] or "").lower() in single],
        "related": [],
    }


def search(r: Search) -> dict[str, Any]:
    if r.provider == "soundcloud":
        return soundcloud_search(r)
    if r.provider == "youtube":
        # Flat search: ids, titles, durations and channels without a page per video.
        info = _flat(f"ytsearch{r.limit}:{r.query}")
        return {"items": items.compact([items.youtube_entry(e) for e in info.get("entries") or []])}
    rows = _ytm().search(r.query, filter=r.scope, limit=r.limit)
    return {"items": items.compact([items.ytmusic_search_row(x) for x in rows])[: r.limit]}


def _flat(url: str) -> dict[str, Any]:
    """A flat extraction (playlist entries without their pages), with the shared options."""
    ydl = _ydl()
    saved = ydl.params.get("extract_flat")
    ydl.params["extract_flat"] = "in_playlist"
    try:
        return ydl.extract_info(url, download=False) or {}
    finally:
        ydl.params["extract_flat"] = saved


def _expiry(url: str) -> int | None:
    """Google's stream URLs say when they stop working (``expire=<unix s>``; 6 h, measured)."""
    q = urllib.parse.parse_qs(urllib.parse.urlsplit(url).query)
    try:
        return int(q["expire"][0])
    except (KeyError, IndexError, ValueError):
        return None


def _has_audio(info: dict[str, Any]) -> bool:
    """Whether the answer has a format that is only sound (chorus's, or any at all)."""
    fmt = (info.get("requested_formats") or [info])[0]
    return bool(fmt.get("url")) and fmt.get("vcodec") in (None, "none")


def _video(url: str, cookies: bool = False) -> dict[str, Any]:
    """A video's page through yt-dlp: the light way first (``options.light_youtube_args``), then
    yt-dlp's own default for what that can't play, or answers only with a picture. Not after a rate
    limit or a dead network: asking six more times makes those worse.

    A session YouTube turned away is thrown out: it goes by the visitor it once gave us, and this
    thread would go on being that visitor until the process ended. A bot check is asked once more, as
    somebody new and yt-dlp's own way: it comes and goes, and one client may get it while another
    plays (2026-12-24).

    With `cookies` (a person asked, and an administrator uploaded them), the once more is as that account
    instead, and for a while after a bot check the account is asked first (``account.py``). Never after a rate
    limit: that is about this address, whoever asks."""
    if cookies and ACCOUNT.first():
        if (info := ACCOUNT.ask(url)) is not None:
            return info
        LOG.start()  # what cookies that no longer work said is no part of a stranger's answer
    ydl = _ydl()
    saved = ydl.params.get("extractor_args")
    ydl.params["extractor_args"] = {**(saved or {}), "youtube": options.light_youtube_args()}
    try:
        info = ydl.extract_info(url, download=False) or {}
        if _has_audio(info):
            return info
        print("the light way has no audio of its own, trying yt-dlp's default", file=sys.stderr)
    except Exception as e:  # noqa: BLE001 - the second try reports what is really wrong
        if classify(e).cls == "unavailable":
            if refused(e):
                _local.ydl = None
                ACCOUNT.stranger_refused(bot_check(e))
            if not bot_check(e):
                raise
            if cookies and (info := ACCOUNT.ask(url)) is not None:
                return info
        print(f"the light way failed, trying yt-dlp's default: {e}"[:300], file=sys.stderr)
    finally:
        ydl.params["extractor_args"] = saved or {}
    LOG.start()  # the first try's lines say nothing about this answer
    try:
        return _ydl().extract_info(url, download=False) or {}
    except Exception as e:  # noqa: BLE001 - only looked at
        if refused(e):
            _local.ydl = None
            ACCOUNT.stranger_refused(bot_check(e))
        raise


def resolve(r: Resolve) -> dict[str, Any]:
    host = "music.youtube.com" if r.provider == "ytmusic" else "www.youtube.com"
    info = _video(f"https://{host}/watch?v={r.video_id}", r.cookies)
    if not info:
        raise ProtocolError("extractor", "yt-dlp answered nothing")
    fmt = (info.get("requested_formats") or [info])[0]
    url = fmt.get("url") or info.get("url")
    if not url:
        raise ProtocolError("extractor", "no stream URL in yt-dlp's answer")
    artists_ = info.get("artists") or ([info["artist"]] if info.get("artist") else [])
    return {
        "url": url,
        "format_id": fmt.get("format_id"),
        "ext": fmt.get("ext"),
        "acodec": fmt.get("acodec"),
        "abr": round(fmt["abr"]) if fmt.get("abr") else None,  # kbps, whole
        "asr": fmt.get("asr"),
        "filesize": fmt.get("filesize") or fmt.get("filesize_approx"),
        "protocol": fmt.get("protocol"),
        "http_headers": fmt.get("http_headers") or {},
        "expires_at": _expiry(url),
        # YouTube's URLs answer 403 until this Unix time (yt-dlp sleeps for it before a download;
        # whoever fetches the URL must too).
        "available_at": fmt.get("available_at"),
        "duration_ms": round(info["duration"] * 1000) if info.get("duration") else None,
        "title": info.get("track") or info.get("title"),
        "artists": [a for a in artists_ if isinstance(a, str)],
        "album": info.get("album"),
        "release_year": info.get("release_year"),
    }


def try_cookies(r: TryCookies) -> dict[str, Any]:
    """Asked as the uploaded account alone; ``account.py`` counts the use and marks cookies YouTube refuses."""
    try:
        return {"works": bool(ACCOUNT.ask(f"https://www.youtube.com/watch?v={r.video_id}"))}
    except ProtocolError:
        raise
    except Exception:  # noqa: BLE001 - counted with its reason beside the cookies
        return {"works": False}


def _item_url(r: ResolveItem) -> str:
    if r.provider == "soundcloud":
        return f"https://api.soundcloud.com/tracks/{r.item}"
    return r.item  # a Bandcamp track page, shape-checked by the protocol


def _token_expiry(url: str) -> int | None:
    """Bandcamp's ``token=<unix s>_<hash>`` and SoundCloud's ``Policy`` both say when a URL
    stops working; Bandcamp's is in the query."""
    q = urllib.parse.parse_qs(urllib.parse.urlsplit(url).query)
    try:
        return int(q["token"][0].split("_", 1)[0])
    except (KeyError, IndexError, ValueError):
        return _expiry(url)


def resolve_item(r: ResolveItem) -> dict[str, Any]:
    info = _ydl().extract_info(_item_url(r), download=False)
    if not info:
        raise ProtocolError("extractor", "yt-dlp answered nothing")
    fmt = (info.get("requested_formats") or [info])[0]
    url = fmt.get("url") or info.get("url")
    if not url:
        raise ProtocolError("extractor", "no stream URL in yt-dlp's answer")
    artist = info.get("artist") or info.get("uploader")
    return {
        "url": url,
        "format_id": fmt.get("format_id"),
        "ext": fmt.get("ext"),
        "acodec": fmt.get("acodec"),
        "abr": round(fmt["abr"]) if fmt.get("abr") else None,
        "asr": fmt.get("asr"),
        "filesize": fmt.get("filesize") or fmt.get("filesize_approx"),
        "protocol": fmt.get("protocol"),
        "http_headers": fmt.get("http_headers") or {},
        "expires_at": _token_expiry(url),
        "available_at": None,
        "duration_ms": round(info["duration"] * 1000) if info.get("duration") else None,
        "title": info.get("track") or info.get("title"),
        "artists": [artist] if isinstance(artist, str) else [],
        "album": info.get("album"),
        "release_year": info.get("release_year"),
    }


# The most songs read of a person's playlist: ten requests of a hundred, within what chorusd waits.
MAX_PLAYLIST_TRACKS = 1000
# How the ids of people's own playlists begin; an album's begins otherwise (`MPREb_`, `OLAK5uy_`).
PLAYLIST = ("PL", "FL", "UU", "RDCLAK")


def playlist(r: Album) -> dict[str, Any]:
    """A public or unlisted playlist of YouTube's, in the form of an album."""
    try:
        p = _ytm().get_playlist(r.browse_id, limit=MAX_PLAYLIST_TRACKS)
    except Exception as e:
        # YouTube calls the id of a private or missing one a bad request; ytmusicapi finds no list in the page.
        if isinstance(e, KeyError) or re.search(r"\bhttp (400|403|404)\b", _text(e)):
            raise ProtocolError("not_found", "YouTube shows no such playlist") from e
        raise
    tracks = [items.song(t) for t in p.get("tracks") or []]
    return {
        "title": p.get("title") or "",
        "artists": [],
        "year": None,
        "album_type": "Playlist",
        "thumbnail": items.thumbnail(p),
        "tracks": items.compact(tracks)[:MAX_PLAYLIST_TRACKS],
    }


def album(r: Album) -> dict[str, Any]:
    if r.provider == "soundcloud":
        return soundcloud_album(r)
    if r.browse_id.startswith(PLAYLIST):
        return playlist(r)
    a = _ytm().get_album(r.browse_id)
    fallback_album = {"name": a.get("title") or "", "id": r.browse_id}
    tracks = []
    for n, t in enumerate(a.get("tracks") or [], start=1):
        it = items.song(t, album=items.album(t) or fallback_album, track=t.get("trackNumber") or n)
        if it and not it["artists"]:
            it["artists"] = items.artists(a)
        tracks.append(it)
    return {
        "title": a.get("title") or "",
        "artists": items.artists(a),
        "year": items.year(a),
        "album_type": a.get("type") or None,
        "thumbnail": items.thumbnail(a),
        "tracks": items.compact(tracks),
    }


def artist(r: Artist) -> dict[str, Any]:
    if r.provider == "soundcloud":
        return soundcloud_artist(r)
    a = _ytm().get_artist(r.channel_id)

    def section(key: str, f) -> list[dict[str, Any]]:
        return items.compact([f(x) for x in ((a.get(key) or {}).get("results") or [])])

    return {
        "name": a.get("name") or "",
        "thumbnail": items.thumbnail(a),
        "songs": section("songs", items.song),
        "albums": section("albums", items.album_row),
        "singles": section("singles", items.album_row),
        "related": section("related", items.artist_row),
    }


def watch(r: Watch) -> dict[str, Any]:
    try:
        w = _ytm().get_watch_playlist(videoId=r.video_id, limit=r.limit)
    except Exception as e:
        # A song YouTube makes no radio of. ytmusicapi takes it for a private playlist, a failure that kept every other
        # song waiting (report of 2026-12-27).
        if not refused(e) and "no content returned" in _text(e):
            raise ProtocolError("not_found", "YouTube makes no radio of this song") from e
        raise
    return {"tracks": items.compact([items.song(t) for t in w.get("tracks") or []])[: r.limit]}


def handle(req: Request) -> dict[str, Any]:
    """Run one request; ``ProtocolError`` carries any failure's class."""
    try:
        if isinstance(req, Search):
            return search(req)
        if isinstance(req, Resolve):
            return resolve(req)
        if isinstance(req, TryCookies):
            return try_cookies(req)
        if isinstance(req, ResolveItem):
            return resolve_item(req)
        if isinstance(req, Album):
            return album(req)
        if isinstance(req, Artist):
            return artist(req)
        if isinstance(req, Watch):
            return watch(req)
        if isinstance(req, Health):
            return health()
        if isinstance(req, Version):
            return versions()
    except Exception as e:  # noqa: BLE001 - every failure becomes a typed answer
        raise classify(e) from e
    raise ProtocolError("internal", f"no handler for {type(req).__name__}")

