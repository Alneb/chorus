<script lang="ts">
  // The four pages about what was played: the listens, what they add up to, marks, and texts without a song.
  const { page }: { page: "history" | "stats" | "marks" | "links" } = $props();
  const parts = { history: "Played", stats: "Statistics", marks: "Loved and rated", links: "Being identified" };
</script>

<header>
  <h1>History</h1>
  <nav aria-label="History">
    {#each Object.entries(parts) as [id, label] (id)}<a href="/{id}" aria-current={id === page ? "page" : undefined}>{label}</a>{/each}
  </nav>
</header>

<style>
  header {
    padding: 26px 28px 14px;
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
    background: var(--fill);
    color: var(--on-fill);
  }
  [aria-current]:hover {
    color: var(--on-fill);
  }
  @media (max-width: 720px) {
    header {
      padding-inline: 18px;
    }
  }
</style>
