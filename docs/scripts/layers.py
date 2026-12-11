#!/usr/bin/env python3
"""layers.py: measure how much of the API each client layer really reaches [G-112].

The owner (2026-12-11, session 014): "we have the tests to see if the api is shared across the
whole codebase, we need to measure what part the client core actually implements and is then used
by the TUI and the rest of clients". CAPABILITIES.md says, by hand, which feature each layer has;
this script measures it from the code, per API operation:

  API (docs/api/openapi.json)
    → client-core: a function whose body names the route (string literal "api/…", with its method)
    → TUI: that function is referenced from chorus-tui, directly or through other client-core
      functions (a call graph by name; names defined twice are reported, since the graph can't
      tell them apart)
    → web: web/src names the route ("/api/…" or `/api/…${id}`), as the web calls the API itself.

It also says how much client code sits outside client-core: lines of chorus-tui and, of those,
the files that never touch the terminal (ratatui/crossterm), the candidates for client-core [G-225].

Static: reads sources, never builds.

  python3 docs/scripts/layers.py            # print the summary
  python3 docs/scripts/layers.py --write    # also regenerate docs/LAYERS.md (the per-operation table)
"""

from __future__ import annotations

import json
import re
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CORE = ROOT / "crates/chorus-client-core/src"
TUI = ROOT / "crates/chorus-tui/src"
WEB = ROOT / "web/src"
OUT = ROOT / "docs/LAYERS.md"
METHODS = ("get", "post", "put", "patch", "delete")

FN_RE = re.compile(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+([a-z_][a-z0-9_]*)")
ROUTE_RE = re.compile(r'"(/?api/[^"?]*)')
WEB_ROUTE_RE = re.compile(r"""['"`](/api/[^'"`?]*)""")
# `impl Api {`, `impl Reads for Mirror {`, `impl<T> Foo<T> {`: the type methods belong to.
IMPL_RE = re.compile(r"^impl(?:<[^>]*>)?\s+(?:[\w:]+(?:<[^>]*>)?\s+for\s+)?(?:[\w:]+::)?(\w+)")
# Receivers whose type is known by shape: `client.api()` is an `Api`, `client.reads()` the `Mirror`.
RECEIVERS = {"api()": "Api", "api": "Api", "reads()": "Mirror", "mirror": "Mirror", "library": "Library", "client": "Client"}
# The method a statement uses: `Method::PUT`, `.post(`, `self.get(` (the helper is a GET).
METHOD_RE = re.compile(r"Method::([A-Z]+)|\.(get|post|put|patch|delete)\(")


@dataclass
class Fn:
    name: str
    file: str
    public: bool
    test: bool
    # The `impl` type it is a method of, else its module (the file stem): `Api`, `explore`.
    owner: str = ""
    body: str = ""

    @property
    def key(self) -> str:
        return f"{self.owner}::{self.name}"


@dataclass
class Op:
    method: str
    path: str
    op_id: str
    core: list[str] = field(default_factory=list)
    tui: bool = False
    tui_maybe: bool = False
    web: bool = False


def norm(path: str) -> list[str]:
    """Segments, every placeholder (`{id}`, `${x}`, `{}`) as `*`."""
    path = path.lstrip("/")
    segs = [s for s in path.split("/") if s != ""]
    return ["*" if ("{" in s or "$" in s) else s for s in segs]


def matches(template: list[str], called: list[str]) -> bool:
    """A called path fits an operation; a trailing `*` in the call may stand for several segments
    (`format!("api/ratings/{}", target.path())`)."""
    if len(called) == len(template):
        return all(c == "*" or t == "*" or c == t for t, c in zip(template, called))
    if called and called[-1] == "*" and len(called) < len(template):
        head = called[:-1]
        return all(c == "*" or t == "*" or c == t for t, c in zip(template, head))
    return False


def rust_fns(root: Path) -> list[Fn]:
    """Every fn in a tree, with its body (the lines up to the next fn). `#[cfg(test)]` modules and
    `tests/` are marked as tests."""
    fns: list[Fn] = []
    for path in sorted(root.rglob("*.rs")):
        lines = path.read_text().splitlines()
        in_test = False
        cur: Fn | None = None
        module = "lib" if path.stem == "mod" else path.stem
        owner = module
        for line in lines:
            if line.startswith("#[cfg(test)]"):
                in_test = True
            im = IMPL_RE.match(line)
            if im:
                owner = im.group(1)
            elif line.startswith("}"):
                owner = module
            m = FN_RE.match(line)
            if m:
                cur = Fn(m.group(1), str(path.relative_to(ROOT)), line.lstrip().startswith("pub"), in_test, owner)
                fns.append(cur)
            if cur is not None:
                cur.body += line + "\n"
    return fns


def routes_in(body: str) -> list[tuple[str, list[str]]]:
    """(method, path) for each route literal in a body. The method is the closest one named before
    it on the same line or the two before; a literal bound first (`let path = format!(…)`) takes
    the first one named in the next three lines; else GET (`self.get`)."""
    out = []
    lines = body.splitlines()
    for i, line in enumerate(lines):
        if line.lstrip().startswith("//"):
            continue
        for m in ROUTE_RE.finditer(line):
            before = METHOD_RE.findall("\n".join(lines[max(0, i - 2) : i] + [line[: m.start()]]))
            after = METHOD_RE.findall("\n".join([line[m.end() :]] + lines[i + 1 : i + 4]))
            bound = re.match(r"\s*let\s+\w+\s*=", line) is not None
            pick = after[0] if bound and after else (before[-1] if before else None)
            method = (pick[0] or pick[1]).upper() if pick else "GET"
            out.append((method, norm(m.group(1))))
    return out


def load_ops() -> list[Op]:
    spec = json.loads((ROOT / "docs/api/openapi.json").read_text())
    ops = []
    for path, item in spec["paths"].items():
        for method in METHODS:
            if method in item:
                ops.append(Op(method.upper(), path, item[method].get("operationId", "?")))
    return ops


def edges(text: str, owner: str, module: str, by_name: dict[str, list[Fn]], keys: set[str]) -> tuple[set[str], set[str]]:
    """The functions a body calls: (resolved, ambiguous). Resolved: `self.f(`/`Self::f(` in its
    own type, `Type::f(` / `module::f(`, a bare `f(` in its module, a receiver of known type
    (`.api().f(`), or a name defined once. Ambiguous: `.f(` on an unknown receiver with several
    definitions of `f`."""
    sure: set[str] = set()
    maybe: set[str] = set()
    for m in CALL_RE.finditer(text):
        recv, path_owner, name = m.group(1), m.group(2), m.group(3)
        if name not in by_name:
            continue
        cands = [f.key for f in by_name[name]]
        if path_owner:
            want = owner if path_owner == "Self" else path_owner.split("::")[-1]
            sure.update(k for k in cands if k == f"{want}::{name}")
        elif recv is not None:
            known = "self" if recv.endswith("self") else next((t for r, t in RECEIVERS.items() if recv.endswith(r)), None)
            want = owner if known == "self" else known
            if want and f"{want}::{name}" in keys:
                sure.add(f"{want}::{name}")
            elif len(cands) == 1:
                sure.update(cands)
            else:
                maybe.update(cands)
        else:
            sure.update(k for k in cands if k == f"{module}::{name}")
    return sure, maybe - sure


# `recv.f(`, `Path::f(`, bare `f(`; turbofish allowed.
CALL_RE = re.compile(r"(?:([\w.()]*?)\.|\b([A-Z]\w*|[a-z_]\w*(?:::\w+)*)::|(?<![\w.:]))([a-z_]\w*)(?:::<[^>]*>)?\(")


def reachable_from_tui(core: list[Fn], certain: bool) -> tuple[set[str], set[str]]:
    """Client-core functions (`Owner::name`) the TUI reaches, transitively. `certain` follows only
    resolved calls (a lower bound); otherwise ambiguous ones too (an upper bound). Also returns the
    ambiguous names (several definitions)."""
    live = [f for f in core if not f.test]
    by_name: dict[str, list[Fn]] = {}
    for f in live:
        by_name.setdefault(f.name, []).append(f)
    keys = {f.key for f in live}
    by_key = {f.key: f for f in live}
    seen: set[str] = set()
    for p in TUI.rglob("*.rs"):
        sure, maybe = edges(p.read_text(), "", "", by_name, keys)
        seen |= sure if certain else sure | maybe
    todo = list(seen)
    while todo:
        f = by_key.get(todo.pop())
        if f is None:
            continue
        sure, maybe = edges(f.body, f.owner, Path(f.file).stem, by_name, keys)
        for k in (sure if certain else sure | maybe) - seen:
            seen.add(k)
            todo.append(k)
    ambiguous = {n for n, fs in by_name.items() if len(fs) > 1}
    return seen, ambiguous


def measure() -> tuple[list[Op], dict]:
    ops = load_ops()
    core = rust_fns(CORE)
    for f in core:
        if f.test:
            continue
        for method, segs in routes_in(f.body):
            for op in ops:
                if op.method == method and matches(norm(op.path), segs) and f.key not in op.core:
                    op.core.append(f.key)
    tui_seen, dupes = reachable_from_tui(core, certain=True)
    tui_upper, _ = reachable_from_tui(core, certain=False)
    for op in ops:
        op.tui = any(n in tui_seen for n in op.core)
        op.tui_maybe = not op.tui and any(n in tui_upper for n in op.core)
    web_routes = []
    for p in list(WEB.rglob("*.ts")) + list(WEB.rglob("*.svelte")):
        web_routes += [norm(m.group(1)) for m in WEB_ROUTE_RE.finditer(p.read_text())]
    for op in ops:
        op.web = any(matches(norm(op.path), r) for r in web_routes)
    # Streams and covers are fetched through the signed URLs the server hands out
    # (`stream_url`, `cover_url`), not by a route literal: client-core's player and cover store.
    for op in ops:
        if op.path.startswith(("/stream/", "/cover/")):
            op.core.append("(signed URL)")

    public = [f for f in core if f.public and not f.test]
    tui_files = sorted(TUI.rglob("*.rs"))
    tui_lines = {str(p.relative_to(ROOT)): len(p.read_text().splitlines()) for p in tui_files}
    no_term = [
        str(p.relative_to(ROOT))
        for p in tui_files
        if not re.search(r"\b(ratatui|crossterm)\b", p.read_text())
    ]
    core_lines = sum(len(p.read_text().splitlines()) for p in CORE.rglob("*.rs"))
    stats = {
        "ops": len(ops),
        "core": sum(1 for o in ops if o.core),
        "tui": sum(1 for o in ops if o.tui),
        "tui_upper": sum(1 for o in ops if o.tui or o.tui_maybe),
        "core_pub_tui_upper": len({f.key for f in public if f.key in tui_upper}),
        "web": sum(1 for o in ops if o.web),
        "core_pub": len({f.key for f in public}),
        "core_pub_tui": len({f.key for f in public if f.key in tui_seen}),
        "dupes": sorted(dupes),
        "core_lines": core_lines,
        "tui_lines": sum(tui_lines.values()),
        "tui_no_term": no_term,
        "tui_no_term_lines": sum(tui_lines[f] for f in no_term),
    }
    return ops, stats


def pct(a: int, b: int) -> str:
    return f"{a} of {b} ({100 * a / b:.0f} %)" if b else "0"


def summary(s: dict) -> list[str]:
    return [
        f"- API operations: **{s['ops']}**",
        f"- called by client-core: **{pct(s['core'], s['ops'])}**",
        f"- reached from the TUI (through client-core): **{pct(s['tui'], s['ops'])}** certain, "
        f"at most {s['tui_upper']} counting ambiguous names",
        f"- called by the web: **{pct(s['web'], s['ops'])}**",
        f"- client-core public functions the TUI reaches: **{pct(s['core_pub_tui'], s['core_pub'])}** "
        f"certain, at most {s['core_pub_tui_upper']}",
        f"- client code: client-core {s['core_lines']:,} lines, chorus-tui {s['tui_lines']:,} lines; "
        f"TUI files that never touch the terminal: {len(s['tui_no_term'])} "
        f"({s['tui_no_term_lines']:,} lines: {', '.join(Path(f).name for f in s['tui_no_term'])}), "
        "the first candidates for client-core [G-225]",
        f"- ambiguous names ({len(s['dupes'])}: defined twice in client-core, or also in chorus-tui; "
        "the call graph can't tell them apart, so they only count toward the upper bounds; "
        "a TUI cell `maybe` is reached only through one of them)",
    ]


def render(ops: list[Op], s: dict) -> str:
    yes = lambda b: "yes" if b else "—"
    tui = lambda o: "yes" if o.tui else ("maybe" if o.tui_maybe else "—")
    rows = [
        f"| `{o.method} {o.path}` | `{o.op_id}` | {', '.join(f'`{n}`' for n in o.core) or '—'} | {tui(o)} | {yes(o.web)} |"
        for o in sorted(ops, key=lambda o: (o.path, o.method))
    ]
    return "\n".join(
        [
            "# Layers: which API operations each client reaches",
            "",
            "_Generated by `docs/scripts/layers.py --write`; do not edit by hand. The hand-written",
            "feature matrix is [design/CAPABILITIES.md](design/CAPABILITIES.md); this one is measured",
            "from the code (owner, session 014: \"measure what part the client core actually implements",
            "and is then used by the TUI and the rest of clients\")._",
            "",
            "## Summary",
            *summary(s),
            "",
            "How it is measured: a client-core function *calls* an operation when its body holds the route",
            "literal with the matching method; the TUI *reaches* it when chorus-tui names that function, or",
            "a client-core function that (transitively) names it. The web calls the API directly from",
            "`web/src`. Subsonic is a separate protocol and is not in this table.",
            "",
            "## Per operation",
            "| Operation | operationId | client-core | TUI | Web |",
            "|---|---|---|---|---|",
            *rows,
            "",
        ]
    )


def main() -> int:
    ops, stats = measure()
    print("\n".join(summary(stats)))
    if "--write" in sys.argv:
        OUT.write_text(render(ops, stats))
        print(f"wrote {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
