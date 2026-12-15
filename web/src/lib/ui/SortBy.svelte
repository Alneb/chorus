<script lang="ts">
  // The one sort control: the orders of one list (sorting.svelte.ts), under the names every client
  // gives them. The same order again turns it round. The choice is remembered (sortMemory.ts).
  import { choiceLine, choose, orderName, orders } from "../view";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  import { spec as specOf, type SortPlace } from "../sortMemory";
  import { sorts } from "./sorting.svelte";
  const { view }: { view: SortPlace } = $props();
  const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
  const spec = $derived(specOf(view));
  const choice = $derived(sorts.of(view));
  const name = (by: Parameters<typeof orderName>[1]): string => (by === "own" && spec.own !== undefined ? spec.own : orderName(spec.list, by));
  const line = $derived.by(() => {
    const l = choiceLine(spec.list, choice);
    return l === undefined || spec.own === undefined ? l : l.replace(orderName(spec.list, "own"), spec.own);
  });

  function open(e: MouseEvent): void {
    const without = spec.without ?? [];
    menu.open(
      e,
      orders(spec.list)
        .filter((by) => !without.includes(by))
        .map((by) => ({ label: capital(name(by)), checked: by === choice.by, act: () => { sorts.set(view, choose(choice, by)); } })),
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
