#!/usr/bin/env python3
"""Merge several listening-history exports into ONE ListenBrainz-format zip for `chorusd import listenbrainz`.

Why a ListenBrainz zip: chorus already imports that shape (crates/chorus-providers/src/import/listenbrainz.rs),
it carries MBIDs, durations and `duration_played_ms`, and unknown `additional_info` keys survive in each
listen's `original` JSON. So the merged file needs no new importer, and nothing from the sources is lost.

Inputs (any number of each, all optional):
  --lb       ListenBrainz export zip (`listens/<y>/<m>.jsonl` + `feedback.jsonl`), or an old one-array .json
  --lastfm   Last.fm CSV (`uts,utc_time,artist,artist_mbid,album,album_mbid,track,track_mbid`, the
             lastfm.ghan.nl / benjaminbenben exporter)
  --lastfm-old  older Last.fm CSVs: NOT listens (every timestamp is in the newest one), read only for the
             names Last.fm renamed since (written to `aliases.json` as evidence for artist dedup)
  --spotify  Spotify Extended Streaming History zip(s) or `Streaming_History_Audio_*.json`

Merge rules (measured on the owner's data, session 014, docs/design/LISTEN-MERGE.md):
  1. Every source is normalised to one record: start time, artist, title, release, MBIDs, duration, played.
     Spotify's `ts` is when the play ENDED, so start = ts - ms_played.
  2. Same listen in two sources = same normalised title, artist compatible (equal, one containing the other,
     or the times within 120 s), and start times within a window: 300 s LB<->Last.fm (the same scrobble seen
     by both; 0 s for 93 %), 600 s Spotify<->scrobble (scrobblers stamp start, Spotify's end minus played is
     an estimate). Matching is one-to-one, nearest first, so a song on repeat never collapses.
  3. The kept listen takes the best of each field: LB first (msid, MBID mapping), then Last.fm (MBIDs, the
     current canonical names), then Spotify (track URI, played time, reason_end/skipped/shuffle/offline).
     `additional_info.chorus_sources` lists every source that saw it.
  4. Same play reported twice, sources ignored: same title, starts closer than half the track (>= 30 s).
     Then different sources within 2 s with similar titles (names corrected later). Then two Last.fm scrobbles
     one track length apart with a single Spotify play (start- vs end-stamping scrobblers). See same_play,
     same_second, double_scrobble.
  5. Spotify-only rows: podcasts/audiobooks/no-metadata rows dropped; a row counts when played >= 4 min or
     >= 50 % of a track length known from the other sources; unknown length -> kept when played >= 30 s and
     tagged `chorus_listen_rule: "unknown_length"` (the server re-judges once linked to a recording).
     Shorter rows are dropped and counted in the report.

Output: <out>.zip (listens/<y>/<m>.jsonl, feedback.jsonl copied from the newest LB zip, user.json) plus
<out>.report.json (counts per source and rule) and <out>.aliases.json. Everything is narrated on stderr.

Privacy: Spotify's ip_addr / user_agent / username are never copied. Paths are arguments; nothing here
names a person or a file of theirs.
"""
from __future__ import annotations

import argparse
import bisect
import collections
import csv
import dataclasses
import difflib
import datetime as dt
import enum
import io
import json
import re
import sys
import zipfile
from pathlib import Path

import normal


def log(stage: str, msg: str) -> None:
    print(f"[listen-merge] {stage}: {msg}", file=sys.stderr, flush=True)


class Source(enum.Enum):
    """Priority order = declaration order (lower wins a field)."""

    LISTENBRAINZ = "listenbrainz"
    LASTFM = "lastfm"
    SPOTIFY = "spotify"

    @property
    def rank(self) -> int:
        return list(Source).index(self)


@dataclasses.dataclass
class Listen:
    source: Source
    start: int  # unix seconds, when the play started (estimated for Spotify)
    artist: str
    title: str
    release: str | None = None
    recording_mbid: str | None = None
    release_mbid: str | None = None
    artist_mbids: list[str] = dataclasses.field(default_factory=list)
    duration_ms: int | None = None
    played_ms: int | None = None
    lb_line: dict | None = None  # the untouched LB object, kept as the base when present
    extra: dict = dataclasses.field(default_factory=dict)  # source-specific facts for additional_info
    sources: set[str] = dataclasses.field(default_factory=set)

    def __post_init__(self) -> None:
        self.sources.add(self.source.value)


def norm(s: str | None) -> str:
    """Case-, accent- and punctuation-free key; keeps non-Latin letters (凛として時雨 stays itself). Chorus's own
    `fold` without spaces (normal.py, checked against the Rust rules), so "A & B" and "A and B" are one name."""
    return normal.compact(s)


# ---------------------------------------------------------------- readers

def read_lb(path: Path) -> tuple[list[Listen], bytes | None]:
    """An LB export zip (+ its feedback.jsonl) or an old one-array JSON."""
    def to_listen(j: dict) -> Listen | None:
        t = j.get("track_metadata") or {}
        if not t.get("artist_name") or not t.get("track_name") or j.get("listened_at") is None:
            return None
        info = t.get("additional_info") or {}
        mp = t.get("mbid_mapping") or {}
        return Listen(Source.LISTENBRAINZ, int(float(j["listened_at"])), t["artist_name"], t["track_name"],
                      release=t.get("release_name"),
                      recording_mbid=info.get("recording_mbid") or mp.get("recording_mbid"),
                      release_mbid=info.get("release_mbid") or mp.get("release_mbid"),
                      artist_mbids=info.get("artist_mbids") or mp.get("artist_mbids") or [],
                      duration_ms=info.get("duration_ms"), lb_line=j)

    out, feedback = [], None
    if zipfile.is_zipfile(path):
        z = zipfile.ZipFile(path)
        for n in sorted(z.namelist()):
            if n.startswith("listens/") and n.endswith(".jsonl"):
                for line in z.open(n):
                    if line.strip() and (l := to_listen(json.loads(line))):
                        out.append(l)
            elif n == "feedback.jsonl":
                feedback = z.read(n)
    else:
        out = [l for j in json.load(open(path, encoding="utf-8")) if (l := to_listen(j))]
    return out, feedback


def read_lastfm_csv(path: Path) -> list[Listen]:
    out = []
    with open(path, newline="", encoding="utf-8") as f:
        for r in csv.DictReader(f):
            if not r.get("uts") or not r.get("artist") or not r.get("track") or r["uts"] == "0":
                continue
            out.append(Listen(Source.LASTFM, int(r["uts"]), r["artist"], r["track"], release=r["album"] or None,
                              recording_mbid=r["track_mbid"] or None, release_mbid=r["album_mbid"] or None,
                              artist_mbids=[r["artist_mbid"]] if r["artist_mbid"] else []))
    return out


SPOTIFY_PRIVATE = {"ip_addr", "ip_addr_decrypted", "user_agent_decrypted", "username"}


def read_spotify(path: Path, drops: collections.Counter) -> list[Listen]:
    def rows():
        if zipfile.is_zipfile(path):
            z = zipfile.ZipFile(path)
            for n in sorted(z.namelist()):
                if "Streaming_History_Audio_" in n and n.endswith(".json"):
                    yield from json.load(z.open(n))
        else:
            yield from json.load(open(path, encoding="utf-8"))

    out = []
    seen: set[tuple] = set()
    for r in rows():
        # Spotify's export repeats some rows verbatim or with a different ms_played (same end, same track):
        # one play, written twice. Keep the first.
        dup_key = (r.get("ts"), r.get("spotify_track_uri"), r.get("master_metadata_track_name"))
        if dup_key in seen:
            drops["spotify_duplicate_row"] += 1
            continue
        seen.add(dup_key)
        if r.get("episode_name") or r.get("spotify_episode_uri") or r.get("audiobook_title"):
            drops["spotify_podcast_or_audiobook"] += 1
            continue
        if not r.get("master_metadata_track_name") or not r.get("master_metadata_album_artist_name"):
            drops["spotify_no_metadata"] += 1
            continue
        played = int(r.get("ms_played") or 0)
        end = int(dt.datetime.strptime(r["ts"], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=dt.timezone.utc).timestamp())
        facts = {k: r.get(k) for k in ("reason_start", "reason_end", "shuffle", "skipped", "offline",
                                        "incognito_mode", "platform", "conn_country") if k not in SPOTIFY_PRIVATE}
        facts["ts_end"] = r["ts"]
        uri = r.get("spotify_track_uri")
        if uri:
            facts["spotify_id"] = "https://open.spotify.com/track/" + uri.rsplit(":", 1)[-1]
        out.append(Listen(Source.SPOTIFY, end - played // 1000, r["master_metadata_album_artist_name"],
                          r["master_metadata_track_name"], release=r.get("master_metadata_album_album_name"),
                          played_ms=played, extra={"spotify": facts}))
    return out


# ---------------------------------------------------------------- merge

def artists_compatible(a: str, b: str) -> bool:
    a, b = norm(a), norm(b)
    return a == b or (bool(a) and bool(b) and (a in b or b in a))


def absorb(base: Listen, other: Listen, windows: collections.Counter, dt_s: int) -> None:
    """Fill base's missing fields from a lower-priority duplicate; remember every source."""
    for f in ("release", "recording_mbid", "release_mbid", "duration_ms", "played_ms"):
        if getattr(base, f) is None and getattr(other, f) is not None:
            setattr(base, f, getattr(other, f))
    if not base.artist_mbids and other.artist_mbids:
        base.artist_mbids = other.artist_mbids
    base.extra.update({k: v for k, v in other.extra.items() if k not in base.extra})
    base.sources |= other.sources
    windows[f"{other.source.value}->{base.source.value} within {dt_s // 60 + 1} min"] += 1


def merge_into(kept: list[Listen], incoming: list[Listen], window: int, windows: collections.Counter) -> list[Listen]:
    """One-to-one, nearest-first: each incoming listen claims the closest unclaimed kept listen of the same
    title (and a compatible artist, or within 120 s); unmatched ones are added as new listens."""
    by_title: dict[str, list[tuple[int, int]]] = collections.defaultdict(list)
    for i, l in enumerate(kept):
        by_title[norm(l.title)].append((l.start, i))
    for v in by_title.values():
        v.sort()
    claimed: set[int] = set()
    pairs = []
    for j, l in enumerate(incoming):
        cands = by_title.get(norm(l.title), [])
        lo = bisect.bisect_left(cands, (l.start - window, -1))
        # A Spotify skip (< 30 s) next to the real play must not steal the scrobble: the scrobbler only
        # reported the real one (seen: a 4 s skip matched, the full play 50 s later left Spotify-only).
        skip = l.played_ms is not None and l.played_ms < 30_000
        for start, i in cands[lo:]:
            if start > l.start + window:
                break
            d = abs(start - l.start)
            if artists_compatible(kept[i].artist, l.artist) or d <= 120:
                pairs.append((skip, d, j, i))
    pairs.sort()
    used_in: set[int] = set()
    for _, d, j, i in pairs:
        if j in used_in or i in claimed:
            continue
        used_in.add(j)
        claimed.add(i)
        absorb(kept[i], incoming[j], windows, d)
    added = [l for j, l in enumerate(incoming) if j not in used_in]
    return kept + added


BASE_CUT = re.compile(r"\s+[-–—]\s+|\s*[(\[]|\s+feat\.?\s|:\s", re.IGNORECASE)


def base_title(t: str) -> str:
    """The title before its version suffix: 'Title - Remastered 2011', 'Title (Alternate Take)' -> 'title'.
    Lets Spotify's suffixed titles meet the scrobblers' rewritten ones."""
    return norm(BASE_CUT.split(t, maxsplit=1)[0]) or norm(t)


EXAMPLES: dict[str, list[str]] = collections.defaultdict(list)  # every second-chance merge, for review


def collapse(listens: list[Listen], key, window, label: str, windows: collections.Counter) -> list[Listen]:
    """Second-chance merges inside the merged list: two listens with the same `key`, compatible artists and
    DISJOINT source sets (a service never reports one play twice, so two LB listens are two plays), within
    `window(a, b)` seconds. One-to-one, nearest first; the higher-priority listen keeps its fields."""
    groups: dict[str, list[int]] = collections.defaultdict(list)
    for i, l in enumerate(listens):
        groups[key(l)].append(i)
    pairs = []
    for idx in groups.values():
        idx.sort(key=lambda i: listens[i].start)
        for x, i in enumerate(idx):
            for j in idx[x + 1:]:
                a, b = listens[i], listens[j]
                d = b.start - a.start
                if d > 1800:
                    break
                if a.sources & b.sources or not artists_compatible(a.artist, b.artist):
                    continue
                if d <= window(a, b):
                    pairs.append((d, i, j))
    pairs.sort()
    gone: set[int] = set()
    for d, i, j in pairs:
        if i in gone or j in gone or listens[i].sources & listens[j].sources:
            continue
        keep, drop = (i, j) if min(map(lambda s: Source(s).rank, listens[i].sources)) <= min(
            map(lambda s: Source(s).rank, listens[j].sources)) else (j, i)
        EXAMPLES[label].append(f"{d:>4}s  {listens[keep].artist} - {listens[keep].title}  <=  "
                               f"{listens[drop].artist} - {listens[drop].title}  [{'+'.join(sorted(listens[drop].sources))}]")
        absorb(listens[keep], listens[drop], windows, d)
        windows[label] += 1
        gone.add(drop)
    return [l for i, l in enumerate(listens) if i not in gone]


def end_stamped_window(a: Listen, b: Listen) -> int:
    """Some scrobblers stamp a listen when it ENDS, so the same play can sit one track-length apart."""
    length = max((x.duration_ms or x.played_ms or 0) for x in (a, b)) // 1000
    return max(300, length + 120) if length else 300


def play_length_s(l: Listen) -> int:
    """Best guess at how long this play lasted: the track length, else the played time."""
    return (l.duration_ms or l.played_ms or 0) // 1000


def priority(l: Listen) -> tuple[int, int]:
    """Which of two duplicates keeps its record: the best source (LB's object carries msid + mapping), then
    the one more sources saw."""
    return min(Source(s).rank for s in l.sources), -len(l.sources)


def same_play(listens: list[Listen], windows: collections.Counter) -> list[Listen]:
    """Third pass, sources IGNORED: one person cannot hear the same song twice at once. Two listens of the
    same title (compatible artists) whose starts are closer than half the track (at least 30 s) are one play
    reported twice. Catches what the disjoint-source passes cannot: a scrobbler that double-submitted to
    Last.fm (both copies then also reach LB through its Last.fm importer), LB holding a direct submission
    AND its Last.fm-importer copy, and Spotify rows written twice with different `ts`."""
    groups: dict[str, list[int]] = collections.defaultdict(list)
    for i, l in enumerate(listens):
        groups[norm(l.title)].append(i)
    gone: set[int] = set()
    for idx in groups.values():
        idx.sort(key=lambda i: listens[i].start)
        keep = None
        for i in idx:
            if keep is not None:
                a, b = listens[keep], listens[i]
                d = b.start - a.start
                limit = max(30, max(play_length_s(a), play_length_s(b)) // 2)
                if d < limit and artists_compatible(a.artist, b.artist):
                    win, lose = (keep, i) if priority(a) <= priority(b) else (i, keep)
                    w, l = listens[win], listens[lose]
                    if Source.SPOTIFY.value in w.sources and Source.SPOTIFY.value in l.sources:
                        w.played_ms = max(w.played_ms or 0, l.played_ms or 0)  # a skip, then the real play
                    EXAMPLES["collapse:same_play"].append(
                        f"{d:>4}s  {w.artist} - {w.title} [{'+'.join(sorted(w.sources))}]  <=  "
                        f"{l.artist} - {l.title}  [{'+'.join(sorted(l.sources))}]")
                    absorb(w, l, windows, d)
                    windows["collapse:same_play"] += 1
                    gone.add(lose)
                    keep = win
                    continue
            keep = i
    return [l for i, l in enumerate(listens) if i not in gone]


def double_scrobble(listens: list[Listen], spotify_span: tuple[int, int], windows: collections.Counter) -> list[Listen]:
    """Fifth pass: two Last.fm scrobbles of one song exactly one track length apart (+-20 s), only ONE of them
    matched by a Spotify play, inside the span the Spotify history covers. One scrobbler stamped the start,
    another the end; a real back-to-back replay on Spotify would have left a second Spotify row. Measured:
    1,320 pairs, gap = length +-2 s for most; in 514 LB's own direct submission also saw a single play.
    The kept listen takes the Spotify-backed start (end - played), which is the true one."""
    sp = Source.SPOTIFY.value
    groups: dict[str, list[int]] = collections.defaultdict(list)
    for i, l in enumerate(listens):
        if Source.LASTFM.value in l.sources and spotify_span[0] <= l.start <= spotify_span[1]:
            groups[norm(l.title)].append(i)
    gone: set[int] = set()
    for idx in groups.values():
        idx.sort(key=lambda i: listens[i].start)
        for i, j in zip(idx, idx[1:]):
            a, b = listens[i], listens[j]
            if i in gone or (sp in a.sources) == (sp in b.sources) or not artists_compatible(a.artist, b.artist):
                continue
            length = (a.duration_ms or b.duration_ms or a.played_ms or b.played_ms or 0) // 1000
            d = b.start - a.start
            if not length or abs(d - length) > 20:
                continue
            start = (a if sp in a.sources else b).start
            win, lose = (i, j) if priority(a) <= priority(b) else (j, i)
            EXAMPLES["collapse:double_scrobble"].append(
                f"{d:>4}s (track {length}s)  {listens[win].artist} - {listens[win].title} "
                f"[{'+'.join(sorted(listens[win].sources))}]  <=  [{'+'.join(sorted(listens[lose].sources))}]")
            absorb(listens[win], listens[lose], windows, d)
            listens[win].start = start
            windows["collapse:double_scrobble"] += 1
            gone.add(lose)
    return [l for i, l in enumerate(listens) if i not in gone]


def similar_titles(a: str, b: str) -> bool:
    """Renamed after the fact: a leading article added ('X' / 'The X'), a typo fixed, a catalogue number or
    version suffix appended ('X' / 'X (ABC12)')."""
    x, y = norm(a), norm(b)
    if not x or not y:
        return False
    return x in y or y in x or base_title(a) == base_title(b) or difflib.SequenceMatcher(None, x, y).ratio() >= 0.8


def same_second(listens: list[Listen], windows: collections.Counter) -> list[Listen]:
    """Fourth pass: listens from DIFFERENT sources stamped within 2 s whose titles are similar are one play
    whose names one service corrected later (Last.fm rewrites names; LB keeps what was submitted). The artist
    may differ completely (native script vs romanised). Offline batches put several plays on one second, but
    those are different songs of one album, so the title test keeps them apart."""
    order = sorted(range(len(listens)), key=lambda i: listens[i].start)
    gone: set[int] = set()
    for x, i in enumerate(order):
        if i in gone:
            continue
        for j in order[x + 1:]:
            a, b = listens[i], listens[j]
            if b.start - a.start > 2:
                break
            if j in gone or a.sources & b.sources or not similar_titles(a.title, b.title):
                continue
            keep, drop = (i, j) if min(Source(s).rank for s in a.sources) <= min(Source(s).rank for s in b.sources) else (j, i)
            EXAMPLES["collapse:same_second"].append(
                f"{b.start - a.start:>4}s  {listens[keep].artist} - {listens[keep].title}  <=  "
                f"{listens[drop].artist} - {listens[drop].title}  [{'+'.join(sorted(listens[drop].sources))}]")
            absorb(listens[keep], listens[drop], windows, b.start - a.start)
            windows["collapse:same_second"] += 1
            gone.add(drop)
            if drop == i:
                break
    return [l for i, l in enumerate(listens) if i not in gone]


def judge_spotify_only(listens: list[Listen], report: collections.Counter) -> list[Listen]:
    """The listen rule for rows only Spotify saw; track lengths come from the other sources."""
    lengths: dict[tuple[str, str], int] = {}
    for l in listens:
        if l.duration_ms:
            lengths.setdefault((norm(l.artist), norm(l.title)), l.duration_ms)
    out = []
    for l in listens:
        if l.sources != {Source.SPOTIFY.value}:
            out.append(l)
            continue
        played = l.played_ms or 0
        length = lengths.get((norm(l.artist), norm(l.title)))
        if played >= 240_000 or (length and length > 30_000 and played >= length // 2):
            l.duration_ms = l.duration_ms or length
            report["spotify_only_listen"] += 1
            out.append(l)
        elif not length and played >= 30_000:
            l.extra["chorus_listen_rule"] = "unknown_length"
            report["spotify_only_unknown_length_kept"] += 1
            out.append(l)
        else:
            report["spotify_only_dropped_too_short"] += 1
    return out


# ---------------------------------------------------------------- output

def to_lb_object(l: Listen) -> dict:
    if l.lb_line is not None:
        obj = json.loads(json.dumps(l.lb_line))  # deep copy; the LB original stays the base
    else:
        obj = {"listened_at": l.start, "track_metadata": {"artist_name": l.artist, "track_name": l.title}}
        if l.release:
            obj["track_metadata"]["release_name"] = l.release
    tm = obj["track_metadata"]
    info = tm.setdefault("additional_info", {}) or {}
    tm["additional_info"] = info
    for k, v in (("recording_mbid", l.recording_mbid), ("release_mbid", l.release_mbid),
                 ("duration_ms", l.duration_ms), ("duration_played_ms", l.played_ms)):
        if v is not None and k not in info:
            info[k] = v
    if l.artist_mbids and "artist_mbids" not in info:
        info["artist_mbids"] = l.artist_mbids
    sp = l.extra.get("spotify")
    if sp and sp.get("spotify_id") and "spotify_id" not in info:
        info["spotify_id"] = sp["spotify_id"]
    if sp:
        info["chorus_spotify"] = {k: v for k, v in sp.items() if k != "spotify_id"}
    if "chorus_listen_rule" in l.extra:
        info["chorus_listen_rule"] = l.extra["chorus_listen_rule"]
    info["chorus_sources"] = sorted(l.sources, key=lambda s: Source(s).rank)
    info.setdefault("submission_client", "chorus listen-merge")
    return obj


def aliases(old_files: list[Path], current: list[Listen]) -> dict[str, list[str]]:
    """Old name -> current name, from scrobbles whose timestamp survived but whose names Last.fm changed."""
    now: dict[int, list[Listen]] = collections.defaultdict(list)
    for l in current:
        now[l.start].append(l)
    found: dict[str, set[str]] = collections.defaultdict(set)
    for p in old_files:
        for o in read_lastfm_csv(p):
            for c in now.get(o.start, []):
                # Same second AND same title: several scrobbles can share a timestamp (offline batches).
                if norm(c.title) == norm(o.title) and norm(c.artist) != norm(o.artist):
                    found[o.artist].add(c.artist)
    return {k: sorted(v) for k, v in sorted(found.items())}


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--lb", type=Path, action="append", default=[])
    ap.add_argument("--lastfm", type=Path, action="append", default=[])
    ap.add_argument("--lastfm-old", type=Path, action="append", default=[])
    ap.add_argument("--spotify", type=Path, action="append", default=[])
    ap.add_argument("--out", type=Path, required=True, help="output path without extension")
    a = ap.parse_args()

    report: collections.Counter = collections.Counter()
    windows: collections.Counter = collections.Counter()

    log("read", "ListenBrainz exports (the base: msids + MBID mapping)")
    lb, feedback = [], None
    for p in a.lb:
        rows, fb = read_lb(p)
        log("read", f"  {p.name}: {len(rows)} listens{' + feedback' if fb else ''}")
        # Several LB exports overlap completely (an old one is a prefix of a new one). Key on time + title:
        # the msid sits at the top level in new exports but inside additional_info in old ones.
        seen = {(l.start, norm(l.title)) for l in lb}
        lb += [l for l in rows if (l.start, norm(l.title)) not in seen]
        feedback = fb or feedback
    report["in_listenbrainz"] = len(lb)

    lfm = []
    for p in a.lastfm:
        rows = read_lastfm_csv(p)
        log("read", f"  {p.name}: {len(rows)} Last.fm scrobbles")
        seen = {(l.start, norm(l.title)) for l in lfm}
        lfm += [l for l in rows if (l.start, norm(l.title)) not in seen]
    report["in_lastfm"] = len(lfm)

    spot = []
    for p in a.spotify:
        rows = read_spotify(p, report)
        log("read", f"  {p.name}: {len(rows)} Spotify music rows")
        spot += rows
    report["in_spotify_music_rows"] = len(spot)

    log("merge", "Last.fm into ListenBrainz (window 300 s, one-to-one, nearest first)")
    merged = merge_into(lb, lfm, 300, windows)
    log("merge", f"  -> {len(merged)} listens")
    log("merge", "Spotify into those (window 600 s; Spotify start = end - played)")
    merged = merge_into(merged, spot, 600, windows)
    log("merge", f"  -> {len(merged)} listens before the Spotify-only listen rule")
    log("merge", "second chance A: same title, one side stamped at the END (window = track length + 120 s)")
    merged = collapse(merged, lambda l: norm(l.title), end_stamped_window, "collapse:end_stamped", windows)
    log("merge", "second chance B: same base title (version suffix cut: '- Remastered 2011', '(Live)'), within 60 s")
    merged = collapse(merged, lambda l: base_title(l.title), lambda a, b: 60, "collapse:base_title", windows)
    log("merge", "third pass: the same song started again before half of it could have played -> one play")
    merged = same_play(merged, windows)
    log("merge", "fourth pass: different sources, same second (2 s), similar titles -> one play, renamed later")
    merged = same_second(merged, windows)
    if spot:
        span = (min(l.start for l in spot), max(l.start for l in spot))
        log("merge", "fifth pass: two Last.fm scrobbles one track length apart, Spotify saw one play -> one play")
        merged = double_scrobble(merged, span, windows)
    log("merge", f"  -> {len(merged)} listens")
    merged = judge_spotify_only(merged, report)
    merged.sort(key=lambda l: l.start)
    by_sources = collections.Counter("+".join(sorted(l.sources, key=lambda s: Source(s).rank)) for l in merged)
    log("merge", f"  -> {len(merged)} listens; by sources: {dict(by_sources)}")

    out_zip = a.out.with_suffix(".zip")
    log("write", f"{out_zip}")
    months: dict[str, io.StringIO] = collections.defaultdict(io.StringIO)
    for l in merged:
        d = dt.datetime.fromtimestamp(l.start, dt.timezone.utc)
        months[f"listens/{d.year}/{d.month}.jsonl"].write(json.dumps(to_lb_object(l), ensure_ascii=False) + "\n")
    with zipfile.ZipFile(out_zip, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("user.json", json.dumps({"exported_by": "chorus listen-merge"}))
        for name in sorted(months, key=lambda n: [int(x) if x.isdigit() else x for x in n.replace(".", "/").split("/")]):
            z.writestr(name, months[name].getvalue())
        if feedback:
            z.writestr("feedback.jsonl", feedback)

    al = aliases(a.lastfm_old, lfm) if a.lastfm_old else {}
    a.out.with_suffix(".aliases.json").write_text(json.dumps(al, ensure_ascii=False, indent=1), encoding="utf-8")
    rep = {"counts": dict(report), "matches": dict(windows), "by_sources": dict(by_sources),
           "listens_written": len(merged), "aliases_found": len(al),
           "inputs": {"lb": [p.name for p in a.lb], "lastfm": [p.name for p in a.lastfm],
                      "lastfm_old": [p.name for p in a.lastfm_old], "spotify": [p.name for p in a.spotify]}}
    a.out.with_suffix(".merges.txt").write_text(
        "".join(f"== {k} ({len(v)})\n" + "\n".join(v) + "\n" for k, v in EXAMPLES.items()), encoding="utf-8")
    a.out.with_suffix(".report.json").write_text(json.dumps(rep, indent=1, ensure_ascii=False), encoding="utf-8")
    log("done", json.dumps(rep["counts"]))
    return 0


if __name__ == "__main__":
    sys.exit(main())
