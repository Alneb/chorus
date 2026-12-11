"""Normalising ytmusicapi and yt-dlp rows into the protocol's one ``item`` shape.

Ported from coldstore's ``runtime/music/ytm_helper.py`` (our own project; itself ported from
tuna's helper), reduced to the fields chorus's matcher needs, with the artist list kept whole
(every credited artist, not only the first: composer and performer credits must both reach the
stream matcher, DISCOVERY.md §10).

An item::

    {"kind": "song"|"video"|"album"|"artist",
     "id": str,                 # a video id (song, video), a browse id (album), a channel id (artist)
     "title": str,
     "artists": [{"name": str, "id": str|null}],
     "album": {"name": str, "id": str|null} | null,
     "duration_s": int|null, "year": int|null, "track": int|null,
     "thumbnail": str|null, "explicit": bool, "album_type": str|null,
     "plays": int|null}         # how often it was played ("265M plays")

Rows without an id are dropped: a row chorus can't play or open is noise.
"""

from __future__ import annotations

from typing import Any

Row = dict[str, Any]


def thumbnail(x: Row) -> str | None:
    """The largest thumbnail; ytmusicapi and yt-dlp both list them small to large."""
    ts = x.get("thumbnails") or []
    if ts and isinstance(ts[-1], dict):
        return ts[-1].get("url") or None
    t = x.get("thumbnail")
    return t if isinstance(t, str) and t else None


def artists(x: Row) -> list[dict[str, Any]]:
    out = []
    for a in x.get("artists") or []:
        if isinstance(a, dict) and a.get("name"):
            out.append({"name": a["name"], "id": a.get("id") or None})
    if not out and isinstance(x.get("artist"), str) and x["artist"]:
        out.append({"name": x["artist"], "id": None})
    return out


def album(x: Row) -> dict[str, Any] | None:
    a = x.get("album")
    if isinstance(a, dict) and a.get("name"):
        return {"name": a["name"], "id": a.get("id") or None}
    if isinstance(a, str) and a:
        return {"name": a, "id": None}
    return None


def seconds(x: Row) -> int | None:
    """Seconds, from the numeric field or an "M:SS" / "H:MM:SS" string."""
    for key in ("duration_seconds", "duration"):
        d = x.get(key)
        if isinstance(d, (int, float)) and not isinstance(d, bool) and d > 0:
            return int(round(d))
    s = x.get("duration") or x.get("length")
    if isinstance(s, str) and ":" in s:
        try:
            total = 0
            for part in s.split(":"):
                total = total * 60 + int(part)
            return total or None
        except ValueError:
            return None
    return None


def year(x: Row) -> int | None:
    try:
        y = int(x.get("year"))  # type: ignore[arg-type]
    except (TypeError, ValueError):
        return None
    return y if 1000 <= y <= 3000 else None


def plays(x: Row) -> int | None:
    """ytmusicapi's ``views`` ("265M", "4.2K", "698") as a count: a popularity hint."""
    v = x.get("views")
    if not isinstance(v, str) or not v:
        return None
    word = v.split()[0].replace(",", "")
    mult = {"K": 1e3, "M": 1e6, "B": 1e9}.get(word[-1:], 1)
    try:
        return round(float(word[:-1] if mult != 1 else word) * mult)
    except ValueError:
        return None


def _item(kind: str, id_: str | None, x: Row, **over: Any) -> Row | None:
    if not id_:
        return None
    item = {
        "kind": kind,
        "id": id_,
        "title": (x.get("title") or "").strip(),
        "artists": artists(x),
        "album": album(x),
        "duration_s": seconds(x),
        "year": year(x),
        "track": None,
        "thumbnail": thumbnail(x),
        "explicit": bool(x.get("isExplicit")),
        "album_type": None,
        "plays": plays(x),
    }
    item.update(over)
    return item


def song(x: Row, **over: Any) -> Row | None:
    """A YouTube Music song or video row (``resultType`` says which)."""
    kind = "video" if x.get("resultType") == "video" or x.get("videoType") == "MUSIC_VIDEO_TYPE_UGC" else "song"
    return _item(kind, x.get("videoId"), x, **over)


def album_row(x: Row) -> Row | None:
    return _item("album", x.get("browseId"), x, album=None, album_type=x.get("type") or None)


def artist_row(x: Row) -> Row | None:
    name = x.get("artist") or x.get("title") or ""
    return _item("artist", x.get("browseId"), {**x, "title": name}, artists=[], album=None)


def ytmusic_search_row(x: Row) -> Row | None:
    rt = x.get("resultType")
    if rt in ("song", "video"):
        return song(x)
    if rt in ("album", "single", "ep"):
        return album_row(x)
    if rt == "artist":
        return artist_row(x)
    return None


def youtube_entry(e: Row) -> Row | None:
    """A flat ``ytsearchN:`` entry from yt-dlp: an upload on YouTube (not YouTube Music)."""
    uploader = e.get("channel") or e.get("uploader")
    return _item(
        "video",
        e.get("id"),
        e,
        artists=[{"name": uploader, "id": e.get("channel_id")}] if uploader else [],
        album=None,
        thumbnail=thumbnail(e),
    )


def compact(rows: list[Row | None]) -> list[Row]:
    return [r for r in rows if r]
