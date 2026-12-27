<script lang="ts">
  // What the artist wrote about an album on its Bandcamp page, and whom they credit.
  import { api } from "../api/client";
  import { must } from "../data";
  import About from "./About.svelte";
  import Load from "./Load.svelte";
  /** `at`: `chorus:<id>` or `bandcamp:<page>`. */
  const { at }: { at: string } = $props();
</script>

<Load extra on={at} load={async () => must(await api.GET("/api/bandcamp/notes", { params: { query: { at } } }))}>
  {#snippet children(notes)}
    {@const text = [notes.about ?? "", notes.credits ?? ""].filter((t) => t !== "").join("\n\n")}
    {#if text !== ""}<About title="From the artist" name="" info={{ links: [], text: { text, source: "bandcamp", page: notes.page ?? null } }} />{/if}
  {/snippet}
</Load>
