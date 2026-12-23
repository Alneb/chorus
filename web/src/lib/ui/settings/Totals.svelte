<script lang="ts">
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count } from "../../format";
  import Load from "../Load.svelte";
  const load = async (): Promise<Schemas["LibraryStats"]> => must(await api.GET("/api/library/stats"));
</script>

<fieldset>
  <legend>What the library has</legend>
  <Load {load}>
    {#snippet children(s)}
      <p>{count(s.recordings, "song")} on {count(s.releases, "album")} by {count(s.artists, "artist")}, in {count(s.files, "file")}.</p>
      <p class="kinds">{s.by_codec.map((c) => `${c.codec.toUpperCase()} ${c.files.toLocaleString()}`).join(" · ")}</p>
    {/snippet}
  </Load>
</fieldset>

<style>
  .kinds {
    flex-basis: 100%;
    color: var(--ink-soft);
  }
</style>
