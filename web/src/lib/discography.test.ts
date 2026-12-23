import assert from "node:assert/strict";
import { test } from "node:test";
import { others, wanted } from "./discography.ts";

const album = (title: string, album_type: string | null, held = 0): Parameters<typeof wanted>[0][number] => ({ at: `musicbrainz:${title}`, title, album_type, held });

void test("all their albums: those without a file here, no live albums or compilations", () => {
  const all = [album("Studio", "album"), album("Unsaid", null), album("Here", "album", 3), album("Single", "single"), album("EP", "ep"), album("Live", "live"), album("Best of", "compilation")];
  assert.deepEqual(wanted(all).map((a) => a.title), ["Studio", "Unsaid", "Single", "EP"]);
  assert.deepEqual(others(all).map((a) => a.shelf), ["Albums", "Albums", "Singles and EPs", "Singles and EPs", "Live, compilations and more", "Live, compilations and more"]);
});
