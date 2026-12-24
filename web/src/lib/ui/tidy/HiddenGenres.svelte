<script lang="ts">
  // The genres somebody hid, for whoever may show them again. Nothing when there are none.
  import { changes } from "../../changes.svelte";
  import { hiddenGenres } from "../../data";
  import { saveEdit } from "../../editing";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { href } from "../../router.svelte";
  import type { Schemas } from "../../api/client";
  import Load from "../Load.svelte";

  async function show(g: Schemas["GenreDto"]): Promise<void> {
    const undo = await saveEdit({ kind: "genre", id: g.id }, { hidden: false });
    changes.saw("library");
    notices.say(`“${g.name}” is shown again`, undo === undefined ? undefined : { label: "Undo", act: async () => { await undo(); changes.saw("library"); } });
  }
</script>

<Load extra on={changes.library} load={hiddenGenres}>
  {#snippet children(all)}
    {#if all.length > 0}
      <details>
        <summary>{count(all.length, "hidden genre")}</summary>
        <ul>
          {#each all as g (g.id)}
            <li><a href={href({ page: "edit", of: { kind: "genre", id: g.id } })}><b class="cut">{g.name}</b><small>{count(g.songs, "song")}</small></a>
              <button type="button" class="quiet small" aria-label="Show {g.name} again" onclick={() => { notices.attempt(show(g)); }}>Show again</button></li>
          {/each}
        </ul>
      </details>
    {/if}
  {/snippet}
</Load>

<style>
  details {
    max-width: 560px;
    padding: 0 28px 28px;
  }
  summary {
    padding: 12px 0;
    color: var(--ink-soft);
  }
  li {
    display: flex;
    gap: 14px;
    align-items: center;
    justify-content: space-between;
    padding: 8px 0;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  a {
    display: grid;
    min-width: 0;
  }
  a:hover b {
    text-decoration: underline;
  }
  button {
    flex: none;
  }
  @media (max-width: 720px) {
    details {
      padding-inline: 18px;
    }
  }
</style>
