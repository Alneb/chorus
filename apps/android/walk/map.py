#!/usr/bin/env python3
"""map.py DB: the owner of the walk gets a map of invented artists, as chorus makes one from years of plays.

The walk's own few plays make a map of one artist, and nothing shows how a real one looks.
"""

import json
import math
import random
import sqlite3
import sys
import time
import uuid

AREAS = (("Ambient", 34), ("Folk", 26), ("Electronic", 30), ("Rock", 40), ("Jazz", 18))
FIRST = ("Paper", "Harbour", "Slow", "Glass", "Northern", "Quiet", "Copper", "Winter", "Hollow", "Silver", "Salt", "Velvet")
SECOND = ("Lanterns", "Ferry", "Orchard", "Signal", "Mile", "Choir", "Harvest", "Tram", "Comets", "Garden", "Machine", "Tide")

dice = random.Random(29)
names = [f"{a} {b}" for a in FIRST for b in SECOND]
dice.shuffle(names)
# Years of plays: a few artists have most of them.
names.extend(f"The {n}" for n in names[: sum(n for _, n in AREAS)])
places, areas = [], []
for area, (genre, many) in enumerate(AREAS):
    turn = 2 * math.pi * area / len(AREAS)
    here = [names.pop(0) for _ in range(many)]
    for i, name in enumerate(here):
        # A sunflower's seeds: the most played in the middle, nobody over another.
        far, angle = 1.15 * math.sqrt(i * 1.6), i * 2.39996
        places.append(
            {
                "mbid": str(uuid.UUID(int=dice.getrandbits(128), version=4)),
                "name": name,
                "x": 13 * math.cos(turn) + far * math.cos(angle),
                "y": 13 * math.sin(turn) + far * math.sin(angle),
                "radius": max(0.37, 1.35 / (1 + i * 0.35)),
                "area": area,
            }
        )
    areas.append({"genre": genre, "artists": here[:2]})

db = sqlite3.connect(sys.argv[1], timeout=20, isolation_level=None)
db.execute("PRAGMA foreign_keys = ON")
db.execute(
    "INSERT OR REPLACE INTO taste_map (user_id, made_at, map) SELECT id, ?, ? FROM user WHERE name = 'owner'",
    (int(time.time() * 1000), json.dumps({"plays": 0, "places": places, "areas": areas})),
)
