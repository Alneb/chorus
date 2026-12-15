"""The sidecar's loop: read request lines from stdin, answer each on stdout, in any order.

Requests run on a small thread pool so a slow resolve (2-3 s) doesn't hold up a search (0.3 s);
each answer carries its request id, and one lock keeps answer lines whole. stdout carries only
protocol lines: anything a library prints goes to stderr, which chorusd logs.

Exit: at end of input (chorusd closed the pipe) after in-flight requests finish. chorusd also kills
the process on a hang (the per-request timeouts live in the Rust supervisor, not here).
"""

from __future__ import annotations

import json
import os
import sys
import threading
from concurrent.futures import ThreadPoolExecutor, wait
from typing import Any, TextIO

from . import handlers
from .protocol import ProtocolError, Request, Version, parse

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


def warm(pool: ThreadPoolExecutor, workers: int) -> None:
    """Every worker builds its instances before the first line is read (so before the handshake
    answers): a barrier makes each warm-up task take its own thread."""
    gate = threading.Barrier(workers, timeout=WARM_WAIT)

    def one() -> None:
        try:
            gate.wait()
        except threading.BrokenBarrierError:
            pass
        handlers.warm()

    wait([pool.submit(one) for _ in range(workers)], timeout=WARM_WAIT)


def serve(stdin: TextIO, out: Out, warm_up: bool = True) -> None:
    workers = max(1, WORKERS)
    with ThreadPoolExecutor(max_workers=workers, thread_name_prefix="extract") as pool:
        if warm_up:
            warm(pool, workers)
        for raw in stdin:
            raw = raw.strip()
            if not raw:
                continue
            try:
                rid, req = parse(json.loads(raw))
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
            if isinstance(req, Version):
                # The liveness lane: answered here, not behind busy workers, so chorusd's ping
                # tells a hung process from a loaded one.
                answer(out, rid, req)
                continue
            pool.submit(answer, out, rid, req)


def main() -> None:
    # Keep the protocol channel clean: libraries that print go to stderr.
    real_stdout = sys.stdout
    sys.stdout = sys.stderr
    serve(sys.stdin, Out(real_stdout))


if __name__ == "__main__":
    main()
