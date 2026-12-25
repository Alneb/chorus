#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "scipy>=1.14", "pyarrow>=18", "regex"]
# ///
"""Make the map of music a radio uses (docs/design/RADIO.md): who is played by the same people.

    music-map.py listens WORK --files 60     # ListenBrainz's public dump: what people play (0.5 GB each, two at a time)
    music-map.py artists WORK                # MusicBrainz's public dump: genres and countries (streamed, ~2 GB)
    music-map.py styles WORK                 # Discogs' public dump: what the albums of an artist are (streamed, ~0.6 GB)
    music-map.py build WORK map.db           # the map: about 100 MB
    music-map.py names WORK map.db           # MusicBrainz's other names of its artists, into a map made without them
    music-map.py update WORK map.db          # all of it, and the song file beside it (song-map.py), when the public
                                             # data are newer
    chorusd serve --music-map map.db

Each step can be stopped and started again. Nothing of this server or its users goes in: the map holds counts
over many thousands of strangers, and no person of the dump can be told from it (an artist needs 8 listeners, a
nearness 4 in common).

Needs python3 with numpy, scipy and pyarrow; about 4 GB of memory for 60 files.
Data: ListenBrainz (CC0) and MusicBrainz (CC0; tags CC BY-NC-SA 3.0), https://metabrainz.org/datasets
      Discogs' monthly files (CC0), https://data.discogs.com
"""

import argparse
import gzip
import hashlib
import html
import importlib.util
import json
import os
import random
import re
import shutil
import sqlite3
import subprocess
import sys
import tarfile
import threading
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

os.environ.setdefault("OPENBLAS_NUM_THREADS", "3")

SCHEMA_VERSION = "1"
# The song file's name, beside the map: chorus finds it there.
SONGS = "song-map.db"
# Files of listens it uses.
SONG_FILES = 40
AGENT = "chorus-music-map/1 (a public dataset reader)"
DUMPS = "https://data.metabrainz.org/pub/musicbrainz"
DISCOGS = "https://data.discogs.com/"
# A song counts for somebody who played it twice: once is an accident.
PLAYED = 2
# People with fewer artists than this say nothing about who belongs together.
PERSON_ARTISTS = 30
# An artist needs this many listeners, a pair this many in common, and more than chance gives.
LISTENERS, IN_COMMON, ABOVE_CHANCE = 8, 4, 2.5
# Whom two in five people play is never shared 2.5 times as often as chance gives, not even by all of them. For those it
# is this much of the way from chance to all there could be.
OF_POSSIBLE = 0.5
FACTORS = 96
# Artists compared at once: the first ones share listeners with nearly everybody.
TOGETHER = 40
# How near two artists are: by the songs people share, and by the pattern behind them (which also finds pairs few
# people share). Chosen on people who were left out.
BY_SONGS, BY_PATTERN = 0.65, 0.35
NEAR_KEPT, SONGS_KEPT = 80, 12
# A style counts when this share of an artist's albums has it; so many of them join MusicBrainz's genres.
STYLE_SHARE, STYLES_KEPT = 0.2, 5
# Discogs' names that MusicBrainz writes in another way.
STYLE_NAMES = {"synth-pop": "synthpop", "prog rock": "progressive rock", "rnb/swing": "r&b", "contemporary r&b": "r&b", "dnb": "drum and bass", "drum n bass": "drum and bass"}

LANGUAGE_OF_COUNTRY = {
    "es": "ES MX AR CL CO PE VE UY CU DO EC GT BO PY CR PA PR NI HN SV", "it": "IT SM", "fr": "FR", "de": "DE AT",
    "pt": "BR PT AO", "en": "US GB AU NZ IE", "sv": "SE", "no": "NO", "da": "DK", "fi": "FI", "nl": "NL", "pl": "PL",
    "ru": "RU", "ja": "JP", "ko": "KR", "zh": "CN TW HK", "tr": "TR", "el": "GR", "hu": "HU", "cs": "CZ", "ro": "RO",
}  # fmt: skip
COUNTRY = {c: language for language, all_ in LANGUAGE_OF_COUNTRY.items() for c in all_.split()}
# Tags that name what is sung in, said by people: they beat the country.
TAG_LANGUAGE = {
    "spanish": "es", "rock en español": "es", "rock urbano": "es", "cantautor": "es", "italian": "it",
    "canzone d'autore": "it", "cantautori": "it", "french": "fr", "chanson": "fr", "chanson française": "fr",
    "german": "de", "deutschrock": "de", "neue deutsche welle": "de", "portuguese": "pt", "mpb": "pt", "fado": "pt",
    "catalan": "ca", "basque": "eu", "galician": "gl", "english": "en", "japanese": "ja", "korean": "ko", "k-pop": "ko",
    "j-pop": "ja", "instrumental": "", "swedish": "sv", "russian": "ru", "polish": "pl",
}  # fmt: skip
OTHER_VERSION = re.compile(
    r"\b(live|vivo|directo|demo|remix|karaoke|instrumental|interlude|skit|intro|outro|commentary|edit|dal vivo|version|versión)\b",
    re.IGNORECASE,
)


def say(*what: object) -> None:
    print(time.strftime("%H:%M:%S"), *what, flush=True)


def ask(url: str, start: int | None = None, end: int | None = None) -> bytes:
    headers = {"User-Agent": AGENT}
    if start is not None:
        headers["Range"] = f"bytes={start}-{end}"
    with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=60) as r:
        return r.read()


def script(name: str):
    """Another script of this folder."""
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), Path(__file__).with_name(f"{name}.py"))
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def name_keys():
    """chorus's own name rules (catalogue-prepare.py), so that the map finds an artist by name as the library does."""
    module = script("catalogue-prepare")
    return module.artist_key, module.text_key


def song_file(work: Path, out: Path) -> None:
    """Which songs the same people play, from the same listens."""
    script("song-map").build(work, out, SONG_FILES)


# ── listens: people × songs, one file of the dump after another ───────────────────────────────────


def dump_url() -> str:
    """The newest full export for Spark: one tar of Parquet files, each with some hundred people's whole history."""
    root = f"{DUMPS}/listenbrainz/fullexport/"
    folders = sorted(re.findall(r'href="(listenbrainz-dump-[^"/]+-full)/"', ask(root).decode()))
    for folder in reversed(folders):
        files = re.findall(r'href="(listenbrainz-spark-dump-[^"]+\.tar)"', ask(f"{root}{folder}/").decode())
        if files:
            return f"{root}{folder}/{files[0]}"
    raise SystemExit("no full export found")


def files_of(url: str) -> list[tuple[str, int, int]]:
    """The tar's files, by their headers alone: name, where it begins, its size."""
    out, at = [], 0
    while True:
        head = ask(url, at, at + 511)
        if len(head) < 512 or not head.strip(b"\0"):
            return out
        info = tarfile.TarInfo.frombuf(head, "utf-8", "surrogateescape")
        if info.isreg() and info.name.endswith(".parquet"):
            out.append((Path(info.name).name, at + 512, info.size))
        at += 512 + (info.size + 511) // 512 * 512


def fetched(url: str, at: int, size: int, raw: Path) -> bool:
    """One file of the tar, going on where an earlier try stopped."""
    for _ in range(8):
        have = raw.stat().st_size if raw.exists() else 0
        if have >= size:
            break
        with raw.open("ab") as f:
            reach = f"{at + have}-{at + size - 1}"
            slow = ["--speed-limit", "20000", "--speed-time", "30"]
            subprocess.run(["curl", "-sf", "-A", AGENT, *slow, "-r", reach, url], stdout=f, check=False)
    return raw.stat().st_size == size


def listens(work: Path, files: int, room: float, at_once: int, url: str | None = None) -> None:
    index = work / "files.json"
    if not index.exists():
        url = url or dump_url()
        index.write_text(json.dumps({"url": url, "files": files_of(url)}))
    known = json.loads(index.read_text())
    order = list(known["files"])
    random.Random(7).shuffle(order)
    stems = [(name.removesuffix(".parquet"), at, size) for name, at, size in order[:files]]
    todo = [f for f in stems if not (work / f"song-{f[0]}.parquet").exists()]
    counting = threading.Lock()
    done = len(stems) - len(todo)
    say(f"{done} of {len(stems)} files are here")

    def one(file: tuple[str, int, int]) -> None:
        nonlocal done
        stem, at, size = file
        disk = os.statvfs(work)
        if disk.f_bavail * disk.f_frsize < room * 1e9:
            raise SystemExit(f"less than {room} GB free: stopped")
        raw = work / f"raw-{stem}.parquet"
        if not fetched(known["url"], at, size, raw):
            raise SystemExit(f"{raw.name} did not arrive whole: start again to go on")
        # One at a time, for the memory; in its own process, as Arrow keeps the memory of what it read.
        with counting:
            subprocess.run([sys.executable, __file__, "count", str(work), stem], check=True)
            raw.unlink()
            done += 1
            say(f"{done} of {len(stems)} files")

    with ThreadPoolExecutor(at_once) as pool:
        tries = [pool.submit(one, f) for f in todo]
        try:
            for t in tries:
                t.result()
        except BaseException:
            pool.shutdown(wait=False, cancel_futures=True)
            raise


def count(work: Path, stem: str) -> None:
    """One file of listens -> song-<k> (person, song, plays) and art-<k> (song, artist, names)."""
    import numpy as np
    import pyarrow as pa
    import pyarrow.compute as pc
    import pyarrow.parquet as pq

    pa.set_memory_pool(pa.system_memory_pool())
    file = pq.ParquetFile(work / f"raw-{stem}.parquet")
    columns = ["user_id", "recording_mbid", "artist_credit_mbids", "artist_name", "recording_name"]
    songs, pairs = None, []
    seen: dict[str, int] = {}
    for group in range(file.metadata.num_row_groups):
        t = file.read_row_group(group, columns=columns)
        credited = pc.greater(pc.fill_null(pc.list_value_length(t["artist_credit_mbids"]), 0), 0)
        t = t.filter(pc.and_(pc.is_valid(t["recording_mbid"]), credited))
        r = t["recording_mbid"].combine_chunks().dictionary_encode()
        place = np.fromiter((seen.setdefault(x, len(seen)) for x in r.dictionary.to_pylist()), np.int64)
        first = np.unique(r.indices.to_numpy(), return_index=True)[1]
        few = t.take(pa.array(first))
        few = pa.table({"r": few["recording_mbid"], "a": pc.list_element(few["artist_credit_mbids"], 0),
                        "n": few["artist_name"], "t": few["recording_name"],
                        "s": pa.array(place[r.indices.to_numpy()[first]])})  # fmt: skip
        songs = few if songs is None else pa.concat_tables([songs, few])
        key = (t["user_id"].to_numpy().astype(np.int64) << 32) | place[r.indices.to_numpy()]
        pairs.append(np.unique(key, return_counts=True))
    s = songs["s"].to_numpy()
    songs = songs.take(pa.array(np.unique(s, return_index=True)[1])).drop_columns(["s"])
    key, plays = (np.concatenate(x) for x in zip(*pairs, strict=True))
    key, back = np.unique(key, return_inverse=True)
    plays = np.bincount(back, plays).astype(np.int32)
    # What nobody played twice says nothing, and is more than half of it.
    key, plays = key[plays >= PLAYED], plays[plays >= PLAYED]
    played, song = np.unique(key & 0xFFFFFFFF, return_inverse=True)
    songs, key = songs.take(pa.array(played)), (key >> 32 << 32) | song
    counted = pa.table({"u": (key >> 32).astype(np.int32), "s": (key & 0xFFFFFFFF).astype(np.int32), "p": plays})
    for kind, table in (("art", songs), ("song", counted)):
        pq.write_table(table, work / f"{kind}-{stem}.tmp", compression="zstd")
        (work / f"{kind}-{stem}.tmp").rename(work / f"{kind}-{stem}.parquet")


# ── artists: genres and languages, by MusicBrainz's people ─────────────────────────────────────────


def language(tags: list[str], country: str) -> list[str]:
    said = {TAG_LANGUAGE[t] for t in tags if t in TAG_LANGUAGE}
    if said:
        return sorted(said - {""})
    return [COUNTRY[country]] if country in COUNTRY else []


def strongest(votes: dict[str, int]) -> list[str]:
    """What several people say; one vote among many is a joke or a mistake."""
    top = max(votes.values(), default=0)
    return [g for g, n in sorted(votes.items(), key=lambda g: (-g[1], g[0])) if n * 4 >= top][:6]


def names_of(artist: dict) -> list[tuple[str, str]]:
    """What MusicBrainz calls an artist ("main") and the names it lists as theirs ("other"). No search hints: they are
    misspellings, or a game for its composer."""
    said = [("other", x["name"]) for x in artist.get("aliases") or [] if x.get("type") == "Artist name"]
    return [(kind, " ".join(name.split())) for kind, name in [("main", artist["name"]), *said]]


def other_names(work: Path, has: dict[str, int], keys: set[str]) -> dict[str, int]:
    """Name keys that aren't in the map (`keys`) -> the one artist of it (`has`: by MusicBrainz id) they mean.
    A key MusicBrainz has for a second artist means neither: it may be the one who isn't in the map."""
    artist_key, _ = name_keys()
    file = work / "names.tsv"
    if not file.exists():
        return {}
    means: dict[str, int] = {}
    with file.open() as lines:
        for line in lines:
            mbid, _, name = line.rstrip("\n").split("\t", 2)
            if mbid in has and (key := artist_key(name)) and key not in keys:
                means[key] = has[mbid] if means.get(key, has[mbid]) == has[mbid] else 0
    with file.open() as lines:
        for line in lines:
            mbid, kind, name = line.rstrip("\n").split("\t", 2)
            if kind == "main" and (key := artist_key(name)) in means and has.get(mbid) != means[key]:
                means[key] = 0
    return {key: i for key, i in means.items() if i}


def right_names(work: Path, has: dict[str, tuple[int, str]]) -> list[tuple[str, str, int]]:
    """(name, key, artist) for those the listens name by a joint credit ("The Philadelphia Orchestra, Eugene Ormandy"):
    a name that is none of the artist's own gives way to MusicBrainz's. `has`: number and name key by MusicBrainz id."""
    artist_key, _ = name_keys()
    file = work / "names.tsv"
    if not file.exists():
        return []
    main: dict[str, str] = {}
    own = set()
    with file.open() as lines:
        for line in lines:
            mbid, kind, name = line.rstrip("\n").split("\t", 2)
            if mbid in has:
                if kind == "main":
                    main[mbid] = name
                if artist_key(name) == has[mbid][1]:
                    own.add(mbid)
    return [(name, key, has[a][0]) for a, name in main.items() if a not in own and (key := artist_key(name))]


def put_other_names(db: sqlite3.Connection, work: Path) -> None:
    before = {mbid: (i, key) for i, mbid, key in db.execute("SELECT id, mbid, key FROM artist")}
    joint = right_names(work, before)
    db.executemany("UPDATE artist SET name = ?, key = ? WHERE id = ?", joint)
    say(len(joint), "artists by their own name instead of a joint credit")
    # `credit`: only a credit the listens have, maybe of several artists. It finds one, it doesn't say who somebody is.
    db.execute("CREATE TABLE IF NOT EXISTS other_name (key TEXT PRIMARY KEY, artist INTEGER NOT NULL, credit INTEGER NOT NULL) WITHOUT ROWID")
    found = db.execute("SELECT id, mbid, key FROM artist").fetchall()
    keys = {key for *_, key in found}
    names = {key: (i, 0) for key, i in other_names(work, {mbid: i for i, mbid, _ in found}, keys).items()}
    # What they were found by until now still finds them, also when this runs a second time.
    old = db.execute("SELECT key, artist, credit FROM other_name").fetchall()
    for key, i, credit in [*old, *((key, i, 1) for i, key in before.values())]:
        if key not in keys:
            names.setdefault(key, (i, credit))
    db.execute("DELETE FROM other_name")
    db.executemany("INSERT INTO other_name VALUES (?, ?, ?)", [(key, *of) for key, of in sorted(names.items())])
    say(len(names), "other names")


def names(work: Path, out: Path) -> None:
    """Into a map that is made already; chorus sees the old file or the new one, never half of it."""
    if not (work / "names.tsv").exists():
        artists(work)
    beside = out.with_suffix(".new")
    shutil.copyfile(out, beside)
    db = sqlite3.connect(beside)
    put_other_names(db, work)
    db.commit()
    db.close()
    beside.replace(out)


def artists(work: Path) -> None:
    root = f"{DUMPS}/data/json-dumps"
    latest = ask(f"{root}/LATEST").decode().strip()
    fetch = subprocess.Popen(["curl", "-sfL", "-A", AGENT, f"{root}/{latest}/artist.tar.xz"], stdout=subprocess.PIPE)
    lines = subprocess.Popen(["tar", "xJO", "mbdump/artist"], stdin=fetch.stdout, stdout=subprocess.PIPE)
    kept = 0
    with (work / "artists.tmp").open("w") as out, (work / "names.tmp").open("w") as called_too:
        for line in lines.stdout:
            a = json.loads(line)
            for kind, name in names_of(a):
                print(a["id"], kind, name, sep="\t", file=called_too)
            votes = {g["name"]: g["count"] for g in a.get("genres") or [] if g["count"] > 0}
            tags = [t["name"] for t in a.get("tags") or [] if t["count"] > 0]
            area = a.get("area") or {}
            where = area.get("iso-3166-1-codes") or [c[:2] for c in area.get("iso-3166-2-codes") or []] or [a.get("country") or ""]
            genres, languages, page = strongest(votes), language(tags, where[0]), discogs_page(a)
            if genres or languages or page:
                kept += 1
                print(a["id"], "|".join(genres), "|".join(languages), page, sep="\t", file=out)
    if lines.wait() or fetch.wait():
        raise SystemExit("the artists did not arrive whole")
    (work / "names.tmp").rename(work / "names.tsv")
    (work / "artists.tmp").rename(work / "artists.tsv")
    say(kept, "artists with a genre, a language or a page at Discogs")


def discogs_page(artist: dict) -> str:
    """The artist's number at Discogs, as MusicBrainz's people linked it; none when they name two."""
    links = (r["url"]["resource"] for r in artist.get("relations") or [] if r.get("type") == "discogs" and r.get("url"))
    pages = {m[1] for link in links if (m := re.search(r"discogs\.com/(?:[a-z]{2}/)?artist/(\d+)", link))}
    return pages.pop() if len(pages) == 1 else ""


# ── styles: what an artist's albums are, by Discogs' people ────────────────────────────────────────


def newest_masters() -> tuple[str, str]:
    """The newest month's file of albums that is there whole: its address and its SHA-256."""
    for year in range(time.gmtime().tm_year, time.gmtime().tm_year - 2, -1):
        page = ask(f"{DISCOGS}?prefix=data/{year}/").decode()
        for month in sorted(set(re.findall(r"discogs_(\d{8})_masters\.xml\.gz", page)), reverse=True):
            at = f"{DISCOGS}?download=data%2F{year}%2Fdiscogs_{month}_"
            sums = re.search(r"([0-9a-f]{64})\s+\S*masters\.xml\.gz", ask(f"{at}CHECKSUM.txt").decode())
            if sums:
                return f"{at}masters.xml.gz", sums[1]
    raise SystemExit("no file of Discogs' albums found")


def albums_of(lines, wanted: set[str]) -> dict[str, tuple[int, dict[str, int]]]:
    """How many albums each wanted artist has, and in how many of them each style is said."""
    of: dict[str, tuple[int, dict[str, int]]] = {}
    for line in lines:
        # One album a line, whatever its videos' texts break over more lines: what is read stands before them.
        if not line.startswith("<master "):
            continue
        styles = [html.unescape(s) for s in re.findall(r"<style>(.*?)</style>", line)]
        credited = line[line.find("<artists>") : line.find("</artists>")]
        for artist in set(re.findall(r"<artist><id>(\d+)</id>", credited)) & wanted:
            albums, said = of.get(artist, (0, {}))
            for style in styles:
                said[style] = said.get(style, 0) + 1
            of[artist] = (albums + 1, said)
    return of


def own_styles(albums: int, said: dict[str, int]) -> list[str]:
    strong = [s for s, n in sorted(said.items(), key=lambda s: (-s[1], s[0])) if n >= albums * STYLE_SHARE][:STYLES_KEPT]
    return [STYLE_NAMES.get(s.lower(), s.lower()) for s in strong]


def styles(work: Path) -> None:
    if not (work / "artists.tsv").exists():
        raise SystemExit("the artists come first: music-map.py artists")
    pages = (line.rstrip("\n").split("\t")[3:4] for line in (work / "artists.tsv").open())
    wanted = {p[0] for p in pages if p and p[0]}
    url, whole = newest_masters()
    raw = work / "masters.xml.gz"
    subprocess.run(["curl", "-sfL", "--retry", "5", "-A", AGENT, "-o", str(raw), url], check=True)
    with raw.open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != whole:
            raise SystemExit("Discogs' albums did not arrive whole")
    with gzip.open(raw, "rt", encoding="utf-8", errors="replace") as lines:
        of = albums_of(lines, wanted)
    raw.unlink()
    with (work / "styles.tmp").open("w") as out:
        for artist, (albums, said) in of.items():
            if own := own_styles(albums, said):
                print(artist, "|".join(own), sep="\t", file=out)
    (work / "styles.tmp").rename(work / "styles.tsv")
    say(len(of), "of", len(wanted), "artists have albums at Discogs")


def known_artists(work: Path, place: dict[str, int]) -> dict[int, tuple[list[str], list[str]]]:
    """Genres and languages by place: what MusicBrainz's people say, then the styles of the albums at Discogs."""
    at_discogs: dict[str, list[str]] = {}
    if (work / "styles.tsv").exists():
        for line in (work / "styles.tsv").read_text().splitlines():
            page, own = line.rstrip("\n").split("\t")
            at_discogs[page] = own.split("|")
    known = {}
    if (work / "artists.tsv").exists():
        for line in (work / "artists.tsv").read_text().splitlines():
            # One made by an older version has no page.
            a, genres, languages, page = [*line.rstrip("\n").split("\t"), ""][:4]
            if a in place:
                said = [g for g in genres.split("|") if g]
                said += [s for s in at_discogs.get(page, []) if s not in said]
                known[place[a]] = (said, [w for w in languages.split("|") if w])
    return known


# ── update: all of it, when there is something new ─────────────────────────────────────────────────


def told(map_file: Path) -> dict[str, str]:
    if not map_file.exists():
        return {}
    db = sqlite3.connect(f"file:{map_file}?mode=ro", uri=True)
    try:
        return dict(db.execute("SELECT key, value FROM meta"))
    finally:
        db.close()


def put(new: Path, out: Path, old: dict[str, str], counted: tuple[str, ...]) -> None:
    made = told(new)
    for what in counted:
        was, now = (int(m.get(what, 0)) for m in (old, made))
        if now * 5 < was * 4:
            raise SystemExit(f"the new {out.name} has {now} {what}, the old one {was}: the old one stays; look at {new}")
    # Copied beside it first: the two may be on different disks, and chorus must never see half a file.
    beside = out.with_suffix(".new")
    shutil.copyfile(new, beside)
    beside.replace(out)


def update(work: Path, out: Path, files: int, room: float, at_once: int, least: int) -> None:
    """The old files stay until the new ones are whole and at least about as big."""
    old, url = told(out), dump_url()
    songs, dump = out.with_name(SONGS), url.split("/")[-2]
    old_songs = told(songs)
    if old.get("dump") == dump == old_songs.get("dump"):
        say("the map and the song file are already from", dump)
        return
    here = work / dump
    # Listens counted for an older map: this one counts all again.
    for past in work.glob("listenbrainz-dump-*"):
        if past != here:
            shutil.rmtree(past)
    here.mkdir(parents=True, exist_ok=True)
    listens(here, min(files, SONG_FILES) if old.get("dump") == dump else files, room, at_once, url)
    if old_songs.get("dump") != dump:
        song_file(here, here / SONGS)
        put(here / SONGS, songs, old_songs, ("songs", "listeners"))
    if old.get("dump") == dump:
        shutil.rmtree(here)
        return
    if not (here / "artists.tsv").exists():
        artists(here)
    if not (here / "styles.tsv").exists():
        try:
            styles(here)
        except (OSError, SystemExit, subprocess.CalledProcessError) as e:
            say("without Discogs' styles this time:", e)
    new = here / "map.db"
    build(here, new, None, least)
    put(new, out, old, ("artists", "listeners"))
    shutil.rmtree(here)
    say("the map is new, from", dump)


# ── build ──────────────────────────────────────────────────────────────────────────────────────────


def read_people(work: Path, stems: list[str]):
    """People × artists: how much of each they play, the logarithm of every song's plays summed up."""
    import numpy as np
    import pyarrow.parquet as pq
    import scipy.sparse as sp

    ids: dict[str, int] = {}
    names: dict[int, str] = {}
    rows, people = [], 0
    for stem in stems:
        art = pq.read_table(work / f"art-{stem}.parquet", columns=["a", "n"])
        a = art["a"].combine_chunks().dictionary_encode()
        lut = np.fromiter((ids.setdefault(x or "", len(ids)) for x in a.dictionary.to_pylist()), np.int64)
        artist = lut[a.indices.to_numpy(zero_copy_only=False)]
        first = np.unique(artist, return_index=True)[1]
        for i, name in zip(artist[first].tolist(), art["n"].take(first).to_pylist(), strict=True):
            names.setdefault(i, name or "")
        t = pq.read_table(work / f"song-{stem}.parquet")
        u, s, p = (t[c].to_numpy() for c in "usp")
        u, s, p = (x[p >= PLAYED] for x in (u, s, p))
        who, u = np.unique(u, return_inverse=True)
        key = (u.astype(np.int64) + people) * (1 << 32) + artist[s]
        key, back = np.unique(key, return_inverse=True)
        rows.append((key, np.bincount(back, np.log1p(p)).astype(np.float32)))
        people += len(who)
    key, weight = (np.concatenate(x) for x in zip(*rows, strict=True))
    x = sp.csr_matrix((weight, (key >> 32, key & 0xFFFFFFFF)), (people, len(ids)))
    return x[np.diff(x.indptr) >= PERSON_ARTISTS], ids, names


def called(work: Path, stems: list[str], place: dict[str, int]) -> dict[int, str]:
    """What most songs of an artist call them, without whom a song has along."""
    import pyarrow.compute as pc
    import pyarrow.parquet as pq

    songs: dict[tuple[int, str], int] = {}
    for stem in stems:
        t = pq.read_table(work / f"art-{stem}.parquet", columns=["a", "n"])
        t = t.set_column(1, "n", pc.replace_substring_regex(t["n"], r"(?i)\s+[(\[]?(feat|ft|featuring)\b.*", ""))
        for row in t.group_by(["a", "n"]).aggregate([([], "count_all")]).to_batches():
            for a, n, count_ in zip(*(row.column(c).to_pylist() for c in ("a", "n", "count_all")), strict=True):
                if n and a in place:
                    songs[place[a], n] = songs.get((place[a], n), 0) + count_
    best: dict[int, tuple[int, str]] = {}
    for (i, n), count_ in songs.items():
        best[i] = max(best.get(i, (0, "")), (count_, n))
    return {i: n for i, (_, n) in best.items()}


def best_songs(db: sqlite3.Connection, work: Path, stems: list[str], place: dict[str, int]) -> None:
    """How many people play each song, by artist and title; the takes on stage and the like are left out."""
    import numpy as np
    import pyarrow.parquet as pq

    count_ = "INSERT INTO heard VALUES (?, ?, ?) ON CONFLICT DO UPDATE SET listeners = listeners + excluded.listeners"
    for stem in stems:
        art = pq.read_table(work / f"art-{stem}.parquet", columns=["a", "t"])
        t = pq.read_table(work / f"song-{stem}.parquet", columns=["s", "p"])
        s = t["s"].to_numpy()[t["p"].to_numpy() >= PLAYED]
        heard = np.bincount(s, minlength=art.num_rows)
        some = np.flatnonzero(heard)
        few = art.take(some)
        rows = zip(few["a"].to_pylist(), few["t"].to_pylist(), heard[some].tolist(), strict=True)
        known = ((place[a], re.sub(r"\s*[(\[].*|\s+-\s+.*", "", t).strip() or t, n)
                 for a, t, n in rows if a in place and t and not OTHER_VERSION.search(t))  # fmt: skip
        db.executemany(count_, known)
        db.commit()


def songs_of(db: sqlite3.Connection, artist: int, text_key) -> list[str]:
    """The artist's songs with the most listeners, one of each name."""
    merged: dict[str, list] = {}
    for title, n in db.execute("SELECT title, listeners FROM heard WHERE artist = ? ORDER BY listeners DESC", (artist,)):
        merged.setdefault(text_key(title), [title, 0])[1] += n
    best = sorted(merged.values(), key=lambda x: (-x[1], x[0]))[:SONGS_KEPT]
    return [t for t, n in best if n >= 2]


def nearest(given: list):
    """For each artist the nearest others and how near they are, 1 being as near as a very near one is. The matrix is
    taken out of `given`: with a second one kept elsewhere, the whole data need some GB more."""
    from concurrent.futures import ThreadPoolExecutor

    import numpy as np
    import scipy.sparse as sp
    from scipy.sparse.linalg import svds

    x = given.pop()
    people, artists = x.shape
    listeners = np.diff(x.tocsc().indptr).astype(np.float32)
    # Nobody's taste counts for more because they play much.
    much = 1 / np.sqrt(np.maximum(np.diff(x.indptr), 1) / PERSON_ARTISTS)
    y = x.tocsc()
    del x
    length = np.sqrt(np.asarray(y.multiply(y).sum(0)).ravel())
    y = (y @ sp.diags(1 / (length + 0.6))).tocsc().astype(np.float32)
    _, strength, v = svds((sp.diags(much.astype(np.float32)) @ y).tocsr(), k=min(FACTORS, artists - 1), random_state=1)
    v = v.T * np.sqrt(strength)
    v = (v / (np.linalg.norm(v, axis=1, keepdims=True) + 1e-9)).astype(np.float32)
    y.sort_indices()
    y_people = y.tocsr()

    def counted(z):
        """1 where `z` has something, with the same places in memory."""
        return type(z)((np.ones_like(z.data), z.indices, z.indptr), z.shape)

    ones, ones_people = counted(y), counted(y_people)

    def fifteenth(z):
        """What a very near one has."""
        return max(np.partition(z, -15)[-15], 1e-6) if len(z) >= 15 else 1e-6

    def played(z, z_people, these):
        return z[:, these].T.tocsr() @ z_people

    # The two sums of the same places are made side by side: they are most of the work.
    aside = ThreadPoolExecutor(1)
    # Only pairs with listeners in common are looked at: of all pairs they are few.
    for at in range(0, artists, TOGETHER):
        these = np.arange(at, min(at + TOGETHER, artists))
        if at % 10_000 == 0:
            say(f"{at} of {artists} artists")
        # From these artists to their people to what those play: only their listeners are read. The two have the same
        # places in the same order, since they are filled alike.
        later = aside.submit(played, y, y_people, these)
        both = played(ones, ones_people, these)
        songs = later.result()
        assert np.array_equal(songs.indices, both.indices)
        alike = np.maximum(v[these] @ v.T, 0)
        by_pattern = np.partition(alike, -15, axis=1)[:, -15] if artists >= 15 else np.zeros(len(these))
        for i, a in enumerate(these.tolist()):
            own = slice(both.indptr[i], both.indptr[i + 1])
            other, n, z = both.indices[own], both.data[own], songs.data[own]
            chance = listeners[other] * (listeners[a] / np.float32(people))
            possible = np.float32(people) / np.maximum(listeners[other], listeners[a])
            above = np.minimum(ABOVE_CHANCE, 1 + OF_POSSIBLE * (possible - 1))
            sure = (n >= IN_COMMON) & ((n - 1.3 * np.sqrt(n)) / (chance + 0.3) >= above) & (other != a)
            near = z[sure] / fifteenth(z) * BY_SONGS
            other = other[sure]
            near += alike[i, other] / max(by_pattern[i], 1e-6) * BY_PATTERN
            top = np.argsort(-near, kind="stable")[:NEAR_KEPT]
            top = top[near[top] > 0.05]
            yield a, other[top].astype(np.int32), near[top]


def build(work: Path, out: Path, most: int | None, least: int = LISTENERS) -> None:
    import numpy as np

    artist_key, text_key = name_keys()
    stems = sorted(p.stem.removeprefix("song-") for p in work.glob("song-*.parquet"))
    stems = [s for s in stems if (work / f"art-{s}.parquet").exists()][:most]
    x, ids, names = read_people(work, stems)
    listeners = np.diff(x.tocsc().indptr)
    kept = np.flatnonzero(listeners >= least)
    by_place = {i: a for a, i in ids.items()}
    kept = np.array([i for i in kept.tolist() if by_place[i] and artist_key(names.get(i, "")) not in ("", "various artists")])
    x = x[:, kept].tocsr()
    say(len(stems), "files:", x.shape[0], "people,", x.shape[1], "artists")
    mbids = [by_place[i] for i in kept.tolist()]
    place = {a: i for i, a in enumerate(mbids)}
    known = known_artists(work, place)
    say(sum(bool(genres) for genres, _ in known.values()), "of them with a genre")
    people, listeners = x.shape[0], listeners[kept]
    given = [x]
    del x
    near = {a: (others, shares) for a, others, shares in nearest(given)}
    say(sum(len(others) for others, _ in near.values()), "nearnesses")
    alone = [names.get(k, "?") for i, k in enumerate(kept.tolist()) if listeners[i] >= 1000 and not len(near[i][0])]
    say(len(alone), "artists with 1,000 listeners and nobody near:", *alone[:20])

    new = out.with_suffix(".tmp")
    new.unlink(missing_ok=True)
    db = sqlite3.connect(new)
    db.executescript("""
        PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA temp_store = FILE;
        -- Songs come in any order: with a small cache their table (some 300 MB) is written over and over.
        PRAGMA temp.cache_size = -800000;
        CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
        CREATE TABLE artist (id INTEGER PRIMARY KEY, mbid TEXT NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL,
            listeners INTEGER NOT NULL, genres TEXT NOT NULL, languages TEXT NOT NULL);
        CREATE TABLE near (artist INTEGER NOT NULL, place INTEGER NOT NULL, other INTEGER NOT NULL, share REAL NOT NULL,
            PRIMARY KEY (artist, place)) WITHOUT ROWID;
        CREATE TABLE song (artist INTEGER NOT NULL, place INTEGER NOT NULL, title TEXT NOT NULL,
            PRIMARY KEY (artist, place)) WITHOUT ROWID;
        CREATE TEMP TABLE heard (artist INTEGER NOT NULL, title TEXT NOT NULL, listeners INTEGER NOT NULL,
            PRIMARY KEY (artist, title)) WITHOUT ROWID;""")
    best_songs(db, work, stems, place)
    say("songs counted")
    names = {i: names[k] for i, k in enumerate(kept.tolist())} | called(work, stems, place)
    many = lambda x: json.dumps(x, ensure_ascii=False)
    for i, mbid in enumerate(mbids):
        genres, languages = known.get(i, ([], []))
        if not genres:
            # What several of the nearest are, most likely it is too.
            votes: dict[str, int] = {}
            for b in near[i][0][:14].tolist():
                for g in known.get(b, ([], []))[0]:
                    votes[g] = votes.get(g, 0) + 1
            genres = [g for g, n in sorted(votes.items(), key=lambda g: (-g[1], g[0])) if n >= 4][:3]
        name = names[i]
        row = (i + 1, mbid, artist_key(name), name, int(listeners[i]), many(genres), many(languages))
        db.execute("INSERT INTO artist VALUES (?, ?, ?, ?, ?, ?, ?)", row)
        db.executemany("INSERT INTO near VALUES (?, ?, ?, ?)", [(i + 1, p, b + 1, round(n, 3)) for p, (b, n) in enumerate(zip(near[i][0].tolist(), near[i][1].tolist(), strict=True))])
        db.executemany("INSERT INTO song VALUES (?, ?, ?)", [(i + 1, p, t) for p, t in enumerate(songs_of(db, i, text_key))])
    put_other_names(db, work)
    index = work / "files.json"
    dump = json.loads(index.read_text())["url"].split("/")[-2] if index.exists() else ""
    meta = {"schema_version": SCHEMA_VERSION, "dump": dump, "artists": len(mbids), "listeners": people, "files": len(stems),
            "made": time.strftime("%Y-%m-%d"), "from": "ListenBrainz, MusicBrainz, Discogs"}  # fmt: skip
    db.executemany("INSERT INTO meta VALUES (?, ?)", [(k, str(v)) for k, v in meta.items()])
    db.executescript("CREATE UNIQUE INDEX artist_by_mbid ON artist(mbid); CREATE INDEX artist_by_key ON artist(key); ANALYZE;")
    db.commit()
    db.execute("VACUUM")
    db.close()
    new.rename(out)
    say(out, round(out.stat().st_size / 1e6), "MB")


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    step = p.add_subparsers(dest="step", required=True)
    one = step.add_parser("listens", help="fetch and count what people play")
    one.add_argument("work", type=Path)
    one.add_argument("--files", type=int, default=60, help="of 256; each has some hundred people (default 60)")
    one.add_argument("--room", type=float, default=10, help="stop when less than this many GB are free")
    one.add_argument("--at-once", type=int, default=2, help="files to fetch at the same time (default 2)")
    two = step.add_parser("artists", help="fetch genres and countries")
    two.add_argument("work", type=Path)
    more = step.add_parser("names", help="put the other names of the artists into a map made without them")
    more.add_argument("work", type=Path)
    more.add_argument("out", type=Path)
    also = step.add_parser("styles", help="fetch what the albums of the artists are, from Discogs")
    also.add_argument("work", type=Path)
    three = step.add_parser("build", help="make the map")
    three.add_argument("work", type=Path)
    three.add_argument("out", type=Path)
    three.add_argument("--files", type=int, help="use only so many")
    three.add_argument("--listeners", type=int, default=LISTENERS, help="leave out artists with fewer: 40 makes it in minutes")
    all_ = step.add_parser("update", help="fetch and make a new map when the public data are newer than this one")
    all_.add_argument("work", type=Path)
    all_.add_argument("out", type=Path)
    for name, usual in (("--files", 256), ("--room", 10), ("--at-once", 2), ("--listeners", LISTENERS)):
        all_.add_argument(name, type=int, default=usual)
    inner = step.add_parser("count")
    inner.add_argument("work", type=Path)
    inner.add_argument("stem")
    a = p.parse_args()
    if a.step != "build":
        a.work.mkdir(parents=True, exist_ok=True)
    match a.step:
        case "listens":
            listens(a.work, a.files, a.room, a.at_once)
        case "count":
            count(a.work, a.stem)
        case "artists":
            artists(a.work)
        case "names":
            names(a.work, a.out)
        case "styles":
            styles(a.work)
        case "update":
            update(a.work, a.out, a.files, a.room, a.at_once, a.listeners)
        case "build":
            build(a.work, a.out, a.files, a.listeners)


if __name__ == "__main__":
    main()
