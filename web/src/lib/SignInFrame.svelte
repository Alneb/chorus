<script lang="ts">
  // The card every way in stands on: the web's sign-in, the apps' connect screen, the pairing page.
  import type { Snippet } from "svelte";
  import Mark from "./ui/Mark.svelte";
  const { children, title = "chorus", note }: { children: Snippet; title?: string; note?: string | undefined } = $props();
</script>

<main>
  <div class="card">
    <header>
      <Mark size={76} />
      <h1>{title}</h1>
      {#if note !== undefined}<p>{note}</p>{/if}
    </header>
    {@render children()}
  </div>
</main>

<style>
  main {
    display: grid;
    place-items: center;
    height: 100dvh;
    overflow: auto;
    padding: max(20px, var(--safe-top)) max(20px, var(--safe-right)) max(20px, var(--safe-bottom)) max(20px, var(--safe-left));
  }
  .card {
    display: grid;
    gap: 18px;
    width: min(100%, 400px);
    padding: 34px;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: var(--panel);
  }
  header {
    display: grid;
    justify-items: start;
    gap: 10px;
  }
  h1 {
    font-size: 40px;
  }
  header p {
    color: var(--ink-soft);
  }
  /* A phone: the card is the screen. */
  @media (max-width: 480px) {
    main {
      place-items: start stretch;
      padding: 0;
    }
    .card {
      width: 100%;
      min-height: 100%;
      align-content: start;
      padding: max(28px, var(--safe-top)) max(22px, var(--safe-right)) max(28px, var(--safe-bottom)) max(22px, var(--safe-left));
      border: 0;
      border-radius: 0;
    }
    h1 {
      font-size: 40px;
    }
  }
</style>
