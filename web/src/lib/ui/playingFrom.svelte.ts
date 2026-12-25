import { untrack } from "svelte";
import { player } from "../player";
import { radio } from "../radio.svelte";
import { originOf, type Origin } from "./origin";
import { named } from "./originNamed";

/** What the list that plays was started from, while the component lives. `now` is `undefined` when nothing plays. */
export function playingFrom(): { readonly now: Origin | undefined } {
  /** The playlist or artist, once its name is here. */
  let origin: Origin | undefined = $state.raw();
  const from = $derived(radio.now === undefined ? player.source : undefined);
  const key = $derived(JSON.stringify(from));
  $effect(() => {
    const asked = key;
    origin = undefined;
    // Without its name (offline, or gone) the album is said instead.
    named(untrack(() => from)).then((o) => { if (asked === key) origin = o; }, () => undefined);
  });
  const now = $derived(player.track === undefined ? undefined : origin ?? originOf(player.source, player.track, radio.now?.of.name));
  return { get now() { return now; } };
}
