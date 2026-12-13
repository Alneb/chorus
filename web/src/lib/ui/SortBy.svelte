<script lang="ts">
  // The orders of one list, under the names every client gives them. The same order again turns it round.
  import { choiceLine, choose, orderName, orders, type Choice, type ListKind } from "../view";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  const { list, choice, change }: { list: ListKind; choice: Choice; change: (c: Choice) => void } = $props();
  const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
  const line = $derived(choiceLine(list, choice));
</script>

<button
  type="button"
  class="quiet"
  onclick={(e) => { menu.open(e, orders(list).map((by) => ({ label: capital(orderName(list, by)), checked: by === choice.by, act: () => { change(choose(choice, by)); } }))); }}
>
  <Icon name="list" />{line === undefined ? "Sort" : capital(line)}
</button>
