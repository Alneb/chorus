#!/usr/bin/env python3
"""Gather artist aliases for the search-quality eval's sample (research/19 §5; DISCOVERY.md §10).

For every artist of the sample: the MusicBrainz ids the listening history carries for that name
(the scrobbler's ``artist_mbids`` and ListenBrainz's ``mbid_mapping``), then each id's MusicBrainz
aliases and "member of band" relations, at 1 request a second (MusicBrainz's limit). The answer is
an evidence file the eval loads (``--aliases``)::

    {"<artist as in the sample>": {"same": [names…], "member_of": [bands…], "members": [people…],
                                  "sources": ["listens", "listenbrainz", "musicbrainz"]}}

It also adds the ListenBrainz mapping's own artist names (``mbid_mapping.artists``) as ``same``.

PRIVATE: the sample and the output hold the owner's artists; keep both outside the repository.
Answers are cached per MBID in ``CACHE_DIR`` so a re-run asks nothing again.

Usage: python3 -I docs/scripts/search-eval-aliases.py LISTENS.zip SAMPLE.jsonl OUT.json CACHE_DIR
"""

from __future__ import annotations

import collections
import json
import sys
import time
import unicodedata
import urllib.request
import zipfile
from pathlib import Path

MB = "https://musicbrainz.org/ws/2/artist/{}?inc=aliases+artist-rels&fmt=json"
AGENT = "chorus-search-eval/0.1 (https://musicbrainz.org/doc/MusicBrainz_API)"
PAUSE_S = 1.5


def fold(s: str) -> str:
    s = unicodedata.normalize("NFKD", s.casefold())
    return " ".join("".join(c for c in s if c.isalnum() or c.isspace()).split())


def history(zip_path: str, wanted: set[str]) -> tuple[dict, dict]:
    """Per folded artist name: the MBIDs seen with it, and ListenBrainz's names for it."""
    mbids: dict[str, collections.Counter] = collections.defaultdict(collections.Counter)
    lb_names: dict[str, set[str]] = collections.defaultdict(set)
    with zipfile.ZipFile(zip_path) as z:
        for name in z.namelist():
            if not (name.startswith("listens/") and name.endswith(".jsonl")):
                continue
            for line in z.open(name):
                tm = json.loads(line).get("track_metadata") or {}
                key = fold(tm.get("artist_name") or "")
                if key not in wanted:
                    continue
                for m in (tm.get("additional_info") or {}).get("artist_mbids") or []:
                    mbids[key][("listens", m)] += 1
                mp = tm.get("mbid_mapping") or {}
                for m in mp.get("artist_mbids") or []:
                    mbids[key][("listenbrainz", m)] += 1
                for a in mp.get("artists") or []:
                    if isinstance(a, dict) and a.get("artist_credit_name"):
                        lb_names[key].add(a["artist_credit_name"])
    return mbids, lb_names


def lookup(mbid: str, cache: Path) -> dict:
    f = cache / f"{mbid}.json"
    if f.exists():
        return json.loads(f.read_text())
    req = urllib.request.Request(MB.format(mbid), headers={"User-Agent": AGENT, "Accept": "application/json"})
    for attempt in range(3):
        try:
            with urllib.request.urlopen(req, timeout=20) as r:
                data = json.load(r)
            time.sleep(PAUSE_S)
            f.write_text(json.dumps(data))
            return data
        except Exception as e:  # noqa: BLE001 - a miss is reported, not cached; the run goes on
            print(f"  {mbid}: attempt {attempt + 1}: {e}", file=sys.stderr)
            time.sleep(PAUSE_S * 3 * (attempt + 1))
    return {}


def main() -> None:
    zip_path, sample_path, out_path, cache_dir = sys.argv[1:5]
    cache = Path(cache_dir)
    cache.mkdir(parents=True, exist_ok=True)
    sample = [json.loads(l) for l in open(sample_path, encoding="utf-8") if l.strip()]
    artists = sorted({s["artist"] for s in sample})
    print(f"stage 1: {len(artists)} artists; reading the history for their MBIDs", flush=True)
    mbids, lb_names = history(zip_path, {fold(a) for a in artists})
    out = {}
    for n, artist in enumerate(artists, 1):
        key = fold(artist)
        ev = {"same": set(lb_names.get(key, ())), "member_of": set(), "members": set(), "sources": set()}
        if ev["same"]:
            ev["sources"].add("listenbrainz")
        ids = {m for (_, m) in mbids.get(key, {})}
        ev["sources"].update(src for (src, _) in mbids.get(key, {}))
        for m in sorted(ids):
            a = lookup(m, cache)
            if not a:
                continue
            ev["sources"].add("musicbrainz")
            ev["same"].add(a.get("name") or "")
            ev["same"].update(x.get("name") or "" for x in a.get("aliases") or [])
            for rel in a.get("relations") or []:
                if rel.get("type") != "member of band" or not rel.get("artist"):
                    continue
                other = rel["artist"].get("name") or ""
                # "backward": the other artist is a member of this band.
                (ev["members"] if rel.get("direction") == "backward" else ev["member_of"]).add(other)
        out[artist] = {k: sorted(x for x in v if x) for k, v in ev.items()}
        if n % 25 == 0:
            print(f"stage 2: {n}/{len(artists)} artists looked up", flush=True)
    Path(out_path).write_text(json.dumps(out, ensure_ascii=False, indent=1))
    with_any = sum(1 for v in out.values() if v["same"] or v["member_of"] or v["members"])
    print(f"done: {len(out)} artists, {with_any} with aliases or relations -> {out_path}")


if __name__ == "__main__":
    main()
