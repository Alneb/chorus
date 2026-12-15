"""Offline tests of the sidecar: request validation, row normalisation and the answer loop.

Run: ``uv run --project extract python -m unittest discover -s extract/tests``. No network: the
handlers that talk to providers are replaced by fakes.
"""

import io
import json
import threading
import unittest
from unittest import mock

from chorus_extract import __main__ as loop
from chorus_extract import handlers, items
from chorus_extract.protocol import ProtocolError, Resolve, ResolveItem, Search, parse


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
        self.assertEqual(
            parse({"id": 3, "kind": "search", "provider": "soundcloud", "query": "q", "scope": "tracks", "limit": 5}),
            (3, Search("soundcloud", "q", "tracks", 5)),
        )
        self.assertEqual(
            parse({"id": 4, "kind": "resolve_item", "provider": "soundcloud", "item": "291313240"}),
            (4, ResolveItem("soundcloud", "291313240")),
        )
        self.assertEqual(
            parse({"id": 5, "kind": "resolve_item", "provider": "bandcamp", "item": "https://a.bandcamp.com/track/b-c"}),
            (5, ResolveItem("bandcamp", "https://a.bandcamp.com/track/b-c")),
        )

    def test_rejects_urls_and_unknowns(self):
        bad = [
            {"id": 1, "kind": "resolve", "provider": "ytmusic", "video_id": "https://evil/x"},
            {"id": 1, "kind": "resolve", "provider": "spotify", "video_id": "4IJI6soiQhI"},
            {"id": 1, "kind": "search", "provider": "youtube", "query": "q", "scope": "songs"},
            {"id": 1, "kind": "search", "provider": "ytmusic", "query": "q", "scope": "songs", "limit": 999},
            {"id": 1, "kind": "album", "browse_id": "../../etc"},
            {"id": 1, "kind": "explode"},
            {"id": 1, "kind": "search", "provider": "soundcloud", "query": "q", "scope": "songs"},
            {"id": 1, "kind": "search", "provider": "ytmusic", "query": "q", "scope": "tracks"},
            {"id": 1, "kind": "search", "provider": "bandcamp", "query": "q", "scope": "tracks"},
            {"id": 1, "kind": "resolve", "provider": "soundcloud", "video_id": "4IJI6soiQhI"},
            {"id": 1, "kind": "resolve_item", "provider": "youtube", "item": "4IJI6soiQhI"},
            {"id": 1, "kind": "resolve_item", "provider": "soundcloud", "item": "0"},
            {"id": 1, "kind": "resolve_item", "provider": "soundcloud", "item": "https://evil/1"},
            {"id": 1, "kind": "resolve_item", "provider": "bandcamp", "item": "https://a.bandcamp.com/album/b"},
            {"id": 1, "kind": "resolve_item", "provider": "bandcamp", "item": "file:///etc/passwd"},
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

    def test_soundcloud_rows_keep_label_credits_and_drop_unplayable(self):
        hls = {"format": {"protocol": "hls"}, "snipped": False}
        row = {
            "id": 42, "title": "Night Forest", "duration": 30000, "full_duration": 102400,
            "policy": "ALLOW", "user": {"username": "uploader"},
            "publisher_metadata": {"artist": "Kai Moreno", "album_title": "Star Quest", "explicit": False},
            "media": {"transcodings": [hls]}, "release_date": "2019-03-08T00:00:00Z",
            "artwork_url": "https://i1.sndcdn.com/artworks-x-large.jpg", "playback_count": 1200,
        }
        it = items.soundcloud_track(row)
        self.assertEqual((it["kind"], it["id"], it["duration_s"], it["year"]), ("upload", "42", 102, 2019))
        self.assertEqual([a["name"] for a in it["artists"]], ["Kai Moreno"])
        self.assertEqual(it["album"], {"name": "Star Quest", "id": None})
        self.assertTrue(it["thumbnail"].endswith("-t500x500.jpg"))
        # The uploader stands in when the label says nothing.
        self.assertEqual(items.soundcloud_track({**row, "publisher_metadata": None})["artists"][0]["name"], "uploader")
        drm = {"format": {"protocol": "ctr-encrypted-hls"}}
        for unplayable in (
            {**row, "policy": "SNIP"},
            {**row, "policy": "BLOCK"},
            {**row, "media": {"transcodings": [drm]}},
            {**row, "media": {"transcodings": [{**hls, "snipped": True}]}},
            {**row, "streamable": False},
        ):
            self.assertIsNone(items.soundcloud_track(unplayable), unplayable)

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
        loop.serve(io.StringIO("\n".join(lines) + "\n"), loop.Out(buf), warm_up=False)
        return [json.loads(l) for l in buf.getvalue().splitlines()]

    def test_a_version_is_answered_while_the_workers_are_busy(self):
        # The liveness lane: chorusd's ping must not wait behind a slow search.
        released = threading.Event()

        def fake(req):
            if isinstance(req, Search):
                released.wait(0.5)
            return {"ok": True}

        with mock.patch.object(handlers, "handle", fake):
            out = self.run_lines(
                '{"id":1,"kind":"search","provider":"ytmusic","query":"q","scope":"songs"}',
                '{"id":2,"kind":"version"}',
            )
        self.assertEqual([o["id"] for o in out], [2, 1])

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
