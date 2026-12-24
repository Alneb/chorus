<script lang="ts">
  // The queues left by starting something else, to go back to: each goes on with the song it was at.
  import { api, type Schemas } from "../api/client";
  import { must, track as fetchTrack, type Track } from "../data";
  import { ago, count } from "../format";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import Cover from "./Cover.svelte";

  type Past = Schemas["PastQueueDto"];
  let past: readonly { q: Past; t: Track | undefined }[] = $state.raw([]);
  $effect(() => {
    void (async () => {
      const all = (await api.GET("/api/queue/past").catch(() => undefined))?.data ?? [];
      const songs = await Promise.all(all.map((q) => fetchTrack(q.current).catch(() => undefined)));
      past = all.map((q, i) => ({ q, t: songs[i] }));
    })();
  });

  const WHOLE: Partial<Record<Past["source"]["kind"], string>> = { library: "All songs", liked: "Loved songs", mix: "A mix", search: "A search" };
  const name = (q: Past, t: Track | undefined): string => q.name ?? WHOLE[q.source.kind] ?? (t === undefined ? "Songs" : `${t.title} and others`);
  async function back(q: Past): Promise<void> {
    const songs = must(await api.GET("/api/queue/past/{id}", { params: { path: { id: q.id } } }));
    player.play(songs.source, songs.tracks, songs.start);
  }
</script>

{#if past.length > 0}
  <h4 aria-level="3">Earlier queues</h4>
  <ul>
    {#each past as { q, t } (q.id)}
      <li>
        <button type="button" onclick={() => { notices.attempt(back(q)); }}>
          <Cover url={t?.cover_url} name={t?.album ?? " "} size={40} />
          <span class="names"><b>{name(q, t)}</b><small>{count(q.songs, "song")}{t === undefined ? "" : `, at ${t.title}`}, {ago(q.left_at)}</small></span>
        </button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  h4 {
    padding: 18px 0 8px;
    font-size: var(--size-small);
    font-weight: 700;
  }
  button {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr);
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 56px;
    border-radius: var(--radius-control);
    text-align: start;
  }
  button:hover {
    background: var(--hover);
  }
  .names {
    min-width: 0;
    display: grid;
  }
  .names > * {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  small {
    color: var(--ink-soft);
  }
</style>
