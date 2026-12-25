<script lang="ts">
  // The head of a start page: the day and its part, and the page's buttons.
  import type { Snippet } from "svelte";
  import { pageName } from "./pageName.svelte";

  const { children }: { children: Snippet } = $props();

  function greets(): string {
    const now = new Date();
    const hour = now.getHours();
    const part = hour < 5 ? "night" : hour < 12 ? "morning" : hour < 18 ? "afternoon" : "evening";
    return `${now.toLocaleDateString("en", { weekday: "long" })} ${part}`;
  }
  // A page left open overnight says good morning too.
  let greeting = $state(greets());
  $effect(() => {
    const timer = setInterval(() => { greeting = greets(); }, 60_000);
    return () => { clearInterval(timer); };
  });
</script>

<header>
  <h1 {@attach pageName.is("Home")}>{greeting}</h1>
  {@render children()}
</header>

<style>
  header {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 28px var(--side) 10px;
  }
  h1 {
    flex: 1;
  }
  @media (max-width: 720px) {
    header {
      padding: 18px 10px 12px 18px;
    }
    h1 {
      font-size: 30px;
    }
  }
</style>
