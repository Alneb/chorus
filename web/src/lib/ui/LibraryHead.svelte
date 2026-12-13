<script lang="ts">
  // The library's title. On a phone its four parts are tabs, since there is no side bar.
  import type { Snippet } from "svelte";
  const { page, title, children }: { page: "albums" | "artists" | "songs" | "genres" | "playlists"; title?: string | undefined; children?: Snippet } = $props();
  const parts = { albums: "Albums", artists: "Artists", songs: "Songs", genres: "Genres", playlists: "Playlists" };
</script>

<header>
  <h1 class="cut">{title ?? parts[page]}</h1>
  {#if children !== undefined}<div class="acts">{@render children()}</div>{/if}
</header>
<nav aria-label="Library">
  {#each Object.entries(parts) as [id, label] (id)}
    <a href="/{id}" aria-current={id === page ? "page" : undefined}>{label}</a>
  {/each}
</nav>

<style>
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 26px 28px 14px;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
  nav {
    display: none;
  }
  @media (max-width: 720px) {
    header {
      padding: 22px 18px 12px;
    }
    h1 {
      font-size: 34px;
    }
    nav {
      display: grid;
      grid-template-columns: repeat(5, 1fr);
      margin: 0 18px 14px;
      padding: 3px;
      border-radius: var(--radius-control);
      background: var(--hover);
    }
    a {
      display: grid;
      place-items: center;
      height: 38px;
      border-radius: 8px;
      color: var(--ink-soft);
      font-size: 14px;
      font-weight: 600;
    }
    a[aria-current] {
      background: var(--panel);
      color: var(--ink);
    }
  }
</style>
