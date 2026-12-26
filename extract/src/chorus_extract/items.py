"""Normalising ytmusicapi and yt-dlp rows into the protocol's one ``item`` shape.

Ported from coldstore's ``runtime/music/ytm_helper.py`` (our own project; itself ported from
tuna's helper), reduced to the fields chorus's matcher needs, with the artist list kept whole
(every credited artist, not only the first: composer and performer credits must both reach the
stream matcher, DISCOVERY.md §10).

An item::

    {"kind": "song"|"video"|"upload"|"album"|"artist",
     "id": str,                 # a video id (song, video), a SoundCloud track id (upload),
                                # a browse id (album), a channel id (artist); at SoundCloud
                                # the numbers of a playlist and of a user
     "title": str,
     "artists": [{"name": str, "id": str|null}],
     "album": {"name": str, "id": str|null} | null,
     "duration_s": int|null, "year": int|null, "track": int|null,
     "thumbnail": str|null, "explicit": bool, "isrc": str|null,
     "album_type": str|null,
     "plays": int|null}         # how often it was played ("265M plays")

Rows without an id are dropped: a row chorus can't play or open is noise.
"""

from __future__ import annotations

from typing import Any

Row = dict[str, Any]


def thumbnail(x: Row) -> str | None:
    """The largest thumbnail; ytmusicapi and yt-dlp both list them small to large."""
    t = x.get("thumbnail")
    # What plays next (`get_watch_playlist`) has the list under this name.
    ts = x.get("thumbnails") or (t if isinstance(t, list) else [])
    if ts and isinstance(ts[-1], dict):
        return ts[-1].get("url") or None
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
        "isrc": None,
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


def soundcloud_playable(t: Row) -> bool:
    """A SoundCloud track a guest can play in full: not blocked, not a 30 s preview (``SNIP``,
    Go+), and with at least one unencrypted, unsnipped transcoding (major-label tracks carry only
    DRM ones, which yt-dlp refuses)."""
    if t.get("streamable") is False or t.get("policy") in ("BLOCK", "SNIP"):
        return False
    for tc in (t.get("media") or {}).get("transcodings") or []:
        proto = ((tc or {}).get("format") or {}).get("protocol") or ""
        if tc.get("snipped") or proto.startswith(("ctr-", "cbc-")) or "encrypted" in proto:
            continue
        return True
    return False


def soundcloud_picture(art: Any) -> str | None:
    """A picture's address in the biggest size SoundCloud serves ("-large" is 100 px)."""
    return art.replace("-large.", "-t500x500.") if isinstance(art, str) and art else None


def soundcloud_album(a: Any) -> Row | None:
    """A SoundCloud album, EP or single (a playlist its owner says is a record; anybody's list of
    favourites isn't one).

    The artist is the one its songs are credited to, when that is one and the same (a label's
    account holds records of many artists), else the account. A record comes with its first songs
    whole: when none of them plays here (the labels' are for SoundCloud's own apps), it is left out."""
    if not isinstance(a, dict) or not a.get("id") or not a.get("is_album") or not (a.get("title") or "").strip():
        return None
    songs = [t for t in a.get("tracks") or [] if isinstance(t, dict) and t.get("title")]
    if songs and not any(soundcloud_playable(t) for t in songs):
        return None
    credits = [(t.get("publisher_metadata") or {}).get("artist") for t in songs]
    user = (a.get("user") or {}).get("username")
    artist = credits[0] if credits and credits[0] and len(set(credits)) == 1 else user
    released = a.get("release_date") or a.get("published_at") or a.get("created_at") or ""
    kind = a.get("set_type")
    return {
        "kind": "album",
        "id": str(a["id"]),
        "title": a["title"].strip(),
        "artists": [{"name": artist, "id": None}] if artist else [],
        "album": None,
        "duration_s": None,
        "year": year({"year": released[:4]}),
        "track": None,
        "thumbnail": soundcloud_picture(a.get("artwork_url")),
        "explicit": False,
        "isrc": None,
        "album_type": {"ep": "EP"}.get(kind, kind.capitalize()) if isinstance(kind, str) and kind else "Album",
        "plays": None,
    }


# An account with fewer followers, and not verified, is taken for a listener's.
FEW_FOLLOWERS = 100


def soundcloud_user(u: Any) -> Row | None:
    """A SoundCloud account that makes music: it has songs, and is verified or followed."""
    if not isinstance(u, dict) or not u.get("id") or not u.get("username") or not u.get("track_count"):
        return None
    if not u.get("verified") and (u.get("followers_count") or 0) < FEW_FOLLOWERS:
        return None
    return _item(
        "artist", str(u["id"]), {"title": u["username"]}, thumbnail=soundcloud_picture(u.get("avatar_url"))
    )


def soundcloud_track(t: Any) -> Row | None:
    """A SoundCloud api-v2 track as an ``upload`` item (the artist's own, or someone's upload).

    The artist is the label's credit (``publisher_metadata.artist``) when there is one, else the
    uploader; the album likewise. Durations are in milliseconds there. The artist has the account's id only when
    it is the artist's own: SoundCloud verified it and it is called so. Anybody can write a name into the credit."""
    if not isinstance(t, dict) or not t.get("id") or not soundcloud_playable(t):
        return None
    pm = t.get("publisher_metadata") or {}
    account = t.get("user") or {}
    user = account.get("username")
    artist = pm.get("artist") if isinstance(pm.get("artist"), str) and pm.get("artist") else user
    vouched = account.get("verified") is True and user and artist.casefold().strip() == user.casefold().strip()
    album_name = pm.get("album_title") or pm.get("release_title")
    dur = t.get("full_duration") or t.get("duration")
    released = t.get("release_date") or t.get("display_date") or t.get("created_at") or ""
    return {
        "kind": "upload",
        "id": str(t["id"]),
        "title": t.get("title") or "",
        "artists": [{"name": artist, "id": str(account["id"]) if vouched and account.get("id") else None}]
        if artist
        else [],
        "album": {"name": album_name, "id": None} if album_name else None,
        "duration_s": int(round(dur / 1000)) if isinstance(dur, (int, float)) and dur > 0 else None,
        "year": year({"year": released[:4]}),
        "track": None,
        "thumbnail": soundcloud_picture(t.get("artwork_url") or (t.get("user") or {}).get("avatar_url")),
        "explicit": bool(pm.get("explicit")),
        "isrc": pm.get("isrc") if isinstance(pm.get("isrc"), str) and pm.get("isrc") else None,
        "album_type": None,
        "plays": t.get("playback_count") if isinstance(t.get("playback_count"), int) else None,
    }
