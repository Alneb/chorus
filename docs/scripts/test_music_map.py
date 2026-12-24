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
        (self.work / "listenbrainz-dump-1-full").mkdir(parents=True)

    def update(self, dump: str, artists: int) -> mock.Mock:
        steps = mock.Mock()
        steps.build.side_effect = lambda work, out, most, least: write(out, dump, artists)
        with (
            mock.patch.multiple(music_map, listens=steps.listens, artists=steps.artists, styles=steps.styles, build=steps.build),
            mock.patch.object(music_map, "dump_url", lambda: f"https://x/{dump}/a.tar"),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            music_map.update(self.work, self.out, 256, 10, 2, 8)
        return steps

    def test_a_newer_dump_makes_a_new_map_and_leaves_nothing_behind(self) -> None:
        self.update("listenbrainz-dump-2-full", 90)
        self.assertEqual(music_map.told(self.out)["dump"], "listenbrainz-dump-2-full")
        self.assertEqual((list(self.work.iterdir()), list(self.out.parent.glob("*.new"))), ([], []))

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

    def test_two_pages_at_discogs_are_none(self) -> None:
        page = lambda *ids: {"relations": [{"type": "discogs", "url": {"resource": f"https://www.discogs.com/artist/{i}"}} for i in ids]}
        self.assertEqual([music_map.discogs_page(a) for a in (page(3), page(3, 4), {})], ["3", "", ""])


if __name__ == "__main__":
    unittest.main()
