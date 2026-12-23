<script lang="ts">
  // One album or artist that isn't in the library: a click opens it in full. An artist near another may be here.
  import type { Snippet } from "svelte";
  import { remember, type FoundCard } from "../found";
  import Card from "./Card.svelte";
  import Cover from "./Cover.svelte";
  import { foundMenu, playFound } from "./foundMenu";
  const { card, round = false, corner }: { card: FoundCard; round?: boolean; corner?: Snippet | undefined } = $props();
  const to = $derived(card.to);
  const ours = $derived(to.page === "artist" ? { kind: "artist", artist: { id: to.id, name: card.title } } as const : undefined);
</script>

<Card of={ours} name={card.title} {to} {round} {corner} visit={() => { remember(card); }}
  play={() => { if (to.page === "found") playFound(to); }} more={(e) => { if (to.page === "found") foundMenu(e, to, card.title); }}>
  {#snippet picture()}<Cover url={card.cover} name={card.title} size={180} {round} />{/snippet}
  <span title={card.note}>{card.note}</span>
</Card>
