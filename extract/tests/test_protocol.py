"""Offline tests of the sidecar: request validation, row normalisation and the answer loop.

Run: ``uv run --project extract python -m unittest discover -s extract/tests``. No network: the
handlers that talk to providers are replaced by fakes.
"""

import io
import json
import unittest
from unittest import mock

from chorus_extract import __main__ as loop
from chorus_extract import handlers, items
from chorus_extract.protocol import ProtocolError, Resolve, Search, parse


class Parse(unittest.TestCase):
    def test_typed_requests(self):
        self.assertEqual(
            parse({"id": 1, "kind": "search", "provider": "ytmusic", "query": " a b ", "scope": "songs"}),
            (1, Search("ytmusic", "a b", "songs", 20)),
        )
        self.assertEqual(
            parse({"id": 2, "kind": "resolve", "provider": "youtube", "video_id": "4IJI6soiQhI"}),
            (2, Resolve("youtube", "4IJI6soiQhI")),
        )

    def test_rejects_urls_and_unknowns(self):
        bad = [
            {"id": 1, "kind": "resolve", "provider": "ytmusic", "video_id": "https://evil/x"},
            {"id": 1, "kind": "resolve", "provider": "spotify", "video_id": "4IJI6soiQhI"},
            {"id": 1, "kind": "search", "provider": "youtube", "query": "q", "scope": "songs"},
            {"id": 1, "kind": "search", "provider": "ytmusic", "query": "q", "scope": "songs", "limit": 999},
            {"id": 1, "kind": "album", "browse_id": "../../etc"},
            {"id": 1, "kind": "explode"},
            {"id": -1, "kind": "version"},
        ]
        for b in bad:
            with self.assertRaises(ProtocolError, msg=b) as e:
                parse(b)
            self.assertEqual(e.exception.cls, "bad_request")


class Items(unittest.TestCase):
    def test_song_row_keeps_every_artist_album_and_duration(self):
        row = {
            "resultType": "song", "videoId": "4IJI6soiQhI", "title": "Karma Police",
            "artists": [{"name": "Radiohead", "id": "UC1"}, {"name": "Nigel", "id": None}],
            "album": {"name": "OK Computer", "id": "MPREb_1"}, "duration": "4:24",
            "duration_seconds": 264, "thumbnails": [{"url": "s"}, {"url": "big"}],
        }
        it = items.ytmusic_search_row(row)
        self.assertEqual(it["kind"], "song")
        self.assertEqual([a["name"] for a in it["artists"]], ["Radiohead", "Nigel"])
        self.assertEqual(it["album"], {"name": "OK Computer", "id": "MPREb_1"})
        self.assertEqual(it["duration_s"], 264)
        self.assertEqual(it["thumbnail"], "big")

    def test_rows_without_ids_are_dropped(self):
        self.assertIsNone(items.ytmusic_search_row({"resultType": "song", "title": "x"}))
        self.assertIsNone(items.ytmusic_search_row({"resultType": "podcast", "browseId": "x"}))
        self.assertEqual(items.seconds({"length": "1:02:03"}), 3723)


class Classify(unittest.TestCase):
    def test_classes(self):
        self.assertEqual(handlers.classify(Exception("ERROR: [youtube] x: Video unavailable")).cls, "not_found")
        self.assertEqual(handlers.classify(Exception("HTTP Error 429: Too Many Requests")).cls, "unavailable")
        self.assertEqual(handlers.classify(KeyError("musicShelfRenderer")).cls, "extractor")


class Loop(unittest.TestCase):
    def run_lines(self, *lines):
        buf = io.StringIO()
        loop.serve(io.StringIO("\n".join(lines) + "\n"), loop.Out(buf))
        return [json.loads(l) for l in buf.getvalue().splitlines()]

    def test_answers_carry_ids_warnings_and_errors(self):
        def fake(req):
            handlers.LOG.warning("[youtube] x: n challenge solving failed")
            if isinstance(req, Resolve):
                raise ProtocolError("not_found", "gone")
            return {"items": []}

        with mock.patch.object(handlers, "handle", fake):
            out = self.run_lines(
                '{"id":7,"kind":"search","provider":"ytmusic","query":"q","scope":"songs"}',
                '{"id":8,"kind":"resolve","provider":"ytmusic","video_id":"4IJI6soiQhI"}',
                "garbage",
            )
        by_id = {o["id"]: o for o in out}
        self.assertEqual(by_id[7]["ok"], {"items": []})
        self.assertEqual(by_id[7]["warnings"], ["WARNING: [youtube] x: n challenge solving failed"])
        self.assertEqual(by_id[8]["err"]["class"], "not_found")
        self.assertEqual(by_id[None]["err"]["class"], "bad_request")


if __name__ == "__main__":
    unittest.main()
