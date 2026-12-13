<script lang="ts" module>
  export interface Field {
    key: string;
    label: string;
    now: string;
    /** A choice of these instead of free text. */
    of?: readonly string[];
    hint?: string;
  }
</script>

<script lang="ts">
  // A few values to correct. Only what changed is sent; emptied means "not set by hand".
  import { untrack } from "svelte";
  import { SvelteMap } from "svelte/reactivity";
  import { notices } from "../../notices.svelte";
  import { words } from "../../tidy";
  const { fields, save }: { fields: readonly Field[]; save: (changed: Record<string, string | null>) => Promise<void> } = $props();
  const values = new SvelteMap(untrack(() => fields).map((f) => [f.key, f.now]));
  const changed = $derived(fields.filter((f) => values.get(f.key)?.trim() !== f.now));

  async function send(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    await save(Object.fromEntries(changed.map((f) => { const v = values.get(f.key)?.trim() ?? ""; return [f.key, v === "" ? null : v]; })));
  }
</script>

<form onsubmit={(e) => { notices.attempt(send(e)); }}>
  {#each fields as f (f.key)}
    <label><small>{f.label}</small>
      {#if f.of === undefined}<input class="field" value={values.get(f.key)} placeholder={f.hint} oninput={(e) => { values.set(f.key, e.currentTarget.value); }} />
      {:else}<select class="field" value={values.get(f.key)} onchange={(e) => { values.set(f.key, e.currentTarget.value); }}><option value="">Not set</option>{#each f.of as o (o)}<option value={o}>{words(o)}</option>{/each}</select>{/if}
    </label>
  {/each}
  <button type="submit" class="go" disabled={changed.length === 0}>Save</button>
</form>

<style>
  label {
    display: grid;
    flex: 1 1 200px;
    gap: 5px;
  }
  .go {
    align-self: end;
  }
</style>
