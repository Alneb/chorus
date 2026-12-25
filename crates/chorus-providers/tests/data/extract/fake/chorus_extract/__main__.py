"""A fake chorus-extract for chorusd's tests (no yt-dlp, no network).

It speaks the real protocol and answers from the recorded answers next to it
(`../../*.json`). What it does is driven by the search query, so one fake covers every case
the supervisor must handle:

* "hang": never answers (the per-request deadline), though the process still answers others;
* "stall": holds its worker for 30 s, then answers (a slow provider: real busy time);
* "wedge": holds its worker for good, reported busy for an hour (a call that never returns);
* "freeze": the process stops answering anything, pings included (a real hang);
* "crash": exits at once (the restart);
* "warn": answers with a degrading yt-dlp warning (Degraded health);
* "broken": answers an `extractor`-class error (Broken health after three);
* "garbage": writes a line that isn't JSON, then answers (a protocol hiccup is survivable);
* anything else: the recorded YouTube Music songs page.

`FAKE_MODE_FILE`, when set, names a file read at every request (the updater's tests flip an
environment's behaviour with it): "broken" answers every search with an `extractor` error,
"refused" with YouTube's bot check,
"noopus" resolves to an AAC format, "slow" takes 2 s for every stream, "nobandcamp" finds no Bandcamp
stream. `FAKE_STREAM_URL` replaces the resolved URL (the canary's
ranged GET goes to the test's server).

Like the real sidecar it runs requests on `CHORUS_EXTRACT_WORKERS` workers, announces each start,
and answers `version` and `ping` (the workers' load) on the reader thread.

`FAKE_PROTOCOL` overrides the protocol version in the handshake; `FAKE_CLIENT` is the number of the client
that apps look up with (none without it); `FAKE_STARTS`, when set, is a
file that gets one line per start (the tests count restarts with it).
"""

import json
import os
import pathlib
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(__file__).resolve().parent.parent.parent
LOCK = threading.Lock()
FROZEN = threading.Event()
WORKERS = max(1, int(os.environ.get("CHORUS_EXTRACT_WORKERS", "2")))
# The load `ping` reports: task token -> busy since / queued since (monotonic seconds).
BUSY, QUEUED = {}, {}
NEXT = [0]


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
    if kind == "health":
        return send({"id": rid, "ok": {**recorded("version.json"), "problems": []}, "warnings": []})
    if kind == "resolve_item" and req.get("provider") == "bandcamp" and m == "nobandcamp":
        return send({"id": rid, "err": {"class": "extractor", "message": "no trackinfo"}, "warnings": []})
    if kind in ("resolve", "resolve_item"):
        if m == "slow":
            time.sleep(2)
        r = recorded("resolve-ytmusic.json")
        if m == "noopus":
            r["acodec"] = "mp4a.40.2"
        r["url"] = os.environ.get("FAKE_STREAM_URL", r["url"])
        return send({"id": rid, "ok": r, "warnings": []})
    if kind == "search":
        q = req.get("query", "")
        if q == "hang":
            return
        if q == "stall":
            time.sleep(30)
        if q == "wedge":
            with LOCK:
                BUSY[threading.get_ident()] = time.monotonic() - 3600
            threading.Event().wait()
        if q == "freeze":
            FROZEN.set()
            return
        if q == "crash":
            os._exit(3)
        if q == "broken" or m == "broken":
            return send({"id": rid, "err": {"class": "extractor", "message": "KeyError: 'contents'"}, "warnings": []})
        if m == "refused":
            why = "ERROR: [youtube] x: Sign in to confirm you\u2019re not a bot."
            return send({"id": rid, "err": {"class": "unavailable", "message": why}, "warnings": []})
        if q == "garbage":
            with LOCK:
                sys.stdout.write("this is not an answer\n")
                sys.stdout.flush()
        warnings = ["WARNING: [youtube] x: n challenge solving failed"] if q == "warn" else []
        name = "search-youtube-videos.json" if req.get("provider") == "youtube" else "search-ytmusic-songs.json"
        found = recorded(name)
        if req.get("provider") == "soundcloud":
            for n, item in enumerate(found["items"], start=1):
                item["id"] = str(n)
        return send({"id": rid, "ok": found, "warnings": warnings})
    send({"id": rid, "err": {"class": "bad_request", "message": f"unknown kind {kind}"}, "warnings": []})


def load():
    now = time.monotonic()
    with LOCK:
        oldest = min(QUEUED.values(), default=None)
        return {
            "workers": WORKERS,
            "busy_ms": sorted(int((now - t) * 1000) for t in BUSY.values()),
            "queued": len(QUEUED),
            "oldest_queued_ms": None if oldest is None else int((now - oldest) * 1000),
        }


def work(token, req):
    with LOCK:
        QUEUED.pop(token, None)
        BUSY[threading.get_ident()] = time.monotonic()
    try:
        if not FROZEN.is_set():
            send({"id": req.get("id"), "started": True})
        answer(req)
    finally:
        with LOCK:
            BUSY.pop(threading.get_ident(), None)


def main():
    starts = os.environ.get("FAKE_STARTS")
    if starts:
        with open(starts, "a") as f:
            f.write("start\n")
    pool = ThreadPoolExecutor(max_workers=WORKERS)
    for line in sys.stdin:
        if not line.strip() or FROZEN.is_set():
            continue
        req = json.loads(line)
        rid, kind = req.get("id"), req.get("kind")
        if kind == "version":
            v = recorded("version.json")
            v["protocol"] = int(os.environ.get("FAKE_PROTOCOL", "2"))
            if name := os.environ.get("FAKE_CLIENT"):
                v["look_up_clients"] = [{"name_id": int(name), "host": "www.youtube.com", "context": {}, "params": None}]
            send({"id": rid, "ok": v, "warnings": []})
        elif kind == "ping":
            send({"id": rid, "ok": load(), "warnings": []})
        else:
            with LOCK:
                NEXT[0] += 1
                token = NEXT[0]
                QUEUED[token] = time.monotonic()
            pool.submit(work, token, req)
    # End of input: leave without waiting for stuck workers.
    os._exit(0)


main()
