<script module lang="ts">
  // A song was two: what names only the song stayed with the first one (loves, stars, places in
  // playlists), as nobody but the listener knows which of the two was meant (MANUAL-EDITS.md).
  import type { Schemas } from "../../api/client";
  type Uid = Schemas["RecordingUid"];
  let split: { from: Uid; into: Uid } | undefined = $state.raw();
  /** Said by whoever splits a song, just before the page of the new one opens. */
  export function wasSplit(from: Uid, into: Uid): void {
    split = { from, into };
  }
</script>

<script lang="ts">
  import { api } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must, playlist, playlists, type Playlist } from "../../data";
  import { marks } from "../../marks.svelte";
  import { notices } from "../../notices.svelte";
  import { editable } from "../../playlists";
  import { href } from "../../router.svelte";
  import Load from "../Load.svelte";
  const { song }: { song: Uid } = $props();

  interface Place { list: Playlist; entry: Schemas["PlaylistEntryUid"] }

  const from = $derived(split?.into === song ? { kind: "recording" as const, id: split.from } : undefined);
  const into = $derived({ kind: "recording" as const, id: song });
  const given = $derived(from === undefined ? undefined : marks.stars(from));

  /** One list after the other: only the ones this person may change, and only entries bound to no file. */
  async function places(of: Uid): Promise<Place[]> {
    const found: Place[] = [];
    for (const list of (await playlists()).playlists.filter(editable)) {
      const { entries } = await playlist(list.id);
      found.push(...entries.filter((e) => e.recording === of).map((e) => ({ list, entry: e.id })));
    }
    return found;
  }

  async function moved({ list, entry }: Place): Promise<void> {
    must(await api.POST("/api/playlists/{id}/entries/match", { params: { path: { id: list.id } }, body: { entry, recording: song } }));
    changes.saw("playlists");
  }
</script>

{#if from !== undefined}
  <fieldset><legend>What stayed with the other song</legend>
    <p>Listens went with the files. These name only the song: move the ones that meant this one.</p>
    <ul>
      {#if marks.loved(from) || marks.hated(from)}
        {@const loved = marks.loved(from)}
        <li><span>{loved ? "Your love" : "Your “don’t like”"}</span>
          <button type="button" class="quiet small" onclick={() => { if (loved) { marks.love(into, true); marks.love(from, false); } else { marks.hate(into, true); marks.hate(from, false); } }}>Move it here</button></li>
      {/if}
      {#if given !== undefined}
        <li><span>Your {given} of 5 stars</span><button type="button" class="quiet small" onclick={() => { marks.rate(into, given); marks.rate(from, undefined); }}>Move them here</button></li>
      {/if}
      {#if marks.away(from)}
        <li><span>Never played again</span><button type="button" class="quiet small" onclick={() => { marks.turnAway(into, true); marks.turnAway(from, false); }}>Move it here</button></li>
      {/if}
      <Load on={changes.playlists} load={() => places(from.id)}>
        {#snippet children(all)}
          {#each all as p (p.entry)}
            <li><span>In <a href={href({ page: "playlist", id: p.list.id })}>{p.list.name}</a></span><button type="button" class="quiet small" onclick={() => { notices.attempt(moved(p)); }}>Move it here</button></li>
          {:else}<li class="soft">None of your playlists has it.</li>{/each}
        {/snippet}
      </Load>
    </ul>
    <button type="button" class="quiet" onclick={() => { split = undefined; }}>Done</button>
  </fieldset>
{/if}

<style>
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 6px 0;
  }
  a {
    font-weight: 600;
  }
  .soft {
    color: var(--ink-soft);
  }
</style>
