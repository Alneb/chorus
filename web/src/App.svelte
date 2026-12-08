<script lang="ts">
  import { tierLabel, type Tier } from "./lib/tier";

  const tiers: Tier[] = ["library", "trial", "stream", "unavailable"];
</script>

<main>
  <h1>Chorus</h1>
  <p>Milestone M0: the web toolchain skeleton (strict TypeScript, svelte-check, eslint).</p>
  <ul>
    {#each tiers as tier (tier)}
      <li>{tierLabel(tier)}</li>
    {/each}
  </ul>
</main>
