<script lang="ts">
  // Where the music of a library list is: everything, what the server has as files, or what is on this
  // device. One of three for every list, remembered; the last only where music can be kept (the app).
  // A phone has one button for it, which says the choice unless it is everything.
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  import { offline } from "../offline.svelte";
  import { prefs, WHERES, type Where } from "../prefs.svelte";
  const NAMES: Record<Where, string> = { all: "All", server: "On the server", device: "On this device" };
  /** The marks the songs carry (Source.svelte). */
  const MARKS = { all: "stream", server: "disc", device: "keep" } as const satisfies Record<Where, string>;
  const shown = $derived(WHERES.filter((w) => w !== "device" || offline.available));
</script>

<fieldset class="where">
  <legend class="hidden">Where the music is</legend>
  {#each shown as w (w)}
    <label class:on={prefs.where === w}><input type="radio" class="hidden" name="where" value={w} checked={prefs.where === w} onchange={() => { prefs.where = w; }} />{NAMES[w]}</label>
  {/each}
</fieldset>
<button type="button" class="quiet" class:only={prefs.where !== "all"} aria-haspopup="menu" aria-label="Where the music is: {NAMES[prefs.where]}"
  onclick={(e) => { menu.open(e, shown.map((w) => ({ label: NAMES[w], icon: MARKS[w], checked: prefs.where === w, act: () => { prefs.where = w; } })), "Show"); }}>
  <Icon name={MARKS[prefs.where]} size={20} />{#if prefs.where !== "all"}{NAMES[prefs.where]}{/if}
</button>

<style>
  .where {
    position: relative;
    display: flex;
    margin: 0;
    padding: 3px;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--hover);
  }
  label {
    display: grid;
    place-items: center;
    min-height: 36px;
    padding: 0 12px;
    border-radius: 8px;
    color: var(--ink-soft);
    font-size: 14px;
    font-weight: 600;
    white-space: nowrap;
    cursor: pointer;
  }
  .on {
    background: var(--panel);
    color: var(--ink);
  }
  label:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  button {
    display: none;
  }
  @media (max-width: 720px) {
    .where {
      display: none;
    }
    button {
      display: inline-flex;
      justify-content: center;
      min-width: 44px;
      min-height: 44px;
      padding: 0;
      background: none;
      font-size: 14px;
    }
    .only {
      padding: 0 14px 0 11px;
      background: var(--hover);
    }
  }
</style>
