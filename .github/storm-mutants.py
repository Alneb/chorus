"""Takes one known fix out at a time and says which tests notice."""
import pathlib, subprocess
SRC = pathlib.Path("crates/chorus-client-core/src")
STORM = "phones_and_server_agree"
MUTANTS = [
    ("a commit nobody waits for leaves no note", "mirror.rs",
     "        let done = tokio::spawn(async move {", "        let done = std::panic::AssertUnwindSafe(async move {",
     "cut_short"),
    ("a copy forgets what was merged", "sync/copy.rs", "        self.ask_for_the_rest().await?;\n", "", "nobody_reads_any_more"),
    ("what was sent meanwhile isn't put on top", "mirror/answers.rs",
     "let acts = self.sent.since(asked);", "let acts = { let _ = self.sent.since(asked); Vec::new() };", STORM),
    ("an older answer replaces a newer one", "mirror/answers.rs",
     "let newer = self.sent.seen_since(asked);", "let newer: HashSet<DocKey> = { let _ = self.sent.seen_since(asked); HashSet::new() };", STORM),
    ("nothing is noted as unsure", "mirror/answers.rs",
     "        let since = i64::try_from(self.sent.asked())", "        if self.snap > i64::MIN { return Ok(()); }\n        let since = i64::try_from(self.sent.asked())", STORM),
    ("writes don't name themselves", "writes.rs", "api.for_write(next.uid)", "api.for_write(next.uid.filter(|_| false))", STORM),
    ("two passes at once", "sync.rs", "        let _alone = self.mirror.syncing().await;\n", "", STORM),
]
missed = []
for name, file, old, new, test in MUTANTS:
    path = SRC / file
    good = path.read_text()
    assert good.count(old) >= 1, name
    path.write_text(good.replace(old, new, 1))
    if test == "cut_short":
        path.write_text(path.read_text().replace("done.await.map_err(|_| sqlx::Error::WorkerCrashed)?", "done.0.await", 1))
    r = subprocess.run(["cargo", "test", "-p", "chorus-client-core", "--test", "it", "--", test, "--nocapture"],
                       capture_output=True, text=True)
    out = r.stdout + r.stderr
    built = "running " in out
    print(f"MUTANT {name}: {'NOTICED' if built and r.returncode else 'DID NOT BUILD' if not built else 'MISSED'}", flush=True)
    keep = [l for l in out.splitlines() if l.startswith(("=== STORM", "error", "phone:", "tablet:", "cut after"))]
    print("\n".join("    " + l[:250] for l in keep[:6]), flush=True)
    if not (built and r.returncode):
        missed.append(name)
    path.write_text(good)
assert not missed, missed
