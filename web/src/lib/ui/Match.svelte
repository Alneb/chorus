<script lang="ts">
  // An entry the library has no song for: find it at the stream sources, or say which song it is.
  import { api, type Schemas } from "../api/client";
  import { must, search, type Entry } from "../data";
  import { clock, provider } from "../format";
  import { notices } from "../notices.svelte";
  import { find, match } from "../playlists";
  import Load from "./Load.svelte";
  const { id, entry, mine }: { id: Schemas["PlaylistUid"]; entry: Entry; mine: boolean } = $props();
  type Offer = Schemas["RemoteHitDto"];

  const h = $derived(entry.hints);
  let busy = $state(false);
  let choosing = $state(false);
  let offers: readonly Offer[] = $state.raw([]);
  let said = $state("");
  let typed = $derived([h.artist, h.title].filter((x) => typeof x === "string").join(" "));
  let q = $state("");

  const ANSWERS: Record<Schemas["EntryLookup"], string> = {
    found: "Found.", unsure: "Is it one of these?", no_name: "It has no title to look for.",
    no_result: "No source has it.", no_provider: "This server has no stream sources set up.",
  };

  async function look(): Promise<void> {
    busy = true;
    try {
      const found = await find(id, entry.id);
      said = ANSWERS[found.outcome];
      offers = found.offers;
    } finally {
      busy = false;
    }
  }

  async function take(o: Offer): Promise<void> {
    if (o.hit === null || o.hit === undefined) return;
    const { track } = must(await api.POST("/api/discover/materialise", { body: { hit: o.hit } }));
    await match(id, entry.id, track.recording);
  }
</script>

<li>
  <span class="what"><b class="cut">{h.title ?? h.location ?? "Unnamed"}</b><small class="cut">{[h.artist, h.album].filter((x) => typeof x === "string" && x !== "").join(" · ")}</small></span>
  {#if said !== ""}<small>{said}</small>{/if}
  {#if mine}
    <button type="button" class="quiet small" disabled={busy} onclick={() => { notices.attempt(look()); }}>{busy ? "Looking…" : "Find a stream"}</button>
    <button type="button" class="quiet small" aria-expanded={choosing} onclick={() => { choosing = !choosing; q = typed; }}>Choose a song</button>
  {/if}
  {#if offers.length > 0}
    <ul>
      {#each offers as o (o.provider + o.provider_ref)}
        <li class="row"><button type="button" class="pick" onclick={() => { notices.attempt(take(o)); }}><b class="cut">{o.title}</b><small class="cut">{o.artists.join(", ")} · {provider(o.provider)} · {clock(o.duration_ms)}</small></button></li>
      {/each}
    </ul>
  {/if}
  {#if choosing}
    <form onsubmit={(e) => { e.preventDefault(); q = typed; }}>
      <input class="field" aria-label="Look in your library" bind:value={typed} autocomplete="off" />
      <button type="submit" class="quiet small">Search</button>
    </form>
    {#key q}
      <Load load={() => search(q)}>
        {#snippet children(r)}
          <ul>
            {#each r.tracks.slice(0, 8) as t (t.id)}
              <li class="row"><button type="button" class="pick" onclick={() => { notices.attempt(match(id, entry.id, t.recording)); }}><b class="cut">{t.title}</b><small class="cut">{t.artist} · {t.album} · {clock(t.duration_ms)}</small></button></li>
            {:else}
              <li class="row"><small>Your library has nothing like it.</small></li>
            {/each}
          </ul>
        {/snippet}
      </Load>
    {/key}
  {/if}
</li>

<style>
  li {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 12px;
    align-items: center;
    min-height: 54px;
    padding: 7px 0;
    border-bottom: 1px solid var(--line);
  }
  .what {
    display: grid;
    flex: 1 1 220px;
    min-width: 0;
  }
  ul,
  form {
    flex-basis: 100%;
  }
  form {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  input {
    flex: 1;
  }
  .row {
    min-height: 0;
    padding: 0;
    border: 0;
  }
  .pick {
    display: grid;
    width: 100%;
    padding: 7px 12px;
    border-radius: var(--radius-control);
  }
  .pick:hover {
    background: var(--hover);
  }
</style>
