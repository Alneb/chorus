<script lang="ts">
  // How often the person played this song or this artist, first and last. The page is whole without it.
  import { api, type Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { must } from "../data";
  import { playedLine } from "../format";
  import Load from "./Load.svelte";
  type Of = { kind: "song"; id: Schemas["RecordingUid"] } | { kind: "artist"; id: Schemas["ArtistUid"] };
  const { of }: { of: Of } = $props();
  const load = async (): Promise<Schemas["PlayedOut"]> => must(of.kind === "song"
    ? await api.GET("/api/listens/songs/{id}", { params: { path: { id: of.id } } })
    : await api.GET("/api/listens/artists/{id}", { params: { path: { id: of.id } } }));
</script>

{#key of.id}
  <Load on={changes.history} {load} extra>
    <!-- Its line is kept free, so nothing under it moves when it comes. -->
    {#snippet meanwhile()}<p aria-hidden="true">&nbsp;</p>{/snippet}
    {#snippet children({ plays, first_at, last_at })}
      <p>{playedLine(plays, first_at ?? 0, last_at ?? 0)}</p>
    {/snippet}
  </Load>
{/key}

<style>
  p {
    color: var(--ink-soft);
    font-size: 13px;
  }
</style>
