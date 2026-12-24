#!/usr/bin/env python3
"""How much room what the sources said takes in the database, at 100,000 tracks (METADATA.md §10, G-302).

Usage: claim-weight.py            a small made-up library, scaled up (seconds, a few dozen MB)
       claim-weight.py DB         a chorusd database as it is (read-only)

The made-up library goes through chorus's own migrations, into the tables as the server writes them, one step on top of
the other: the files' tags, then every album at MusicBrainz, every song in the catalogue and every artist at the
services that know artists. The answers have the shape and the fields the services send, random ids included (they are
what deflate can't shrink), and are deflated as `packed.rs` does. So it is the upper end: everything identified, every
source on. The size of tables and indexes is SQLite's own count of their pages (`dbstat`).
"""
from __future__ import annotations

import argparse
import json
import random
import sqlite3
import sys
import tempfile
import uuid
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
MIGRATIONS = ROOT / "crates/chorus-store/migrations"
TABLES = ["claim", "source_record", "source_link", "artist_edge", "lookup_cache"]
GOAL = 100_000
# The made-up library: chorus-perf's proportions (`synth.rs`).
ARTISTS, ALBUMS_EACH, SONGS_EACH = 60, 3, 12
NEIGHBOURS = 100  # what ListenBrainz is asked for
NOW = 1_796_728_400_420
WORDS = ("amber basalt cinder delta ember fathom garnet harbour indigo juniper kelp lantern meadow nimbus opal pebble "
         "quarry river saffron thistle umber velvet willow xenon yarrow zephyr").split()

rng = random.Random(302)


def uid() -> str:
    return str(uuid.UUID(int=rng.getrandbits(128), version=4))


def name(words: int = 2) -> str:
    return " ".join(rng.choice(WORDS).capitalize() for _ in range(words))


def spotify_id() -> str:
    return "".join(rng.choice("0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ") for _ in range(22))


def isrc() -> str:
    return f"GB{rng.choice('ABCDEFGH')}{rng.choice('ABCDEFGH')}Y{rng.randrange(10**7):07}"


def packed(document: object) -> bytes:
    deflate = zlib.compressobj(6, zlib.DEFLATED, -15)
    return deflate.compress(json.dumps(document, separators=(",", ":")).encode()) + deflate.flush()


class Library:
    def __init__(self, db: sqlite3.Connection) -> None:
        self.db = db
        self.artists = [{"id": i + 1, "mbid": uid(), "name": name()} for i in range(ARTISTS)]
        self.albums = []
        songs = 0
        for n in range(ARTISTS * ALBUMS_EACH):
            album = {"id": n + 1, "mbid": uid(), "group": uid(), "title": name(3), "artist": self.artists[n // ALBUMS_EACH],
                     "barcode": f"{rng.randrange(10**13):013}", "songs": []}
            for track in range(SONGS_EACH):
                songs += 1
                album["songs"].append({"id": songs, "n": track + 1, "title": name(3), "mbid": uid(), "track": uid(),
                                       "isrc": isrc(), "ms": rng.randrange(120_000, 420_000)})
            self.albums.append(album)
        self.songs = songs

    def claims(self, source: str, origin: tuple[str, int], said: list[tuple[str, int, str, object]]) -> None:
        for entity, entity_id, field, value in said:
            self.db.execute(
                f"INSERT INTO claim ({entity}_id, field, value, source, {origin[0]}, observed_at) VALUES (?, ?, ?, ?, ?, ?)",
                (entity_id, field, str(value), "audio" if field == "duration" else source, origin[1], NOW))

    def record(self, source: str, kind: str, external: str, document: object) -> int:
        sql = "INSERT INTO source_record (source, kind, external_id, payload, fetched_at) VALUES (?, ?, ?, ?, ?)"
        return self.db.execute(sql, (source, kind, external, packed(document), NOW)).lastrowid

    def link(self, entity: str, entity_id: int, source: str, kind: str, external: str, method: str) -> None:
        features = json.dumps({"title_core_equal": True, "artists": "equal", "length_delta_ms": 210, "length_fit": "close"})
        self.db.execute(
            f"INSERT INTO source_link ({entity}_id, source, kind, external_id, state, method, confidence, features, decided_at) "
            "VALUES (?, ?, ?, ?, 'linked', ?, 0.99, ?, ?)", (entity_id, source, kind, external, method, features, NOW))

    def asked(self, source: str) -> None:
        self.db.execute("INSERT INTO lookup_cache (source, query_key, outcome, looked_up_at) VALUES (?, ?, 'linked', ?)",
                        (source, f"{rng.getrandbits(256):064x}", NOW))

    # What each step writes: `file_claims` (claim.rs), then `put_record_claims` (source_link.rs) of the sources.

    def files(self) -> None:
        """A well tagged library: ids, ISRCs, genres and the edition are in the files."""
        for album in self.albums:
            for s in album["songs"]:
                said = [("track", s["id"], "title", s["title"]), ("track", s["id"], "credit", album["artist"]["name"]),
                        ("track", s["id"], "position", s["n"]), ("track", s["id"], "disc", 1),
                        ("recording", s["id"], "duration", s["ms"]), ("recording", s["id"], "mbid", s["mbid"]),
                        ("recording", s["id"], "isrc", s["isrc"]), ("recording", s["id"], "genre", rng.choice(WORDS)),
                        ("recording", s["id"], "genre", rng.choice(WORDS) + " rock")]
                for field, value in [("title", album["title"]), ("credit", album["artist"]["name"]), ("date", "2007-11-05"),
                                     ("country", "GB"), ("barcode", album["barcode"]), ("medium_format", "digital"),
                                     ("mbid", album["mbid"])]:
                    said.append(("release", album["id"], field, value))
                said += [("release_group", album["id"], "mbid", album["group"]), ("release_group", album["id"], "primary_type", "album")]
                self.claims("file_tag", ("file_id", s["id"]), said)

    def musicbrainz(self) -> None:
        """Every album's release and release group, as `RELEASE_INC` and `GROUP_INC` ask for them."""
        for album in self.albums:
            who = album["artist"]
            artist = {"id": who["mbid"], "name": who["name"], "sort-name": who["name"], "disambiguation": "", "type": "Group",
                      "type-id": "e431f5f6-b5d2-343d-8b36-72607fffb74b", "country": "GB", "genres": genres(4)}
            credit = [{"name": who["name"], "joinphrase": "", "artist": artist}]
            group = {"id": album["group"], "title": album["title"], "primary-type": "Album", "secondary-types": [],
                     "primary-type-id": "f529b476-6e62-324f-b0aa-1f3e33d313fc", "secondary-type-ids": [], "disambiguation": "",
                     "first-release-date": "2007-11-05", "artist-credit": credit, "genres": genres(4)}
            tracks = [{"id": s["track"], "position": s["n"], "number": str(s["n"]), "title": s["title"], "length": s["ms"],
                       "artist-credit": credit,
                       "recording": {"id": s["mbid"], "title": s["title"], "length": s["ms"], "video": False, "disambiguation": "",
                                     "first-release-date": "2007-11-05", "isrcs": [s["isrc"]], "artist-credit": credit,
                                     "genres": genres(2)}} for s in album["songs"]]
            release = {"id": album["mbid"], "title": album["title"], "status": "Official", "status-id": uid(), "date": "2007-11-05",
                       "country": "GB", "barcode": album["barcode"], "asin": None, "packaging": None, "packaging-id": None,
                       "quality": "normal", "disambiguation": "", "text-representation": {"language": "eng", "script": "Latn"},
                       "release-events": [{"date": "2007-11-05", "area": {"id": uid(), "name": "United Kingdom", "sort-name":
                                           "United Kingdom", "iso-3166-1-codes": ["GB"]}}], "artist-credit": credit,
                       "label-info": [{"catalog-number": "HDB002", "label": {"id": uid(), "name": name(), "label-code": None}}],
                       "cover-art-archive": {"artwork": True, "back": False, "count": 1, "darkened": False, "front": True},
                       "release-group": group, "genres": genres(4),
                       "media": [{"id": uid(), "position": 1, "format": "Digital Media", "format-id": uid(), "title": "",
                                  "track-count": SONGS_EACH, "track-offset": 0, "tracks": tracks}]}
            row = self.record("musicbrainz", "release", album["mbid"], release)
            said = [("release", album["id"], f, v) for f, v in [
                ("title", album["title"]), ("credit", who["name"]), ("date", "2007-11-05"), ("country", "GB"),
                ("barcode", album["barcode"]), ("label", name()), ("catalogue_number", "HDB002"),
                ("medium_format", "digital"), ("status", "official"), ("mbid", album["mbid"])]]
            said += [("release_group", album["id"], f, v) for f, v in [
                ("title", album["title"]), ("primary_type", "album"), ("first_date", "2007-11-05"), ("mbid", album["group"]),
                *(("genre", g["name"]) for g in group["genres"])]]
            for s in album["songs"]:
                said += [("recording", s["id"], f, v) for f, v in [
                    ("title", s["title"]), ("credit", who["name"]), ("length", s["ms"]), ("mbid", s["mbid"]),
                    ("isrc", s["isrc"]), *(("genre", rng.choice(WORDS)) for _ in range(2))]]
                self.link("recording", s["id"], "musicbrainz", "recording", s["mbid"], "alignment")
            self.claims("musicbrainz", ("record_id", row), said)
            page = self.record("musicbrainz", "release_group", album["group"], group | {"relations": links(4)})
            self.claims("musicbrainz", ("record_id", page), [("release_group", album["id"], "link", x["url"]["resource"]) for x in links(4)])
            self.link("release", album["id"], "musicbrainz", "release", album["mbid"], "alignment")
            self.link("release_group", album["id"], "musicbrainz", "release_group", album["group"], "record")
            self.asked("musicbrainz")

    def catalogue(self) -> None:
        """Every song's record in the catalogue (`catalogue/document.rs`)."""
        for album in self.albums:
            of_album, of_artist = spotify_id(), spotify_id()
            for s in album["songs"]:
                track = spotify_id()
                row = self.record("catalogue", "track", track, {
                    "id": track, "isrc": s["isrc"], "name": s["title"], "duration_ms": s["ms"], "disc": 1, "number": s["n"],
                    "popularity": 31, "album_id": of_album, "album": album["title"], "upc": album["barcode"], "date": "2007-11-05",
                    "total_tracks": SONGS_EACH, "album_type": "album", "label": name(), "artists": [[of_artist, album["artist"]["name"]]]})
                self.claims("catalogue", ("record_id", row), [
                    ("recording", s["id"], f, v) for f, v in [
                        ("title", s["title"]), ("credit", album["artist"]["name"]), ("length", s["ms"]), ("isrc", s["isrc"])]])
                self.link("recording", s["id"], "catalogue", "track", track, "isrc")
                self.asked("catalogue")

    def about_artists(self) -> None:
        """MusicBrainz's page of every artist, a text from Wikidata, and the neighbours ListenBrainz names."""
        for who in self.artists:
            aliases = [{"name": name(), "sort-name": name(), "locale": None, "primary": None, "type": "Artist name", "type-id": uid(),
                        "begin": None, "end": None, "ended": False} for _ in range(5)]
            members = [{"type": "member of band", "type-id": "5be4c609-9afa-4ea0-910b-12ffb71e3821", "direction": "backward",
                        "target-type": "artist", "attributes": ["original"], "attribute-ids": {"original": uid()}, "begin": "1999",
                        "end": None, "ended": False, "artist": {"id": uid(), "name": name(), "sort-name": name(), "type": "Person",
                                                               "type-id": uid(), "disambiguation": ""}} for _ in range(6)]
            tags, pages = genres(6), links(12)
            row = self.record("musicbrainz", "artist", who["mbid"], {
                "id": who["mbid"], "name": who["name"], "sort-name": who["name"], "type": "Group", "country": "GB",
                "disambiguation": "", "life-span": {"begin": "1999", "end": None, "ended": False}, "aliases": aliases,
                "genres": tags, "relations": members + pages})
            said = [("name", who["name"]), ("sort_name", who["name"]), ("kind", "group"), ("mbid", who["mbid"])]
            said += [("alias", a["name"]) for a in aliases] + [("genre", g["name"]) for g in tags]
            said += [("link", p["url"]["resource"]) for p in pages]
            self.claims("musicbrainz", ("record_id", row), [("artist", who["id"], f, v) for f, v in said])
            self.link("artist", who["id"], "musicbrainz", "artist", who["mbid"], "record")
            self.edges(row, "member", [(m["artist"]["id"], m["artist"]["name"], 1.0) for m in members])

            text = " ".join(name(9).lower() + "." for _ in range(50))
            item = f"Q{rng.randrange(10**8)}"
            row = self.record("wikidata", "artist", item, {"text": text, "sitelinks": [f"https://example.org/{i}/{item}" for i in range(20)]})
            self.claims("wikidata", ("record_id", row), [("artist", who["id"], "biography", text)])
            self.link("artist", who["id"], "wikidata", "artist", item, "record")

            near = [(uid(), name(), 1 - n / (NEIGHBOURS + 1)) for n in range(NEIGHBOURS)]
            row = self.record("listenbrainz", "artist", who["mbid"], [
                {"artist_mbid": m, "name": n, "comment": "", "type": "Group", "gender": None, "score": int(share * 9000),
                 "reference_mbid": who["mbid"]} for m, n, share in near])
            self.edges(row, "similar", near)

    def edges(self, row: int, relation: str, to: list[tuple[str, str, float]]) -> None:
        self.db.executemany("INSERT INTO artist_edge (record_id, relation, to_mbid, name, share) VALUES (?, ?, ?, ?, ?)",
                            [(row, relation, mbid, who, share) for mbid, who, share in to])


def genres(n: int) -> list[dict]:
    return [{"id": uid(), "name": f"{rng.choice(WORDS)} {rng.choice(['rock', 'folk', 'jazz', 'dub'])}", "count": rng.randrange(1, 9),
             "disambiguation": ""} for _ in range(n)]


def links(n: int) -> list[dict]:
    return [{"type": "discography", "type-id": uid(), "direction": "forward", "target-type": "url", "ended": False, "begin": None,
             "end": None, "attributes": [], "attribute-ids": {}, "attribute-values": {}, "url": {
                 "id": uid(), "resource": f"https://www.example.org/{rng.choice(WORDS)}/{rng.randrange(10**8)}"}} for _ in range(n)]


def sizes(db: sqlite3.Connection) -> dict[str, tuple[int, int, int]]:
    """Of each table: its rows, its own bytes and its indexes'."""
    out = {}
    for table in TABLES:
        rows = db.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
        own, indexes = db.execute(
            "SELECT ifnull(sum(CASE WHEN s.name = ?1 THEN s.pgsize END), 0), ifnull(sum(CASE WHEN s.name <> ?1 THEN s.pgsize END), 0) "
            "FROM dbstat s JOIN sqlite_schema m ON m.name = s.name WHERE m.tbl_name = ?1 AND s.aggregate = TRUE", (table,)).fetchone()
        out[table] = (rows, own, indexes)
    return out


def show(found: dict[str, tuple[int, int, int]], scale: float) -> float:
    mib = scale / 2**20
    print(f"  {'table':<14}{'rows':>12}{'rows MiB':>11}{'indexes MiB':>13}{'all MiB':>10}")
    for table, (rows, own, indexes) in found.items():
        print(f"  {table:<14}{rows * scale:>12,.0f}{own * mib:>11,.1f}{indexes * mib:>13,.1f}{(own + indexes) * mib:>10,.1f}")
    total = sum(own + indexes for _, own, indexes in found.values()) * mib
    print(f"  {'together':<14}{'':>36}{total:>10,.1f}")
    return total


def made_up() -> None:
    with tempfile.TemporaryDirectory() as folder:
        db = sqlite3.connect(Path(folder) / "weight.db")
        for migration in sorted(MIGRATIONS.glob("*.sql")):
            db.executescript(migration.read_text())
        db.execute("PRAGMA foreign_keys = OFF")  # only the sources' own tables are filled
        library = Library(db)
        scale = GOAL / library.songs
        print(f"{library.songs:,} made-up songs on {len(library.albums)} albums by {ARTISTS} artists, scaled to {GOAL:,} songs")
        before = 0.0
        for says, step in [("the files' tags", library.files), ("and MusicBrainz's albums", library.musicbrainz),
                           ("and the catalogue's songs", library.catalogue), ("and what is known of the artists", library.about_artists)]:
            step()
            db.commit()
            print(f"\n{says}:")
            total = show(sizes(db), scale)
            print(f"  this step adds {total - before:,.1f} MiB, {(total - before) * 2**20 / GOAL:,.0f} bytes a song")
            before = total
        db.close()


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("db", nargs="?", help="a chorusd database to measure as it is")
    args = ap.parse_args()
    if not args.db:
        made_up()
        return
    db = sqlite3.connect(f"{Path(args.db).resolve().as_uri()}?mode=ro", uri=True)
    songs = db.execute("SELECT COUNT(*) FROM track").fetchone()[0]
    print(f"{songs:,} songs")
    total = show(sizes(db), 1.0)
    pages, size = (db.execute(f"PRAGMA {p}").fetchone()[0] for p in ("page_count", "page_size"))
    print(f"  of a database of {pages * size / 2**20:,.1f} MiB; {total * 2**20 / max(songs, 1):,.0f} bytes a song")


if __name__ == "__main__":
    try:
        main()
    except sqlite3.OperationalError as e:
        sys.exit(f"claim-weight: {e} (this Python's SQLite may lack `dbstat`)")
