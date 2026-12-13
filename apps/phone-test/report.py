"""What the phone measured: did the sound go on while the screen was off and the page asleep?"""
import json
import pathlib
import sys

out = pathlib.Path(sys.argv[1])
samples = [json.loads(line) for line in (out / "samples.jsonl").read_text().splitlines()]
samples = [s for s in samples if s["elapsed_ms"] > 0]
events = [(int(at), what) for at, what in (line.split(" ", 1) for line in (out / "events.log").read_text().splitlines())]
if not samples:
    sys.exit("no music was played")


def clock(ms: int) -> str:
    return f"{ms // 3_600_000}:{ms // 60_000 % 60:02}:{ms // 1000 % 60:02}"


began, end, last = samples[0]["boot_ms"] - samples[0]["elapsed_ms"], samples[-1]["boot_ms"], samples[-1]
dark, off = 0, None
for at, what in [*events, (end, "SCREEN_ON")]:
    if what.startswith("SCREEN_OFF"):
        off = max(at, began)
    elif what.startswith("SCREEN_ON") and off is not None:
        dark, off = dark + max(0, min(at, end) - off), None
print(f"played        {clock(last['elapsed_ms'])}, {last['songs']} songs, output: {last['audio']}")
print(f"screen off    {clock(dark)}")
print(f"sound lost    {last['lost_ms'] / 1000:.1f} s in all, worst {last['worst_gap_ms'] / 1000:.1f} s")
print(f"page asleep   {clock(last['longest_page_silence_ms'])} at most")
print(f"problems      {sorted({s['error'] for s in samples if s['error']}) or 'none'}")
holes = [(a, b) for a, b in zip(samples, samples[1:]) if b["boot_ms"] - a["boot_ms"] > 15_000]
print(f"log holes     {[clock(b['boot_ms'] - a['boot_ms']) for a, b in holes] or 'none'}")
for at, what in events:
    print(f"  {clock(at - began) if at >= began else 'before':>8}  {what}")
