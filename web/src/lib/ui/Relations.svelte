<script lang="ts">
  // Who an artist belongs with, by what they are to them: "Members", "Formerly". Each name leads to its page.
  import { href, type Route } from "../router.svelte";
  const { groups }: { groups: readonly (readonly [string, readonly { name: string; to: Route }[]])[] } = $props();
  const some = $derived(groups.filter(([, who]) => who.length > 0));
</script>

{#if some.length > 0}
  <dl>
    {#each some as [what, who] (what)}
      <dt>{what}</dt><dd>{#each who as p, i (i)}{i > 0 ? ", " : ""}<a href={href(p.to)}>{p.name}</a>{/each}</dd>
    {/each}
  </dl>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 9px 22px;
    padding: 14px 28px;
  }
  a:hover {
    text-decoration: underline;
  }
  @media (max-width: 720px) {
    dl {
      padding-inline: 18px;
    }
  }
</style>
