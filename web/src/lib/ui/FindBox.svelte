<script lang="ts" module>
  /** From here on a list is worth looking through by words. */
  export const LONG = 15;
</script>

<script lang="ts">
  // Finds songs in the list on the page. Escape empties it, once more leaves it.
  let { words = $bindable(), what }: { words: string; what: string } = $props();
</script>

<input
  class="field find"
  type="search"
  placeholder="Find in {what}"
  aria-label="Find in {what}"
  bind:value={words}
  onkeydown={(e) => {
    if (e.key !== "Escape" || words === "") return;
    e.preventDefault();
    e.stopPropagation();
    words = "";
  }}
/>

<style>
  .find {
    flex: 0 1 260px;
    min-width: 0;
  }
  @media (max-width: 720px) {
    .find {
      flex-grow: 1;
    }
  }
</style>
