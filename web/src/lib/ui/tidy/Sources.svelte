<script lang="ts">
  // What each metadata source answered so far.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count } from "../../format";
  import { onlyPlays, source } from "../../tidy";
  import Load from "../Load.svelte";
  const load = async (): Promise<Schemas["SourceStatus"][]> => must(await api.GET("/api/metadata/sources"));
</script>

<Load {load}>
  {#snippet children(all)}
    <ul>
      {#each all as s (s.source)}
        <li><span class="what"><b>{source(s.source)}</b><small>{[s.on ? "on" : onlyPlays(s.source) ? "for playing, not asked for tags" : "off", s.linked > 0 ? `${s.linked.toLocaleString()} linked` : "", s.claims > 0 ? count(s.claims, "value") : "", s.open_reviews > 0 ? count(s.open_reviews, "question") : ""].filter((x) => x !== "").join(" · ")}</small></span></li>
      {/each}
    </ul>
  {/snippet}
</Load>
