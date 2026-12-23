import assert from "node:assert/strict";
import { test } from "node:test";
import { streamLine } from "./streamProgress.ts";

void test("a streamed song says what is happening while it loads", () => {
  assert.equal(
    streamLine({ playing: true, waiting: true, streamed: true, provider: "YouTube Music", activity: { phase: "resolving", bytes: 0, total: null, reason: null } }),
    "Asking YouTube Music where the audio is…",
  );
  assert.equal(
    streamLine({ playing: true, waiting: true, streamed: true, provider: "YouTube Music", activity: { phase: "fetching", bytes: 500, total: 2000, reason: null } }),
    "Fetching 500 bytes of 2 KB (25%)…",
  );
  assert.equal(
    streamLine({ playing: true, waiting: true, streamed: true, provider: "YouTube Music", activity: { phase: "fetching", bytes: 0, total: null, reason: null } }),
    "Fetching from YouTube Music…",
  );
  assert.equal(
    streamLine({
      playing: true,
      waiting: true,
      streamed: true,
      provider: "YouTube Music",
      buffered: 42.4,
      activity: { phase: "fetching", bytes: 5000, total: null, reason: null },
    }),
    "Fetching 5 KB…",
  );
  assert.equal(streamLine({ playing: true, waiting: true, streamed: false, buffered: 42.4 }), "Buffering 42%");
  assert.equal(streamLine({ playing: true, waiting: true, streamed: false, buffered: 100 }), "Starting…");
  assert.equal(streamLine({ playing: true, waiting: true, streamed: false }), "Buffering…");
});

void test("a failure keeps its reason, and a playing song says nothing", () => {
  assert.equal(
    streamLine({ playing: false, waiting: false, streamed: true, activity: { phase: "failed", bytes: 0, total: null, reason: "not found" } }),
    "Couldn’t play: not found",
  );
  assert.equal(streamLine({ playing: false, waiting: false, streamed: true }), undefined);
});

// Review 2026-12-15 (downloads R7): the retry played while the bar still said "Couldn’t play".
void test("a song that sounds after a retry is not said to have failed", () => {
  const activity = { phase: "failed", bytes: 0, total: null, reason: "not found" } as const;
  assert.equal(streamLine({ playing: true, waiting: false, streamed: true, activity }), undefined);
});
