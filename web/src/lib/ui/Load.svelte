<script lang="ts" generics="T">
  // Waits for data, says what went wrong, and offers another try. When `on` changes it asks again
  // and keeps showing what it has until the answer is here.
  import type { Snippet } from "svelte";
  import { messageOf } from "../data";
  import { live } from "../live.svelte";
  /** `waiting`: said for an answer that takes seconds; a quick one needs no words. `meanwhile`: shown until then.
      `extra`: the page is whole without it, so without the server it is simply left out. */
  const { load, on, waiting, meanwhile, extra = false, children }: { load: () => Promise<T>; on?: unknown; waiting?: string; meanwhile?: Snippet; extra?: boolean; children: Snippet<[T]> } = $props();

  type State = { kind: "waiting" } | { kind: "here"; value: T } | { kind: "failed"; why: string };
  let got: State = $state.raw({ kind: "waiting" });
  let tries = $state(0);

  $effect(() => {
    void tries;
    void on;
    let current = true;
    load().then(
      (value) => {
        if (current) got = { kind: "here", value };
      },
      (e: unknown) => {
        if (current) got = { kind: "failed", why: messageOf(e) };
      },
    );
    return () => {
      current = false;
    };
  });
</script>

{#if got.kind === "here"}
  {@render children(got.value)}
{:else if got.kind === "failed" && extra && !live.connected}<!-- left out -->
{:else if got.kind === "failed"}
  <div class="failed" role="alert">
    <p>{got.why}</p>
    <button type="button" class="quiet" onclick={() => tries++}>Try again</button>
  </div>
{:else if meanwhile !== undefined}
  {@render meanwhile()}
{:else if waiting !== undefined}
  <p class="waiting" role="status">{waiting}</p>
{/if}

<style>
  .waiting {
    padding: 14px 28px;
    color: var(--ink-soft);
  }
  .failed {
    display: grid;
    justify-items: start;
    gap: 14px;
    padding: 28px;
  }
</style>
