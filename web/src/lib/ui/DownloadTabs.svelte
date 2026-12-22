<script lang="ts">
  // What was downloaded, to the server and to this device: two pages under one heading. A browser keeps
  // nothing, so there it is one page without tabs.
  import { curation } from "../curation.svelte";
  import { offline } from "../offline.svelte";
  import { href, router } from "../router.svelte";
</script>

{#if offline.available && curation.allowed}
  <nav class="tabs" aria-label="Downloads">
    <a href={href({ page: "device" })} aria-current={router.route.page === "device" ? "page" : undefined}>On this device</a>
    <a href={href({ page: "downloads" })} aria-current={router.route.page === "downloads" ? "page" : undefined}>On the server</a>
  </nav>
{/if}

<style>
  nav {
    margin: 0 28px 16px;
  }
</style>
