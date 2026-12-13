<script lang="ts">
  // The orders of one list, under the names every client gives them. The same order again turns it round.
  import { choiceLine, choose, orderName, orders, type Choice, type ListKind, type Order } from "../view";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  interface Props {
    list: ListKind;
    choice: Choice;
    change: (c: Choice) => void;
    /** Orders whose value the server doesn't send with these rows. */
    without?: readonly Order[];
  }
  const { list, choice, change, without = [] }: Props = $props();
  const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
  const line = $derived(choiceLine(list, choice));
</script>

<button
  type="button"
  class="quiet"
  onclick={(e) => { menu.open(e, orders(list).filter((by) => !without.includes(by)).map((by) => ({ label: capital(orderName(list, by)), checked: by === choice.by, act: () => { change(choose(choice, by)); } }))); }}
>
  <Icon name="list" />{line === undefined ? "Sort" : capital(line)}
</button>
