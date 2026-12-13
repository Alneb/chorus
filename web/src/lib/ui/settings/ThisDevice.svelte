<script lang="ts">
  // What this device keeps (the app only): the loved songs, the smart cache and its size, the
  // quality of new downloads, and how it stands.
  import { notices } from "../../notices.svelte";
  import { BUDGETS, offline, type Quality } from "../../offline.svelte";
  const QUALITIES: { value: Quality; name: string }[] = [
    { value: "original", name: "As the file is" },
    { value: "high", name: "High" },
    { value: "normal", name: "Normal" },
    { value: "low", name: "Low (saves space)" },
  ];
  const v = $derived(offline.view);
  const gb = (bytes: number): string => `${String(bytes / 2 ** 30)} GB`;
</script>

{#if offline.available && v !== undefined}
  <fieldset>
    <legend>On this device</legend>
    <p class="soft">{v.line}</p>
    <label class="choice">
      <input type="checkbox" checked={offline.kept("loved", "")} onchange={(e) => { notices.attempt(offline.keep("loved", "", e.currentTarget.checked)); }} />
      Keep every loved song
    </label>
    <label class="choice">
      <input type="checkbox" checked={v.settings.smart} onchange={(e) => { notices.attempt(offline.set({ ...v.settings, smart: e.currentTarget.checked })); }} />
      Keep what is about to play and what played recently
    </label>
    {#if v.settings.smart}
      <label class="choice">
        Up to
        <select value={v.settings.smart_bytes} onchange={(e) => { notices.attempt(offline.set({ ...v.settings, smart_bytes: Number(e.currentTarget.value) })); }}>
          {#each BUDGETS as b (b)}<option value={b}>{gb(b)}</option>{/each}
        </select>
      </label>
    {/if}
    <label class="choice">
      New downloads
      <select value={v.settings.quality} onchange={(e) => { const q = QUALITIES.find((x) => x.value === e.currentTarget.value); if (q !== undefined) notices.attempt(offline.set({ ...v.settings, quality: q.value })); }}>
        {#each QUALITIES as q (q.value)}<option value={q.value}>{q.name}</option>{/each}
      </select>
    </label>
    {#if v.problem !== null}<p role="alert">{v.problem}</p>{/if}
  </fieldset>
{/if}
