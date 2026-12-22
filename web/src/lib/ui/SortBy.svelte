<script lang="ts">
  // The one sort control: the orders of one list (sorting.svelte.ts), under the names every client
  // gives them. The same order again turns it round. The choice is remembered (sortMemory.ts).
  import { choiceLine, choose, orderName } from "../view";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  import { listOf, ordersOf, type SortPlace } from "../sortMemory";
  import { sorts } from "./sorting.svelte";
  const { view }: { view: SortPlace } = $props();
  const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
  const list = $derived(listOf(view));
  const choice = $derived(sorts.of(view));
  const line = $derived(choiceLine(list, choice));

  function open(e: MouseEvent): void {
    menu.open(
      e,
      ordersOf(view).map((by) => ({ label: capital(orderName(list, by)), checked: by === choice.by, act: () => { sorts.set(view, choose(choice, by)); } })),
      "Sort by",
    );
  }
</script>

<button type="button" class="quiet sort" aria-haspopup="menu" title="Sort" onclick={open}>
  <Icon name="list" /><span class="cut">{line === undefined ? "Sort" : capital(line)}</span>
</button>

<style>
  .sort {
    max-width: 100%;
    min-width: 0;
  }
</style>
