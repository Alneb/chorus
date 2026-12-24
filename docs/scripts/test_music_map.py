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
            mock.patch.multiple(music_map, listens=steps.listens, artists=steps.artists, build=steps.build),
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


if __name__ == "__main__":
    unittest.main()
