// What this device keeps (lib/offline.svelte.ts), as something to open.
import type { Schemas } from "../api/client";
import { group, track } from "../data";
import type { PinRef } from "../offline.svelte";
import { router } from "../router.svelte";

async function shown(album: Schemas["ReleaseGroupUid"]): Promise<Schemas["ReleaseUid"]> {
  const { edition, rule_pick } = (await group(album)).default;
  return edition ?? rule_pick;
}

/** To the page of what is kept; an album's is its default edition's. */
export async function openKept(pin: PinRef): Promise<void> {
  switch (pin.kind) {
    case "album":
      router.go({ page: "album", id: await shown(pin.id) });
      break;
    case "track":
      router.go({ page: "song", id: (await track(pin.id)).recording });
      break;
    case "loved":
      router.go({ page: "loved" });
      break;
    case "artist":
      router.go({ page: "artist", id: pin.id });
      break;
    case "playlist":
      router.go({ page: "playlist", id: pin.id });
  }
}
