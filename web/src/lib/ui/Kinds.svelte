<script lang="ts" generics="K extends string">
  // One list shown a kind at a time: the kinds as a row of buttons.
  interface Props { label: string; kinds: readonly { is: K; many?: number }[]; picked: K; pick: (kind: K) => void }
  const { label, kinds, picked, pick }: Props = $props();
</script>

<div class="kinds" role="group" aria-label={label}>
  {#each kinds as k (k.is)}
    <button type="button" aria-pressed={k.is === picked} onclick={() => { pick(k.is); }}>{k.is}{#if k.many !== undefined} <span class="figures">{k.many}</span>{/if}</button>
  {/each}
</div>

<style>
  .kinds {
    display: flex;
    gap: 8px;
    overflow-x: auto;
    padding: 10px var(--side) 14px;
    scrollbar-width: none;
  }
  button {
    flex: none;
    min-height: 34px;
    padding: 0 14px;
    border-radius: 17px;
    background: var(--hover);
  }
  button[aria-pressed="true"] {
    background: var(--ink);
    color: var(--panel);
  }
  span {
    margin-inline-start: 4px;
    opacity: 0.65;
  }
</style>
