"""Draw the search-quality sample: distinct songs from the master listen archive.

Private data: the sample and every per-song result stay in this folder (never in the chorus repo).
Usage: python3 -I sample.py <listens zip> <out.jsonl> [n=500] [seed=14]

A song is one folded (artist, title); its duration is the most common non-empty one among its
listens. Songs are drawn uniformly at random (fixed seed) from those with a duration, so every
answer can be judged on title, artist and length. Songs with no duration are counted, not drawn.
"""
import collections, json, random, sys, unicodedata, zipfile


def fold(s):
    s = unicodedata.normalize("NFKD", s or "")
    return " ".join("".join(c for c in s if not unicodedata.combining(c)).casefold().split())


def main():
    src, out = sys.argv[1], sys.argv[2]
    n = int(sys.argv[3]) if len(sys.argv) > 3 else 500
    seed = int(sys.argv[4]) if len(sys.argv) > 4 else 14
    songs = {}
    with zipfile.ZipFile(src) as z:
        for name in z.namelist():
            if not (name.startswith("listens/") and name.endswith(".jsonl")):
                continue
            for line in z.open(name):
                d = json.loads(line)
                m = d.get("track_metadata") or {}
                artist, title = m.get("artist_name") or "", m.get("track_name") or ""
                if not artist.strip() or not title.strip():
                    continue
                key = (fold(artist), fold(title))
                s = songs.setdefault(key, {"artist": artist, "title": title, "albums": collections.Counter(),
                                           "durations": collections.Counter(), "plays": 0})
                s["plays"] += 1
                if m.get("release_name"):
                    s["albums"][m["release_name"]] += 1
                dur = (m.get("additional_info") or {}).get("duration_ms")
                if isinstance(dur, int) and dur > 0:
                    s["durations"][round(dur / 1000)] += 1
    with_dur = [s for s in songs.values() if s["durations"]]
    print(f"distinct songs: {len(songs)}, with a duration: {len(with_dur)}", file=sys.stderr)
    random.Random(seed).shuffle(with_dur)
    with open(out, "w") as f:
        for i, s in enumerate(with_dur[:n]):
            f.write(json.dumps({
                "n": i, "artist": s["artist"], "title": s["title"],
                "album": s["albums"].most_common(1)[0][0] if s["albums"] else None,
                "duration_s": s["durations"].most_common(1)[0][0], "plays": s["plays"],
            }, ensure_ascii=False) + "\n")


main()
