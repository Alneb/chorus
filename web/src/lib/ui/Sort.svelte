<script lang="ts">
  import type { Order } from "../data";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  const { order, change }: { order: Order; change: (o: Order) => void } = $props();
  const NAMES: Record<Order, string> = { name: "Title", artist: "Artist", newest: "Newly added", year: "Year", length: "Length", plays: "Most played", rating: "Your rating", random: "Random" };
  const ORDERS: Order[] = ["name", "artist", "newest", "year", "length", "plays", "rating", "random"];
</script>

<button
  type="button"
  class="quiet"
  onclick={(e) => { menu.open(e, ORDERS.map((o) => ({ label: NAMES[o], checked: o === order, act: () => { change(o); } }))); }}
>
  <Icon name="list" size={18} />{NAMES[order]}
</button>

<style>
  .quiet {
    min-height: 38px;
    padding: 0 16px 0 13px;
  }
</style>
