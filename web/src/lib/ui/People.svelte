<script lang="ts">
  // Who took part in an album, or in one song of it, as Discogs' public file says. Nothing where nothing is known.
  import type { Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { albumPeople } from "../data";
  import { count } from "../format";
  import { takers } from "../people";
  import { href } from "../router.svelte";
  import Load from "./Load.svelte";
  const { release, song }: { release: Schemas["ReleaseUid"]; song?: Schemas["RecordingUid"] } = $props();
  /** So many are shown before somebody asks for the rest. */
  const FIRST = 12;
  let whole = $state(false);
</script>

<Load extra on={changes.library} load={() => albumPeople(release)} last={() => albumPeople.last(release)}>
  {#snippet children(said)}
    {@const all = takers(said, song)}
    {#if all.length > 0}
      <section>
        <h2>Who took part</h2>
        <ul>
          {#each whole ? all : all.slice(0, FIRST) as t (t.name)}
            <li>
              {#if t.artist === null}<b>{t.name}</b>{:else}<a href={href({ page: "artist", id: t.artist })}><b>{t.name}</b></a>{/if}
              <small>{t.did.join(", ")}{t.songs === undefined ? "" : ` · on ${count(t.songs, "song")}`}</small>
            </li>
          {/each}
        </ul>
        <p>
          {#if all.length > FIRST}<button type="button" class="quiet" onclick={() => { whole = !whole; }}>{whole ? "Show fewer" : `Show all ${String(all.length)}`}</button>{/if}
          {#if said.discogs !== null && said.discogs !== undefined}<small>From <a href="https://www.discogs.com/release/{said.discogs}" target="_blank" rel="noreferrer">an edition at Discogs</a></small>{/if}
        </p>
      </section>
    {/if}
  {/snippet}
</Load>

<style>
  section {
    padding: 12px var(--side);
  }
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 10px 20px;
    margin: 8px 0;
    padding: 0;
    list-style: none;
  }
  li small {
    display: block;
    color: var(--ink-soft);
  }
  p {
    display: flex;
    align-items: center;
    gap: 14px;
    color: var(--ink-soft);
  }
  a:hover {
    text-decoration: underline;
  }
</style>
