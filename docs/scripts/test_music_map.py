"""The map's update: `python3 -m unittest docs/scripts/test_music_map.py`. No network and no packages."""

import contextlib
import importlib.util
import io
import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest import mock

spec = importlib.util.spec_from_file_location("music_map", Path(__file__).with_name("music-map.py"))
music_map = importlib.util.module_from_spec(spec)
spec.loader.exec_module(music_map)


def write(path: Path, dump: str, artists: int) -> None:
    db = sqlite3.connect(path)
    db.execute("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT)")
    db.executemany("INSERT INTO meta VALUES (?, ?)", [("dump", dump), ("artists", artists), ("listeners", 100)])
    db.commit()
    db.close()


class Update(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.work, self.out = Path(folder.name, "work"), Path(folder.name, "map.db")
        write(self.out, "listenbrainz-dump-1-full", 100)
        write(self.out.with_name(music_map.SONGS), "listenbrainz-dump-1-full", 100)
        (self.work / "listenbrainz-dump-1-full").mkdir(parents=True)

    def update(self, dump: str, artists: int) -> mock.Mock:
        steps = mock.Mock()
        steps.build.side_effect = lambda work, out, most, least: write(out, dump, artists)
        steps.song_file.side_effect = lambda work, out: write(out, dump, artists)
        with (
            mock.patch.multiple(music_map, song_file=steps.song_file, listens=steps.listens, artists=steps.artists, styles=steps.styles, build=steps.build),
            mock.patch.object(music_map, "dump_url", lambda: f"https://x/{dump}/a.tar"),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            music_map.update(self.work, self.out, 256, 10, 2, 8)
        return steps

    def test_a_newer_dump_makes_a_new_map_and_leaves_nothing_behind(self) -> None:
        self.update("listenbrainz-dump-2-full", 90)
        self.assertEqual(music_map.told(self.out)["dump"], "listenbrainz-dump-2-full")
        self.assertEqual((list(self.work.iterdir()), list(self.out.parent.glob("*.new"))), ([], []))

    def test_a_missing_song_file_is_made_and_the_map_stays(self) -> None:
        self.out.with_name(music_map.SONGS).unlink()
        steps = self.update("listenbrainz-dump-1-full", 70)
        self.assertEqual([c[0] for c in steps.mock_calls], ["listens", "song_file"])
        self.assertEqual(steps.listens.call_args.args[1], music_map.SONG_FILES, "no more than it needs")
        self.assertEqual(music_map.told(self.out.with_name(music_map.SONGS))["artists"], "70")
        self.assertEqual((music_map.told(self.out)["artists"], list(self.work.iterdir())), ("100", []))

    def test_nothing_is_fetched_when_the_map_is_from_the_newest(self) -> None:
        self.assertEqual(self.update("listenbrainz-dump-1-full", 90).mock_calls, [])

    def test_a_much_smaller_map_does_not_replace_the_old_one(self) -> None:
        with self.assertRaises(SystemExit):
            self.update("listenbrainz-dump-2-full", 20)
        self.assertEqual(music_map.told(self.out)["artists"], "100")


class Styles(unittest.TestCase):
    def test_an_artist_has_the_styles_many_of_their_albums_have(self) -> None:
        album = "<master id=\"1\"><artists><artist><id>{}</id><name>X</name></artist></artists><styles>{}</styles>\n"
        said = lambda *names: "".join(f"<style>{n}</style>" for n in names)
        lines = [album.format(7, said("Prog Rock", "Folk &amp; Country"))] * 5 + [album.format(7, said("Prog Rock", "Polka"))]
        lines += ["<style>a video's text</style>\n", album.format(8, said("Techno"))]
        of = music_map.albums_of(lines, {"7"})
        self.assertEqual(list(of), ["7"])
        self.assertEqual(music_map.own_styles(*of["7"]), ["progressive rock", "folk & country"])

    def test_the_styles_come_behind_the_genres_of_musicbrainz(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            work = Path(folder)
            (work / "artists.tsv").write_text("a\tska\ten\t7\nb\t\t\t8\nold\trock\tes\n")
            (work / "styles.tsv").write_text("7\tpunk|ska\n8\ttechno\n")
            known = music_map.known_artists(work, {"a": 0, "b": 1, "old": 2})
        self.assertEqual(known, {0: (["ska", "punk"], ["en"]), 1: (["techno"], []), 2: (["rock"], ["es"])})

    def test_another_name_means_one_artist_or_nobody(self) -> None:
        alias = lambda name, kind: {"name": name, "type": kind}
        said = {"name": "宇多田ヒカル", "aliases": [alias("Hikaru Utada", "Artist name"), alias("Utada Hikari", "Search hint")]}
        self.assertEqual(music_map.names_of(said), [("main", "宇多田ヒカル"), ("other", "Hikaru Utada")])
        rows = [("u", "main", "宇多田ヒカル"), ("u", "other", "Hikaru Utada"), ("u", "other", "Cubic U"), ("u", "other", "Kato"),
                ("k", "other", "Kato"), ("u", "other", "Ayaka"), ("outside", "main", "Ayaka"), ("outside", "other", "Nobody")]  # fmt: skip
        key = (lambda name: name.lower(), None)
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(music_map, "name_keys", lambda: key):
            Path(folder, "names.tsv").write_text("".join("\t".join(r) + "\n" for r in rows))
            found = music_map.other_names(Path(folder), {"u": 1, "k": 2}, {"宇多田ヒカル", "cubic u"})
        self.assertEqual(found, {"hikaru utada": 1}, "not one two have, nor one that is another's own name")

    def test_a_joint_credit_gives_way_to_the_artists_own_name(self) -> None:
        rows = [("o", "main", "The Orchestra"), ("u", "main", "宇多田ヒカル"), ("u", "other", "Hikaru Utada"), ("x", "main", "X")]
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(music_map, "name_keys", lambda: (str.lower, None)):
            Path(folder, "names.tsv").write_text("".join("\t".join(r) + "\n" for r in rows))
            has = {"o": (1, "the orchestra, a conductor"), "u": (2, "hikaru utada")}
            self.assertEqual(music_map.right_names(Path(folder), has), [("The Orchestra", "the orchestra", 1)])

    def test_the_joint_credit_still_finds_the_artist(self) -> None:
        db = sqlite3.connect(":memory:")
        db.execute("CREATE TABLE artist (id INTEGER PRIMARY KEY, mbid TEXT, key TEXT, name TEXT)")
        db.executemany("INSERT INTO artist VALUES (?, ?, ?, ?)", [(1, "l", "lyn", "Lyn"), (2, "d", "a & b", "A & B"), (3, "b", "b", "B")])
        rows = [("l", "main", "稲泉りん"), ("d", "main", "A"), ("d", "other", "Aa"), ("b", "main", "B")]
        with (
            tempfile.TemporaryDirectory() as folder,
            mock.patch.object(music_map, "name_keys", lambda: (str.lower, None)),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            Path(folder, "names.tsv").write_text("".join("\t".join(r) + "\n" for r in rows))
            for _again in range(2):
                music_map.put_other_names(db, Path(folder))
        self.assertEqual(db.execute("SELECT name FROM artist ORDER BY id").fetchall(), [("稲泉りん",), ("A",), ("B",)])
        self.assertEqual(db.execute("SELECT * FROM other_name ORDER BY key").fetchall(), [("a & b", 2, 1), ("aa", 2, 0), ("lyn", 1, 1)])

    def test_two_pages_at_discogs_are_none(self) -> None:
        page = lambda *ids: {"relations": [{"type": "discogs", "url": {"resource": f"https://www.discogs.com/artist/{i}"}} for i in ids]}
        self.assertEqual([music_map.discogs_page(a) for a in (page(3), page(3, 4), {})], ["3", "", ""])


if __name__ == "__main__":
    unittest.main()
