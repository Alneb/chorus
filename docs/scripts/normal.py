#!/usr/bin/env python3
"""The Python port of chorus's normaliser (`chorus_metadata::normal`, docs/design/METADATA.md §6.1), and its check.

`listen-merge.py` and `identity-report.py` import the forms from here; `catalogue-prepare.py` keeps its own
faster port of the name keys (it runs alone on another machine). Both are checked against the fixture the Rust
tests check, so a rule can't change in one language only (G-301).

  python3 docs/scripts/normal.py --check       # every port against the fixture (the docs gate runs this)
  python3 docs/scripts/normal.py --self-test   # the check itself fails on a planted difference

After an intended change to the rules: regenerate the fixture (crates/chorus-metadata/tests/it/normal_forms.rs says
how), then fix this port. Standard library only; `--check` also needs `regex` (catalogue-prepare.py's dependency).
"""
from __future__ import annotations

import importlib.util
import json
import sys
import unicodedata
from collections.abc import Callable, Iterable
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIXTURE = HERE.parent.parent / "crates/chorus-metadata/tests/fixtures/normal-forms.jsonl"
_APOSTROPHES = frozenset("'\u2018\u2019\u02bc\u00b4`")


def _is_mark(c: str) -> bool:
    return unicodedata.category(c).startswith("M")


def _is_alphanumeric(c: str) -> bool:
    """Rust's `char::is_alphanumeric`: also the alphabetic marks (Indic vowel signs), which are the marks that
    don't stack on their base (combining class 0; `unicodedata` has no Alphabetic property to ask)."""
    return c.isalnum() or (_is_mark(c) and unicodedata.combining(c) == 0)


def _words(s: str) -> list[tuple[str, bool]]:
    """(word, was there a dot before it) after NFKC, full case fold, NFKC."""
    folded = unicodedata.normalize("NFKC", unicodedata.normalize("NFKC", s).casefold())
    out: list[tuple[str, bool]] = []
    word, dot = "", False
    for c in folded + " ":
        if c in _APOSTROPHES:
            continue  # inside a word: "don't" -> "dont"
        if _is_alphanumeric(c):
            word += c
            continue
        if _is_mark(c):
            word += c if word else ""  # an orphan mark is dropped
            continue
        if word:
            out.append((word, dot))
            word, dot = "", False
        if c == "&":
            out.append(("and", False))
        elif c == ".":
            dot = True
    return out


def text_key(s: str | None) -> str:
    """`NameKey::text`: letters and numbers in words, "&" read as "and", accents kept."""
    out: list[str] = []
    last_single = False
    for word, after_dot in _words(s or ""):
        single = sum(not _is_mark(c) for c in word) == 1
        if single and after_dot and last_single and out:
            out[-1] += word  # "r.e.m" -> "rem"
            continue
        last_single = single
        out.append(word)
    return " ".join(out)


def signs(s: str) -> str:
    """The key of an artist's name without a letter or a number ("!!!"): what was written, case folded."""
    folded = unicodedata.normalize("NFKC", unicodedata.normalize("NFKC", s).casefold())
    # Rust's white space among the control characters; `str.split` takes a few more for it.
    shown = (c for c in folded if unicodedata.category(c) != "Cc" or c in "\t\n\v\f\r\x85")
    return " ".join("".join(shown).split())


def artist_key(s: str | None) -> str:
    """`NameKey::artist`: the text key without a leading or trailing "the" (when something is left)."""
    words = text_key(s).split(" ")
    if words == [""]:
        return signs(s or "")
    if len(words) > 1:
        if words[0] == "the":
            words = words[1:]
        elif words[-1] == "the":
            words = words[:-1]
    return " ".join(words)


def _unaccent(key: str) -> str:
    return "".join(c for c in unicodedata.normalize("NFD", key) if not _is_mark(c))


def fold(s: str | None) -> str:
    """`normal::fold`: the text key without accents (similarity, never identity)."""
    return _unaccent(text_key(s))


def compact(s: str | None) -> str:
    """`fold` without spaces: for tools that group by name however it is spaced."""
    return fold(s).replace(" ", "")


def artist_fold(s: str | None) -> str:
    return _unaccent(artist_key(s))


# ──────────────────────────────── the check ────────────────────────────────


def _load(script: str):
    """A sibling script as a module (their names have hyphens). Registered first: dataclasses look it up."""
    name = script.removesuffix(".py").replace("-", "_")
    spec = importlib.util.spec_from_file_location(name, HERE / script)
    if spec is None or spec.loader is None:
        raise SystemExit(f"can't load {script}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def ports() -> list[tuple[str, str, Callable[[str], str], Callable[[dict], str]]]:
    """(where, form, the port, what the fixture says it must give)."""
    try:
        catalogue = _load("catalogue-prepare.py")
    except ModuleNotFoundError as e:
        raise SystemExit(f"catalogue-prepare.py needs the `{e.name}` package to be checked: pip install {e.name}") from e
    merge, report = _load("listen-merge.py"), _load("identity-report.py")
    squash = lambda case: case["fold"].replace(" ", "")
    return [
        ("normal.py", "text", text_key, lambda c: c["text"]),
        ("normal.py", "artist", artist_key, lambda c: c["artist"]),
        ("normal.py", "fold", fold, lambda c: c["fold"]),
        ("normal.py", "artist fold", artist_fold, lambda c: c["sort"]),
        ("catalogue-prepare.py", "text", catalogue.text_key, lambda c: c["text"]),
        ("catalogue-prepare.py", "artist", catalogue.artist_key, lambda c: c["artist"]),
        ("listen-merge.py", "norm", merge.norm, squash),
        ("identity-report.py", "norm_artist", report.norm_artist, lambda c: c["sort"]),
        ("identity-report.py", "norm", report.norm, squash),
    ]


def differences(cases: Iterable[dict], checked) -> list[str]:
    return [
        f"{where} {form} of {case['input']!r}: {got!r}, the Rust rules give {want(case)!r}"
        for case in cases
        for where, form, port, want in checked
        if (got := port(case["input"])) != want(case)
    ]


def cases() -> list[dict]:
    out = [json.loads(line) for line in FIXTURE.read_text(encoding="utf-8").splitlines() if line.strip()]
    if len(out) < 260:  # a truncated file must not pass as "all match"
        raise SystemExit(f"{FIXTURE} has only {len(out)} cases")
    return out


def main() -> int:
    if sys.argv[1:] == ["--check"]:
        checked = ports()
        bad = differences(cases(), checked)
        if bad:
            print(f"normaliser drift, {len(bad)} differences:", *bad[:20], sep="\n  ", file=sys.stderr)
            return 1
        print(f"normal.py: {len(checked)} Python forms agree with the Rust rules on {len(cases())} strings")
        return 0
    if sys.argv[1:] == ["--self-test"]:
        real = [("normal.py", "fold", fold, lambda c: c["fold"])]
        planted = cases()
        planted[0] = planted[0] | {"fold": planted[0]["fold"] + "x"}
        dropped = [("planted", "fold", lambda s: fold(s.replace("&", " ")), lambda c: c["fold"])]
        if len(differences(planted, real)) != 1 or not differences(cases(), dropped):
            raise SystemExit("normal.py --self-test: a planted difference was NOT caught")
        print("normal.py --self-test: planted differences are caught")
        return 0
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main())
