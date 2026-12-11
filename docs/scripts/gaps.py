#!/usr/bin/env python3
"""The gap registry check (docs/GAPS.md).

Finds every "not built / later / still open / to build / TODO / known gap" marker in the design
and research docs by its *shape* (phrase patterns and gap-section headings, not a list of known
lines) and requires each one to carry a registry id such as `[G-012]`. The ids live in one table
in docs/GAPS.md, which also holds a status table this script generates.

Usage:
  gaps.py --check       fail (exit 1) on an untracked marker, an unknown or duplicate id, a bad
                        status/phase/milestone, a registry row its source doc no longer names,
                        or a stale status table
  gaps.py --write       regenerate the status table in docs/GAPS.md, then check
  gaps.py --list        print every marker found, with the ids it carries
  gaps.py --self-test   run the classifier against built-in positive and negative samples

Rules (docs/GAPS.md §How the check works has the why):
- A marker *line* matches one of MARKER_PATTERNS once struck-through text (~~…~~) and inline
  code are removed. Its *item* (the list item, table row or paragraph it sits in) must carry an
  id somewhere.
- A *gap heading* (a heading matching GAP_HEADING) makes every item below it, up to the next
  heading of the same or a higher level, need an id; unless the heading itself carries one,
  which then covers the whole section.
- Fenced code blocks are skipped.
- Source code (crates/, web/src/) may hold a TODO/FIXME/XXX/HACK *comment* only with an id on
  the same line, and every id it names must be registered: a gap noted in code is tracked too.
- A `done` row names its evidence: a session, a commit, a `code path` or a dated decision
  (owner, session 014; gapburn.py also lists the commit that set `done`).
"""
from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass, field
from enum import Enum
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DOCS = ROOT / "docs"
REGISTRY = DOCS / "GAPS.md"
# The scanned docs. plan-history holds the frozen original plans: history, never gaps.
SCAN = [("design", "*.md"), ("research", "*.md")]

ID = re.compile(r"\bG-(\d{3})\b")

# Phrase shapes that state "this is not there yet". Case-insensitive unless noted.
MARKER_PATTERNS = [
    r"\bnot (yet )?built\b",
    r"\bunbuilt\b",
    r"\bto build\b",
    r"\bstill open\b",
    # "not yet", "not covered yet"; not "not yet sent/approved" (states) or "lfm 14 = not yet" (a code).
    r"(?<!= )\bnot (yet\b(?! (sent|approved))|(covered|built|wired|modelled|modeled|filled|applied|measured|"
    r"tested|exposed|honoured|persisted|written|designed|decided|run|done) yet\b)",
    r"\b(isn't|aren't|nothing \w+ them) \w+ yet\b",  # "isn't modelled yet"
    r"\bnot in (it|this|them) yet\b",       # "Not in it yet: …"
    r"\bknown gaps?\b",
    r"\bgaps?\s*:",                     # "Two gaps:", "gap:"
    r"\b[\w-]+\.md gap\b",              # "CONNECT.md gap"
    r"\bthe gap in\b",
    r"\bfollow-?ups?\s*:",               # "Follow-up: compare …"
    r"\b(recorded|listed) as a gap\b",
    r"\b(real|three|two|four|remaining) gaps\b",
    # "later" as a status, not as a time word ("a later version", "later events").
    r"\b(come|comes|coming|designed|deferred|decided|planned|wired|moved|left|built|waits?)( \w+)? later\b",
    r"\bfor later\b",
    r"\bnew tables? later\b",
    r"\blater (task|slices?|milestone|phase)\b",
    r"\blater\b(?=\s*\)|\*\*)",         # "(later)", "curation later)", "**later**"
    r"\blater, (with|as|in|when|additive)\b",
    r"\b(default|owner):? later\b",
    r"\btables only\b(?![\"”*])",        # the schema exists, nothing fills it (not a quoted label)
]
CASE_SENSITIVE = [r"\bTODO\b", r"\bFIXME\b", r"\bXXX\b"]
MARKER = re.compile("|".join(MARKER_PATTERNS), re.IGNORECASE)
MARKER_CS = re.compile("|".join(CASE_SENSITIVE))

GAP_HEADING = re.compile(
    r"not (yet )?built|\bgaps?\b|still open|not yet|to build|\blater slices?\b",
    re.IGNORECASE,
)
HEADING = re.compile(r"^(#{1,6})\s+(.*)$")
ITEM_START = re.compile(r"^\s*([-*+]\s|\d+[.)]\s|\|)")
FENCE = re.compile(r"^\s*(```|~~~)")
STRIKE = re.compile(r"~~.*?~~")
CODE = re.compile(r"`[^`]*`")
# Licence names ("GPL-2.0-or-later") are not "later" as a status.
# Neither are "cheap later" (a schema property: addable without a rebuild) or "retry later".
OR_LATER = re.compile(r"\b(or[- ]|cheap |expensive |retry |again )later\b|\b(fails?|s|seconds|minutes) to build\b", re.IGNORECASE)
# A doc trailer ("_Updated in session-012 — …_") is never a gap item.
TRAILER = re.compile(r"^_.*_\s*$", re.DOTALL)


class Status(Enum):
    DONE = "done"
    PARTIAL = "partial"
    MISSING = "missing"


# Phases of ROADMAP.md, in order. "A" includes its close-out list.
PHASES = ["A", "B", "C", "D", "E", "F"]
PHASE_NAMES = {
    "A": "base schema + close-out",
    "B": "discovery (M8 stream tier)",
    "C": "TUI (rest of M3)",
    "D": "web (M6)",
    "E": "clean and complete (M4 + M5)",
    "F": "later milestones (M7, M9–M14)",
}
MILESTONE = re.compile(r"^M(\d|1[0-4])$")


def strip_inline(line: str) -> str:
    """The text a marker may sit in: no struck-through (closed) text, no inline code."""
    return OR_LATER.sub("", CODE.sub("", STRIKE.sub("", line)))


def is_marker(line: str) -> bool:
    text = strip_inline(line)
    return bool(MARKER.search(text) or MARKER_CS.search(text))


@dataclass
class Item:
    path: Path
    line: int            # 1-based first line of the item
    text: str            # the item's lines joined
    marker_line: int     # the line that made it a gap (or the item's first line, in a section)
    why: str             # "marker" or "section: <heading>"

    @property
    def ids(self) -> list[str]:
        return [f"G-{m}" for m in ID.findall(self.text)]


@dataclass
class Section:
    level: int
    heading: str
    gap: bool            # a gap heading: its items need ids
    covered: bool        # the heading carries an id: the whole section is one gap


def items_of(lines: list[str]):
    """Yield (first_line_no, [lines]) for each item: list item, table row or paragraph."""
    cur: list[str] = []
    start = 0
    for no, line in lines:
        if not line.strip():
            if cur:
                yield start, cur
            cur = []
            continue
        if ITEM_START.match(line) and cur:
            yield start, cur
            cur = []
        if not cur:
            start = no
        cur.append(line)
    if cur:
        yield start, cur


def scan_file(path: Path) -> list[Item]:
    """Every gap item in one doc."""
    raw = path.read_text(encoding="utf-8").splitlines()
    found: list[Item] = []
    # Split into blocks between headings, skipping fenced code.
    blocks: list[tuple[list[Section], list[tuple[int, str]]]] = []
    stack: list[Section] = []
    body: list[tuple[int, str]] = []
    in_fence = False
    for no, line in enumerate(raw, start=1):
        if FENCE.match(line):
            in_fence = not in_fence
            body.append((no, ""))
            continue
        if in_fence:
            continue
        h = HEADING.match(line)
        if h:
            blocks.append((list(stack), body))
            body = []
            level, title = len(h.group(1)), h.group(2)
            while stack and stack[-1].level >= level:
                stack.pop()
            gap = bool(GAP_HEADING.search(strip_inline(title)))
            covered = bool(ID.search(title))
            stack.append(Section(level, title, gap, covered))
            if not gap and not covered and is_marker(title):
                # A heading that is itself one gap ("Offline manager (designed, not built)").
                found.append(Item(path, no, title, no, "heading"))
            continue
        body.append((no, line))
    blocks.append((list(stack), body))

    for sections, lines in blocks:
        if any(s.covered for s in sections):
            continue  # a heading id covers its whole section
        gap_sections = [s for s in sections if s.gap]
        in_gap = bool(gap_sections)
        for start, item in items_of(lines):
            text = "\n".join(item)
            if TRAILER.match(text):
                continue
            marker = next((start + i for i, l in enumerate(item) if is_marker(l)), None)
            if marker is not None:
                found.append(Item(path, start, text, marker, "marker"))
            elif in_gap and not text.rstrip().endswith(":"):
                found.append(Item(path, start, text, start, f"section: {gap_sections[-1].heading}"))
    return found


def scanned_docs() -> list[Path]:
    out: list[Path] = []
    for sub, pattern in SCAN:
        out.extend(sorted((DOCS / sub).glob(pattern)))
    return out


@dataclass
class Row:
    id: str
    status: Status
    milestone: str
    phase: str
    gap: str
    source: str
    line: int


ROW = re.compile(r"^\|\s*(G-\d{3})\s*\|(.*)\|\s*$")
LINK = re.compile(r"\]\(([^)#]+)(#[^)]*)?\)")
# What a `done` row must name [G-239]: a session, a commit, a code path or a dated decision.
EVIDENCE = re.compile(r"\bsession \d+|\b[0-9a-f]{7,40}\b|`[^`]*[/.:_][^`]*`|\b20\d\d-\d\d-\d\d\b")
TABLE_BEGIN = "<!-- gaps:status:begin (generated by docs/scripts/gaps.py --write) -->"
TABLE_END = "<!-- gaps:status:end -->"


def parse_registry(errors: list[str]) -> list[Row]:
    rows: list[Row] = []
    for no, line in enumerate(REGISTRY.read_text(encoding="utf-8").splitlines(), start=1):
        m = ROW.match(line)
        if not m:
            continue
        cells = [c.strip() for c in m.group(2).split("|")]
        if len(cells) != 5:
            errors.append(f"GAPS.md:{no}: {m.group(1)} needs 5 cells after the id (status, milestone, phase, gap, source), has {len(cells)}")
            continue
        status, milestone, phase, gap, source = cells
        try:
            st = Status(status)
        except ValueError:
            errors.append(f"GAPS.md:{no}: {m.group(1)}: status '{status}' is not one of done/partial/missing")
            continue
        if not (MILESTONE.match(milestone) or milestone == "—"):
            errors.append(f"GAPS.md:{no}: {m.group(1)}: milestone '{milestone}' is not M0–M14 or —")
        if phase not in PHASES:
            errors.append(f"GAPS.md:{no}: {m.group(1)}: phase '{phase}' is not one of {'/'.join(PHASES)}")
        if not gap:
            errors.append(f"GAPS.md:{no}: {m.group(1)}: empty description")
        if st is Status.DONE and not EVIDENCE.search(gap):
            errors.append(f"GAPS.md:{no}: {m.group(1)}: done, but names no evidence (a session, commit, "
                          "`code path` or dated decision); gapburn.py lists the closing commit")
        rows.append(Row(m.group(1), st, milestone, phase, gap, source, no))
    return rows


def status_table(rows: list[Row]) -> str:
    def counts(sel: list[Row]) -> str:
        n = {s: sum(r.status is s for r in sel) for s in Status}
        return f"{n[Status.DONE]} | {n[Status.PARTIAL]} | {n[Status.MISSING]} | {len(sel)}"

    out = [TABLE_BEGIN, "", "| Phase | done | partial | missing | total |", "|---|---:|---:|---:|---:|"]
    for p in PHASES:
        sel = [r for r in rows if r.phase == p]
        if sel:
            out.append(f"| {p}: {PHASE_NAMES[p]} | {counts(sel)} |")
    out.append(f"| **all** | {counts(rows)} |")
    out += ["", "| Milestone | done | partial | missing | total |", "|---|---:|---:|---:|---:|"]

    def mkey(m: str) -> int:
        return int(m[1:]) if m != "—" else 99

    for m in sorted({r.milestone for r in rows}, key=mkey):
        out.append(f"| {m if m != '—' else 'none (cross-cutting)'} | {counts([r for r in rows if r.milestone == m])} |")
    out += ["", TABLE_END]
    return "\n".join(out)


def splice_table(text: str, table: str) -> str:
    a, b = text.index(TABLE_BEGIN), text.index(TABLE_END) + len(TABLE_END)
    return text[:a] + table + text[b:]


# A marker inside a comment (`//`, `/*`, ` * `, `<!--`), not inside a string such as "CC-XXX-YY".
CODE_MARKER = re.compile(r"(//|/\*|^\s*\*|<!--).*\b(TODO|FIXME|XXX|HACK)\b")
CODE_TREES = [("crates", ("*.rs",)), ("web/src", ("*.ts", "*.svelte"))]


def code_problems(by_id: dict) -> list[str]:
    """Untracked markers and unknown ids in source comments."""
    out = []
    for tree, globs in CODE_TREES:
        for glob in globs:
            for path in sorted((ROOT / tree).rglob(glob)):
                if "node_modules" in path.parts or "target" in path.parts:
                    continue
                rel = path.relative_to(ROOT)
                for no, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
                    ids = [f"G-{m}" for m in ID.findall(line)]
                    if CODE_MARKER.search(line) and not ids:
                        out.append(f"{rel}:{no}: untracked code marker: {line.strip()[:110]}")
                    out += [f"{rel}:{no}: {gid} is not in docs/GAPS.md" for gid in ids if gid not in by_id]
    return out


def check(write: bool) -> int:
    errors: list[str] = []
    rows = parse_registry(errors)
    by_id: dict[str, Row] = {}
    for r in rows:
        if r.id in by_id:
            errors.append(f"GAPS.md:{r.line}: duplicate id {r.id} (also line {by_id[r.id].line})")
        by_id[r.id] = r

    seen: dict[str, set[Path]] = {}
    for path in scanned_docs():
        rel = path.relative_to(ROOT)
        for item in scan_file(path):
            if not item.ids:
                first = item.text.splitlines()[0][:110]
                errors.append(f"{rel}:{item.marker_line}: untracked gap ({item.why}): {first}")
        # Every id written anywhere in the doc must exist; remember where each one is named.
        for no, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
            for m in ID.findall(line):
                gid = f"G-{m}"
                seen.setdefault(gid, set()).add(path.resolve())
                if gid not in by_id:
                    errors.append(f"{rel}:{no}: {gid} is not in docs/GAPS.md")

    errors += code_problems(by_id)

    # A row whose source links a scanned doc must still be named there (they move together).
    scanned = {p.resolve() for p in scanned_docs()}
    for r in rows:
        for link, _ in LINK.findall(r.source):
            target = (REGISTRY.parent / link).resolve()
            if not target.exists():
                errors.append(f"GAPS.md:{r.line}: {r.id}: source link {link} does not exist")
            elif target in scanned and target not in seen.get(r.id, set()):
                errors.append(f"GAPS.md:{r.line}: {r.id}: its source {link} does not name {r.id}")

    text = REGISTRY.read_text(encoding="utf-8")
    if TABLE_BEGIN not in text or TABLE_END not in text:
        errors.append("GAPS.md: the status table markers are missing")
    else:
        fresh = splice_table(text, status_table(rows))
        if fresh != text:
            if write:
                REGISTRY.write_text(fresh, encoding="utf-8")
                print("gaps: status table regenerated in docs/GAPS.md")
            else:
                errors.append("GAPS.md: the status table is stale: run python3 docs/scripts/gaps.py --write")

    for e in errors:
        print(e)
    n = {s: sum(r.status is s for r in rows) for s in Status}
    print(f"gaps: {len(rows)} registered ({n[Status.DONE]} done, {n[Status.PARTIAL]} partial, "
          f"{n[Status.MISSING]} missing); {len(errors)} problem(s)")
    return 1 if errors else 0


def list_markers() -> int:
    total = 0
    for path in scanned_docs():
        for item in scan_file(path):
            total += 1
            first = item.text.splitlines()[0][:120]
            print(f"{path.relative_to(ROOT)}:{item.marker_line}: [{','.join(item.ids) or '-'}] {first}")
    print(f"gaps: {total} marker item(s)")
    return 0


# Positive samples must be found, negatives must not; keeps the heuristic honest.
SELF_TEST_POS = [
    "- Deleting a user: not built.",
    "**Not yet:** ReplayGain; a real multichannel downmix.",
    "- TODO: wire the adapter",
    "15. ~~**No tombstones**~~ **Answered: keep tombstones.** To build.",
    "- Edition-wide pins later, designed later with M5.",
    "- **Known gap:** a listen deleted in flight may reach LB.",
    "shuffle waits for the server's model (CONNECT.md gap)",
    "- **Concerts:** New table later: `concert(id, …)`.",
    "- WebDAV (later)",
    "About 4 are real misses. Follow-up: compare the resolver's text step.",
    "**Still open:**",
]
SELF_TEST_NEG = [
    "- ~~Offline search~~ **built** (session 008).",
    "- an offline client can send a week of events later under the ids it chose then.",
    "- Triggers are cheap to add later.",
    "- a pause/resume pair with a huge gap changes nothing.",
    "- If the crate starts trimming in a later version, we trim twice.",
    "- `todo!()` is never used in `TODO_LIST`.",
    "| troi | GPL-2.0-or-later (README) | Python |",
    "- `pending` = intents not confirmed yet; a listen not yet sent anywhere disappears.",
    "1. **Prepare the library** (100k: about 53 s to build).",
]


def self_test() -> int:
    bad = [s for s in SELF_TEST_POS if not is_marker(s)] + [s for s in SELF_TEST_NEG if is_marker(s)]
    for s in bad:
        print(f"self-test: misclassified: {s}")
    # A section rule sample: items under a gap heading need ids, the intro line doesn't.
    import tempfile

    with tempfile.TemporaryDirectory() as d:
        p = Path(d) / "x.md"
        p.write_text("# Doc\n\n## Not built\nThese are:\n\n- one thing\n- another [G-001]\n\n## Built\n- fine\n")
        got = [(i.line, bool(i.ids)) for i in scan_file(p)]
        if got != [(6, False), (7, True)]:
            print(f"self-test: section rule gave {got}")
            bad.append("section")
    print(f"gaps self-test: {len(SELF_TEST_POS) + len(SELF_TEST_NEG) + 1 - len(bad)} passed, {len(bad)} failed")
    return 1 if bad else 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--check", action="store_true")
    g.add_argument("--write", action="store_true")
    g.add_argument("--list", action="store_true")
    g.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.list:
        return list_markers()
    if a.self_test:
        return self_test()
    return check(write=a.write)


if __name__ == "__main__":
    sys.exit(main())
