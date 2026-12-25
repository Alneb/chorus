<script lang="ts">
  // What was downloaded, to the server and to this device, and what was bought on Bandcamp: pages under one
  // heading. A browser keeps nothing, so there "On this device" is missing.
  import { curation } from "../curation.svelte";
  import { offline } from "../offline.svelte";
  import { href, router } from "../router.svelte";
</script>

{#if curation.adds}
  <nav class="tabs" aria-label="Downloads">
    {#if offline.available}<a href={href({ page: "device" })} aria-current={router.route.page === "device" ? "page" : undefined}>On this device</a>{/if}
    <a href={href({ page: "downloads" })} aria-current={router.route.page === "downloads" ? "page" : undefined}>On the server</a>
    <a href={href({ page: "bandcamp" })} aria-current={router.route.page === "bandcamp" ? "page" : undefined}>Bandcamp</a>
  </nav>
{/if}

<style>
  nav {
    margin: 0 var(--side) 16px;
  }
</style>
