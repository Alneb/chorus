// Where a guest's addresses and names lead. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { forGuest, guestLink } from "./guest.ts";
import type { Route } from "./router.svelte";

void test("a guest's own pages open, and everything of the library shows Search", () => {
  const own: Route[] = [{ page: "home" }, { page: "search" }, { page: "albums" }, { page: "artists" }, { page: "loved" }, { page: "playlists" }, { page: "history" }, { page: "learned" }, { page: "now" }, { page: "settings" }, { page: "lost" }];
  for (const to of own) assert.equal(forGuest(to), to);
  const closed: Route[] = [
    { page: "songs" }, { page: "genres" }, { page: "composers" }, { page: "label", name: "Quay" }, { page: "series", id: "1" },
    { page: "marks" }, { page: "links" }, { page: "stats" }, { page: "map" }, { page: "server" }, { page: "server", tab: "people" }, { page: "tidy" }, { page: "downloads" }, { page: "device" }, { page: "wanted" }, { page: "bandcamp" },
  ];
  for (const to of closed) assert.deepEqual(forGuest(to), { page: "search" });
});

void test("an artist leads to their page by name; a page a guest lacks leads nowhere", () => {
  assert.deepEqual(guestLink(undefined, "Ana Sample"), { page: "found", what: "artist", at: "name:Ana Sample" });
  assert.equal(guestLink({ page: "stats" }), undefined);
  assert.deepEqual(guestLink({ page: "playlists" }), { page: "playlists" });
  assert.equal(guestLink(undefined), undefined);
});
