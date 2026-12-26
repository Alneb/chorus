"""rustscan.py: a light static scan of Rust sources, shared by the measurement scripts.

No parser and no build: a line scanner with a small lexer (strings, chars, comments) that is
enough to find each `fn`, its owner (`impl` type, else the module), its exact body (brace depth),
and the calls in that body, resolved by name, owner and receiver. Used by debt.py and what it runs. A real parser (syn, rust-analyzer) would
be exact; this stays dependency-free and fast, and the scripts report what it can't resolve.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field
from functools import lru_cache
from pathlib import Path
from typing import Callable

ROOT = Path(__file__).resolve().parents[2]

FN_RE = re.compile(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+\"C\"\s+)?fn\s+([a-z_][a-z0-9_]*)")
IMPL_RE = re.compile(r"^\s*impl(?:<[^>]*>)?\s+(?:[\w:]+(?:<[^>]*>)?\s+for\s+)?(?:[\w:]+::)?(\w+)")
ITEM_RE = re.compile(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:struct|enum|type|trait|const|static)\s+([A-Za-z_]\w*)")
# `recv.f(`, `Path::f(`, bare `f(`; turbofish allowed.
CALL_RE = re.compile(r"(?:([\w.()]*?)\.|\b([A-Z]\w*|[a-z_]\w*(?:::\w+)*)::|(?<![\w.:]))([a-z_]\w*)(?:::<[^>]*>)?\(")
FIELD_RE = re.compile(r"\bself\.([a-z_]\w*)\b(?!\s*(?:::<[^>]*>)?\()")
# Receivers whose type the scan can name (`.api().f(` is an `Api` method).
RECEIVERS = {"api()": "Api", "api": "Api", "reads()": "Mirror", "mirror": "Mirror", "library": "Library", "client": "Client"}


@dataclass
class Fn:
    name: str
    file: str
    public: bool
    test: bool
    # The `impl` type it is a method of, else its module (the file stem): `Api`, `explore`.
    owner: str = ""
    body: str = ""
    start: int = 0  # 1-based line of the signature
    end: int = 0  # 1-based line of the closing brace (or the `;` of a declaration)

    @property
    def key(self) -> str:
        return f"{self.owner}::{self.name}"

    @property
    def lines(self) -> int:
        return self.end - self.start + 1


@dataclass
class Item:
    """A type, trait, const or static declared at any depth of a file."""

    name: str
    line: int


@dataclass
class FileScan:
    path: Path
    lines: int
    fns: list[Fn] = field(default_factory=list)
    items: list[Item] = field(default_factory=list)


def module_of(path: Path) -> str:
    return path.parent.name if path.stem in ("mod", "lib", "main") else path.stem


# Where a comment, a string or a char may start; all else is copied as it is.
OPENS = re.compile(r"[/\"']|b?r#*\"")
RAW_RE = re.compile(r'b?r(#*)"')
CHAR_RE = re.compile(r"'(?:\\.|\\u\{[0-9a-fA-F]+\}|[^'\\])'")


def code_only(line: str, state: dict) -> str:
    """The line with string/char literals blanked and comments removed, so braces count true.
    `state["block"]` carries an open `/* */` across lines, `state["raw"]` an open string."""
    out = []
    i, n = 0, len(line)
    while i < n:
        if state.get("block"):
            j = line.find("*/", i)
            if j < 0:
                return "".join(out)
            state["block"] = False
            i = j + 2
            continue
        if state.get("raw") is not None:
            j = line.find(state["raw"], i)
            if j < 0:
                return "".join(out)
            i = j + len(state["raw"])
            state["raw"] = None
            out.append('""')
            continue
        found = OPENS.search(line, i)
        if found is None:
            out.append(line[i:])
            break
        if found.start() > i:
            out.append(line[i:found.start()])
            i = found.start()
        c = line[i]
        if line.startswith("//", i):
            break
        if line.startswith("/*", i):
            state["block"] = True
            i += 2
            continue
        m = RAW_RE.match(line, i)
        if m and (i == 0 or not (line[i - 1].isalnum() or line[i - 1] == "_")):
            state["raw"] = '"' + m.group(1)
            i += len(m.group(0))
            continue
        if c == '"':
            j = i + 1
            while j < n and line[j] != '"':
                j += 2 if line[j] == "\\" else 1
            if j >= n:  # a plain string spanning lines
                state["raw"] = '"'
                return "".join(out)
            out.append('""')
            i = j + 1
            continue
        if c == "'":
            m = CHAR_RE.match(line, i)
            if m:  # a char literal; otherwise a lifetime
                out.append("' '")
                i += len(m.group(0))
                continue
        out.append(c)
        i += 1
    return "".join(out)


def scan_file(path: Path) -> FileScan:
    """Every fn with its owner, exact body and line span, plus the file's declared items.
    `#[cfg(test)]` and `#[cfg(any(test, …))]` items (and everything under `tests/`) are marked as tests. Read once a run: don't change it."""
    return scan_text(path, path.read_text())


@lru_cache(maxsize=None)
def scan_text(path: Path, text: str) -> FileScan:
    raw = text.splitlines()
    # a file outside the repo (the self-tests' samples, in a fresh clone with no target/) is not a test file
    rel = str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else path.name
    module = module_of(path)
    scan = FileScan(path, len(raw))
    state: dict = {}
    depth = 0
    test_depth: int | None = 0 if "/tests/" in f"/{rel}" else None
    pending_test = False
    impls: list[tuple[int, str]] = []  # (depth the impl body opens at, type)
    open_fns: list[tuple[int, Fn]] = []  # (depth the body opens at, fn)
    pending_fn: Fn | None = None
    pending_impl: str | None = None
    for no, line in enumerate(raw, 1):
        code = code_only(line, state)
        stripped = code.strip()
        if stripped.startswith(("#[cfg(test)]", "#[cfg(any(test,")):
            pending_test = True
        im = IMPL_RE.match(code)
        if im:
            pending_impl = im.group(1)
        m = FN_RE.match(code)
        if m:
            owner = impls[-1][1] if impls else module
            f = Fn(m.group(1), rel, stripped.startswith("pub"), test_depth is not None or pending_test, owner, "", no, no)
            scan.fns.append(f)
            pending_fn = f
        it = ITEM_RE.match(code)
        if it:
            scan.items.append(Item(it.group(1), no))
        for _, f in open_fns:
            f.body += line + "\n"
        if pending_fn is not None and not any(f is pending_fn for _, f in open_fns):
            pending_fn.body += line + "\n"
        for ch in code:
            if ch == "{":
                depth += 1
                if pending_test:  # the attributed item (mod, impl or fn) is test code to its end
                    if test_depth is None:
                        test_depth = depth
                    pending_test = False
                if pending_fn is not None:
                    open_fns.append((depth, pending_fn))
                    pending_fn = None
                elif pending_impl is not None:
                    impls.append((depth, pending_impl))
                    pending_impl = None
            elif ch == "}":
                if open_fns and open_fns[-1][0] == depth:
                    open_fns.pop()[1].end = no
                if impls and impls[-1][0] == depth:
                    impls.pop()
                if test_depth is not None and test_depth == depth and "/tests/" not in f"/{rel}":
                    test_depth = None
                depth -= 1
            elif ch == ";" and pending_fn is not None and depth >= 0:
                # A declaration without a body (a trait method): it ends here.
                pending_fn.end = no
                pending_fn = None
        if pending_test and stripped and not stripped.startswith("#") and "{" not in code:
            # `#[cfg(test)] use …;` or an item without a body: the attribute is spent.
            if stripped.endswith(";"):
                pending_test = False
    return scan


def scan_tree(root: Path) -> list[FileScan]:
    return [scan_file(p) for p in sorted(root.rglob("*.rs"))]


def rust_fns(root: Path) -> list[Fn]:
    return [f for s in scan_tree(root) for f in s.fns]


def resolve(text: str, owner: str, module: str, by_name: dict[str, list[Fn]], keys: set[str]) -> tuple[set[str], set[str]]:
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


def strip_code(body: str) -> str:
    """A body with literals and comments removed (for identifier matching)."""
    state: dict = {}
    return "\n".join(code_only(l, state) for l in body.splitlines())


def report_path(name: str) -> Path:
    """Where a report for reading is written: not kept in the repository, where it would be out of date."""
    out = ROOT / "target" / "reports" / name
    out.parent.mkdir(parents=True, exist_ok=True)
    return out


def report_cli(doc: str, out: Path, count: Callable[[], str], render: Callable[[], str]) -> int:
    """The shared `[--write | --count]` front of the generated reports: print, write `out`, or count."""
    import argparse

    ap = argparse.ArgumentParser(description=doc, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--write", action="store_true")
    ap.add_argument("--count", action="store_true")
    a = ap.parse_args()
    if a.count:
        print(count())
    elif a.write:
        out.write_text(render())
        print(f"wrote {out.relative_to(ROOT)}: {count()}")
    else:
        print(render())
    return 0
