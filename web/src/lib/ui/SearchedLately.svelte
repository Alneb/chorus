<script lang="ts">
  import Icon from "./Icon.svelte";
  import { searched } from "./searched.svelte";
  import { words } from "./words.svelte";
</script>

{#if searched.words.length > 0}
  <section aria-label="Searched lately">
    <h2>Searched lately <button type="button" class="round" aria-label="Forget these searches" title="Forget these searches" onclick={() => { searched.forget(); }}><Icon name="close" size={15} /></button></h2>
    <ul>
      {#each searched.words as w (w)}<li><button type="button" class="quiet small cut" onclick={() => { words.type(w); }}>{w}</button></li>{/each}
    </ul>
  </section>
{/if}

<style>
  section {
    padding: 6px 28px 10px;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 8px;
  }
  ul {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    min-width: 0;
  }
  li button {
    max-width: 260px;
  }
  @media (max-width: 720px) {
    section {
      padding-inline: 18px;
    }
  }
</style>
