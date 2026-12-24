<script lang="ts">
  // A song of the queue in its row: its cover plays it, its names and its length. The cells stand in the row's grid.
  import { clock } from "../format";
  import { player, type QueueEntry } from "../player";
  import { radio } from "../radio.svelte";
  import Cover from "./Cover.svelte";
  import type { QueueNames } from "./queueNames.svelte";
  import SongNames from "./SongNames.svelte";
  /** `still`: rows are being picked, so the cover plays nothing. */
  const { e, names, still }: { e: QueueEntry; names: QueueNames; still: boolean } = $props();
  const t = $derived(names.of(e));
  const why = $derived([radio.fresh(e.id) ? "New to you" : undefined, radio.why(e.id)].filter((w) => w !== undefined).join(" · ") || undefined);
</script>

<button type="button" class="pic" tabindex="-1" aria-label="Play {t?.title ?? ''}" disabled={t === undefined || still} onclick={(ev) => { ev.stopPropagation(); player.jump(e.id); }}><Cover url={t?.cover_url} name={t?.album ?? " "} size={40} /></button>
{#if t !== undefined}<span class="song" class:open={radio.open(e.id)}><SongNames {t} album={false} from={t} {why} /></span>{:else if names.unread(e)}<span class="names unread"><b class="cut">This song’s name couldn’t be read</b><button type="button" onclick={(ev) => { ev.stopPropagation(); names.retry(); }}>Try again</button></span>{:else}<b class="names">…</b>{/if}
<small class="figures">{clock(t?.duration_ms)}</small>

<style>
  .pic {
    --cover-radius: 6px;
  }
  .song {
    min-width: 0;
  }
  /* It may still change: the ones that stay stand out. */
  .open :global(b) {
    color: var(--ink-soft);
    font-weight: 500;
  }
  .unread {
    display: grid;
    justify-items: start;
    min-width: 0;
  }
  .unread button {
    color: var(--accent);
    font-size: var(--size-small);
  }
</style>
