<script lang="ts">
  // An entry the library has no song for: find it at the stream sources, or say which song it is.
  import { api, type Schemas } from "../api/client";
  import { must, type Entry } from "../data";
  import { clock, provider } from "../format";
  import { notices } from "../notices.svelte";
  import { find, match } from "../playlists";
  import Choose from "./tidy/Choose.svelte";
  const { id, entry, mine }: { id: Schemas["PlaylistUid"]; entry: Entry; mine: boolean } = $props();
  type Offer = Schemas["RemoteHitDto"];

  const h = $derived(entry.hints);
  let busy = $state(false);
  let choosing = $state(false);
  let offers: readonly Offer[] = $state.raw([]);
  let said = $state("");
  const words = $derived([h.artist, h.title].filter((x) => typeof x === "string").join(" "));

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
    <button type="button" class="quiet small" aria-expanded={choosing} onclick={() => { choosing = !choosing; }}>Choose a song</button>
  {/if}
  {#if offers.length > 0}
    <ul>
      {#each offers as o (o.provider + o.provider_ref)}
        <li class="row"><button type="button" class="pick" onclick={() => { notices.attempt(take(o)); }}><b class="cut">{o.title}</b><small class="cut">{o.artists.join(", ")} · {provider(o.provider)} · {clock(o.duration_ms)}</small></button></li>
      {/each}
    </ul>
  {/if}
  {#if choosing}
    <Choose kind="recording" start={words} choose={(song) => { if (song.kind === "recording") notices.attempt(match(id, entry.id, song.id)); }} />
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
  ul {
    flex-basis: 100%;
  }
  .row {
    min-height: 0;
    padding: 0;
    border: 0;
  }
</style>
