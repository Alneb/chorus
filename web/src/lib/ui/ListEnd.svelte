<script lang="ts">
  // The end of a list that is read a page at a time: that it is on its way, that it failed (asked again
  // by a press, or by itself once the server is back), or that there is nothing in it.
  import { untrack } from "svelte";
  import { live } from "../live.svelte";
  interface Props {
    /** Nothing is on screen yet. */
    waiting: boolean;
    trouble: string | undefined;
    again: () => void;
    /** Said of a list without any rows. */
    nothing?: string | undefined;
  }
  const { waiting, trouble, again, nothing }: Props = $props();
  $effect(() => {
    if (live.connected && untrack(() => trouble !== undefined)) untrack(again);
  });
</script>

{#if trouble !== undefined}
  <div role="alert"><p>{trouble}</p><button type="button" class="quiet" onclick={again}>Try again</button></div>
{:else if waiting}
  <p class="waiting" role="status">Loading…</p>
{:else if nothing !== undefined}
  <p role="status">{nothing}</p>
{/if}

<style>
  p,
  div {
    padding: 0 28px 14px;
  }
  div {
    display: flex;
    flex-wrap: wrap;
    gap: 14px;
    align-items: center;
  }
  div p {
    padding: 0;
  }
  /* A quick answer needs no words. */
  .waiting {
    color: var(--ink-soft);
    animation: late 0s 0.5s both;
  }
  @keyframes late {
    from {
      opacity: 0;
    }
  }
  @media (max-width: 720px) {
    p,
    div {
      padding-inline: 18px;
    }
  }
</style>
