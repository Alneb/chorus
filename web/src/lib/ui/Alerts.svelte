<script lang="ts">
  // What the server wants this person to know, over whatever page is open, until they put it away.
  import { nameOf, told, type Alert } from "../alerts";
  import { api } from "../api/client";
  import { changes } from "../changes.svelte";
  import { must } from "../data";
  import { href } from "../router.svelte";
  import { readStored, writeStored } from "../stored";
  import Strip from "./Strip.svelte";
  const { manage }: { manage: boolean } = $props();

  const KEY = "chorus.alerts.seen";
  let all: readonly Alert[] = $state.raw([]);
  let seen = $state.raw(readStored(KEY));
  const open = $derived(all.filter((a) => seen[nameOf(a)] !== true));

  $effect(() => {
    void changes.alerts;
    api.GET("/api/alerts").then((got) => { all = must(got).alerts; }).catch(() => undefined);
  });

  function putAway(a: Alert): void {
    // Only what still stands is remembered, so the list doesn't grow for good.
    const standing = Object.fromEntries(all.map(nameOf).filter((n) => seen[n] === true).map((n) => [n, true]));
    seen = { ...standing, [nameOf(a)]: true };
    writeStored(KEY, seen);
  }
</script>

{#each open as a (nameOf(a))}
  {@const { says, to } = told(a)}
  <Strip putAway={() => { putAway(a); }}>{says}{#if to === "scrobbling"} <a href={href({ page: "settings", tab: "history" })}>Open its settings</a>{:else if to === "server" && manage} <a href={href({ page: "server", tab: "sources" })}>See the server’s sources</a>{/if}</Strip>
{/each}
