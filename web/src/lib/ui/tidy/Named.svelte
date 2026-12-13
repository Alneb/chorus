<script lang="ts">
  import { KINDS, named, type Ref } from "../../tidy";
  const { it }: { it: Ref } = $props();
  const found = $derived(named(it).catch(() => undefined));
</script>

{#await found then n}{#if n === undefined}<span class="gone">{KINDS[it.kind]} that is gone</span>{:else}<a href={n.to}>{n.name}</a>{/if}{/await}

<style>
  a {
    font-weight: 600;
  }
  a:hover {
    text-decoration: underline;
  }
  .gone {
    color: var(--ink-soft);
  }
</style>
