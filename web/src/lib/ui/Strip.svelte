<script lang="ts">
  // A line over the page that stays until it is put away.
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  const { putAway, children }: { putAway: () => void; children: Snippet } = $props();
</script>

<div role="status">
  <p>{@render children()}</p>
  <button type="button" class="round" aria-label="Put this away" onclick={putAway}><Icon name="close" size={16} /></button>
</div>

<style>
  div {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 6px 10px 6px var(--side);
    background: var(--hover);
    font-size: var(--size-small);
  }
  p {
    flex: 1;
    margin: 0;
  }
  p :global(a) {
    font-weight: 600;
    text-decoration: underline;
  }
  @media (max-width: 720px) {
    div {
      padding-left: 18px;
    }
  }
</style>
