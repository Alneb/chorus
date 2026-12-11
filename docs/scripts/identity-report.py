"""Measure the identity problem in a chorusd database (read-only). Usage: identity-report.py DB

What the rules left unmerged: songs and albums of one name, artists of one name, credits that look like several
artists. Names are compared with chorus's own forms (normal.py), accents dropped. Run it before and after a change
to the rules: an unchanged report means unchanged decisions (METADATA.md §12, C-day).
"""
import re
import sqlite3
import sys
from collections import Counter, defaultdict

import normal

EDITION = re.compile(r"[\(\[][^)\]]*(deluxe|remaster|edition|expanded|anniversary|bonus|version|reissue|live|mono|stereo)[^)\]]*[\)\]]", re.I)

norm = normal.compact
norm_artist = normal.artist_fold


def norm_title(s):
    """An album or song title with its edition decorations removed."""
    return norm(EDITION.sub("", s or ""))


FIRST_CREDIT = "(select credited_as from artist_credit_part p where p.credit_id = {}.credit_id and p.position = 0)"


def totals(q):
    print("== totals")
    for t in ["artist", "release_group", "release", "recording", "track", "copy"]:
        print(f"{t:14} {q(f'select count(*) from {t}')[0][0]:6}")
    for t in ["artist", "release", "recording"]:
        n, m = q(f"select count(*), count(mbid) from {t}")[0]
        print(f"{t:10} with MBID: {m}/{n} ({100 * m / max(n, 1):.0f}%)")
    print("recordings with ISRC:", q("select count(isrc) from recording")[0][0])
    print("\n== one track, several files (already merged by the scanner)")
    rows = q("select group_concat(codec) from copy where track_id is not null group by track_id having count(*) > 1")
    print("tracks with >1 file:", len(rows))
    combos = Counter(",".join(sorted(c.split(","))) for (c,) in rows)
    for k, v in sorted(combos.items(), key=lambda x: (-x[1], x[0]))[:8]:
        print("  ", v, k)


def same_name(q, what, table, extra):
    """Rows of `table` sharing an artist and a title: {key: [(id, mbid, extra, title, artist)]}."""
    rows = q(f"""select x.id, x.mbid, x.{extra}, a.text, {FIRST_CREDIT.format('x')}
                 from {table} x join {table}_alias a on a.{table}_id = x.id and a.is_primary = 1 order by x.id""")
    by = defaultdict(list)
    for row in rows:
        by[(norm_artist(row[4]), norm_title(row[3]))].append(row)
    several = {k: v for k, v in by.items() if len(v) > 1}
    print(f"\n== same artist+title, several {what}")
    print("groups:", len(several), f" {what} involved:", sum(len(v) for v in several.values()))
    return several


def report(q):
    totals(q)
    songs = same_name(q, "recordings", "recording", "duration_ms")
    close = sum(1 for v in songs.values() if all(a[2] and v[0][2] and abs(a[2] - v[0][2]) < 3000 for a in v))
    print("  of which all durations within 3 s (likely the same recording):", close)
    for v in list(songs.values())[:12]:
        print("   ", " | ".join(f"{a[4]} – {a[3]} [{(a[2] or 0) // 1000}s{' mbid' if a[1] else ''}]" for a in v))
    for v in list(same_name(q, "releases", "release", "release_group_id").values())[:12]:
        print("   ", " | ".join(f"{a[4]} – {a[3]}{' mbid' if a[1] else ''}" for a in v))

    names = defaultdict(list)
    for aid, text in q("select artist_id, text from artist_alias order by artist_id, text"):
        names[norm_artist(text)].append((aid, text))
    split = [v for v in names.values() if len({aid for aid, _ in v}) > 1]
    print("\n== artists: one normalised name, several artist rows")
    print("groups:", len(split))
    for v in split[:15]:
        print("   ", " / ".join(text for _, text in v))
    multi = q("select group_concat(text, ' / '), count(*) from artist_alias group by artist_id having count(*) > 1 order by 2 desc, 1")
    print("artists already holding several names:", len(multi))
    for (texts, _) in multi[:10]:
        print("   ", texts[:160])

    collab = q("select text from artist_alias where " + " or ".join(f"text like '%{s}%'" for s in ("feat", " & ", ";", ", ", " x ", "•")) + " order by text")
    print("\n== artist names that look like several artists in one string:", len(collab))
    for (t,) in collab[:12]:
        print("   ", t)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    db = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
    report(lambda sql, *a: db.execute(sql, a).fetchall())
