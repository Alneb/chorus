"""The sidecar's loop: read request lines from stdin, answer each on stdout, in any order.

Requests run on a small thread pool so a slow resolve (2-3 s) doesn't hold up a search (0.3 s);
each answer carries its request id, and one lock keeps answer lines whole. stdout carries only
protocol lines: anything a library prints goes to stderr, which chorusd logs.

Exit: at end of input (chorusd closed the pipe) after in-flight requests finish. chorusd also kills
the process on a hang (the per-request timeouts live in the Rust supervisor, not here): it asks
``ping`` for the workers' load (``Load``) and kills when every worker has been busy, or a request
has waited, for far longer than any deadline. A thread can't be cancelled, so a worker stuck in a
call that never returns is only freed that way.
"""

from __future__ import annotations

import json
import os
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from typing import Any, TextIO

from . import handlers
from .protocol import Ping, ProtocolError, Request, Version, deadline_ms, parse

# Bounded: two resolves and two searches at once is plenty for one household, and every worker
# holds its own YoutubeDL and YTMusic.
WORKERS = int(os.environ.get("CHORUS_EXTRACT_WORKERS", "4"))
# How long the warm-up may hold the handshake (chorusd waits 15 s for it).
WARM_WAIT = 10.0


class Out:
    """Whole answer lines on the real stdout, one writer at a time."""

    def __init__(self, stream: TextIO):
        self._stream = stream
        self._lock = threading.Lock()

    def send(self, obj: dict[str, Any]) -> None:
        line = json.dumps(obj, ensure_ascii=False, separators=(",", ":"))
        # Half a surrogate pair in a title can't be written: its request would never be answered.
        line = line.encode("utf-8", "replace").decode("utf-8")
        with self._lock:
            self._stream.write(line + "\n")
            self._stream.flush()


def answer(out: Out, rid: int, req: Request) -> None:
    handlers.LOG.start()
    try:
        ok = handlers.handle(req)
        out.send({"id": rid, "ok": ok, "warnings": handlers.LOG.take()})
    except ProtocolError as e:
        out.send({"id": rid, "err": {"class": e.cls, "message": e.message}, "warnings": handlers.LOG.take()})
    except BaseException as e:  # noqa: BLE001 - a bug here must still answer its request
        out.send(
            {
                "id": rid,
                "err": {"class": "internal", "message": f"{type(e).__name__}: {e}"[:300]},
                "warnings": handlers.LOG.take(),
            }
        )


def _ms(seconds: float) -> int:
    return max(0, int(seconds * 1000))


class Load:
    """What the workers are doing, for ``ping``: since when each busy one has been busy, and how
    long the oldest queued request has waited. ``version`` answering only proved the reader
    thread alive; with every worker stuck the process looked healthy forever (review B1)."""

    def __init__(self, workers: int):
        self.workers = workers
        self._lock = threading.Lock()
        self._busy: dict[int, float] = {}  # task token -> monotonic start
        self._queued: dict[int, float] = {}  # task token -> monotonic enqueue time (in order)
        self._next = 0

    def queue(self) -> int:
        with self._lock:
            self._next += 1
            self._queued[self._next] = time.monotonic()
            return self._next

    def start(self, token: int) -> None:
        with self._lock:
            self._queued.pop(token, None)
            self._busy[token] = time.monotonic()

    def done(self, token: int) -> None:
        with self._lock:
            self._busy.pop(token, None)

    def snapshot(self) -> dict[str, Any]:
        now = time.monotonic()
        with self._lock:
            busy = sorted(_ms(now - t) for t in self._busy.values())
            oldest = next(iter(self._queued.values()), None)
            return {
                "workers": self.workers,
                "busy_ms": busy,
                "queued": len(self._queued),
                "oldest_queued_ms": None if oldest is None else _ms(now - oldest),
            }


def submit(pool: ThreadPoolExecutor, load: Load, task: Any, *args: Any) -> None:
    """Run ``task(*args)`` on the pool, its queueing and running booked in ``load``."""
    token = load.queue()

    def run() -> None:
        load.start(token)
        try:
            task(*args)
        finally:
            load.done(token)

    pool.submit(run)


def run_request(out: Out, rid: int, req: Request, until: float | None) -> None:
    """A worker's request: dropped as ``busy`` when it waited out its deadline in the queue (nobody
    waits for it any more), else announced as started and answered."""
    if until is not None and time.monotonic() > until:
        late = {"class": "busy", "message": "waited out its deadline in the queue"}
        out.send({"id": rid, "err": late, "warnings": []})
        return
    out.send({"id": rid, "started": True})
    answer(out, rid, req)


def warm(pool: ThreadPoolExecutor, load: Load, workers: int) -> None:
    """Every worker builds its instances first: a barrier makes each warm-up task take its own
    thread. Not waited for: the handshake (answered on the reader thread) goes out at once, and
    requests queue behind the warm-up; waiting here held the handshake up to 10 s of chorusd's
    15 s on a loaded machine (review R1)."""
    gate = threading.Barrier(workers, timeout=WARM_WAIT)

    def one() -> None:
        try:
            gate.wait()
        except threading.BrokenBarrierError:
            pass
        handlers.warm()

    for _ in range(workers):
        submit(pool, load, one)


def serve(stdin: TextIO, out: Out, warm_up: bool = True) -> None:
    workers = max(1, WORKERS)
    load = Load(workers)
    with ThreadPoolExecutor(max_workers=workers, thread_name_prefix="extract") as pool:
        if warm_up:
            warm(pool, load, workers)
        for raw in stdin:
            raw = raw.strip()
            if not raw:
                continue
            try:
                obj = json.loads(raw)
                rid, req = parse(obj)
                budget = deadline_ms(obj)
            except json.JSONDecodeError as e:
                # No id to answer to: say so on an id-less line the supervisor logs.
                out.send({"id": None, "err": {"class": "bad_request", "message": f"not JSON: {e}"}, "warnings": []})
                continue
            except ProtocolError as e:
                out.send(
                    {
                        "id": getattr(e, "request_id", None),
                        "err": {"class": e.cls, "message": e.message},
                        "warnings": [],
                    }
                )
                continue
            if isinstance(req, Ping):
                # The liveness lane: answered here, not behind busy workers, with what they do.
                out.send({"id": rid, "ok": load.snapshot(), "warnings": []})
                continue
            if isinstance(req, Version):
                answer(out, rid, req)
                continue
            until = None if budget is None else time.monotonic() + budget / 1000
            submit(pool, load, run_request, out, rid, req, until)


def main() -> None:
    # Keep the protocol channel clean: libraries that print go to stderr.
    real_stdout = sys.stdout
    sys.stdout = sys.stderr
    serve(sys.stdin, Out(real_stdout))


if __name__ == "__main__":
    main()
