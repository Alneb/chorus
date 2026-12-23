<script lang="ts">
  // A song of the queue in its row: its cover plays it, its names and its length. The cells stand in the row's grid.
  import { clock } from "../format";
  import { player, type QueueEntry } from "../player";
  import Cover from "./Cover.svelte";
  import type { QueueNames } from "./queueNames.svelte";
  import SongNames from "./SongNames.svelte";
  /** `still`: rows are being picked, so the cover plays nothing. */
  const { e, names, still }: { e: QueueEntry; names: QueueNames; still: boolean } = $props();
  const t = $derived(names.of(e));
</script>

<button type="button" class="pic" tabindex="-1" aria-label="Play {t?.title ?? ''}" disabled={t === undefined || still} onclick={(ev) => { ev.stopPropagation(); player.jump(e.id); }}><Cover url={t?.cover_url} name={t?.album ?? " "} size={40} /></button>
{#if t !== undefined}<SongNames {t} album={false} from={t} />{:else if names.unread(e)}<span class="names unread"><b class="cut">This song’s name couldn’t be read</b><button type="button" onclick={(ev) => { ev.stopPropagation(); names.retry(); }}>Try again</button></span>{:else}<b class="names">…</b>{/if}
<small class="figures">{clock(t?.duration_ms)}</small>

<style>
  .pic {
    --cover-radius: 6px;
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
