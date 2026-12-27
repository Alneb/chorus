<script lang="ts" generics="T">
  // Waits for data, says what went wrong, and offers another try. When `on` changes it asks again
  // and keeps showing what it has until the answer is here.
  import { untrack, type Snippet } from "svelte";
  import { messageOf, Refused } from "../data";
  import { live } from "../live.svelte";
  import { notices } from "../notices.svelte";
  import { isFault, reportProblem } from "../report";
  import Icon from "./Icon.svelte";
  /** `waiting`: said when the answer takes longer than a moment. `meanwhile`: shown until then.
      `last`: what this device was told the last time, shown until the answer is here.
      `still`: what was shown from the last time stays for this visit when the answer is another: a page
      doesn't rearrange itself under a reader. The new one is there the next time.
      `extra`: the page is whole without it, so without the server, or where there is none, it is simply left out,
      and nothing says that it is waited for. */
  // eslint-disable-next-line @typescript-eslint/no-redundant-type-constituents -- `T` is the caller's, not `unknown`
  const { load, last, on, waiting, meanwhile, extra = false, still = false, children }: { load: () => Promise<T>; last?: () => Promise<T | undefined>; on?: unknown; waiting?: string; meanwhile?: Snippet; extra?: boolean; still?: boolean; children: Snippet<[T]> } = $props();

  type State = { kind: "waiting" } | { kind: "here"; value: T } | { kind: "failed"; why: string; gone: boolean; fault: boolean };
  let got: State = $state.raw({ kind: "waiting" });
  let tries = $state(0);
  /** `on` at the last question: only a new `on` is the same question again (a refresh). */
  let seen: unknown;
  let first = true;
  /** How often in a row asking anew failed while something was shown. */
  let owed = 0;

  // What failed without the server is asked again by itself once it is back.
  $effect(() => {
    if (live.connected && untrack(() => got.kind === "failed" || owed > 0)) tries++;
  });

  function same(a: T, b: T): boolean {
    return a === b || JSON.stringify(a) === JSON.stringify(b);
  }

  $effect(() => {
    void tries;
    const refresh = seen !== undefined && seen !== on;
    seen = on;
    let current = true;
    let answered = false;
    let old = false;
    let again: ReturnType<typeof setTimeout> | undefined;
    // Only before anything is shown: later it would undo, for a moment, what was just changed.
    if (first && last !== undefined) {
      last().then((value) => {
        if (!current || answered || value === undefined) return;
        old = true;
        got = { kind: "here", value };
      }, () => undefined);
    }
    first = false;
    load().then(
      (value) => {
        answered = true;
        if (!current) return;
        owed = 0;
        // Most changes are elsewhere: the same answer again draws nothing.
        if (got.kind === "here" && ((still && old && !refresh) || same(got.value, value))) return;
        got = { kind: "here", value };
      },
      (e: unknown) => {
        if (!current) return;
        // What is on screen is still the best there is. It is asked again by itself: the next change may never come.
        if ((refresh || old || owed > 0) && got.kind === "here") {
          again = setTimeout(() => { tries++; }, Math.min(5000 * 2 ** owed, 300_000));
          owed++;
          return;
        }
        answered = true;
        got = { kind: "failed", why: messageOf(e), gone: e instanceof Refused && e.gone, fault: isFault(e) };
      },
    );
    return () => {
      current = false;
      clearTimeout(again);
    };
  });
</script>

{#if got.kind === "here"}
  {@render children(got.value)}
{:else if got.kind === "failed" && extra && (got.gone || !live.connected)}<!-- left out -->
{:else if got.kind === "failed" && got.gone}
  <p class="failed" role="alert">This isn’t here any more. <a href="/">Go home</a></p>
{:else if got.kind === "failed"}
  <div class="failed" role="alert">
    <p>{got.why}</p>
    <div class="ways">
      <button type="button" class="quiet" onclick={() => tries++}>Try again</button>
      {#if got.fault && !extra}{@const why = got.why}<button type="button" class="quiet" onclick={() => { notices.attempt(reportProblem(why)); }}><Icon name="flag" />Report it</button>{/if}
    </div>
  </div>
{:else if meanwhile !== undefined}
  {@render meanwhile()}
{:else if waiting !== undefined || !extra}
  <p class="waiting" role="status">{waiting ?? "Loading…"}</p>
{/if}

<style>
  .waiting {
    padding: 14px var(--side);
    color: var(--ink-soft);
    animation: late 0s 0.5s both;
  }
  /* Until then it takes no room either: a quick answer moves nothing. */
  @keyframes late {
    from {
      position: absolute;
      opacity: 0;
    }
  }
  .failed a {
    text-decoration: underline;
  }
  .ways {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
  .failed {
    display: grid;
    justify-items: start;
    gap: 14px;
    padding: 28px var(--side);
  }
</style>
