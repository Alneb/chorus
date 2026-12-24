#!/usr/bin/env python3
"""drift.py: do the schema, the API, the web, the tests and the documents still agree?

    python3 docs/scripts/drift.py --check   # the gate: fails on a disagreement or a stale page
    python3 docs/scripts/drift.py --write   # write docs/reports/STATUS.md

The other checks compare two things each (the OpenAPI document with the code, the enums with the
schema's CHECKs, client-core with the API). This one asks what none of them did (owner, 2026-12-16:
"has it drifted?"):

* a table or column the code never uses, unless it is listed here with its gap;
* an operation the web never calls, unless it is listed here with the reason;
* the capability matrix's Web column against what the web calls;
* a link between the documents that leads nowhere;
* an operation no test reaches (counted; debt.py keeps the number from rising).

It reads text, so a name built at run time is not seen; the lists below say so where it matters.
"""

from __future__ import annotations

import argparse
import json
import re
import sqlite3
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PAGE = ROOT / "docs" / "reports" / "STATUS.md"

# Tables the schema keeps ready and the code doesn't fill yet, with the gap that will.
RESERVED_TABLES = {
    "label": "G-057", "release_label": "G-057", "series": "G-057", "release_group_series": "G-057",
    "work": "G-019",
    "release_video": "G-057", "mb_redirect": "G-443",
}
# Tables whose statements take the name from a list or a trigger: in use, though no statement spells them.
BY_NAME = {"release_image", "release_group_image", "artist_image", "retired_uid"}
# Columns nothing names, in tables that are used.
RESERVED_COLUMNS = {
    "copy.stream_index": "G-060", "file.content_hash": "G-443", "library_root.scan_rules": "G-443",
    "medium.disc_id": "G-443", "work_alias.locale": "G-019",
    "external_id.label_id": "G-057", "external_id.series_id": "G-057",
}
# Operations the web doesn't call, and why.
NOT_WEB = {
    **dict.fromkeys(["device_start", "device_token", "oidc_device_exchange", "token", "device_sign_out"],
                    "the apps' own sign-in and sign-out"),
    **dict.fromkeys(["cover", "found_cover", "artist_image", "playlist_cover", "stream", "stream_copy"], "a signed address inside an answer"),
    **dict.fromkeys(["oidc_login", "oidc_callback"], "a link the browser follows"),
    **dict.fromkeys(["device_approve", "device_deny"], "Pair.svelte chooses between the two paths"),
    **dict.fromkeys(["snapshot_artists", "snapshot_recording_copies", "snapshot_recordings", "snapshot_release_groups",
                     "snapshot_releases", "sync_sums", "tell_kept", "genre_index"], "the apps' offline copy of the library"),
    **dict.fromkeys(["get_review", "decide_review"], "Tidy up reads the list and decides in batches"),
    "copy_pins": "a song's page carries its own pin", "list_release_groups": "the grids read the albums list",
    "random_tracks": "the web shuffles the whole library itself",
    "mix_around": "apps from before the radio ask for it",
    "track_ids": "a song played by itself goes on as a radio; pages from before that ask for it",
    "track_look_up": "YouTube's answers are closed to other sites' pages; the server streams to the browser",
    "discover_providers": "the Server page reads it inside the admins' status",
    "events": "the event socket", "batch": "api/patient.ts sends it by its path",
}
# Operations the web should call and doesn't, with their gap.
WEB_LATER: dict[str, str] = {}


# Tested through an address put together in the test, which a search for the path doesn't see.
TESTED = {"sink_enable", "sink_disable", "sink_retry", "undo_playlist_edit", "undo_tag_write_files"}


def read(*globs: str) -> str:
    return "\n".join(p.read_text(errors="ignore") for g in globs for p in sorted(ROOT.glob(g))
                     if "node_modules" not in p.parts and p.name != "schema.ts")


def production(text: str) -> str:
    """Without the test modules at a file's end."""
    return re.sub(r"#\[cfg\(test\)\]\s*(?:pub(?:\(\w+\))? )?mod \w+ \{.*?(?=\n\}\n|\Z)", "", text, flags=re.S)


def gaps() -> dict[str, str]:
    rows = (line.split("|") for line in (ROOT / "docs/GAPS.md").read_text().splitlines())
    return {r[1].strip(): r[2].strip() for r in rows if len(r) > 6 and re.fullmatch(r"\s*G-\d+\s*", r[1])}


def schema() -> tuple[dict[str, tuple[bool, bool]], list[str]]:
    """Each table, whether the code writes it and reads it; the columns no code names."""
    db = sqlite3.connect(":memory:")
    for f in sorted((ROOT / "crates/chorus-store/migrations").glob("*.sql")):
        db.executescript(f.read_text())
    code = "\n".join(production(p.read_text(errors="ignore")) for p in sorted(ROOT.glob("crates/*/src/**/*.rs"))
                     if not p.name.endswith("tests.rs"))
    names = [n for (n,) in db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY 1")
             if not n.startswith(("sqlite_", "_sqlx")) and "_fts" not in n]
    triggers = " ".join(s for (s,) in db.execute("SELECT sql FROM sqlite_master WHERE type='trigger'"))
    # Each in one pass: looking through the whole code for every name took a minute.
    words = set(re.findall(r"\w+", code))
    written = {t.lower() for t in re.findall(r'\b(?:INTO|UPDATE OR \w+|UPDATE)\s+"?(\w+)', code + triggers, re.I)}
    read = {t.lower() for t in re.findall(r'\b(?:FROM|JOIN)\s+"?(\w+)', code, re.I)}
    tables, unnamed = {}, []
    for t in names:
        tables[t] = (t.lower() in written or t in BY_NAME, t.lower() in read or t in BY_NAME)
        unnamed += [f"{t}.{c[1]}" for c in db.execute(f'PRAGMA table_info("{t}")') if c[1] not in words]
    return tables, unnamed


def operations() -> list[tuple[str, str, str, str]]:
    spec = json.loads((ROOT / "docs/api/openapi.json").read_text())
    return [(o["operationId"], m.upper(), p, (o.get("tags") or ["other"])[0])
            for p, item in spec["paths"].items() for m, o in item.items() if isinstance(o, dict) and "operationId" in o]


def called_by_web(ops) -> set[str]:
    text = read("web/src/**/*.ts", "web/src/**/*.svelte")
    return {op for op, m, p, _ in ops if re.search(m + r"\(\s*[\"'`]" + re.escape(p) + r"[\"'`]", text)}


def untested(ops) -> list[str]:
    """Operations that no test file names by path and that client-core's sweep doesn't answer with a 2xx."""
    tests = read("crates/*/tests/**/*.rs") + "\n".join(
        p.read_text(errors="ignore") for p in sorted(ROOT.glob("crates/chorus-api/src/**/*.rs")) if p.name.endswith("tests.rs"))
    sweep = (ROOT / "crates/chorus-client-core/tests/it/layers.rs").read_text()
    excused = set(re.findall(r'^    \("(\w+)", "', sweep, re.M))
    out = []
    for op, _, p, _ in ops:
        path = "".join(r"[^\"/?]+" if s.startswith("{") else re.escape(s) for s in re.split(r"(\{[^}]+\})", p))
        if op in excused - TESTED and not re.search(path + r"(?![\w/-])", tests):
            out.append(op)
    return out


def matrix_rows() -> list[tuple[str, list[str], str]]:
    """The capability matrix's features: name, operations, Web cell."""
    matrix = (ROOT / "docs/design/CAPABILITIES.md").read_text().split("## The matrix", 1)[-1]
    rows = []
    for line in matrix.splitlines():
        c = [x.strip() for x in line.split("|")]
        if len(c) == 9 and not line.startswith(("| Feature", "|---")):
            rows.append((c[1], c[2].split("`")[1::2], c[6]))
    return rows


def broken_links() -> list[str]:
    """Relative links of the documents that lead nowhere."""
    out = []
    for f in [ROOT / "README.md", *sorted((ROOT / "docs").rglob("*.md"))]:
        rel = f.relative_to(ROOT)
        if "node_modules" in f.parts or rel.parts[:2] == ("docs", "memory"):
            continue
        for link in re.findall(r"\]\(([^)\s]+)\)", re.sub(r"`[^`\n]*`", "", f.read_text())):
            path = link.split("#")[0]
            if path and not re.match(r"[a-z]+:|/", path) and not (f.parent / path).exists():
                out.append(f"docs: {rel} links {link}, which doesn't exist")
    return out


def look() -> tuple[str, list[str]]:
    problems = broken_links()
    state = gaps()
    tables, unnamed = schema()
    idle = {t for t, (w, r) in tables.items() if not (w and r)}
    for t in sorted(idle - RESERVED_TABLES.keys()):
        w, r = tables[t]
        problems.append(f"schema: table {t} is {'never written' if not w else 'never read'}: use it, or list it with its gap")
    for t in sorted(RESERVED_TABLES.keys() - idle):
        problems.append(f"schema: table {t} is in use (or gone): take it off RESERVED_TABLES")
    columns = [c for c in unnamed if c.split(".")[0] not in RESERVED_TABLES]
    for c in sorted(set(columns) - RESERVED_COLUMNS.keys()):
        problems.append(f"schema: no code names column {c}: use it, or list it with its gap")
    for c in sorted(RESERVED_COLUMNS.keys() - set(columns)):
        problems.append(f"schema: column {c} is in use (or gone): take it off RESERVED_COLUMNS")
    for what, gap in {**RESERVED_TABLES, **RESERVED_COLUMNS, **WEB_LATER}.items():
        if state.get(gap) not in ("missing", "partial"):
            problems.append(f"lists: {what} waits for {gap}, which is {state.get(gap, 'not registered')}")

    ops = operations()
    web = called_by_web(ops)
    excused = NOT_WEB.keys() | WEB_LATER.keys()
    for op, m, p, _ in ops:
        if op in web and op in excused:
            problems.append(f"web: {op} is called now: take it off the script's list")
        if op not in web and op not in excused:
            problems.append(f"web: nothing calls {op} ({m} {p}): build it, or list it with its reason or gap")
    for name, its, cell in matrix_rows():
        used = [op for op in its if op in web]
        if used and cell == "—":
            problems.append(f"matrix: “{name}”: the web calls {used[0]}, and CAPABILITIES.md's Web column says it has nothing")
        if its and not used and not set(its) & NOT_WEB.keys() and cell != "—" and not cell.startswith("n/a"):
            problems.append(f"matrix: “{name}”: CAPABILITIES.md names a web page, and the web calls none of its operations")
    bare = untested(ops)

    tags: dict[str, list[str]] = {}
    for op, _, _, tag in ops:
        tags.setdefault(tag, []).append(op)
    page = ["# Status: the schema, the API and what uses them (generated)", "",
            "Generated by `docs/scripts/drift.py --write`; do not edit by hand. The gate fails when this page or",
            "what it compares disagrees. What is missing is in [GAPS.md](../GAPS.md), the debt in [DEBT.md](DEBT.md).", "",
            "## Schema", "",
            f"{len(list((ROOT / 'crates/chorus-store/migrations').glob('*.sql')))} migrations, {len(tables)} tables, "
            f"{len(tables) - len(idle)} in use.", "", "| Kept ready, not in use | Waits for |", "|---|---|"]
    page += [f"| `{t}` | {g} |" for t, g in sorted({**RESERVED_TABLES, **RESERVED_COLUMNS}.items())]
    page += ["", "## API", "", f"{len(ops)} operations.", "",
             "| Area | Operations | The web calls | Needs no page | Not in the web yet | No test reaches |", "|---|---:|---:|---:|---:|---:|"]
    for tag, names in sorted(tags.items()):
        fine = [o for o in names if o in NOT_WEB]
        left = [o for o in names if o in WEB_LATER]
        page.append(f"| {tag} | {len(names)} | {sum(o in web for o in names)} | {len(fine)} | {len(left)} | {sum(o in bare for o in names)} |")
    page += ["", "Not in the web yet:", ""]
    page += [f"- `{op}` ({m} {p}): {WEB_LATER[op]}" for op, m, p, _ in ops if op in WEB_LATER]
    page += ["", "Operations no test reaches:", ""] + [f"- `{op}`" for op in bare]
    return "\n".join(page) + "\n", problems


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    how = ap.add_mutually_exclusive_group(required=True)
    how.add_argument("--check", action="store_true")
    how.add_argument("--write", action="store_true")
    write = ap.parse_args().write
    page, problems = look()
    if write:
        PAGE.write_text(page)
    elif not PAGE.exists() or PAGE.read_text() != page:
        problems.append("docs/reports/STATUS.md is stale: python3 docs/scripts/drift.py --write")
    for p in problems:
        print(f"drift: {p}")
    print(f"drift: {len(problems)} problem(s)")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
