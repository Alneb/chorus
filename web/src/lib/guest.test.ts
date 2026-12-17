// Where a guest's addresses and names lead. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { forGuest, guestLink } from "./guest.ts";
import type { Route } from "./router.svelte";

void test("a guest's own pages open, and everything of the library shows Search", () => {
  const own: Route[] = [{ page: "search" }, { page: "loved" }, { page: "playlists" }, { page: "history" }, { page: "now" }, { page: "settings" }, { page: "lost" }];
  for (const to of own) assert.equal(forGuest(to, false), to);
  const closed: Route[] = [
    { page: "home" }, { page: "discover" }, { page: "albums" }, { page: "artists" }, { page: "songs" }, { page: "genres" }, { page: "composers" },
    { page: "marks" }, { page: "links" }, { page: "stats" }, { page: "server" }, { page: "server", tab: "people" }, { page: "tidy" }, { page: "downloads" },
  ];
  for (const to of closed) assert.deepEqual(forGuest(to, false), { page: "search" });
});
  for (const page of ["home", "discover", "albums", "artists", "songs", "genres", "composers", "marks", "links", "stats", "server", "tidy", "downloads"] as const) assert.deepEqual(forGuest({ page }, false), { page: "search" });
void test("without the server, home is the music on the device", () => {
  assert.deepEqual(forGuest({ page: "home" }, true), { page: "home" });
  assert.deepEqual(forGuest({ page: "albums" }, true), { page: "search" });
});

void test("an artist leads to their page by name; a page a guest lacks leads nowhere", () => {
  assert.deepEqual(guestLink(undefined, "Ana Sample"), { page: "found", what: "artist", at: "name:Ana Sample" });
  assert.equal(guestLink({ page: "stats" }), undefined);
  assert.deepEqual(guestLink({ page: "playlists" }), { page: "playlists" });
  assert.equal(guestLink(undefined), undefined);
});
