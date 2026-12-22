<script lang="ts">
  // What fills a smart playlist: its rules, one a row, with how many songs meet them now.
  import { untrack } from "svelte";
  import type { Schemas } from "../api/client";
  import { count } from "../format";
  import { notices } from "../notices.svelte";
  import { preview, setRules } from "../playlists";
  import { ABOUT, blank, draftOf, HOW, isAbout, ORDERS, rulesOf, type Draft, type Row, type Rules } from "../smart";
  import Icon from "./Icon.svelte";
  interface Props { id: Schemas["PlaylistUid"]; rules: Rules; close: () => void }
  const { id, rules, close }: Props = $props();

  // The editor starts from the rules it was opened with.
  let draft: Draft = $state.raw(untrack(() => draftOf(rules)));
  const said = $derived(rulesOf(draft));
  let found: Schemas["SmartPreview"] | undefined = $state.raw();

  function set(i: number, change: Partial<Row>): void {
    draft = { ...draft, rows: draft.rows.map((r, at) => (at === i ? { ...r, ...change } : r)) };
  }

  $effect(() => {
    const asked = said;
    found = undefined;
    if (asked === undefined) return undefined;
    let current = true;
    const wait = setTimeout(() => {
      notices.attempt(preview(asked).then((p) => { if (current) found = p; }));
    }, 350);
    return () => { current = false; clearTimeout(wait); };
  });

  async function save(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    if (said === undefined) return;
    await setRules(id, said);
    close();
  }
</script>

<section aria-label="Rules">
  <h2>Rules <button type="button" class="round" aria-label="Close the rules" onclick={close}><Icon name="close" size={16} /></button></h2>
  <form onsubmit={(e) => { notices.attempt(save(e)); }}>
    <p>
      Songs that meet
      <select class="field" aria-label="How many rules a song has to meet" bind:value={() => draft.meets ?? "all", (meets) => { draft = { ...draft, meets }; }}>
        <option value="all">all of these</option>
        <option value="any">any of these</option>
      </select>
    </p>
    <ul>
      {#each draft.rows as row, i (i)}
        {@const about = ABOUT[row.about]}
        <li>
          <select class="field" aria-label="What the rule asks about" value={row.about} onchange={(e) => { const a = e.currentTarget.value; if (isAbout(a)) set(i, blank(a)); }}>
            {#each Object.entries(ABOUT) as [key, a] (key)}<option value={key}>{a.name}</option>{/each}
          </select>
          {#if about.as === "text"}
            <select class="field" aria-label="How it compares" bind:value={() => row.how, (how) => { set(i, { how }); }}>
              {#each Object.entries(HOW) as [key, name] (key)}<option value={key}>{name}</option>{/each}
            </select>
            <input class="field wide" aria-label={about.name} autocomplete="off" maxlength="200" bind:value={() => row.text, (text) => { set(i, { text }); }} />
          {:else if about.as === "range"}
            <span>from</span><input class="field number" inputmode="numeric" aria-label="{about.name}, from" placeholder="any" bind:value={() => row.from, (from) => { set(i, { from }); }} />
            <span>to</span><input class="field number" inputmode="numeric" aria-label="{about.name}, to" placeholder="any" bind:value={() => row.to, (to) => { set(i, { to }); }} />
          {:else}
            <select class="field" aria-label={about.name} bind:value={() => String(row.yes), (yes) => { set(i, { yes: yes === "true" }); }}>
              <option value="true">{about.yes}</option>
              <option value="false">{about.no}</option>
            </select>
            {#if about.as === "days"}
              <input class="field number" inputmode="numeric" aria-label="{about.name}, days" bind:value={() => row.days, (days) => { set(i, { days }); }} /><span>days</span>
            {/if}
          {/if}
          <button type="button" class="round" aria-label="Remove this rule" disabled={draft.rows.length === 1} onclick={() => { draft = { ...draft, rows: draft.rows.filter((_, at) => at !== i) }; }}><Icon name="minus" /></button>
        </li>
      {/each}
    </ul>
    <button type="button" class="quiet small" disabled={draft.rows.length >= 30} onclick={() => { draft = { ...draft, rows: [...draft.rows, blank("artist")] }; }}><Icon name="plus" />Add a rule</button>
    <p>
      Sorted by
      <select class="field" aria-label="Sorted by" bind:value={() => draft.order, (order) => { draft = { ...draft, order }; }}>
        {#each Object.entries(ORDERS) as [key, name] (key)}<option value={key}>{name}</option>{/each}
      </select>
      at most <input class="field number" inputmode="numeric" aria-label="At most this many songs" placeholder="all" bind:value={() => draft.limit, (limit) => { draft = { ...draft, limit }; }} /> songs
    </p>
    <footer>
      <small aria-live="polite">
        {#if said === undefined}Fill in every rule to see its songs.
        {:else if found === undefined}Looking…
        {:else}{count(found.songs, "song")}{found.first.length === 0 ? "" : `: ${found.first.slice(0, 3).map((t) => t.title).join(", ")}${found.songs > 3 ? "…" : ""}`}{/if}
      </small>
      <button type="submit" class="go" disabled={said === undefined}>Save</button>
    </footer>
  </form>
</section>

<style>
  section {
    max-width: 760px;
    margin: 0 28px 20px;
    padding: 16px 18px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  h2,
  p,
  li,
  footer {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 10px;
    align-items: center;
  }
  h2,
  footer {
    justify-content: space-between;
  }
  form {
    display: grid;
    gap: 14px;
    justify-items: start;
  }
  ul {
    display: grid;
    gap: 10px;
    width: 100%;
  }
  span,
  small {
    color: var(--ink-soft);
  }
  footer {
    width: 100%;
  }
  footer small {
    flex: 1;
    min-width: 0;
  }
  .wide {
    flex: 1;
    min-width: 140px;
  }
  .number {
    width: 76px;
  }
</style>
