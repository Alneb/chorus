<script lang="ts">
  // The person, and looking after things: rarely wanted, so it takes one line (the side bar's foot, or
  // the end of the places in the wide layout).
  import { curation } from "../curation.svelte";
  import { offline } from "../offline.svelte";
  import { href, router, type Route } from "../router.svelte";
  import { adds, type Me } from "../session";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  import type { Place } from "./places";
  import { yourItems } from "./you";
  const { me }: { me: Me } = $props();
  const keeping: Place[] = $derived(offline.away ? [] : [
    ...(adds(me) ? [[{ page: "downloads" }, "Downloads", "down"] satisfies Place] : []),
    ...(me.curate ? [[{ page: "tidy" }, "Tidy up", "tidy"] satisfies Place] : []),
    ...(me.manage ? [[{ page: "server" }, "Server", "server"] satisfies Place] : []),
  ]);
  const current = (r: Route): boolean => router.route.page === r.page || (r.page === "tidy" && router.route.page === "edit");
</script>

<div class="keeping">
  <button type="button" class="you" aria-haspopup="menu" onclick={(e) => { menu.open(e, yourItems(me, false)); }}><span class="cut">{me.user}</span></button>
  {#each keeping as [route, label, icon] (label)}
    {@const open = route.page === "tidy" ? curation.open : 0}
    <a class="round" href={href(route)} aria-label={open > 0 ? `${label}, ${open.toLocaleString()} to look at` : label} title={open > 0 ? `${label} (${open.toLocaleString()})` : label} aria-current={current(route) ? "page" : undefined}><Icon name={icon} size={19} />{#if open > 0}<i></i>{/if}</a>
  {/each}
  <a class="round" href="/settings" aria-label="Settings" title="Settings" aria-current={router.route.page === "settings" ? "page" : undefined}><Icon name="settings" size={19} /></a>
</div>

<style>
  .keeping {
    display: flex;
    align-items: center;
    flex: none;
  }
  .round {
    position: relative;
    width: 34px;
    height: 34px;
  }
  [aria-current] {
    background: color-mix(in oklab, var(--ink) 13%, transparent);
    color: var(--ink);
  }
  i {
    position: absolute;
    top: 5px;
    right: 5px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
  }
  .you {
    flex: 1;
    min-height: 34px;
    padding: 0 10px;
    border-radius: var(--radius-control);
    font-weight: 650;
  }
  .you:hover {
    background: var(--hover);
  }
</style>
