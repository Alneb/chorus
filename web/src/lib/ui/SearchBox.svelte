<script lang="ts">
  // Never takes the keyboard by itself: `/` or a click does (owner's rule, G-316).
  import Icon from "./Icon.svelte";
  import { pageName } from "./pageName.svelte";
  import { words } from "./words.svelte";
  const { title, hint }: { title: string; hint: string } = $props();
</script>

<header>
  <h1 {@attach pageName.is(title)}>{title}</h1>
  <label>
    <Icon name="search" />
    <input type="search" data-search value={words.text} placeholder={hint} aria-label={title} autocomplete="off" spellcheck="false" oninput={(e) => { words.type(e.currentTarget.value); }} />
    {#if words.text !== ""}
      <button type="button" class="round" aria-label="Clear" onclick={() => { words.type(""); }}><Icon name="close" size={16} /></button>
    {/if}
  </label>
</header>

<style>
  header {
    padding: 26px 28px 12px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 12px;
    max-width: 560px;
    height: 50px;
    margin-top: 14px;
    padding: 0 8px 0 16px;
    border: 1px solid transparent;
    border-radius: var(--radius-panel);
    background: var(--hover);
    color: var(--ink-soft);
  }
  label:focus-within {
    border-color: var(--accent);
  }
  input {
    flex: 1;
    height: 100%;
    border: 0;
    outline: none;
    background: none;
    color: var(--ink);
    font-size: 16px;
  }
  input::placeholder {
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    header {
      padding-inline: 18px;
    }
    h1 {
      font-size: 34px;
    }
  }
</style>
