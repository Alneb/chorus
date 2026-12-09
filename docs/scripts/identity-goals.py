"""Measure research/08's identity goals on chorusd scan DBs (read-only), side by side.

Usage: identity-goals.py BEFORE.db AFTER.db [more.db ...]
Works on the A2 schema and later (file/copy/artist_credit tables). Each goal prints one row,
one column per DB; a goal whose number did not move the right way is marked with "!".
"""
import sqlite3, sys

dbs = [(p, sqlite3.connect(f"file:{p}?mode=ro", uri=True)) for p in sys.argv[1:]]


def one(db, sql):
    try:
        return db.execute(sql).fetchone()[0]
    except sqlite3.OperationalError as e:
        return f"n/a ({e})"


# (label, sql, better: "lower" | "higher" | None)
GOALS = [
    ("files", "select count(*) from file where missing_since is null", None),
    ("visible artists", "select count(*) from artist where hidden = 0", None),
    ("visible releases", "select count(*) from release where hidden = 0", None),
    ("visible recordings", "select count(*) from recording where hidden = 0", "lower"),
    ("release groups", "select count(*) from release_group", "lower"),
    ("groups with >1 edition",
     "select count(*) from (select release_group_id from release group by 1 having count(*) > 1)", "higher"),
    # An ISRC on two recordings is a missed merge (research/09: 12 such pairs).
    ("ISRCs split over >1 recording",
     """select count(*) from (select v from (
            select isrc v, id r from recording where isrc is not null
            union select value, recording_id from external_id where namespace = 'isrc' and recording_id is not null)
          group by v having count(distinct r) > 1)""", "lower"),
    ("King Gizzard artist rows",
     "select count(distinct artist_id) from artist_alias where lower(text) like '%gizzard%'", "lower"),
    ("artist names holding ';'", "select count(*) from artist_alias where text like '%;%'", "lower"),
    ("'Black Country, New Road' rows",
     "select count(distinct artist_id) from artist_alias where text = 'Black Country, New Road'", None),
    ("Originals files", "select count(*) from file where path like 'Originals/%'", None),
    ("Originals copies with a known provenance",
     """select count(*) from copy c join file f on f.id = c.file_id
        where f.path like 'Originals/%' and c.provenance <> 'unknown'""", "higher"),
    ("copies by provenance",
     "select group_concat(p || ' ' || n, ', ') from (select provenance p, count(*) n from copy group by 1 order by 2 desc)",
     None),
    # One folder, several releases: usually one album whose files disagree on a tag.
    ("folders split over >1 release",
     """select count(*) from (select rtrim(f.path, replace(f.path, '/', '')) dir from file f
        join copy c on c.file_id = f.id join track t on t.id = c.track_id
        group by dir having count(distinct t.release_id) > 1)""", "lower"),
    ("merge events", "select count(*) from event where kind = 'merge'", None),
    ("open review items", "select count(*) from review_item where state = 'open'", None),
]

width = max(len(g[0]) for g in GOALS)
print(f"{'goal':{width}}  " + "  ".join(p.rsplit('/', 1)[-1] for p, _ in dbs))
for label, sql, better in GOALS:
    vals = [one(db, sql) for _, db in dbs]
    flag = ""
    if better and all(isinstance(v, int) for v in vals) and len(vals) >= 2:
        a, b = vals[0], vals[-1]
        if (better == "lower" and b > a) or (better == "higher" and b < a):
            flag = "  !"
    print(f"{label:{width}}  " + "  ".join(str(v) for v in vals) + flag)
