<script lang="ts">
  // The one sort control: the orders of one list (sorting.svelte.ts), under the names every client
  // gives them. The same order again turns it round. The choice is remembered (sortMemory.ts).
  import { choiceLine, choose, orderName } from "../view";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  import { listOf, ordersOf, type SortPlace } from "../sortMemory";
  import { sorts } from "./sorting.svelte";
  /** `small`: the mark alone, for a narrow place. */
  const { view, small = false }: { view: SortPlace; small?: boolean } = $props();
  const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
  const list = $derived(listOf(view));
  const choice = $derived(sorts.of(view));
  /** Said in its usual order too: a button that says only "Sort" is one among many. */
  const line = $derived(choiceLine(list, choice) ?? `by ${orderName(list, choice.by)}`);

  function open(e: MouseEvent): void {
    menu.open(
      e,
      ordersOf(view).map((by) => ({ label: capital(orderName(list, by)), checked: by === choice.by, act: () => { sorts.set(view, choose(choice, by)); } })),
      "Sort by",
    );
  }
</script>

{#if small}
  <button type="button" class="round" aria-haspopup="menu" aria-label="Sort: {line}" title="Sort: {line}" onclick={open}><Icon name="sort" size={17} /></button>
{:else}
  <button type="button" class="sort" aria-haspopup="menu" aria-label="Sort: {line}" title="Sort" onclick={open}>
    <Icon name="sort" /><span class="cut">{capital(line)}</span>
  </button>
{/if}

<style>
  .sort {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    max-width: 100%;
    min-width: 0;
    min-height: 44px;
    padding: 0 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    font-weight: 600;
  }
  .sort:hover {
    background: var(--hover);
  }
  /* A phone has room for the mark alone; the menu it opens ticks the order. */
  @media (max-width: 720px) {
    .sort {
      justify-content: center;
      flex: none;
      width: 44px;
      padding: 0;
      border: 0;
    }
    .cut {
      display: none;
    }
  }
</style>
