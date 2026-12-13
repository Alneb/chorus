#!/usr/bin/env python3
"""Turn every Spotify playlist export a person has into JSPF files that chorus's playlist import reads.

Owner's decision (session 014): convert now (no native importer yet); write a file for EVERY dated version, but
mark only the newest version of each playlist for import; likes from the newest export only; importing is done
by hand. Format reference: docs/design/LISTEN-MERGE.md §Formats.

Inputs (repeat each flag as needed):
  --exportify LABEL=PATH   an Exportify zip of CSVs, or one CSV (LABEL is the export date, e.g. 2023-10)
  --account LABEL=PATH     Spotify Account Data zip (Playlist1.json, YourLibrary.json)
  --spotmybackup LABEL=PATH  SpotMyBackup JSON ({"playlists": {name: {id, tracks:[{id, uri}]}}, "saved": [...]})
  --history PATH           Spotify Extended Streaming History zip: only to resolve track ids to names
  --out DIR

Output:
  DIR/latest/<name>.jspf               newest version of every playlist still in the newest export  -> import these
  DIR/latest/Spotify (deleted)/…jspf   newest version of playlists gone from the newest export        -> your call
  DIR/history/<label>/<name>.jspf      every version, as exported
  DIR/likes/spotify-liked-<label>.jspf the newest liked songs (a playlist file; chorus has no likes import)
  DIR/index.json                       every playlist: versions, track counts, which file is the latest

Exportify names files by a slug of the playlist name (non-ASCII dropped: "¿Dónde está la hoguera?" ->
dnde_est_la_hoguera). Real names come from Playlist1.json / SpotMyBackup through the same slug.
Each track gets title, creator, album, duration (ms) and identifier https://open.spotify.com/track/<id>;
ids without names (SpotMyBackup) are resolved from every other source, the streaming history included.
"""
from __future__ import annotations

import argparse
import collections
import csv
import io
import json
import re
import sys
import zipfile
from pathlib import Path


def log(stage: str, msg: str) -> None:
    print(f"[spotify-jspf] {stage}: {msg}", file=sys.stderr, flush=True)


def slug(name: str) -> str:
    """Exportify's file-name rule, reproduced on real exports: lower case, drop everything but [a-z0-9 -]
    (underscores too: 'CO_PL_No_0001' -> coplno0001), then spaces -> '_'."""
    return re.sub(r"[^a-z0-9 \-]", "", name.lower()).replace(" ", "_")


def safe_file(name: str) -> str:
    return re.sub(r'[/\\:*?"<>|\x00-\x1f]', "_", name).strip(" .") or "untitled"


Track = dict  # {"id", "title", "creator", "album", "duration"}; id may be None (local file)


def track_id(uri_or_id: str | None) -> str | None:
    if not uri_or_id:
        return None
    return uri_or_id.rsplit(":", 1)[-1].rsplit("/", 1)[-1] or None


def read_exportify_csv(text: str) -> list[Track]:
    out = []
    for r in csv.DictReader(io.StringIO(text)):
        tid = r.get("Spotify ID") or r.get("Track ID") or track_id(r.get("Track URI"))
        dur = (r.get("Duration (ms)") or "").strip()
        out.append({"id": tid or None, "title": r.get("Track Name") or None,
                    "creator": (r.get("Artist Name(s)") or "").replace(",", ", ") or None,
                    "album": r.get("Album Name") or None, "duration": int(dur) if dur.isdigit() else None,
                    "added": r.get("Added At") or None})
    return out


def read_exportify(path: Path) -> dict[str, list[Track]]:
    """slug -> tracks."""
    if zipfile.is_zipfile(path):
        z = zipfile.ZipFile(path)
        # A name with no ASCII letters gives Exportify the file ".csv" (stem ".csv"): key it as ""; it is
        # named "untitled" unless an account/SpotMyBackup name maps there.
        return {(Path(n).stem if not Path(n).stem.startswith(".") else ""): read_exportify_csv(z.read(n).decode("utf-8-sig"))
                for n in z.namelist() if n.endswith(".csv")}
    return {path.stem: read_exportify_csv(path.read_text(encoding="utf-8-sig"))}


def read_account(path: Path) -> tuple[dict[str, tuple[str, list[Track]]], list[Track]]:
    """Playlist1.json -> {slug: (real name, tracks)}, YourLibrary.json -> liked tracks."""
    z = zipfile.ZipFile(path)
    pls, likes = {}, []
    for n in z.namelist():
        if re.search(r"Playlist\d+\.json$", n):
            for p in json.load(z.open(n))["playlists"]:
                tr = []
                for it in p.get("items", []):
                    t = it.get("track") or it.get("localTrack")
                    if not t:
                        continue  # episodes, audiobooks
                    tr.append({"id": track_id(t.get("trackUri") or t.get("uri")), "title": t.get("trackName"),
                               "creator": t.get("artistName"), "album": t.get("albumName"), "duration": None,
                               "added": it.get("addedDate")})
                pls[slug(p["name"])] = (p["name"], tr)
        elif n.endswith("YourLibrary.json"):
            for t in json.load(z.open(n)).get("tracks", []):
                likes.append({"id": track_id(t.get("uri")), "title": t.get("track"), "creator": t.get("artist"),
                              "album": t.get("album"), "duration": None})
    return pls, likes


def read_spotmybackup(path: Path) -> tuple[dict[str, tuple[str, list[Track]]], list[Track]]:
    d = json.load(open(path, encoding="utf-8"))
    pls = {slug(name): (p.get("name") or name, [{"id": track_id(t.get("uri") or t.get("id"))} for t in p["tracks"]])
           for name, p in d.get("playlists", {}).items()}
    return pls, [{"id": track_id(t.get("uri") or t.get("id"))} for t in d.get("saved", [])]


def names_from_history(path: Path, known: dict[str, Track]) -> None:
    z = zipfile.ZipFile(path)
    for n in z.namelist():
        if "Streaming_History_Audio_" in n:
            for r in json.load(z.open(n)):
                tid = track_id(r.get("spotify_track_uri"))
                if tid and tid not in known and r.get("master_metadata_track_name"):
                    known[tid] = {"title": r["master_metadata_track_name"],
                                  "creator": r.get("master_metadata_album_artist_name"),
                                  "album": r.get("master_metadata_album_album_name")}


def jspf(title: str, label: str, source: str, tracks: list[Track]) -> dict:
    out = []
    for t in tracks:
        j = {k: t[k] for k in ("title", "creator", "album", "duration") if t.get(k)}
        if t.get("id"):
            j["identifier"] = [f"https://open.spotify.com/track/{t['id']}"]
        if t.get("added"):
            j["extension"] = {"https://chorus.invalid/spotify-export": {"added_at": t["added"]}}
        out.append(j)
    return {"playlist": {"title": title, "annotation": f"Imported from a Spotify export ({source}, {label})",
                         "date": label, "track": out}}


def parse_labeled(values: list[str]) -> list[tuple[str, Path]]:
    out = []
    for v in values:
        label, _, p = v.partition("=")
        if not p:
            sys.exit(f"expected LABEL=PATH, got {v!r}")
        out.append((label, Path(p).expanduser()))
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exportify", action="append", default=[])
    ap.add_argument("--account", action="append", default=[])
    ap.add_argument("--spotmybackup", action="append", default=[])
    ap.add_argument("--history", type=Path, action="append", default=[])
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()

    # versions[slug][label] = (source, tracks); names[slug] = best real name
    versions: dict[str, dict[str, tuple[str, list[Track]]]] = collections.defaultdict(dict)
    names: dict[str, str] = {}
    likes: dict[str, list[Track]] = collections.defaultdict(list)
    known: dict[str, Track] = {}

    for label, p in parse_labeled(a.account):
        pls, lk = read_account(p)
        log("read", f"account data {label}: {len(pls)} playlists, {len(lk)} liked")
        for s, (name, tr) in pls.items():
            names[s] = name
            versions[s].setdefault(label, ("spotify-account-data", tr))
        likes[label] += lk
    for label, p in parse_labeled(a.spotmybackup):
        pls, lk = read_spotmybackup(p)
        log("read", f"SpotMyBackup {label}: {len(pls)} playlists, {len(lk)} saved")
        for s, (name, tr) in pls.items():
            names.setdefault(s, name)
            versions[s].setdefault(label, ("spotmybackup", tr))
        likes[label] += lk
    for label, p in parse_labeled(a.exportify):
        pls = read_exportify(p)
        log("read", f"Exportify {label} ({p.name}): {len(pls)} playlists")
        for s, tr in pls.items():
            if s == "liked_songs":
                likes[label] = tr + likes[label]  # Exportify's liked songs carry durations: first
                continue
            versions[s][label] = ("exportify", tr)  # Exportify wins a label: it has durations and albums

    # Resolve ids to names from every named source.
    for v in versions.values():
        for _, tr in v.values():
            for t in tr:
                if t.get("id") and t.get("title"):
                    known.setdefault(t["id"], t)
    for lk in likes.values():
        for t in lk:
            if t.get("id") and t.get("title"):
                known.setdefault(t["id"], t)
    for p in a.history:
        names_from_history(p, known)
    unresolved = 0
    for v in list(versions.values()) + [{k: ("", x) for k, x in likes.items()}]:
        for _, tr in v.values():
            for t in tr:
                if not t.get("title") and t.get("id"):
                    if t["id"] in known:
                        for k in ("title", "creator", "album", "duration"):
                            t.setdefault(k, known[t["id"]].get(k))
                            if t[k] is None:
                                t[k] = known[t["id"]].get(k)
                    else:
                        unresolved += 1
    log("resolve", f"{len(known)} track ids with names; {unresolved} entries still id-only")

    newest = max(l for v in versions.values() for l in v)
    log("write", f"newest export: {newest}; {len(versions)} distinct playlists")
    index = []
    taken: collections.Counter = collections.Counter()  # chorus keeps one playlist per name, case-insensitively
    for s, v in sorted(versions.items()):
        name = names.get(s) or s.replace("_", " ").strip() or "untitled"
        taken[name.casefold()] += 1
        if taken[name.casefold()] > 1:
            name = f"{name} ({taken[name.casefold()]})"
        labels = sorted(v)
        for label in labels:
            src, tr = v[label]
            f = a.out / "history" / label / f"{safe_file(name)}.jspf"
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_text(json.dumps(jspf(name, label, src, tr), ensure_ascii=False, indent=1), encoding="utf-8")
        last = labels[-1]
        deleted = last != newest
        f = a.out / "latest" / ("Spotify (deleted)" if deleted else "") / f"{safe_file(name)}.jspf"
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_text(json.dumps(jspf(name, last, v[last][0], v[last][1]), ensure_ascii=False, indent=1),
                     encoding="utf-8")
        index.append({"name": name, "slug": s, "versions": {l: len(v[l][1]) for l in labels}, "latest": last,
                      "deleted_on_spotify": deleted, "file": str(f.relative_to(a.out))})
    if likes:
        last = max(likes)
        lk, seen = [], set()
        for t in likes[last]:  # the newest export's likes only (owner); deduplicated by id
            if t.get("id") in seen:
                continue
            seen.add(t.get("id"))
            lk.append(t)
        f = a.out / "likes" / f"spotify-liked-{last}.jspf"
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_text(json.dumps(jspf(f"Spotify liked songs ({last})", last, "liked", lk), ensure_ascii=False,
                                indent=1), encoding="utf-8")
        log("write", f"likes {last}: {len(lk)} tracks")
    (a.out / "index.json").write_text(json.dumps(index, ensure_ascii=False, indent=1), encoding="utf-8")
    log("done", f"{len(index)} playlists ({sum(i['deleted_on_spotify'] for i in index)} deleted on Spotify), "
                f"{sum(len(i['versions']) for i in index)} versions -> {a.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
