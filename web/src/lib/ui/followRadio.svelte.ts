import { player } from "../player";
import { radio } from "../radio.svelte";

/** While the component lives, keep `radio` up to date: the server's radio follows the queue, so any change of its songs is another answer. */
export function followRadio(): void {
  const queue = $derived(`${player.track?.id ?? ""}:${player.following.map((e) => e.id).join(",")}`);
  $effect(() => {
    if (queue === "") return;
    const soon = setTimeout(() => void radio.read(), 250);
    return () => { clearTimeout(soon); };
  });
}
