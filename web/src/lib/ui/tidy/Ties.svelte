<script lang="ts">
  // Who an artist belongs with: what the library says, and saying it by hand.
  import type { Schemas } from "../../api/client";
  import { notices } from "../../notices.svelte";
  import { href } from "../../router.svelte";
  import { TIE_CHOICES, tieName } from "../../ties";
  import Choose from "./Choose.svelte";
  type Tie = Schemas["RelationDto"];
  const { id, name, ties, say }: { id: Schemas["ArtistUid"]; name: string; ties: readonly Tie[]; say: (r: Schemas["RelationEdit"]) => Promise<void> } = $props();
  let as = $state(TIE_CHOICES[0]?.key ?? "");
  let adding = $state(false);
  const chosen = $derived(TIE_CHOICES.find((c) => c.key === as));
</script>

{#if ties.length === 0}<p>Bands and their members, other names, a singer’s own band: each is then named on the other’s page.</p>{/if}
{#if ties.length > 0}
  <ul>
    {#each ties as t (`${t.kind} ${t.outgoing} ${t.artist}`)}
      <li><span class="what"><a href={href({ page: "artist", id: t.artist })}><b>{t.name}</b></a><small>{tieName(t)}{t.source === "user" ? "" : " · from MusicBrainz"}</small></span>
        {#if t.source === "user"}<button type="button" class="quiet small" aria-label="Remove {t.name}" onclick={() => { notices.attempt(say({ kind: t.kind, outgoing: t.outgoing, artist: t.artist, holds: false })); }}>Remove</button>{/if}</li>
    {/each}
  </ul>
{/if}
{#if adding}
  <label><small>For {name} the other one goes under</small>
    <select class="field" bind:value={as}>{#each TIE_CHOICES as c (c.key)}<option value={c.key}>{c.label}</option>{/each}</select></label>
  <Choose kind="artist" start="" not={id} choose={(ref) => { if (ref.kind === "artist" && chosen !== undefined) notices.attempt(say({ kind: chosen.kind, outgoing: chosen.outgoing, artist: ref.id, holds: true })); }} />
{:else}<button type="button" class="quiet" onclick={() => { adding = true; }}>Add an artist</button>{/if}

<style>
  label {
    display: grid;
    gap: 7px;
    max-width: 320px;
  }
  a:hover {
    text-decoration: underline;
  }
</style>
