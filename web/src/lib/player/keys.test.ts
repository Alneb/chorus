import assert from "node:assert/strict";
import { test } from "node:test";
import { act, ACTIONS, artwork, placeOf, type Action, type Keys } from "./keys.ts";

/** A player that plays or not, and what the keys made of it. */
function player(playing: boolean): { keys: Keys; did: string[]; now: () => boolean } {
  const did: string[] = [];
  let on = playing;
  const keys: Keys = {
    play: () => { on = true; },
    pause: () => { on = false; },
    next: () => did.push("next"),
    previous: () => did.push("previous"),
    seek: (ms) => did.push(`seek ${String(ms)}`),
    at: () => 60_000,
  };
  return { keys, did, now: () => on };
}

void test("every key does what it says, whatever the player is at", () => {
  const plays: Record<Action, boolean | undefined> = {
    play: true, pause: false, stop: false,
    nexttrack: undefined, previoustrack: undefined, seekto: undefined, seekforward: undefined, seekbackward: undefined,
  };
  for (const action of ACTIONS) {
    for (const before of [true, false]) {
      const p = player(before);
      act(p.keys, action);
      act(p.keys, action);
      assert.equal(p.now(), plays[action] ?? before, `${action} twice, playing: ${String(before)}`);
    }
  }
});

void test("the keys for a place in the song", () => {
  const { keys, did } = player(true);
  act(keys, "seekto", { seekTime: 0 });
  act(keys, "seekto");
  act(keys, "seekforward");
  act(keys, "seekbackward", { seekOffset: 30 });
  assert.deepEqual(did, ["seek 0", "seek 70000", "seek 30000"]);
});

void test("a place the browser takes", () => {
  assert.deepEqual(placeOf(61_000, 240_000), { duration: 240, position: 61, playbackRate: 1 });
  assert.equal(placeOf(61_000, 240_000, 150)?.playbackRate, 1.5);
  assert.equal(placeOf(241_000, 240_000)?.position, 240, "past the end");
  assert.equal(placeOf(5000, 0), undefined, "a length nobody knows");
});

void test("a cover has full addresses that keep their signature", () => {
  const all = artwork("/cover/x?s=u&exp=5&sig=ab", "https://music.example/album/1");
  assert.equal(all[0]?.src, "https://music.example/cover/x?s=u&exp=5&sig=ab&size=128");
  assert.deepEqual(all.map((a) => a.sizes), ["128x128", "256x256", "512x512"]);
  assert.deepEqual(artwork(null, "https://music.example/"), []);
});
