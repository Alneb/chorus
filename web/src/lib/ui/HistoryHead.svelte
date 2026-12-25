<script lang="ts">
  // The pages about what was played: the listens, what they add up to, a year told back, what the radio learned from them, marks, and the listens to check.
  import type { Snippet } from "svelte";
  import { pageName } from "./pageName.svelte";
  import { openInSight } from "./tabs";
  /** `children`: the page's own controls (its sort), beside the title. */
  const { page, children }: { page: "history" | "stats" | "map" | "recap" | "learned" | "marks" | "links"; children?: Snippet } = $props();
  const parts = { history: "Played", stats: "Statistics", map: "Your map", recap: "Your year", marks: "Loved and rated", learned: "What it learned", links: "To check" };
</script>

<header>
  <div class="top"><h1 {@attach pageName.is(page === "history" ? "History" : parts[page])}>History</h1>{@render children?.()}</div>
  <nav aria-label="History" {@attach openInSight}>
    {#each Object.entries(parts) as [id, label] (id)}<a href="/{id}" aria-current={id === page ? "page" : undefined}>{label}</a>{/each}
  </nav>
</header>

<style>
  header {
    padding: 26px var(--side) 14px;
  }
  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  nav {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 12px;
  }
  a {
    padding: 8px 15px;
    border-radius: var(--radius-control);
    background: var(--hover);
    color: var(--ink-soft);
    font-weight: 600;
  }
  a:hover {
    color: var(--ink);
  }
  [aria-current] {
    background: color-mix(in oklab, var(--ink) 14%, transparent);
    color: var(--ink);
  }
  /* A phone: one line that scrolls sideways, like the library's parts. */
  @media (max-width: 720px) {
    header {
      padding: 22px 0 12px;
    }
    .top {
      min-height: 44px;
      padding-inline: var(--side);
    }
    h1 {
      font-size: 34px;
    }
    nav {
      flex-wrap: nowrap;
      overflow-x: auto;
      scrollbar-width: none;
      padding-inline: var(--side);
    }
    a {
      display: inline-flex;
      align-items: center;
      flex: none;
      min-height: 44px;
    }
  }
</style>
