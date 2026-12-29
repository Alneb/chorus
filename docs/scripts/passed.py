#!/usr/bin/env python3
"""Which of a workflow's checks passed already with the very files they look at, so that GitHub doesn't run them again.

A check that passed leaves an artifact named after itself and a hash of the files it covers. The next run, on whatever
branch or tag, computes the hash anew and leaves out a check whose artifact is there. Every tracked file counts, but for
the contents of those that EXCEPT names for a check: they can't change its result. Names always count, so a file that
comes or goes runs everything. When GitHub can't be asked, nothing is left out.

    passed.py CHECK...      writes `names` (check -> artifact) and `passed` (a list) to $GITHUB_OUTPUT, as JSON
    passed.py --self-test
"""
import hashlib
import json
import os
import re
import subprocess
import sys
import urllib.parse
import urllib.request

KOTLIN = r"^apps/android/(app|authelia)/"
WALK = r"^apps/android/walk/"
PROSE = r"^(docs/(design|reports)/|docs/[^/]*\.md$|README\.md$|LICENSE$)"
RUST_TESTS = r"^(crates|apps)/.*(/tests/|tests\.rs$)"
E2E = r"^web/e2e/"


def other_workflows(own):
    return rf"^\.github/workflows/(?!{re.escape(own)}$)"


# What each check doesn't look at. Left out is only what is sure: a check that runs once too often costs minutes.
EXCEPT = {
    # Its tests read the design documents and which pages the web has.
    "rust": [KOTLIN, WALK, E2E, r"^docs/reports/", r"^web/src/.*\.(svelte|css|ts)$", other_workflows("ci.yml")],
    # It reads the API's description and the examples shared with the other clients.
    "web": [r"^(crates|apps)/.*\.(rs|sql|kt|kts|py|sh)$", r"^\.sqlx/", r"^extract/", PROSE, other_workflows("ci.yml")],
    "flows": [r"^apps/", RUST_TESTS, PROSE, other_workflows("image.yml")],
    "bridge": [KOTLIN, WALK, E2E, PROSE, r"^extract/", r"^web/src/.*\.(svelte|css|ts)$", other_workflows("android-kotlin.yml")],
    "apk": [WALK, E2E, PROSE, RUST_TESTS, r"^extract/", other_workflows("android-kotlin.yml")],
    # The app and the server together.
    "walk": [PROSE, RUST_TESTS, E2E, other_workflows("android-kotlin.yml")],
    "desktop": [r"^apps/android/", E2E, PROSE, r"^extract/", other_workflows("app.yml")],
    "phone": [r"^apps/android/", E2E, PROSE, RUST_TESTS, r"^extract/", other_workflows("app.yml")],
}


def artifact(check, files):
    """`files`: (path, hash of its contents). A part of a check ("walk 1/12") covers what the check does."""
    out = [re.compile(p) for p in EXCEPT[check.split()[0]]]
    h = hashlib.sha256()
    for path, content in sorted(files):
        h.update(f"{path}\0{'' if any(p.search(path) for p in out) else content}\n".encode())
    return f"passed-{re.sub('[^a-z0-9]+', '-', check)}-{h.hexdigest()[:32]}"


def tracked():
    said = subprocess.run(["git", "ls-tree", "-r", "-z", "HEAD"], check=True, capture_output=True, text=True).stdout
    rows = (row.split("\t", 1) for row in said.split("\0") if row)
    return [(path, meta) for meta, path in rows]


def is_there(found, repository):
    """An artifact of a fork's pull request says nothing here."""
    return any(
        not a["expired"] and (a.get("workflow_run") or {}).get("head_repository_id") == repository
        for a in found["artifacts"]
    )


def asked(name):
    url = f"{os.environ['GITHUB_API_URL']}/repos/{os.environ['GITHUB_REPOSITORY']}/actions/artifacts?per_page=100&name="
    head = {"Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}", "Accept": "application/vnd.github+json"}
    try:
        with urllib.request.urlopen(urllib.request.Request(url + urllib.parse.quote(name), headers=head), timeout=20) as r:
            return is_there(json.load(r), int(os.environ["GITHUB_REPOSITORY_ID"]))
    except (OSError, ValueError, KeyError) as e:
        print(f"::warning::whether {name} is there can't be told: {e}")
        return False


def main(checks):
    files = tracked()
    names = {c: artifact(c, files) for c in checks}
    passed = [c for c in checks if asked(names[c])]
    for c in checks:
        print(f"{c}: {'passed already with these files' if c in passed else 'runs'} ({names[c]})")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        out.write(f"names={json.dumps(names)}\npassed={json.dumps(passed)}\n")
        out.write(f"left={json.dumps([c for c in checks if c not in passed])}\n")


def self_test():
    base = {"crates/a/src/lib.rs": "1", "crates/a/tests/it/x.rs": "1", "web/src/App.svelte": "1", "docs/design/A.md": "1"}

    def changed(check, path):
        return artifact(check, base.items()) != artifact(check, {**base, path: "2"}.items())

    assert artifact("rust lint", base.items()) != artifact("rust tests rest", base.items())
    assert changed("rust tests rest", "crates/a/tests/it/x.rs") and changed("rust lint", "docs/design/A.md")
    assert not changed("rust", "web/src/App.svelte") and changed("web", "web/src/App.svelte")
    assert not changed("web", "crates/a/src/lib.rs") and changed("walk 1/12", "crates/a/src/lib.rs")
    assert not changed("walk 1/12", "crates/a/tests/it/x.rs")
    assert changed("rust", "crates/a/src/lib.rs")
    assert all(artifact(c, base.items()) != artifact(c, {**base, "new": ""}.items()) for c in EXCEPT), "names count"
    assert artifact("walk 1/12", base.items()) != artifact("walk 2/12", base.items())
    mine = {"expired": False, "workflow_run": {"head_repository_id": 7}}
    assert is_there({"artifacts": [mine]}, 7) and not is_there({"artifacts": [mine]}, 8)
    assert not is_there({"artifacts": [{**mine, "expired": True}]}, 7)


if __name__ == "__main__":
    self_test() if sys.argv[1:] == ["--self-test"] else main(sys.argv[1:])
