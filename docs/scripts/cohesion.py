#!/usr/bin/env python3
"""cohesion.py: does each source file do one job? Function groups per file [G-236].

The owner (2026-12-11, session 014) asked for scripts that measure cohesion, debt and gaps. The
nodes are a file's non-test functions; what links two of them is what they *share*:
  - a call (`self.f(`, `Self::f(`, a bare `f(`, resolved as layers.py does through rustscan.py;
    a function shares itself with its callers, so caller and callee are linked);
  - a `self.field` of the same type;
  - a type, trait, const or static declared in the file;
except a *hub*, something more than half the file's functions use (an error type, a status
setter, the god object's state), which would glue everything into one lump.

Two measures come out of that graph:
  1. **Components** (LCOM4, Hitz & Montazeri 1995): groups with no link at all between them. Clean
     but blunt: a few shared fields chain a whole god object into one component (app.rs did).
  2. **Communities** (Louvain local moving, Blondel et al. 2008), on links weighted so that each
     shared thing spreads a weight of 1 over its users: groups far denser inside than between.
     Their modularity Q (0 = no structure, above ~0.3 = clear structure) says how real the seams
     are. These are the cut lines for splitting a file.
A **split candidate** has Q ≥ MIN_Q and two or more communities each holding GROUP_SHARE of the
file's function lines and GROUP_LINES lines.

Stdlib only (the gate runs these scripts in CI), hence a 40-line Louvain instead of networkx.
Static, never builds; reads crates/*/src. Deterministic: functions are visited in file order.

  python3 docs/scripts/cohesion.py                # the split candidates
  python3 docs/scripts/cohesion.py --file PATH    # every group of one file
  python3 docs/scripts/cohesion.py --write        # also regenerate docs/reports/COHESION.md
  python3 docs/scripts/cohesion.py --count        # print the number of split candidates
  python3 docs/scripts/cohesion.py --self-test    # the lexer, fn spans and clustering on known inputs
"""

from __future__ import annotations

import random
import re
import statistics
import sys
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rustscan import FIELD_RE, ROOT, FileScan, Fn, module_of, resolve, scan_file, strip_code  # noqa: E402

OUT = ROOT / "docs/reports/COHESION.md"
MIN_FILE_LINES = 300  # shorter files are cheap to read whatever their cohesion
HUB_SHARE = 0.5  # a callee, field or item more than this share of a file's functions use links nothing
MIN_HUB_FNS = 6  # files with fewer functions have no hubs
MIN_Q = 0.3
NULL_RUNS = 20  # shuffles for the null model
MIN_Z = 2.5  # how far above chance Q must stand (one-sided p ≈ 0.006 if normal)
# A table a query names (in the raw body: SQL lives in string literals).
TABLE_RE = re.compile(r"\b(?:FROM|JOIN|INTO|UPDATE|TABLE)\s+([a-z_][a-z0-9_]*)\b")
GROUP_SHARE = 0.15
GROUP_LINES = 80


@dataclass
class Group:
    fns: list[Fn]

    @property
    def lines(self) -> int:
        return sum(f.lines for f in self.fns)

    def label(self, most: int = 6) -> str:
        names = sorted(self.fns, key=lambda f: -f.lines)
        shown = ", ".join(f"`{f.key}`" for f in names[:most])
        return shown + (f" +{len(names) - most}" if len(names) > most else "")


@dataclass
class Report:
    file: str
    lines: int
    components: list[Group] = field(default_factory=list)  # largest first, singletons included
    communities: list[Group] = field(default_factory=list)
    q: float = 0.0
    q_null: float = 0.0  # mean Q of the shuffled graphs
    z: float = 0.0  # (q - q_null) / their standard deviation

    @property
    def fn_lines(self) -> int:
        return sum(g.lines for g in self.components)

    def big(self) -> list[Group]:
        floor = max(GROUP_LINES, GROUP_SHARE * self.fn_lines)
        return [g for g in self.communities if g.lines >= floor]

    @property
    def shaped(self) -> bool:
        return self.q >= MIN_Q and len(self.big()) >= 2

    @property
    def split(self) -> bool:
        return self.shaped and self.z >= MIN_Z

    @property
    def main_share(self) -> float:
        return self.communities[0].lines / self.fn_lines if self.communities and self.fn_lines else 1.0


def features(scan: FileScan, fns: list[Fn]) -> list[set[str]]:
    """What each function touches: itself, its callees, `self` fields (per type), file items."""
    by_name: dict[str, list[Fn]] = {}
    for f in fns:
        by_name.setdefault(f.name, []).append(f)
    keys = {f.key for f in fns}
    module = module_of(scan.path)
    items = {it.name for it in scan.items}
    out = []
    for f in fns:
        code = strip_code(f.body)
        body = code.split("{", 1)[1] if "{" in code else ""
        sure, _ = resolve(body, f.owner, module, by_name, keys)
        fs = {f"fn:{f.key}"} | {f"fn:{k}" for k in sure}
        fs |= {f"field:{f.owner}.{x}" for x in FIELD_RE.findall(code)}
        fs |= {f"item:{n}" for n in set(re.findall(r"\b[A-Za-z_]\w*\b", body)) & items}
        fs |= {f"table:{t.lower()}" for t in TABLE_RE.findall(f.body)}
        out.append(fs)
    return out


def weights(feats: list[set[str]]) -> dict[tuple[int, int], float]:
    """Pair weights: each shared non-hub feature with k users adds 1/(k-1) to each of its pairs,
    so every user gets a total of 1 from it."""
    users: dict[str, list[int]] = {}
    for i, fs in enumerate(feats):
        for x in fs:
            users.setdefault(x, []).append(i)
    n = len(feats)
    w: dict[tuple[int, int], float] = {}
    for us in users.values():
        k = len(us)
        if k < 2 or (n >= MIN_HUB_FNS and k > HUB_SHARE * n):
            continue
        for a in range(k):
            for b in range(a + 1, k):
                pair = (us[a], us[b])
                w[pair] = w.get(pair, 0.0) + 1.0 / (k - 1)
    return w


def components(n: int, w: dict[tuple[int, int], float]) -> list[int]:
    parent = list(range(n))

    def find(x: int) -> int:
        while parent[x] != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    for a, b in w:
        parent[find(a)] = find(b)
    return [find(i) for i in range(n)]


def louvain(n: int, w: dict[tuple[int, int], float]) -> tuple[list[int], float]:
    """Louvain's first phase (local moving) until no move raises modularity; then the levels are
    aggregated and moved again until stable. Returns (community per node, Q)."""
    adj: list[dict[int, float]] = [dict() for _ in range(n)]
    for (a, b), x in w.items():
        adj[a][b] = adj[a].get(b, 0.0) + x
        adj[b][a] = adj[b].get(a, 0.0) + x
    m2 = sum(sum(d.values()) for d in adj)  # 2m
    member = list(range(n))  # node → community, at the original level
    if m2 == 0:
        return member, 0.0
    nodes_adj, groups = adj, [[i] for i in range(n)]
    while True:
        k = [sum(d.values()) for d in nodes_adj]
        comm = list(range(len(nodes_adj)))
        tot = k[:]
        moved_any, moved = False, True
        while moved:
            moved = False
            for i in range(len(nodes_adj)):
                ci = comm[i]
                links: dict[int, float] = {}
                for j, x in nodes_adj[i].items():
                    if j != i:
                        links[comm[j]] = links.get(comm[j], 0.0) + x
                tot[ci] -= k[i]
                best, gain = ci, links.get(ci, 0.0) - tot[ci] * k[i] / m2
                for c, x in sorted(links.items()):
                    g = x - tot[c] * k[i] / m2
                    if g > gain + 1e-12:
                        best, gain = c, g
                tot[best] += k[i]
                if best != ci:
                    comm[i] = best
                    moved = moved_any = True
        if not moved_any:
            break
        # Aggregate: one node per community.
        ids = {c: idx for idx, c in enumerate(sorted(set(comm)))}
        new_groups: list[list[int]] = [[] for _ in ids]
        for i, c in enumerate(comm):
            new_groups[ids[c]] += groups[i]
        new_adj: list[dict[int, float]] = [dict() for _ in ids]
        for i, d in enumerate(nodes_adj):
            for j, x in d.items():
                a, b = ids[comm[i]], ids[comm[j]]
                new_adj[a][b] = new_adj[a].get(b, 0.0) + x
        nodes_adj, groups = new_adj, new_groups
    for c, g in enumerate(groups):
        for i in g:
            member[i] = c
    # Q = Σ_c [ in_c / 2m − (tot_c / 2m)² ]
    deg = [sum(d.values()) for d in adj]
    q = 0.0
    for c in set(member):
        inside = sum(x for i in range(n) if member[i] == c for j, x in adj[i].items() if member[j] == c)
        t = sum(deg[i] for i in range(n) if member[i] == c)
        q += inside / m2 - (t / m2) ** 2
    return member, q


def as_groups(fns: list[Fn], label: list[int]) -> list[Group]:
    by: dict[int, list[Fn]] = {}
    for f, c in zip(fns, label):
        by.setdefault(c, []).append(f)
    return sorted((Group(g) for g in by.values()), key=lambda g: (-g.lines, g.fns[0].start))


def report(scan: FileScan) -> Report:
    fns = [f for f in scan.fns if not f.test]
    r = Report(str(scan.path.relative_to(ROOT)), scan.lines)
    if not fns:
        return r
    feats = features(scan, fns)
    w = weights(feats)
    r.components = as_groups(fns, components(len(fns), w))
    label, r.q = louvain(len(fns), w)
    r.communities = as_groups(fns, label)
    if r.shaped:
        rng = random.Random(r.file)
        qs = [louvain(len(fns), weights(shuffled(feats, rng)))[1] for _ in range(NULL_RUNS)]
        r.q_null = statistics.mean(qs)
        r.z = (r.q - r.q_null) / (statistics.pstdev(qs) or 1e-9)
    return r


def shuffled(feats: list[set[str]], rng: random.Random) -> list[set[str]]:
    """The null model: the same functions and things shared, each function touching as many and
    each thing used as often, but who uses what dealt at random (a bipartite configuration
    model). Sparse graphs show high Q by chance; only Q well above this is a real seam."""
    stubs = [x for fs in feats for x in sorted(fs)]
    rng.shuffle(stubs)
    out, k = [], 0
    for fs in feats:
        out.append(set(stubs[k : k + len(fs)]))
        k += len(fs)
    return out


def measure(paths: list[Path] | None = None) -> list[Report]:
    if paths is not None:
        return [report(scan_file(p)) for p in paths]
    out = []
    for p in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        if re.search(r"(^|_)tests?\.rs$", p.name):
            continue  # tests in a file of their own
        scan = scan_file(p)
        if scan.lines >= MIN_FILE_LINES:
            out.append(report(scan))
    return out


def singles(groups: list[Group]) -> int:
    return sum(1 for g in groups if len(g.fns) == 1)


def describe(r: Report) -> list[str]:
    out = [
        f"{r.file}: {r.lines} lines; {len(r.components)} components ({singles(r.components)} single fns); "
        f"{len(r.communities)} communities, Q = {r.q:.2f}"
        + (f" (chance {r.q_null:.2f}, z = {r.z:.1f})" if r.shaped else "")
        + ("  SPLIT CANDIDATE" if r.split else "")
    ]
    for g in r.communities:
        if len(g.fns) > 1:
            out.append(f"  {g.lines:5} lines {len(g.fns):3} fns  {g.label()}")
    s = [g for g in r.communities if len(g.fns) == 1]
    if s:
        out.append(f"  + {len(s)} single functions, {sum(g.lines for g in s)} lines")
    return out


def render(reports: list[Report]) -> str:
    cands = sorted((r for r in reports if r.split), key=lambda r: -r.lines)
    rows = [
        f"| `{r.file}` | {r.lines} | {r.q:.2f} | {r.q_null:.2f} | {r.z:.1f} | " + "<br>".join(f"{g.lines} lines: {g.label(4)}" for g in r.big()) + " |"
        for r in cands
    ]
    all_rows = [
        f"| `{r.file}` | {r.lines} | {len(r.components)} | {singles(r.components)} | {len(r.communities)} | "
        f"{r.q:.2f} | {f'{r.z:.1f}' if r.shaped else ''} | {100 * r.main_share:.0f} % | {'yes' if r.split else ''} |"
        for r in sorted(reports, key=lambda r: (-r.z, -r.q))
    ]
    return "\n".join(
        [
            "# Cohesion: function groups per source file",
            "",
            "_Generated by `docs/scripts/cohesion.py --write`; do not edit by hand. How it measures:",
            "the script's docstring; the ratchet: [DEBT.md](DEBT.md)._",
            "",
            f"Files of {MIN_FILE_LINES}+ lines under `crates/*/src`. Functions are linked by the calls, `self`",
            "fields and file-local types they share (a hub, used by more than half the file, links nothing).",
            "**Components** have no link between them at all (LCOM4). **Communities** are the dense groups",
            "(Louvain); **Q** is their modularity: 0 means no structure, above 0.3 clear seams. A **split",
            f"candidate** has Q ≥ {MIN_Q}, two or more communities of {GROUP_SHARE:.0%}+ of its function lines",
            f"and {GROUP_LINES}+ lines each, and a Q that stands z ≥ {MIN_Z} above chance: the same file with who-uses-what",
            f"dealt at random ({NULL_RUNS} shuffles; sparse graphs show high Q by chance). z is computed only for",
            "files of that shape. Those communities are where to cut. SQL tables a function names count as",
            "shared things too (the store's seams).",
            "",
            f"## Split candidates ({len(cands)})",
            "| File | Lines | Q | Q by chance | z | The big communities |",
            "|---|---|---|---|---|---|",
            *rows,
            "",
            f"## Every measured file ({len(reports)}), by z then Q",
            "| File | Lines | Components | of them single fns | Communities | Q | z | Main community | Split candidate |",
            "|---|---|---|---|---|---|---|---|---|",
            *all_rows,
            "",
        ]
    )


SAMPLE = r'''
struct A { x: u32 }
impl A {
    fn one(&self) -> u32 { let s = "}{"; let c = '}'; self.x + self.two() } // }
    fn two(&self) -> u32 { self.x }
    /* fn ghost() { */
    fn three(&self) -> &'static str { r#"{"# }
}
#[cfg(test)]
fn helper() {}
fn after() {}
'''


def self_test() -> int:
    """The lexer, the fn spans and the clustering on known inputs."""
    import tempfile

    fails = []
    with tempfile.TemporaryDirectory(dir=ROOT / "target" if (ROOT / "target").is_dir() else None) as d:
        p = Path(d) / "sample.rs"
        p.write_text(SAMPLE)
        got = [(f.key, f.start, f.end, f.test) for f in scan_file(p).fns]
    want = [("A::one", 4, 4, False), ("A::two", 5, 5, False), ("A::three", 7, 7, False),
            ("sample::helper", 10, 10, True), ("sample::after", 11, 11, False)]
    if got != want:
        fails.append(f"scan: {got} != {want}")
    # Two triangles joined by one weak edge: two communities, Q well above 0.
    w = {(0, 1): 1.0, (1, 2): 1.0, (0, 2): 1.0, (3, 4): 1.0, (4, 5): 1.0, (3, 5): 1.0, (2, 3): 0.1}
    label, q = louvain(6, w)
    if not (label[0] == label[1] == label[2] != label[3] == label[4] == label[5]) or q < 0.4:
        fails.append(f"louvain two triangles: {label} Q={q:.2f}")
    comp = components(6, {(0, 1): 1.0, (2, 3): 1.0})
    if len(set(comp)) != 4 or comp[0] != comp[1] or comp[2] != comp[3]:
        fails.append(f"components: {comp}")
    # The null model deals the same features to the same functions (a function dealt one feature
    # twice keeps it once, so counts may only fall).
    feats = [{"a", "b"}, {"b", "c"}, {"c", "d"}, {"a", "d"}]
    sh = shuffled(feats, random.Random(1))
    if len(sh) != len(feats) or set().union(*sh) - set().union(*feats) or any(len(x) > len(y) for x, y in zip(sh, feats)):
        fails.append(f"null model: {sh}")
    for f in fails:
        print("cohesion self-test FAIL:", f)
    print("cohesion self-test:", "ok" if not fails else f"{len(fails)} failed")
    return 1 if fails else 0


def main() -> int:
    args = sys.argv[1:]
    if "--self-test" in args:
        return self_test()
    if "--file" in args:
        for r in measure([(ROOT / args[args.index("--file") + 1]).resolve()]):
            print("\n".join(describe(r)))
        return 0
    reports = measure()
    cands = [r for r in reports if r.split]
    if "--count" in args:
        print(len(cands))
        return 0
    for r in sorted(cands, key=lambda r: -r.lines):
        print("\n".join(describe(r)))
    print(f"\n{len(cands)} split candidates of {len(reports)} files of {MIN_FILE_LINES}+ lines")
    if "--write" in args:
        OUT.write_text(render(reports))
        print(f"wrote {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
