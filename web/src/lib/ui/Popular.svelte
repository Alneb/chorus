<script lang="ts">
  // An artist's songs, one list at a time: what they are known for, what one plays most, whole concerts. A start from
  // any song of the first plays them all. One place (owner, 2026-12-26: two lists under each other were the same twice).
  import type { Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { artistSongs, mostOf } from "../data";
  import type { Source } from "../player";
  import Concerts from "./Concerts.svelte";
  import Kinds from "./Kinds.svelte";
  import ListedSongs from "./ListedSongs.svelte";
  import Load from "./Load.svelte";
  import MostPlayed from "./MostPlayed.svelte";
  /** `id`: of an artist of the library, whose plays are counted. */
  interface Props { at: string; name: string; id?: Schemas["ArtistUid"]; source?: Source }
  const { at, name, id, source }: Props = $props();
  const FIRST = 5;
  const VIEWS = ["Popular", "You play most", "Concerts"] as const;
  type Heard = Awaited<ReturnType<typeof mostOf>>;
  let more = $state(false);
  let view: (typeof VIEWS)[number] = $state("Popular");
  let most: Heard = $state.raw([]);
  $effect(() => {
    const of = id;
    void changes.history;
    if (of === undefined) return;
    const put = (songs: Heard | undefined): void => { if (of === id && songs !== undefined) most = songs; };
    void mostOf.last(of).then(put);
    void mostOf(of).then(put, () => undefined);
  });
  // One or two songs say nothing about what one plays most.
  const views = $derived(VIEWS.filter((v) => v !== "You play most" || most.length > 2));
</script>

<section>
  <h2>Songs</h2>
  <Kinds label="Which songs" kinds={views.map((is) => ({ is }))} picked={view} pick={(v) => { view = v; more = false; }} />
  {#if view === "Concerts"}
    <Concerts {name} />
  {:else if view === "You play most"}
    <div class="most"><MostPlayed songs={most} under="album" /></div>
  {:else}
    <!-- Its place is kept while somebody is asked, so nothing below it jumps. -->
    <Load load={() => artistSongs(at)} last={() => artistSongs.last(at)}>
      {#snippet meanwhile()}
        <div class="kept" aria-busy="true"><p role="status">Looking up the songs they are best known for…</p></div>
      {/snippet}
      {#snippet children(known)}
        {#if known.songs.length > 0}
          <ListedSongs tracks={known.songs} cover={undefined} {...source === undefined ? {} : { source }} ranked shown={more ? known.songs.length : FIRST} />
          {#if known.songs.length > FIRST}<button type="button" aria-expanded={more} onclick={() => { more = !more; }}>{more ? "Show less" : "See more"}</button>{/if}
        {:else}<p class="none">Nobody can tell which songs they are best known for.</p>{/if}
      {/snippet}
    </Load>
  {/if}
</section>

<style>
  section {
    padding: 8px 0 14px;
  }
  h2,
  .most {
    padding: 0 var(--side);
  }
  .none {
    padding: 8px var(--side) 14px;
    color: var(--ink-soft);
  }
  section :global(ul) {
    padding-bottom: 0;
  }
  /* As tall as its first rows and "See more". */
  .kept {
    display: grid;
    place-items: center;
    height: 324px;
    margin: 0 var(--side);
    border-radius: var(--radius-control);
    background: var(--hover);
    color: var(--ink-soft);
  }
  button {
    min-height: 44px;
    margin-inline-start: var(--side);
    color: var(--ink-soft);
    font-weight: 650;
  }
  button:hover {
    color: var(--ink);
  }
  @media (max-width: 720px) {
    button {
      margin-inline-start: 18px;
    }
  }
</style>
