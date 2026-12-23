#!/usr/bin/env python3
"""library.py DIR: an invented music library for the README's pictures: DIR/music, and DIR/plays.jsonl with a month of plays.

Needs ffmpeg, and node with the web's playwright (it draws covers.html). The sound is a hum whose loudness goes
through verses and choruses, so that the position bar looks like a song's.
"""

import array
import json
import math
import random
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
RATE = 8000
WORDS = ["The ferry leaves at seven", "with your name along the side", "I was counting harbour windows", "you were waiting for the tide",
         "", "Leave the lamps on for the morning", "leave the letters by the door", "every word I meant to send you",
         "washed up broken on the shore", "", "Broken letters, broken letters", "half a line and half a sea",
         "if you find one, hold it steady", "read the missing part to me", ""]


def sound(r: random.Random, seconds: int, tone: float) -> bytes:
    """Beats of a hum, quieter at the ends and in the verses."""
    beat = RATE // 5
    wave = [math.sin(2 * math.pi * tone * i / RATE) + 0.4 * math.sin(4 * math.pi * tone * i / RATE) for i in range(beat)]
    beats = seconds * RATE // beat
    parts = [0.25, 0.5, 0.55, 0.85, 0.5, 0.6, 0.9, 0.35, 0.95, 0.3]
    out = array.array("h")
    for b in range(beats):
        level = parts[b * len(parts) // beats] * r.uniform(0.6, 1) * min(1, (b + 2) / 12, (beats - b) / 25)
        out.extend(int(15000 * level * w) for w in wave)
    return out.tobytes()


def main() -> None:
    out = Path(sys.argv[1]).resolve()
    albums = json.loads((HERE / "albums.json").read_text())
    folders = {a["album"]: out / "music" / a["artist"] / a["album"] for a in albums}
    for f in folders.values():
        f.mkdir(parents=True, exist_ok=True)
    subprocess.run(["node", str(HERE / "covers.mjs"), json.dumps({k: str(v / "cover.jpg") for k, v in folders.items()})], check=True, stdin=subprocess.DEVNULL)
    songs = []
    for n, a in enumerate(albums):
        for t, title in enumerate(a["songs"], 1):
            songs.append((a, t, title, random.Random(f"{n}/{t}").randint(125, 285), 90 + n * 9 + t * 6))

    def make(song) -> None:
        a, t, title, seconds, tone = song
        file = folders[a["album"]] / f"{t:02} {title}.flac"
        tags = {"artist": a["artist"], "album_artist": a["artist"], "album": a["album"], "date": a["year"], "genre": a["genre"], "track": t, "title": title}
        said = [x for k, v in tags.items() for x in ("-metadata", f"{k}={v}")]
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-threads", "1", "-f", "s16le", "-ar", str(RATE), "-ac", "1", "-i", "pipe:0", "-c:a", "flac", *said, str(file)],
                       input=sound(random.Random(title), seconds, tone), check=True)

    with ThreadPoolExecutor(2) as pool:
        list(pool.map(make, songs))
    lines = [f"[{(1 + i * 3) // 60:02}:{(1 + i * 3) % 60:02}.00]{w}" for i, w in enumerate(WORDS * 2)]
    (folders["Harbour Lights"] / "01 Broken Letters.lrc").write_text("\n".join(lines) + "\n")

    r, now, plays = random.Random(3), int(time.time()), []
    weights = [1 / (1 + (i * 7) % 23) for i in range(len(songs))]
    at = now - 45 * 86400
    while at < now - 1800:
        if time.localtime(at).tm_hour < 8:
            at += 3600
            continue
        a, _, title, seconds, _ = r.choices(songs, weights)[0]
        plays.append({"listened_at": at, "track_metadata": {"artist_name": a["artist"], "track_name": title, "release_name": a["album"], "additional_info": {"duration": seconds}}})
        at += seconds + (r.randint(4000, 30000) if r.random() < 0.12 else 3)
    (out / "plays.jsonl").write_text("".join(json.dumps(p) + "\n" for p in plays))
    print(len(songs), "songs,", len(plays), "plays")


if __name__ == "__main__":
    main()
