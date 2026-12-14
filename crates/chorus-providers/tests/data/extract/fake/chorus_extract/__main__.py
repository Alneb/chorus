"""A fake chorus-extract for chorusd's tests (no yt-dlp, no network).

It speaks the real protocol and answers from the recorded answers next to it
(`../../*.json`). What it does is driven by the search query, so one fake covers every case
the supervisor must handle:

* "hang": never answers (the per-request deadline), though the process still answers others;
* "freeze": the process stops answering anything, pings included (a real hang);
* "crash": exits at once (the restart);
* "warn": answers with a degrading yt-dlp warning (Degraded health);
* "broken": answers an `extractor`-class error (Broken health after three);
* "garbage": writes a line that isn't JSON, then answers (a protocol hiccup is survivable);
* anything else: the recorded YouTube Music songs page.

`FAKE_MODE_FILE`, when set, names a file read at every request (the updater's tests flip an
environment's behaviour with it): "broken" answers every search with an `extractor` error,
"noopus" resolves to an AAC format. `FAKE_STREAM_URL` replaces the resolved URL (the canary's
ranged GET goes to the test's server).

`FAKE_PROTOCOL` overrides the protocol version in the handshake; `FAKE_STARTS`, when set, is a
file that gets one line per start (the tests count restarts with it).
"""

import json
import os
import pathlib
import sys
import threading

HERE = pathlib.Path(__file__).resolve().parent.parent.parent
LOCK = threading.Lock()
FROZEN = threading.Event()


def recorded(name):
    return json.loads((HERE / name).read_text())["ok"]


def send(obj):
    with LOCK:
        sys.stdout.write(json.dumps(obj) + "\n")
        sys.stdout.flush()


def mode():
    path = os.environ.get("FAKE_MODE_FILE")
    try:
        return pathlib.Path(path).read_text().strip() if path else ""
    except OSError:
        return ""


def answer(req):
    rid, kind = req.get("id"), req.get("kind")
    if FROZEN.is_set():
        return
    m = mode()
    if kind == "version":
        v = recorded("version.json")
        v["protocol"] = int(os.environ.get("FAKE_PROTOCOL", "1"))
        return send({"id": rid, "ok": v, "warnings": []})
    if kind == "health":
        return send({"id": rid, "ok": {**recorded("version.json"), "problems": []}, "warnings": []})
    if kind == "resolve":
        r = recorded("resolve-ytmusic.json")
        if m == "noopus":
            r["acodec"] = "mp4a.40.2"
        r["url"] = os.environ.get("FAKE_STREAM_URL", r["url"])
        return send({"id": rid, "ok": r, "warnings": []})
    if kind == "search":
        q = req.get("query", "")
        if q == "hang":
            return
        if q == "freeze":
            FROZEN.set()
            return
        if q == "crash":
            os._exit(3)
        if q == "broken" or m == "broken":
            return send({"id": rid, "err": {"class": "extractor", "message": "KeyError: 'contents'"}, "warnings": []})
        if q == "garbage":
            with LOCK:
                sys.stdout.write("this is not an answer\n")
                sys.stdout.flush()
        warnings = ["WARNING: [youtube] x: n challenge solving failed"] if q == "warn" else []
        name = "search-youtube-videos.json" if req.get("provider") == "youtube" else "search-ytmusic-songs.json"
        return send({"id": rid, "ok": recorded(name), "warnings": warnings})
    send({"id": rid, "err": {"class": "bad_request", "message": f"unknown kind {kind}"}, "warnings": []})


def main():
    starts = os.environ.get("FAKE_STARTS")
    if starts:
        with open(starts, "a") as f:
            f.write("start\n")
    for line in sys.stdin:
        if line.strip():
            threading.Thread(target=answer, args=(json.loads(line),), daemon=True).start()


main()
