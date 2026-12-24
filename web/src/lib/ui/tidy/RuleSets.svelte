<script lang="ts">
  // Naming rules kept under a name: take one up in the editor, keep what stands there, forget one.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { notices } from "../../notices.svelte";
  type Kept = Schemas["PathRuleSet"];
  interface Props {
    sets: readonly Kept[];
    /** What stands in the editor. */
    draft: string;
    /** The rules files are moved by now. */
    inForce: string;
    /** The rules in the editor can be read. */
    sound: boolean;
    /** May keep and forget some. */
    admin: boolean;
    saved: (sets: Kept[]) => void;
  }
  let { sets, draft = $bindable(), inForce, sound, admin, saved }: Props = $props();

  let typed = $state("");
  const name = $derived(typed.trim());
  const same = (a: string, b: string): boolean => a.toLowerCase() === b.toLowerCase();
  const taken = $derived(sets.find((s) => same(s.name, name)));

  /** Their list changed as `edit` says, with a way back. */
  async function change(next: Kept[], said: string): Promise<void> {
    const page = must(await api.PATCH("/api/admin/settings", { body: { path_rule_sets: next } }));
    saved(page.settings.path_rule_sets ?? []);
    const last = page.history[0];
    notices.say(said, last === undefined ? undefined : { label: "Undo", act: async () => {
      const back = must(await api.POST("/api/admin/settings/history/{id}/undo", { params: { path: { id: last.id } } }));
      saved(back.settings.path_rule_sets ?? []);
    } });
  }

  /** Into the editor; what was typed there and is saved nowhere can be had back. */
  function take(s: Kept): void {
    const before = draft;
    draft = s.rules;
    if (before !== inForce && !sets.some((x) => x.rules === before)) notices.say(`“${s.name}” is in the editor`, { label: "Undo", act: () => { draft = before; return Promise.resolve(); } });
  }

  async function keep(): Promise<void> {
    const set = { name, rules: draft };
    await change(taken === undefined ? [...sets, set] : sets.map((s) => (s === taken ? set : s)), `“${name}” saved`);
    typed = "";
  }
</script>

{#if sets.length > 0 || admin}
  <div class="sets" role="group" aria-label="Saved under a name">
    {#each sets as s (s.name)}
      <span class="set">
        <button type="button" class="quiet small" aria-pressed={draft === s.rules} onclick={() => { take(s); }}>{s.name}</button>
        {#if admin}<button type="button" class="quiet small" aria-label="Delete “{s.name}”" title="Delete" onclick={() => { notices.attempt(change(sets.filter((x) => x !== s), `“${s.name}” deleted`)); }}>×</button>{/if}
      </span>
    {/each}
    {#if admin}
      <form onsubmit={(e) => { e.preventDefault(); if (name !== "" && sound) notices.attempt(keep()); }}>
        <input class="field" maxlength="60" placeholder="A name for these rules" aria-label="A name for these rules" bind:value={typed} />
        <button class="quiet small" disabled={name === "" || !sound || taken?.rules === draft}>{taken === undefined ? "Save under this name" : `Replace “${taken.name}”`}</button>
      </form>
    {/if}
  </div>
{/if}

<style>
  .sets,
  form {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 14px;
    align-items: center;
  }
  .set {
    display: inline-flex;
    max-width: 100%;
  }
  .set button {
    overflow-wrap: anywhere;
  }
  form {
    flex: 1 1 260px;
  }
  input {
    flex: 1 1 160px;
    min-width: 0;
  }
</style>
