"""The walk's server, spoken to beside the phone: what an administrator does on the web, or somebody on another device."""

from __future__ import annotations

import json
import urllib.request
from urllib.parse import urljoin


class Admin:
    """The administrator, or whoever is named."""

    def __init__(self, port: int, name: str = "owner") -> None:
        self.base = f"http://127.0.0.1:{port}/api/"
        self.key = ""
        admin = name == "owner"
        password = "demo-password" if admin else f"{name}-password"
        who = {"username": name, "password": password, "device_name": "the walk", "kind": "chorus_app", "admin": admin}
        self.key = self.ask("POST", "auth/token", who)["api_key"]

    def ask(self, method: str, path: str, body: dict | None = None) -> dict:
        ask = urllib.request.Request(urljoin(self.base, path), method=method, data=None if body is None else json.dumps(body).encode())
        ask.add_header("Content-Type", "application/json")
        if self.key:
            ask.add_header("Authorization", f"Bearer {self.key}")
        with urllib.request.urlopen(ask, timeout=30) as answer:
            said = answer.read()
        return json.loads(said) if said else {}

    def person(self, name: str, guest: bool = False) -> str:
        """Somebody new, whose password is their name and `-password`; answers their id."""
        return self.ask("POST", "admin/users", {"name": name, "password": f"{name}-password", "guest": guest})["id"]

    def library(self, name: str, path: str, person: str) -> None:
        self.ask("POST", "admin/libraries", {"name": name, "path": path, "person": person})

    def playlist(self, name: str, songs: list[str]) -> None:
        made = self.ask("POST", "playlists", {"name": name})["id"]
        self.ask("POST", f"playlists/{made}/entries", {"recordings": songs})

    def played(self, songs: list[tuple[int, str, str, str]]) -> None:
        """Plays as a scrobbler sends them: when (seconds since 1970), the artist, the song and its album."""
        payload = [{"listened_at": at, "track_metadata": {"artist_name": a, "track_name": t, "release_name": r}} for at, a, t, r in songs]
        self.ask("POST", "../1/submit-listens", {"listen_type": "import", "payload": payload})
