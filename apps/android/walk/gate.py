"""A login page in front of a server, as Authelia stands before one: whoever lacks its cookie gets the page."""

from __future__ import annotations

import http.client
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, quote, urlsplit

PAGE = """<!doctype html><meta name=viewport content="width=device-width"><title>Gate</title>
<h1>The gate</h1><form method=post action="/the-gate?to={to}"><button style="font-size:24px;padding:24px">Open the gate</button></form>"""
HOP = {"connection", "transfer-encoding", "keep-alive", "te", "upgrade"}


class Gate:
    """In front of `port` of this computer, while it is entered."""

    def __init__(self, port: int) -> None:
        self.behind = port
        self.remembers = 1
        # As Authelia: another address (here, another path) with an API that asks for a password, then a code.
        self.authelia = False
        gate = self

        class Door(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_: object) -> None:
                pass

            def answer(self) -> None:
                body = self.rfile.read(int(self.headers.get("content-length") or 0))
                at = urlsplit(self.path)
                if gate.authelia and at.path.startswith("/auth/api/"):
                    self.login(at.path.removeprefix("/auth/api/"), json.loads(body or b"{}"))
                elif at.path == "/the-gate" and self.command == "POST":
                    self.say(303, b"", ("location", parse_qs(at.query)["to"][0]), ("set-cookie", f"gate={gate.remembers}; Path=/; HttpOnly"))
                elif f"gate={gate.remembers}" not in (self.headers.get("cookie") or "").split("; "):
                    if gate.authelia and self.headers.get("sec-fetch-mode"):
                        here = f"http://{self.headers['host']}"
                        self.say(302, b"", ("location", f"{here}/auth/?rd={quote(here + self.path, safe='')}&rm=GET"))
                        return
                    self.say(200, PAGE.format(to=quote(self.path, safe="")).encode(), ("content-type", "text/html"))
                else:
                    self.through(body)

            def login(self, path: str, asked: dict[str, str]) -> None:
                """The few answers of Authelia's API that a login with a one-time code needs."""
                half = "half=1" in (self.headers.get("cookie") or "").split("; ")
                good = {
                    "firstfactor": asked.get("username") == "owner" and asked.get("password") == "gate-password",
                    "secondfactor/totp": half and asked.get("token") == "123456",
                }
                data: dict[str, object] | None = {
                    "state": {"authentication_level": int(half), "factor_knowledge": half},
                    "user/info": {"method": "totp", "has_totp": True, "has_webauthn": False},
                    "configuration": {"available_methods": ["totp"]},
                }.get(path)
                cookie = []
                if good.get(path):
                    cookie = [("set-cookie", "half=1; Path=/" if path == "firstfactor" else f"gate={gate.remembers}; Path=/; HttpOnly")]
                    data = {"redirect": asked["targetURL"]} if path == "secondfactor/totp" else {}
                answer = {"status": "KO", "message": "no"} if data is None else {"status": "OK", "data": data}
                self.say(401 if data is None else 200, json.dumps(answer).encode(), ("content-type", "application/json"), *cookie)

            def say(self, status: int, body: bytes, *headers: tuple[str, str]) -> None:
                self.send_response(status)
                for name, value in (*headers, ("content-length", str(len(body)))):
                    self.send_header(name, value)
                self.end_headers()
                self.wfile.write(body)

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
        """Whoever was let in must sign in again."""
        self.remembers += 1

    def __enter__(self) -> Gate:
        threading.Thread(target=self.http.serve_forever, daemon=True).start()
        return self

    def __exit__(self, *_: object) -> None:
        self.http.shutdown()
        self.http.server_close()
