// Which questions of Tidy up are alike. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "./api/client";
import { alike, asks } from "./questions.ts";

type Review = Pick<Schemas["ReviewDto"], "kind" | "evidence">;
const review = (kind: Review["kind"], ...evidence: Review["evidence"]): Review => ({ kind, evidence });
const length = (delta_ms: number): Review["evidence"][number] => ({ kind: "duration", delta_ms });

void test("questions are put together by why they are asked", () => {
  const groups = alike([
    review("merge_recordings", length(4900)),
    review("merge_recordings", length(300)),
    review("merge_recordings", length(-3100)),
    review("merge_recordings"),
    review("merge_recordings", length(300), { kind: "live_album" }),
    review("match_mb", { kind: "tracks", agreeing: 9, of: 9 }),
    review("match_mb", { kind: "tracks", agreeing: 5, of: 9 }),
  ]);
  assert.deepEqual(groups.map((g) => [g.key, g.items.length]), [["song-length", 2], ["song-code", 1], ["song-unknown", 1], ["song-live", 1], ["album-every", 1], ["album-some", 1]]);
});

void test("nothing a person reads names an internal code", () => {
  const kinds: Review["kind"][] = ["merge_recordings", "merge_releases", "group_editions", "match_mb"];
  for (const k of kinds) {
    const [g] = alike([review(k)]);
    const { ask, yes, no } = asks(k);
    const words = [ask, yes, no, g?.title ?? "", g?.why ?? ""].join(" ");
    assert.doesNotMatch(words, /\bmb\b|_|isrc/i, k);
  }
});
