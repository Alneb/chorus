<script lang="ts">
  // The mark of a song its service, or its own file, calls explicit.
  const { of }: { of: boolean | undefined } = $props();
</script>

{#if of === true}<abbr title="Explicit" aria-label="Explicit" role="img">E</abbr>{/if}

<style>
  abbr {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 15px;
    height: 15px;
    border-radius: 3px;
    background: color-mix(in oklab, var(--ink) 18%, transparent);
    color: var(--ink-soft);
    font-size: 10px;
    font-weight: 700;
    line-height: 1;
    text-decoration: none;
    vertical-align: 1px;
  }
</style>
