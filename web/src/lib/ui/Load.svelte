<script lang="ts" generics="T">
  // Waits for data, says what went wrong, and offers another try. When `on` changes it asks again
  // and keeps showing what it has until the answer is here.
  import type { Snippet } from "svelte";
  import { messageOf } from "../data";
  const { load, on, children }: { load: () => Promise<T>; on?: unknown; children: Snippet<[T]> } = $props();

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
{:else if got.kind === "failed"}
  <div class="failed" role="alert">
    <p>{got.why}</p>
    <button type="button" class="quiet" onclick={() => tries++}>Try again</button>
  </div>
{/if}

<style>
  .failed {
    display: grid;
    justify-items: start;
    gap: 14px;
    padding: 28px;
  }
</style>
