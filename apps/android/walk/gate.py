"""A login page in front of a server, as Authelia stands before one: whoever lacks its token gets the page."""

from __future__ import annotations

import http.client
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PAGE = b"<!doctype html><title>Gate</title><h1>The gate</h1>"
HOP = {"connection", "transfer-encoding", "keep-alive", "te", "upgrade"}


class Gate:
    """In front of `port` of this computer, while it is entered."""

    def __init__(self, port: int) -> None:
        self.behind = port
        self.remembers = 1
        gate = self

        class Door(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_: object) -> None:
                pass

            def answer(self) -> None:
                body = self.rfile.read(int(self.headers.get("content-length") or 0))
                if self.headers.get("x-gate") != str(gate.remembers):
                    self.send_response(200)
                    self.send_header("content-type", "text/html")
                    self.send_header("content-length", str(len(PAGE)))
                    self.end_headers()
                    self.wfile.write(PAGE)
                else:
                    self.through(body)

            def through(self, body: bytes) -> None:
                server = http.client.HTTPConnection("127.0.0.1", gate.behind, timeout=60)
                try:
                    server.request(self.command, self.path, body, {k: v for k, v in self.headers.items() if k.lower() not in HOP})
                    got = server.getresponse()
                    self.send_response(got.status)
                    for name, value in got.getheaders():
                        if name.lower() not in HOP:
                            self.send_header(name, value)
                    if got.getheader("content-length") is None:
                        self.send_header("connection", "close")
                        self.close_connection = True
                    self.end_headers()
                    while part := got.read(65536):
                        self.wfile.write(part)
                finally:
                    server.close()

            do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_HEAD = answer

        self.http = ThreadingHTTPServer(("127.0.0.1", 0), Door)
        self.http.daemon_threads = True
        self.port = self.http.server_port

    def forgets(self) -> None:
        """The token of before opens it no longer."""
        self.remembers += 1

    def __enter__(self) -> Gate:
        threading.Thread(target=self.http.serve_forever, daemon=True).start()
        return self

    def __exit__(self, *_: object) -> None:
        self.http.shutdown()
        self.http.server_close()
