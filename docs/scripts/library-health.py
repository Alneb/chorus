"""What may be wrong in a chorusd library, to run again after every change of the rules (read-only).
Usage: library-health.py DB [--list N]

Counts, each with its first N rows (default 10): albums whose owned songs stand on several editions, and whether one
is only a piece of another; albums of one artist and name that stand twice; owned songs MusicBrainz doesn't know;
owned editions without a year; songs whose title or album says another version than their row; live songs that point at no song; uploads with words of the uploader in
their title; and, of the visible albums of the library, the songs without a number, the albums that mix
numbered and unnumbered songs, a number given twice on one disc, holes in the numbers, and streams that stand
beside a numbered song of their own name. Open the database read-only: a copy, or the live file of a server that runs.
"""
import argparse
import re
import sqlite3

# The commonest words only: what the server's own table (chorus-domain/src/words.rs) reads is far wider.
LIVE = re.compile(r"[(\[\-–] *(live|en directo|directo|en vivo|ao vivo|dal vivo|en directe|en concert)\b", re.I)
NOISE = re.compile(r"\b(official|oficial|officiel|ufficiale|offiziell\w*) (music |lyric |m)?(video|audio|clip|visuali[sz]er)"
                   r"|\b(video|vídeo|videoclip|audio|clip) (oficial|officiel|ufficiale)|\b4K\b|\[HD\]", re.I)
OWNED = """select r.release_group_id as g, r.id, a.text, r.mbid is not null, r.date_year, r.barcode
           from release r join release_alias a on a.release_id = r.id and a.is_primary = 1
           where r.owned = 1 and r.hidden = 0 order by r.release_group_id, r.id"""


def split_editions(q):
    """(line, whether one edition's songs are all on another one)"""
    songs = {}
    for release, recording in q("""select distinct t.release_id, t.recording_id from track t join copy c on c.track_id = t.id
                                   where c.kind = 'local' and c.status = 'present'"""):
        songs.setdefault(release, set()).add(recording)
    albums = {}
    for group, release, title, *_ in q(OWNED):
        albums.setdefault(group, []).append((release, title, songs.get(release, set())))
    for editions in albums.values():
        if len(editions) < 2:
            continue
        editions.sort(key=lambda e: -len(e[2]))
        whole = editions[0][2]
        piece = any(e[2] <= whole for e in editions[1:])
        said = " | ".join(f"{t} [{r}]: {len(s)}, {len(s & whole)} shared" for r, t, s in editions)
        yield ("PIECE  " if piece else "       ") + said


def songs(q, where):
    return q(f"""select r.id, a.text, p.credited_as, r.version from recording r
                 join recording_alias a on a.recording_id = r.id and a.is_primary = 1
                 left join artist_credit_part p on p.credit_id = r.credit_id and p.position = 0
                 where r.hidden = 0 and {where} order by r.id""")


# What an edition adds to an album's name.
EDITION = re.compile(r"\s*[(\[][^)\]]*\b(remaster(ed)?|deluxe|expanded|edition|edición|edicion|reissue|live|version)\b[^)\]]*[)\]]"
                     r"|\s+-\s+(remaster(ed)?|deluxe|expanded|live)\b.*$", re.I)


def twice(q):
    """Albums of one artist and one name, or of one name but for its edition, that stand as two albums"""
    albums = {}
    for group, title, artist in q("""select g.id, a.text, group_concat(p.credited_as, ', ') from release_group g
                                     join release r on r.id = g.default_release_id
                                     join release_alias a on a.release_id = r.id and a.is_primary = 1
                                     join artist_credit_part p on p.credit_id = g.credit_id
                                     where exists (select 1 from release o where o.release_group_id = g.id and o.owned = 1 and o.hidden = 0)
                                     group by g.id order by g.id"""):
        key = re.sub(r"\W+", " ", EDITION.sub("", title).casefold()).strip()
        albums.setdefault((artist.casefold(), key or title), []).append(f"{artist} - {title} [{group}]")
    return [" | ".join(names) for names in albums.values() if len(names) > 1]


def named(rows):
    return [f"{r[2]} - {r[1]} [{r[0]}, {r[3]}]" for r in rows]


def numbers(q):
    """The classes of missing and doubtful track numbers: (what, rows)"""
    albums, names = {}, {}
    for release, title, disc, position, number, song, artist, ours in q("""
            select r.id, a.text, m.position, t.position, t.number, t.title, p.artist_id,
                   exists (select 1 from copy c where c.track_id = t.id and c.kind = 'local')
            from release r join release_alias a on a.release_id = r.id and a.is_primary = 1
            join track t on t.release_id = r.id join medium m on m.id = t.medium_id
            join recording s on s.id = t.recording_id and s.hidden = 0
            left join artist_credit_part p on p.credit_id = t.credit_id and p.position = 0
            where r.owned = 1 and r.hidden = 0
              and not exists (select 1 from recording_relation x where x.from_recording = t.recording_id and x.kind = 'medley_of')
            order by r.id, m.position, t.position is null, t.position, t.id"""):
        albums.setdefault(release, []).append((disc, position, number, song, artist, ours))
        names[release] = f"{title} [{release}]"
    bare, mixed, none, again, holes, doubles = [], [], [], [], [], []
    for release, songs in albums.items():
        name = names[release]
        numbered = [s for s in songs if s[1] is not None or s[2] is not None]
        loose = [s for s in songs if s[1] is None and s[2] is None]
        bare += [f"{name}: {s[3]} ({'file' if s[5] else 'stream'})" for s in loose]
        if loose:
            (mixed if numbered else none).append(f"{name}: {len(loose)} of {len(songs)}")
        places = [(s[0], s[1]) for s in numbered if s[1] is not None]
        again += [f"{name}: disc {d}, {n}" for d, n in sorted(set(p for p in places if places.count(p) > 1))]
        for disc in sorted({d for d, _ in places}):
            has = {n for d, n in places if d == disc}
            gone = [n for n in range(1, max(has)) if n not in has]
            if gone:
                holes.append(f"{name}: disc {disc} lacks {', '.join(map(str, gone[:12]))}{'…' if len(gone) > 12 else ''}")
        plain = lambda s: re.sub(r"\W+", " ", s.casefold()).strip()
        there = {(plain(s[3]), s[4]) for s in numbered}
        doubles += [f"{name}: {s[3]}" for s in loose if not s[5] and (plain(s[3]), s[4]) in there]
    yield "songs of ours, or streams beside them, without a number", bare
    yield "albums that mix numbered and unnumbered songs", mixed
    yield "albums without any number", none
    yield "numbers given twice on one disc", again
    yield "discs with holes in their numbers (often songs that aren't here)", holes
    yield "streams beside a numbered song of the same name", doubles


def checks(q):
    yield from numbers(q)
    yield "albums of ours with several editions", list(split_editions(q))
    yield "albums of ours that stand twice", twice(q)
    yield "songs of ours without a MusicBrainz id", named(songs(q, "r.owned = 1 and r.mbid is null"))
    yield "editions of ours without a year", [f"{r[2]} [{r[1]}]" for r in q(OWNED) if r[4] is None]
    plain = songs(q, "coalesce(r.version, 'original') in ('original', 'unknown')")
    yield "songs whose title says live and whose row doesn't", named(r for r in plain if LIVE.search(r[1]))
    on_live = {r[0] for r in q("""select t.recording_id from track t join release e on e.id = t.release_id
                                  join release_group g on g.id = e.release_group_id group by t.recording_id
                                  having min(g.secondary_types like '%"live"%') = 1""")}
    yield "songs on live albums only and not marked live", named(r for r in plain if r[0] in on_live)
    alone = "r.version = 'live' and not exists (select 1 from recording_relation x where x.from_recording = r.id and x.kind = 'version_of')"
    yield "live songs that point at no song (often there is none here)", named(songs(q, alone))
    yield "titles with the uploader's words", named(r for r in songs(q, "1") if NOISE.search(r[1]))


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("db")
    ap.add_argument("--list", type=int, default=10)
    args = ap.parse_args()
    db = sqlite3.connect(f"file:{args.db}?mode=ro", uri=True)
    for what, rows in checks(lambda sql: db.execute(sql).fetchall()):
        print(f"{len(rows):6} {what}")
        for row in rows[: args.list]:
            print("         ", row)


if __name__ == "__main__":
    main()
