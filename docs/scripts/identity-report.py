"""Measure the identity problem in a chorusd scan DB (read-only). Usage: identity_report.py DB"""
import re, sqlite3, sys, unicodedata
from collections import defaultdict

db = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
q = lambda sql, *a: db.execute(sql, a).fetchall()

def norm(s):
    s = unicodedata.normalize("NFKD", s or "").encode("ascii", "ignore").decode().lower()
    s = re.sub(r"\b(the|thee|a)\b", " ", s)
    s = s.replace("&", " and ")
    return re.sub(r"[^a-z0-9]+", "", s)

EDITION = re.compile(r"[\(\[][^)\]]*(deluxe|remaster|edition|expanded|anniversary|bonus|version|reissue|live|mono|stereo)[^)\]]*[\)\]]", re.I)
def norm_title(s):  # album/song title with edition decorations removed
    return norm(EDITION.sub("", s or ""))

print("== totals")
for t in ["artist", "release_group", "release", "recording", "track", "local_file"]:
    print(f"{t:14} {q(f'select count(*) from {t}')[0][0]:6}")
for t in ["artist", "release", "recording"]:
    n, m = q(f"select count(*), count(mbid) from {t}")[0]
    print(f"{t:10} with MBID: {m}/{n} ({100*m/max(n,1):.0f}%)")
print("recordings with ISRC:", q("select count(isrc) from recording")[0][0])

print("\n== files per tree / codec")
for r in q("select coalesce(tree,'(none)'), codec, count(*) from local_file group by 1,2 order by 1,3 desc"):
    print("  ", *r)
print("top-level folder per codec:")
for r in q("select substr(path,1,instr(path,'/')-1) d, codec, count(*) from local_file group by 1,2 order by 1,3 desc"):
    print("  ", *r)

print("\n== one track, several files (already merged by the scanner)")
rows = q("select track_id, group_concat(codec), count(*) from local_file group by track_id having count(*)>1")
print("tracks with >1 file:", len(rows))
combos = defaultdict(int)
for _, c, _ in rows: combos[",".join(sorted(c.split(",")))] += 1
for k, v in sorted(combos.items(), key=lambda x: -x[1])[:8]: print("  ", v, k)

# Song identity: primary artist credit + recording title
rec = q("""select r.id, r.mbid, r.duration_ms, ra.text,
             (select credited_as from recording_credit c where c.recording_id=r.id and position=0)
           from recording r join recording_alias ra on ra.recording_id=r.id and ra.is_primary=1""")
by = defaultdict(list)
for rid, mbid, dur, title, artist in rec:
    by[(norm(artist), norm_title(title))].append((rid, mbid, dur, title, artist))
dups = {k: v for k, v in by.items() if len(v) > 1}
print("\n== same artist+title, several recordings (missed merges or real versions)")
print("groups:", len(dups), " recordings involved:", sum(len(v) for v in dups.values()))
close = sum(1 for v in dups.values() if all(a[2] and v[0][2] and abs(a[2]-v[0][2]) < 3000 for a in v))
print("  of which all durations within 3 s (likely the same recording):", close)
for v in list(dups.values())[:12]:
    print("   ", " | ".join(f"{a[4]} – {a[3]} [{(a[2] or 0)//1000}s{' mbid' if a[1] else ''}]" for a in v))

rel = q("""select l.id, l.mbid, l.release_group_id, a.text,
             (select credited_as from release_credit c where c.release_id=l.id and position=0)
           from release l join release_alias a on a.release_id=l.id and a.is_primary=1""")
byr = defaultdict(list)
for rid, mbid, rg, title, artist in rel:
    byr[(norm(artist), norm_title(title))].append((rid, mbid, rg, title, artist))
d2 = {k: v for k, v in byr.items() if len(v) > 1}
print("\n== same album artist+title, several releases (editions, or one album split by format/tree)")
print("groups:", len(d2), " releases involved:", sum(len(v) for v in d2.values()))
for v in list(d2.values())[:12]:
    print("   ", " | ".join(f"{a[4]} – {a[3]}{' mbid' if a[1] else ''}" for a in v))

names = q("select artist_id, text from artist_alias")
bya = defaultdict(set)
for aid, text in names: bya[norm(text)].add(aid)
split = {k: v for k, v in bya.items() if len(v) > 1}
print("\n== artists: one normalised name, several artist rows")
print("groups:", len(split))
for k, ids in list(split.items())[:15]:
    txt = q(f"select group_concat(text,' / ') from artist_alias where artist_id in ({','.join(map(str,ids))})")[0][0]
    print("   ", txt)
multi = q("select artist_id, group_concat(text,' / '), count(*) from artist_alias group by artist_id having count(*)>1 order by 3 desc limit 10")
print("artists already holding several names:", len(q("select artist_id from artist_alias group by artist_id having count(*)>1")))
for r in multi: print("   ", r[1][:160])

# Collaboration strings that likely hide several artists
collab = q("select text from artist_alias where text like '%feat%' or text like '% & %' or text like '%;%' or text like '%, %' or text like '% x %' or text like '%•%'")
print("\n== artist names that look like several artists in one string:", len(collab))
for (t,) in collab[:12]: print("   ", t)
