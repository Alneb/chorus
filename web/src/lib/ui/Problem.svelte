<script lang="ts">
  // What went wrong in a form, in a box of its own; nothing without words.
  const { says }: { says: string | undefined } = $props();
</script>

{#if says !== undefined}<p role="alert">{says}</p>{/if}

<style>
  p {
    padding: 10px 14px;
    border-radius: var(--radius-control);
    background: color-mix(in oklab, var(--accent) 16%, transparent);
  }
</style>
