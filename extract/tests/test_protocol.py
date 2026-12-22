"""Offline tests of the sidecar: request validation, row normalisation and the answer loop.

Run: ``uv run --project extract python -m unittest discover -s extract/tests``. No network: the
handlers that talk to providers are replaced by fakes.
"""

import io
import json
import os
import threading
import time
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
        gone = handlers.classify(Exception("ERROR: [youtube] x: This video is unavailable"))
        self.assertEqual(gone.cls, "not_found", "a deleted video is no breakage")

    def test_what_youtube_says_is_told_apart(self):
        """yt-dlp 2026.12.6's own texts: each was, or could be, taken for another."""
        hint = "Use --cookies-from-browser or --cookies for the authentication"
        for text, cls in [
            (f"ERROR: [youtube] x: Sign in to confirm you\u2019re not a bot. {hint}", "unavailable"),
            (f"ERROR: [youtube] x: Sign in to confirm your age. {hint}", "not_found"),
            (
                "ERROR: [youtube] x: Video unavailable. This content isn't available, try again later. The current "
                "session has been rate-limited by YouTube for up to an hour.",
                "unavailable",
            ),
            ("ERROR: [youtube] x: The uploader has not made this video available in your country", "not_found"),
            ("Unable to download API page: HTTP Error 400: Bad Request (caused by <HTTPError 400>)", "extractor"),
            ("Unable to download API page: HTTP Error 503: Service Unavailable", "unavailable"),
            ("Server returned HTTP 502: Bad Gateway.\n", "unavailable"),
            ("Server returned HTTP 404: Not Found.\n", "not_found"),
        ]:
            self.assertEqual(handlers.classify(Exception(text)).cls, cls, text)

    def test_the_cause_is_looked_at(self):
        class Wrapped(Exception):
            cause = TimeoutError()

        outer = Exception("Unable to download webpage")
        outer.exc_info = (Wrapped, Wrapped("inner"), None)
        self.assertEqual(handlers.classify(outer).cls, "unavailable")
        with self.assertRaises(ValueError) as page:
            json.loads("<html>")
        self.assertEqual(handlers.classify(page.exception).cls, "unavailable", "a block page is no breakage")


class LightFirst(unittest.TestCase):
    """A video is asked the light way, then yt-dlp's own, unless YouTube turned us away."""

    def ask(self, *outcomes):
        asked = []

        class Ydl:
            def __init__(self):
                self.params = {}

            def extract_info(self, url, download):
                asked.append(dict(self.params.get("extractor_args") or {}))
                out = outcomes[len(asked) - 1]
                if isinstance(out, Exception):
                    raise out
                return out

        args = {"player_client": ["visionos"], "skip": ["hls"]}
        with (
            mock.patch.object(handlers, "_ydl", return_value=Ydl()) as made,
            mock.patch.object(handlers.options, "light_youtube_args", return_value=args),
        ):
            try:
                answer = handlers._video("https://www.youtube.com/watch?v=4IJI6soiQhI")
            except Exception as e:  # noqa: BLE001
                answer = e
            self.assertEqual(made.return_value.params["extractor_args"], {}, "the next search is not limited")
        return answer, asked, {"youtube": args}

    def test_a_played_song_is_asked_once(self):
        answer, asked, light = self.ask({"url": "u"})
        self.assertEqual((answer, asked), ({"url": "u"}, [light]))

    def test_what_the_light_clients_cannot_play_is_asked_yt_dlps_way(self):
        answer, asked, light = self.ask(Exception("This video is not available"), {"url": "u"})
        self.assertEqual((answer, asked), ({"url": "u"}, [light, {}]))

    def test_a_bot_check_is_not_asked_again(self):
        refused = Exception("Sign in to confirm you’re not a bot")
        answer, asked, light = self.ask(refused)
        self.assertEqual((answer, asked), (refused, [light]))

    def test_a_session_turned_away_is_not_used_again(self):
        handlers._local.ydl = "the visitor YouTube refuses"
        self.ask(Exception("Sign in to confirm you\u2019re not a bot"))
        self.assertIsNone(handlers._local.ydl)
        handlers._local.ydl = "kept"
        self.ask({"url": "u"})
        self.assertEqual(handlers._local.ydl, "kept")
        handlers._local.ydl = None

    def test_a_film_is_no_song(self):
        film = {"url": "v", "vcodec": "avc1"}
        answer, asked, light = self.ask(film, {"url": "u", "vcodec": "none"})
        self.assertEqual((answer["url"], asked), ("u", [light, {}]))


class LookUpClients(unittest.TestCase):
    """What the apps are told, with a stand-in for yt-dlp's tables."""

    def clients(self, **changed):
        https = object()
        policy = lambda required=False: mock.Mock(required=required)  # noqa: E731
        light = {
            "INNERTUBE_CONTEXT": {"client": {"clientName": "VISIONOS", "clientVersion": "1.02"}},
            "INNERTUBE_CONTEXT_CLIENT_NAME": 101,
            "INNERTUBE_HOST": "www.youtube.com",
            "REQUIRE_JS_PLAYER": False,
            "REQUIRE_AUTH": False,
            "PLAYER_PARAMS": None,
            "PLAYER_PO_TOKEN_POLICY": policy(),
            "GVS_PO_TOKEN_POLICY": {https: policy()},
        }
        for key, value in changed.items():
            light[key] = {https: policy(True)} if key == "GVS_PO_TOKEN_POLICY" else value
        base = mock.Mock(INNERTUBE_CLIENTS={"visionos": light}, StreamingProtocol=mock.Mock(HTTPS=https))
        youtube = mock.Mock(YoutubeIE=mock.Mock(_DEFAULT_JSLESS_CLIENTS=("visionos",)), _base=base)
        modules = {
            "yt_dlp": mock.Mock(),
            "yt_dlp.extractor": mock.Mock(youtube=youtube),
            "yt_dlp.extractor.youtube": youtube,
            "yt_dlp.extractor.youtube._base": base,
        }
        with mock.patch.dict("sys.modules", modules):
            return handlers.options.look_up_clients()

    def test_a_light_client_is_described_in_yt_dlps_words(self):
        self.assertEqual(
            self.clients(),
            [
                {
                    "name_id": 101,
                    "host": "www.youtube.com",
                    "context": {"client": {"clientName": "VISIONOS", "clientVersion": "1.02"}},
                    "params": None,
                }
            ],
        )

    def test_a_client_that_needs_more_than_one_request_is_not(self):
        self.assertEqual(self.clients(REQUIRE_JS_PLAYER=True), [])
        self.assertEqual(self.clients(REQUIRE_AUTH=True), [])
        self.assertEqual(self.clients(PLAYER_PO_TOKEN_POLICY=mock.Mock(required=True)), [])
        self.assertEqual(self.clients(GVS_PO_TOKEN_POLICY=True), [])

    def test_a_yt_dlp_this_code_does_not_know_gives_none(self):
        with mock.patch("sys.stderr", io.StringIO()):
            self.assertEqual(self.clients(INNERTUBE_CONTEXT=object()), [])


class Loop(unittest.TestCase):
    def run_lines(self, *lines):
        buf = io.StringIO()
        loop.serve(io.StringIO("\n".join(lines) + "\n"), loop.Out(buf), warm_up=False)
        return [json.loads(l) for l in buf.getvalue().splitlines()]

    def test_a_version_is_answered_while_the_workers_are_busy(self):
        # The liveness lane: chorusd's handshake must not wait behind a slow search. One worker, so
        # the pool really is busy (with four, a pooled `version` took a free thread and this test
        # passed with the lane removed: review N1).
        released = threading.Event()

        def fake(req):
            if isinstance(req, Search):
                released.wait(0.5)
            return {"ok": True}

        with mock.patch.object(handlers, "handle", fake), mock.patch.object(loop, "WORKERS", 1):
            out = self.run_lines(
                '{"id":1,"kind":"search","provider":"ytmusic","query":"q","scope":"songs"}',
                '{"id":2,"kind":"version"}',
            )
        self.assertEqual([o["id"] for o in out if "started" not in o], [2, 1])

    def test_a_ping_reports_busy_workers_and_the_queue(self):
        # chorusd kills a process whose workers are all stuck: the ping must say so (review B1).
        entered, release = threading.Event(), threading.Event()

        def fake(req):
            entered.set()
            release.wait(5)
            return {"items": []}

        r, w = os.pipe()
        buf = io.StringIO()
        with mock.patch.object(handlers, "handle", fake), mock.patch.object(loop, "WORKERS", 1):
            with os.fdopen(r) as stdin, os.fdopen(w, "w") as feed:
                t = threading.Thread(target=loop.serve, args=(stdin, loop.Out(buf), False))
                t.start()
                feed.write('{"id":1,"kind":"search","provider":"ytmusic","query":"q","scope":"songs"}\n')
                feed.flush()
                self.assertTrue(entered.wait(5))
                time.sleep(0.05)
                feed.write('{"id":2,"kind":"search","provider":"ytmusic","query":"r","scope":"songs"}\n')
                feed.write('{"id":3,"kind":"ping"}\n')
                feed.flush()
                for _ in range(100):
                    if '"id":3' in buf.getvalue():
                        break
                    time.sleep(0.01)
                release.set()
            t.join(5)
        out = [json.loads(l) for l in buf.getvalue().splitlines()]
        ping = next(o for o in out if o["id"] == 3)["ok"]
        self.assertEqual((ping["workers"], len(ping["busy_ms"]), ping["queued"]), (1, 1, 1))
        self.assertGreaterEqual(ping["busy_ms"][0], 50)
        self.assertIsNotNone(ping["oldest_queued_ms"])
        # Started requests say so before their answer.
        self.assertEqual([o["id"] for o in out if o.get("started")], [1, 2])

    def test_a_request_past_its_deadline_in_the_queue_is_dropped_as_busy(self):
        ran = []

        def fake(req):
            ran.append(req.query)
            if req.query == "slow":
                time.sleep(0.3)
            return {"items": []}

        with mock.patch.object(handlers, "handle", fake), mock.patch.object(loop, "WORKERS", 1):
            out = self.run_lines(
                '{"id":1,"kind":"search","provider":"ytmusic","query":"slow","scope":"songs","deadline_ms":5000}',
                '{"id":2,"kind":"search","provider":"ytmusic","query":"late","scope":"songs","deadline_ms":100}',
            )
        by_id = {o["id"]: o for o in out if "started" not in o}
        self.assertEqual(by_id[2]["err"]["class"], "busy")
        self.assertEqual(ran, ["slow"], "the expired request never reached a provider")

    def test_the_handshake_does_not_wait_for_the_warm_up(self):
        # Review R1: the warm-up held the handshake up to 10 s of chorusd's 15.
        order = []
        answered = threading.Event()

        class Rec(loop.Out):
            def send(self, obj):
                order.append(obj["id"])
                answered.set()

        def slow_warm():
            # As long as the handshake takes (a clock lost this race on a busy machine); a handshake that
            # waits for the warm-up comes after it.
            answered.wait(2)
            order.append("warm")

        with mock.patch.object(handlers, "warm", slow_warm), mock.patch.object(loop, "WORKERS", 2):
            loop.serve(io.StringIO('{"id":1,"kind":"version"}\n'), Rec(io.StringIO()), warm_up=True)
        self.assertEqual(order[0], 1)

    def test_a_title_that_is_no_text_is_still_answered(self):
        raw = io.BytesIO()
        stdout = io.TextIOWrapper(raw, encoding="utf-8")
        loop.Out(stdout).send({"id": 7, "ok": "half \ud83c a flag"})
        self.assertEqual(json.loads(raw.getvalue()), {"id": 7, "ok": "half ? a flag"})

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
