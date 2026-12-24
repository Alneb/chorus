<script lang="ts">
  // Songs found by a line of their lyrics, each with the line that was meant.
  import type { Subject } from "../actions/model";
  import type { Schemas } from "../api/client";
  import { openMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";

  type Hit = Schemas["LyricsHitDto"];
  const { hits, play }: { hits: readonly Hit[]; play: (i: number) => void } = $props();
  const subject = (h: Hit): Subject => ({ kind: "songs", tracks: [h.track], place: { in: "list" } });
</script>

<ul>
  {#each hits as h, i (h.track.id)}
    <li>
      <button type="button" onclick={() => { play(i); }} oncontextmenu={(e) => { openMenu(e, subject(h)); }}>
        <Cover url={h.track.cover_url} name={h.track.title} size={44} />
        <span class="names">
          <b class="cut">{h.track.title}<Latin text={h.track.title} /></b>
          <small class="cut">{h.track.artist}</small>
        </span>
        <q dir="auto">{h.line}</q>
      </button>
    </li>
  {/each}
</ul>

<style>
  ul {
    padding: 0 16px;
  }
  button {
    display: grid;
    grid-template-columns: 44px minmax(0, 2fr) minmax(0, 3fr);
    align-items: center;
    gap: 14px;
    width: 100%;
    padding: 7px 12px;
    border-radius: 8px;
    text-align: start;
  }
  button:hover {
    background: var(--hover);
  }
  .names {
    display: grid;
    min-width: 0;
  }
  small,
  q {
    color: var(--ink-soft);
  }
  q {
    overflow-wrap: anywhere;
  }
  @media (max-width: 720px) {
    button {
      grid-template-columns: 44px minmax(0, 1fr);
      gap: 4px 14px;
    }
    q {
      grid-column: 2;
    }
  }
</style>
