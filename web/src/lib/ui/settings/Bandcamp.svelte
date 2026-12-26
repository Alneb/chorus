<script lang="ts">
  // What was bought at Bandcamp, beside the other accounts: whether one is connected, and the way to its page.
  import { bandcamp, type Mine } from "../../bandcamp.svelte";
  import { ago, count } from "../../format";
  import { href } from "../../router.svelte";
  import Load from "../Load.svelte";
  const load = (): Promise<Mine | null> => bandcamp.load();
  function told(mine: Mine): string {
    if (mine.failure !== null && mine.failure !== undefined) return `nothing comes now: ${mine.failure}`;
    const looked = mine.looked_at === null || mine.looked_at === undefined ? "reading your purchases…" : `${count(mine.purchases.length, "purchase")}, looked at ${ago(mine.looked_at)}`;
    return `${looked}${mine.automatic ? " · what you buy comes by itself" : ""}`;
  }
</script>

<fieldset>
  <legend>Bandcamp</legend>
  <Load {load}>
    {#snippet children(mine)}
      {#if mine === null}
        <p>Not connected. Music you bought there comes into your library in full quality once it is.</p>
        <a class="go" href={href({ page: "bandcamp" })}>Connect Bandcamp</a>
      {:else}
        <ul>
          <li>
            <span class="what"><b class="cut">{mine.name}</b><small>{told(mine)}</small></span>
            <a class="quiet small" href={href({ page: "bandcamp" })}>Your purchases</a>
          </li>
        </ul>
      {/if}
    {/snippet}
  </Load>
</fieldset>
