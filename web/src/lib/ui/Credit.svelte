<script lang="ts">
  // "A feat. B", each name a link.
  import type { Schemas } from "../api/client";
  import { href } from "../router.svelte";
  const { credit }: { credit: readonly Schemas["CreditPartDto"][] } = $props();
</script>

{#each credit as c, i (i)}<a href={href({ page: "artist", id: c.artist })}><b>{c.credited_as}</b></a>{c.join}{/each}

<style>
  a:hover {
    text-decoration: underline;
  }
</style>
