<script lang="ts">
  // Where the music of a library list is: everything, what the server has as files, or what is on this
  // device. One of three for every list, remembered; the last only where music can be kept (the app).
  import { offline } from "../offline.svelte";
  import { prefs, WHERES, type Where } from "../prefs.svelte";
  const NAMES: Record<Where, string> = { all: "All", server: "On the server", device: "On this device" };
  const shown = $derived(WHERES.filter((w) => w !== "device" || offline.available));
</script>

<fieldset class="where">
  <legend class="hidden">Where the music is</legend>
  {#each shown as w (w)}
    <label class:on={prefs.where === w}><input type="radio" class="hidden" name="where" value={w} checked={prefs.where === w} onchange={() => { prefs.where = w; }} />{NAMES[w]}</label>
  {/each}
</fieldset>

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
  @media (max-width: 720px) {
    .where {
      flex: 1 0 100%;
    }
    label {
      flex: 1;
      min-height: 42px;
      padding: 0 4px;
    }
  }
</style>
