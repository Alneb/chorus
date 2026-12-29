"""Offline tests of the sidecar: request validation, row normalisation and the answer loop.

Run: ``uv run --project extract python -m unittest discover -s extract/tests``. No network: the
handlers that talk to providers are replaced by fakes.
"""

import io
import json
import os
import sys
import tempfile
import threading
import time
import types
import unittest
from pathlib import Path
from unittest import mock

from chorus_extract import __main__ as loop
from chorus_extract import account, handlers, items, options
from chorus_extract.protocol import Album, Artist, ProtocolError, Resolve, ResolveItem, Search, TryCookies, Watch, parse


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
            parse({"id": 2, "kind": "resolve", "provider": "ytmusic", "video_id": "4IJI6soiQhI", "cookies": True}),
            (2, Resolve("ytmusic", "4IJI6soiQhI", cookies=True)),
        )
        with self.assertRaises(ProtocolError):
            parse({"id": 2, "kind": "resolve", "provider": "ytmusic", "video_id": "4IJI6soiQhI", "cookies": 1})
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

    def test_a_page_names_its_provider(self):
        self.assertEqual(parse({"id": 1, "kind": "album", "browse_id": "MPREb_1"}), (1, Album("MPREb_1", "ytmusic")))
        self.assertEqual(
            parse({"id": 1, "kind": "artist", "provider": "soundcloud", "channel_id": "475471"}),
            (1, Artist("475471", "soundcloud")),
        )

    def test_rejects_urls_and_unknowns(self):
        bad = [
            {"id": 1, "kind": "album", "provider": "soundcloud", "browse_id": "MPREb_1"},
            {"id": 1, "kind": "album", "provider": "bandcamp", "browse_id": "MPREb_1"},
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
    def test_a_row_of_what_plays_next(self):
        row = {"videoId": "4IJI6soiQhI", "title": "Lucky", "length": "4:20", "thumbnail": [{"url": "s"}, {"url": "l"}]}
        it = items.song(row)
        self.assertEqual((it["title"], it["duration_s"], it["thumbnail"]), ("Lucky", 260, "l"))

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
            "publisher_metadata": {"artist": "Kai Moreno", "album_title": "Star Quest", "explicit": False,
                                   "isrc": "QZES71982312"},
            "media": {"transcodings": [hls]}, "release_date": "2019-03-08T00:00:00Z",
            "artwork_url": "https://i1.sndcdn.com/artworks-x-large.jpg", "playback_count": 1200,
        }
        it = items.soundcloud_track(row)
        self.assertEqual((it["kind"], it["id"], it["duration_s"], it["year"]), ("upload", "42", 102, 2019))
        self.assertEqual([a["name"] for a in it["artists"]], ["Kai Moreno"])
        self.assertEqual(it["album"], {"name": "Star Quest", "id": None})
        self.assertTrue(it["thumbnail"].endswith("-t500x500.jpg"))
        self.assertEqual(it["isrc"], "QZES71982312")
        self.assertIsNone(items.soundcloud_track({**row, "publisher_metadata": {"isrc": ""}})["isrc"])
        # The uploader stands in when the label says nothing.
        self.assertEqual(items.soundcloud_track({**row, "publisher_metadata": None})["artists"][0]["name"], "uploader")
        # An account is told only when SoundCloud verified it and it is called as the artist.
        for user, account in (
            ({"username": "Kai Moreno", "id": 7, "verified": True}, "7"),
            ({"username": "Kai Moreno", "id": 7, "verified": False}, None),
            ({"username": "A Label", "id": 7, "verified": True}, None),
        ):
            self.assertEqual(items.soundcloud_track({**row, "user": user})["artists"][0]["id"], account)
        drm = {"format": {"protocol": "ctr-encrypted-hls"}}
        for unplayable in (
            {**row, "policy": "SNIP"},
            {**row, "policy": "BLOCK"},
            {**row, "media": {"transcodings": [drm]}},
            {**row, "media": {"transcodings": [{**hls, "snipped": True}]}},
            {**row, "streamable": False},
        ):
            self.assertIsNone(items.soundcloud_track(unplayable), unplayable)

    def test_a_soundcloud_album_is_a_record_and_not_a_list(self):
        plays = {"media": {"transcodings": [{"format": {"protocol": "hls"}}]}}
        song = {"id": 1, "title": "One", "publisher_metadata": {"artist": "Kai Moreno"}, **plays}
        row = {
            "id": 77, "title": "Star Quest", "is_album": True, "set_type": "ep", "user": {"username": "A Label"},
            "tracks": [song, {"id": 2}], "release_date": "2019-03-08T00:00:00Z",
            "artwork_url": "https://i1.sndcdn.com/artworks-x-large.jpg",
        }
        it = items.soundcloud_album(row)
        self.assertEqual((it["kind"], it["id"], it["year"], it["album_type"]), ("album", "77", 2019, "EP"))
        self.assertEqual(it["artists"][0]["name"], "Kai Moreno", "the songs' artist, not the label's account")
        other = {"id": 3, "title": "Two", "publisher_metadata": {"artist": "Somebody"}, **plays}
        self.assertEqual(items.soundcloud_album({**row, "tracks": [song, other]})["artists"][0]["name"], "A Label")
        self.assertIsNone(items.soundcloud_album({**row, "is_album": False}), "somebody's list")
        self.assertIsNone(items.soundcloud_album({}))
        self.assertIsNone(items.soundcloud_album({**row, "tracks": [{**song, "policy": "SNIP"}, {"id": 2}]}), "previews")

    def test_a_soundcloud_user_without_songs_or_followers_is_no_artist(self):
        u = {"id": 5, "username": "Kai Moreno", "track_count": 3, "followers_count": 120, "verified": False}
        it = items.soundcloud_user(u)
        self.assertEqual((it["kind"], it["title"]), ("artist", "Kai Moreno"))
        self.assertIsNone(items.soundcloud_user({**u, "track_count": 0}))
        self.assertIsNone(items.soundcloud_user({**u, "followers_count": 2}))
        self.assertIsNotNone(items.soundcloud_user({**u, "followers_count": 2, "verified": True}))

    def test_a_soundcloud_album_page_asks_for_the_songs_it_only_names(self):
        def song(n, **more):
            hls = {"format": {"protocol": "hls"}, "snipped": False}
            return {"id": n, "title": f"Song {n}", "duration": 60000, "media": {"transcodings": [hls]}, **more}

        asked = []

        def api(path, **query):
            asked.append((path, query))
            if path == "tracks":
                return [song(3), song(2, policy="BLOCK")]  # in an order of its own
            album = {"id": 77, "title": "Star Quest", "is_album": True, "user": {"username": "Kai"}}
            return {**album, "tracks": [song(1), {"id": 2}, {"id": 3}]}

        with mock.patch.object(handlers, "_soundcloud", api):
            a = handlers.album(Album("77", "soundcloud"))
        self.assertEqual([(t["id"], t["track"]) for t in a["tracks"]], [("1", 1), ("3", 3)], "no song that can't play")
        self.assertEqual(a["tracks"][1]["album"], {"name": "Star Quest", "id": "77"})
        self.assertEqual(asked[1], ("tracks", {"ids": "2,3"}))
        with mock.patch.object(handlers, "_soundcloud", lambda *_, **__: {}), self.assertRaises(ProtocolError) as e:
            handlers.album(Album("1", "soundcloud"))
        self.assertEqual(e.exception.cls, "not_found")

    def test_a_playlists_songs_are_read_as_an_albums(self):
        asked = []

        class Page:
            def get_playlist(self, at, limit):
                asked.append((at, limit))
                if at == "PLgone":
                    raise RuntimeError("Server returned HTTP 400: Bad Request.\nRequest contains an invalid argument.")
                if at == "PLodd":
                    raise RuntimeError("Server returned HTTP 503: Service Unavailable.")
                song = {"videoId": "4IJI6soiQhI", "title": "Karma Police", "artists": [{"name": "Radiohead", "id": "UC1"}],
                        "album": {"name": "OK Computer", "id": "MPREb_1"}, "duration_seconds": 264}
                return {"title": "On the way", "tracks": [song, {**song, "videoId": None}]}

        with mock.patch.object(handlers, "_ytm", Page):
            a = handlers.album(Album("PLabc"))
            self.assertEqual((a["title"], [t["title"] for t in a["tracks"]]), ("On the way", ["Karma Police"]))
            self.assertEqual((a["tracks"][0]["duration_s"], a["tracks"][0]["album"]["name"]), (264, "OK Computer"))
            for at, cls in (("PLgone", "not_found"), ("PLodd", "unavailable")):
                with self.assertRaises(ProtocolError) as e:
                    handlers.handle(Album(at))
                self.assertEqual(e.exception.cls, cls)
        self.assertEqual(asked[0], ("PLabc", handlers.MAX_PLAYLIST_TRACKS))

    def test_a_soundcloud_users_page_tells_albums_from_singles(self):
        pages = {
            "users/5": {"id": 5, "username": "Kai", "avatar_url": "https://i1.sndcdn.com/avatars-x-large.jpg"},
            "users/5/albums": {"collection": [
                {"id": 1, "title": "Long", "is_album": True, "set_type": "album"},
                {"id": 2, "title": "Short", "is_album": True, "set_type": "single"},
            ]},
            "users/5/toptracks": {"collection": []},
        }
        with mock.patch.object(handlers, "_soundcloud", lambda path, **_: pages[path]):
            a = handlers.artist(Artist("5", "soundcloud"))
        self.assertEqual(([x["title"] for x in a["albums"]], [x["title"] for x in a["singles"]]), (["Long"], ["Short"]))
        self.assertEqual((a["name"], a["thumbnail"]), ("Kai", "https://i1.sndcdn.com/avatars-x-t500x500.jpg"))

    def test_a_song_without_a_radio_is_no_breakage(self):
        class Page:
            def get_watch_playlist(self, **_):
                raise RuntimeError("No content returned by the server.\nEnsure you have access to RDAMVMx - a private playlist may cause this.")

        with mock.patch.object(handlers, "_ytm", Page), self.assertRaises(ProtocolError) as e:
            handlers.watch(Watch("4IJI6soiQhI", 25))
        self.assertEqual(e.exception.cls, "not_found")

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

    def test_a_bot_check_is_asked_once_more_and_a_rate_limit_is_not(self):
        bot = Exception("Sign in to confirm you\u2019re not a bot")
        answer, asked, light = self.ask(bot, {"url": "u"})
        self.assertEqual((answer, asked), ({"url": "u"}, [light, {}]))
        answer, asked, _ = self.ask(bot, bot)
        self.assertEqual((answer, len(asked)), (bot, 2))
        limited = Exception("HTTP Error 429: Too Many Requests")
        answer, asked, _ = self.ask(limited)
        self.assertEqual((answer, asked), (limited, [light]))

    def test_a_session_turned_away_is_not_used_again(self):
        handlers._local.ydl = "the visitor YouTube refuses"
        bot = Exception("Sign in to confirm you\u2019re not a bot")
        self.ask(bot, bot)
        self.assertIsNone(handlers._local.ydl)
        handlers._local.ydl = "kept"
        self.ask({"url": "u"})
        self.assertEqual(handlers._local.ydl, "kept")
        handlers._local.ydl = None

    def test_a_film_is_no_song(self):
        film = {"url": "v", "vcodec": "avc1"}
        answer, asked, light = self.ask(film, {"url": "u", "vcodec": "none"})
        self.assertEqual((answer["url"], asked), ("u", [light, {}]))


BOT = Exception("Sign in to confirm you\u2019re not a bot")
LIMITED = Exception("HTTP Error 429: Too Many Requests")
URL = "https://www.youtube.com/watch?v=4IJI6soiQhI"


class WithCookies(unittest.TestCase):
    """A cookies file helps a person past a bot check, with a stand-in for yt-dlp."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name) / account.FOLDER
        self.folder.mkdir()
        self.stamp = 1_800_000_000_000_000_001
        self.asked: list[str] = []
        self.account: list = []  # what the account is answered, in order
        self.stranger: list = []
        self.sessions: list[str] = []
        self.meanwhile = lambda: None
        test = self

        class Jar:
            def save(self, f):
                f.write("renewed")

        class AsAccount:
            def __init__(self, params):
                test.sessions.append(Path(params["cookiefile"]).name)
                self.log = params["logger"]
                self.cookiejar = Jar()

            def extract_info(self, url, download):
                test.asked.append("account")
                test.meanwhile()
                out = test.account.pop(0)
                if out == "signed out":
                    self.log.warning("[youtube] The provided YouTube account cookies are no longer valid. …")
                    raise BOT
                if isinstance(out, Exception):
                    raise out
                return out

        class AsStranger:
            params: dict = {}

            def extract_info(self, url, download):
                test.asked.append("stranger")
                out = test.stranger.pop(0)
                if isinstance(out, Exception):
                    raise out
                return out

        fake = types.ModuleType("yt_dlp")
        fake.YoutubeDL = AsAccount
        for patch in (
            mock.patch.dict(os.environ, {"CHORUS_EXTRACT_CACHE": temp.name}),
            mock.patch.dict("sys.modules", {"yt_dlp": fake}),
            mock.patch.object(options, "load_yt_dlp"),
            mock.patch.object(options, "light_youtube_args", return_value={}),
            mock.patch.object(handlers, "_ydl", side_effect=AsStranger),
            mock.patch.object(handlers, "ACCOUNT", account.Account(handlers.LOG)),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def upload(self) -> str:
        """A new upload, as chorusd writes it; its id."""
        self.stamp += 1_000
        for old in self.folder.iterdir():
            old.unlink()
        file = self.folder / account.UPLOADED
        file.write_text("uploaded")
        os.utime(file, ns=(self.stamp, self.stamp))
        return str(self.stamp)

    def play(self, cookies=True):
        self.asked.clear()
        handlers.LOG.start()
        try:
            answer = handlers._video(URL, cookies)
        except Exception as e:  # noqa: BLE001
            answer = e
        return answer, list(self.asked)

    def names(self):
        return sorted(p.name for p in self.folder.iterdir())

    def test_a_stranger_who_is_answered_needs_no_account(self):
        self.upload()
        self.stranger = [{"url": "u"}]
        self.assertEqual(self.play(), ({"url": "u"}, ["stranger"]))

    def test_a_bot_check_is_asked_again_as_the_account_then_the_account_first(self):
        self.upload()
        self.stranger, self.account = [BOT], [{"url": "a"}, {"url": "b"}]
        self.assertEqual(self.play(), ({"url": "a"}, ["stranger", "account"]))
        self.assertEqual(self.play(), ({"url": "b"}, ["account"]))
        with mock.patch.object(account.time, "monotonic", return_value=time.monotonic() + account.STRAIGHT_FOR + 1):
            self.stranger = [{"url": "u"}]
            self.assertEqual(self.play(), ({"url": "u"}, ["stranger"]), "later, as a stranger again")

    def test_a_rate_limit_never_reaches_the_account(self):
        self.upload()
        self.stranger = [LIMITED]
        self.assertEqual(self.play(), (LIMITED, ["stranger"]))
        self.stranger, self.account = [BOT, LIMITED], [{"url": "a"}]
        self.play()
        self.play(cookies=False)
        self.stranger = [LIMITED]
        self.assertEqual(self.play(), (LIMITED, ["stranger"]), "the short cut is over")

    def test_what_chorus_asks_by_itself_never_uses_the_account(self):
        self.upload()
        self.stranger = [BOT, BOT, BOT, BOT]
        self.assertEqual(self.play(cookies=False), (BOT, ["stranger", "stranger"]))
        self.assertEqual(self.play(cookies=False), (BOT, ["stranger", "stranger"]), "nor in the short cut")
        self.assertEqual(self.sessions, [])

    def test_a_refused_account_is_a_refusal(self):
        self.upload()
        self.stranger, self.account = [BOT], [BOT]
        self.assertEqual(self.play(), (BOT, ["stranger", "account"]))

    def test_the_renewed_cookies_are_kept_whole_and_private(self):
        upload = self.upload()
        self.stranger, self.account = [BOT], [{"url": "a"}, {"url": "b"}]
        self.play()
        self.assertEqual(self.names(), sorted([f"{upload}.session", f"{upload}.uses", "uploaded.txt"]), "no other file is left")
        session = self.folder / f"{upload}.session"
        self.assertEqual((session.read_text(), session.stat().st_mode & 0o777), ("renewed", 0o600))
        self.assertEqual((self.folder / "uploaded.txt").read_text(), "uploaded")
        handlers.ACCOUNT = account.Account(handlers.LOG)  # chorus started again
        self.stranger = [BOT]
        self.play()
        self.assertEqual(self.sessions, ["uploaded.txt", f"{upload}.session"])

    def test_cookies_no_longer_valid_are_not_used_again(self):
        upload = self.upload()
        self.stranger, self.account = [BOT, {"url": "u"}], ["signed out"]
        self.assertEqual(self.play(), ({"url": "u"}, ["stranger", "account", "stranger"]))
        self.assertEqual(self.names(), sorted([f"{upload}.refused", f"{upload}.uses", "uploaded.txt"]))
        self.assertEqual(self.uses(upload)["failures"][0]["why"], "YouTube no longer accepts these cookies")
        self.assertFalse(handlers.LOG.said("no longer valid"), "no part of the stranger's answer")
        self.stranger = [{"url": "u"}]
        self.assertEqual(self.play(), ({"url": "u"}, ["stranger"]))
        self.upload()
        self.account = [{"url": "a"}]
        self.assertEqual(self.play(), ({"url": "a"}, ["account"]), "another upload is tried at once")

    def test_a_try_names_one_video(self):
        self.assertEqual(parse({"id": 1, "kind": "try_cookies", "video_id": "4IJI6soiQhI"}), (1, TryCookies("4IJI6soiQhI")))

    def test_an_upload_is_tried_as_the_account_alone(self):
        upload = self.upload()
        self.account = [{"url": "a"}, "signed out"]
        ask = TryCookies("4IJI6soiQhI")
        self.assertEqual(handlers.try_cookies(ask), {"works": True})
        self.assertEqual(handlers.try_cookies(ask), {"works": False})
        self.assertEqual(handlers.try_cookies(ask), {"works": False}, "nobody is asked any more")
        self.assertEqual((self.asked, self.uses(upload)["used"]), (["account", "account"], 2))

    def uses(self, upload):
        return json.loads((self.folder / f"{upload}.uses").read_text())

    def test_every_use_is_counted_and_a_failure_says_why(self):
        upload = self.upload()
        private = Exception("ERROR: [youtube] 4IJI6soiQhI: Private video. Use --cookies for the authentication")
        self.stranger, self.account = [BOT], [{"url": "a"}, *[private] * (account.FAILURES + 1)]
        self.play()
        self.assertEqual({k: self.uses(upload)[k] for k in ("used", "failed", "failures")}, {"used": 1, "failed": 0, "failures": []})
        for _ in range(account.FAILURES + 1):
            self.play()
        uses = self.uses(upload)
        self.assertEqual((uses["used"], uses["failed"]), (account.FAILURES + 2, account.FAILURES + 1))
        self.assertEqual([f["why"] for f in uses["failures"]], ["Private video."] * account.FAILURES, "the last ones")
        self.assertEqual((self.folder / f"{upload}.uses").stat().st_mode & 0o777, 0o600)

    def test_an_upload_and_a_removal_need_no_restart(self):
        self.stranger = [BOT, BOT]
        self.assertEqual(self.play(), (BOT, ["stranger", "stranger"]))
        self.upload()
        self.account = [{"url": "a"}]
        self.assertEqual(self.play(), ({"url": "a"}, ["account"]))
        for file in self.folder.iterdir():
            file.unlink()
        self.stranger = [{"url": "u"}]
        self.assertEqual(self.play(), ({"url": "u"}, ["stranger"]))

    def test_a_removal_during_a_request_leaves_nothing_behind(self):
        self.upload()
        self.stranger, self.account = [BOT], [{"url": "a"}]
        self.meanwhile = (self.folder / "uploaded.txt").unlink
        self.assertEqual(self.play()[0], {"url": "a"})
        self.assertEqual(self.names(), [])

    def test_an_unreadable_file_is_not_quoted(self):
        upload = self.upload()

        def broken(params):
            params["logger"].warning("skipping cookie file entry: 'a secret'")
            raise ValueError("a secret")

        self.stranger = [BOT, {"url": "u"}]
        said = io.StringIO()
        with mock.patch.object(sys.modules["yt_dlp"], "YoutubeDL", broken), mock.patch("sys.stderr", said):
            self.assertEqual(self.play()[0], {"url": "u"})
        self.assertNotIn("a secret", said.getvalue() + str(handlers.LOG.take()))
        self.assertIn(f"{upload}.refused", self.names())

    def test_one_song_at_a_time_is_asked_as_the_account(self):
        self.upload()
        with mock.patch.object(account, "MOST_WAIT", 0.01), handlers.ACCOUNT._lock:
            self.stranger = [BOT]
            answer, asked = self.play()
        self.assertEqual((answer.cls, asked), ("busy", ["stranger"]))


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
