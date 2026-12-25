<script lang="ts">
  // The frame of Settings, Server and Tidy up: the sections in a column on the left, the open one beside
  // it in cards (base.css, `.sections`); a narrow window has the sections as a strip that scrolls.
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";
  import { openInSight } from "./tabs";
  export interface Section { to: string; name: string; icon: IconName; open: boolean; said?: string }
  const { label, tabs, children }: { label: string; tabs: readonly Section[]; children: Snippet } = $props();
</script>

<div class="frame">
  <div class="sections">
    <nav aria-label={label} {@attach openInSight}>
      {#each tabs as t (t.to)}
        <a href={t.to} aria-current={t.open ? "page" : undefined}><Icon name={t.icon} size={19} /><span>{t.name}</span>{#if t.said !== undefined}<small>{t.said}</small>{/if}</a>
      {/each}
    </nav>
    <div class="settings">{@render children()}</div>
  </div>
</div>

<style>
  .frame {
    container-type: inline-size;
  }
  .sections {
    display: grid;
    grid-template-columns: 212px minmax(0, 780px);
    gap: 28px;
    align-items: start;
    padding: 6px var(--side) 40px;
  }
  .settings {
    padding: 0;
  }
  nav {
    position: sticky;
    top: 12px;
    display: grid;
    gap: 3px;
  }
  a {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 44px;
    padding: 0 14px;
    border-radius: var(--radius-control);
    color: var(--ink-soft);
    font-weight: 600;
    text-decoration: none;
  }
  a span {
    flex: 1;
  }
  a:hover {
    color: var(--ink);
  }
  a[aria-current] {
    background: var(--card);
    color: var(--ink);
  }
  @container (max-width: 760px) {
    .sections {
      grid-template-columns: minmax(0, 1fr);
      gap: 14px;
      padding: 0 var(--side) 28px;
    }
    nav {
      position: static;
      display: flex;
      overflow-x: auto;
      scrollbar-width: none;
      margin-inline: -18px;
      padding-inline: 18px;
    }
    a {
      flex: none;
      gap: 8px;
      background: var(--hover);
    }
    a[aria-current] {
      background: color-mix(in oklab, var(--ink) 14%, transparent);
    }
  }
</style>
