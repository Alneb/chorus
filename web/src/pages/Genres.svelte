<script lang="ts">
  import { genres } from "../lib/data";
  import { count } from "../lib/format";
  import { changes } from "../lib/changes.svelte";
  import { href } from "../lib/router.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  let typed = $state("");
</script>

<LibraryHead page="genres"><input class="field" type="search" aria-label="Filter genres" placeholder="Filter" bind:value={typed} /></LibraryHead>
<Load on={changes.library} load={genres}>
  {#snippet children(all)}
    <ul>
      {#each all.filter((g) => g.name.toLowerCase().includes(typed.trim().toLowerCase())) as g (g.id)}
        <li><a href={href({ page: "genre", id: g.id })}><b class="cut">{g.name}</b><small>{count(g.songs, "song")} · {count(g.albums, "album")}</small></a></li>
      {:else}
        <li class="none">{all.length === 0 ? "None of your files names a genre." : "No genre of that name."}</li>
      {/each}
    </ul>
  {/snippet}
</Load>

<style>
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
    gap: 10px;
    padding: 4px 28px 28px;
  }
  a {
    display: grid;
    padding: 13px 16px;
    border-radius: var(--radius-control);
    background: var(--hover);
  }
  a:hover {
    background: color-mix(in oklab, var(--accent) 18%, var(--panel));
  }
  b::first-letter {
    text-transform: uppercase;
  }
  b {
    display: block;
  }
  .none {
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    ul {
      padding-inline: 18px;
    }
  }
</style>
