<script lang="ts">
  // What the user loved, rated and hid, newest first, each with its way back.
  import { api, type Schemas } from "../lib/api/client";
  import { artist, group, must, recording } from "../lib/data";
  import { count, day } from "../lib/format";
  import type { Target } from "../lib/marks.svelte";
  import { notices } from "../lib/notices.svelte";
  import { href, type Route } from "../lib/router.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { near } from "../lib/ui/near";
  type Event = Schemas["MarkEventDto"];
  type Mark = Schemas["MarkDto"];

  const SIZE = 50;
  let items: Event[] = $state.raw([]);
  let end = $state(false);
  const last = $derived(items.at(-1));

  async function read(): Promise<void> {
    const page = must(await api.GET("/api/me/journal", { params: { query: { limit: SIZE } } }));
    items = page.items;
    end = page.next === null || page.next === undefined;
  }

  let older = false;
  async function more(before: Event["id"]): Promise<void> {
    if (older) return;
    older = true;
    try {
      const page = must(await api.GET("/api/me/journal", { params: { query: { limit: SIZE, before } } }));
      items = [...items, ...page.items];
      end = page.next === null || page.next === undefined;
    } finally {
      older = false;
    }
  }

  /** What was read further down stays, and so does one's place in it. */
  async function undo(e: Event): Promise<void> {
    must(await api.POST("/api/me/journal/{id}/undo", { params: { path: { id: e.id } } }));
    const { items: fresh } = must(await api.GET("/api/me/journal", { params: { query: { limit: SIZE } } }));
    const by = fresh[0]?.id;
    const rest = items.filter((x) => !fresh.some((f) => f.id === x.id));
    items = [...fresh, ...rest.map((x) => (x.id === e.id && by !== undefined ? { ...x, undone_by: by } : x))];
  }

  interface Named { name: string; to: Route }
  async function named(t: Target): Promise<Named> {
    if (t.kind === "recording") return { name: (await recording(t.id)).title, to: { page: "song", id: t.id } };
    if (t.kind === "artist") return { name: (await artist(t.id)).artist.name, to: { page: "artist", id: t.id } };
    const g = (await group(t.id)).group;
    const at = g.default_edition;
    return { name: g.title, to: at === null || at === undefined ? { page: "albums" } : { page: "album", id: at } };
  }

  const targetOf = (m: Mark): Target => (m.mark === "like" ? { kind: "recording", id: m.recording } : m.target);

  function did(m: Mark): string {
    switch (m.mark) {
      case "like":
        return m.after === "love" ? "Loved" : m.after === "hate" ? "Hated" : m.before === "hate" ? "No longer hated" : "No longer loved";
      case "star":
        return m.on ? "Loved" : "No longer loved";
      case "rating":
        return m.after === null || m.after === undefined ? "Took the rating off" : `Gave ${count(m.after, "star")} to`;
      case "exclusion":
        if (m.scope === "recommendations") return m.on ? "Never suggested again:" : "Suggested again:";
        return m.on ? "Kept out of shuffle" : "Back in shuffle";
    }
  }
</script>

<HistoryHead page="marks" />
<Load waiting="Loading…" load={() => read()}>
    <ol>
      {#each items as e (e.id)}
        {@const m = e.mark}
        {#if m !== null && m !== undefined}
          <li class:undone={(e.undone_by ?? null) !== null}>
            <small>{day(e.at)}</small>
            <span class="cut">{did(m)}
              <Load load={() => named(targetOf(m))}>{#snippet children(n)}<a href={href(n.to)}><b>{n.name}</b></a>{/snippet}</Load>
            </span>
            {#if (e.undone_by ?? null) === null && (e.undoes ?? null) === null}
              <button type="button" class="quiet small" onclick={() => { notices.attempt(undo(e)); }}>Undo</button>
            {:else}<small>{(e.undoes ?? null) === null ? "taken back" : "undo"}</small>{/if}
          </li>
        {/if}
      {:else}
        <li class="none"><small>Love or rate a song and it shows up here.</small></li>
      {/each}
    </ol>
    {#if last !== undefined && !end}<p><button type="button" class="quiet" onclick={() => { notices.attempt(more(last.id)); }} {@attach near(() => { notices.attempt(more(last.id)); })}>Show older</button></p>{/if}
</Load>

<style>
  ol,
  ol + p {
    padding: 4px 28px 24px;
  }
  li {
    display: grid;
    grid-template-columns: 96px minmax(0, 1fr) auto;
    gap: 14px;
    align-items: center;
    min-height: 46px;
    border-bottom: 1px solid var(--line);
  }
  .none {
    display: block;
    border: 0;
  }
  .undone .cut {
    opacity: 0.55;
  }
  a:hover {
    text-decoration: underline;
  }
  @media (max-width: 720px) {
    ol,
    ol + p {
      padding-inline: 18px;
    }
    /* What was done in full, its day below it. */
    li:not(.none) {
      grid-template-columns: minmax(0, 1fr) auto;
      gap: 0 14px;
      padding-block: 8px;
    }
    li > .cut {
      grid-area: 1 / 1;
      white-space: normal;
    }
    li > .cut + * {
      grid-area: 1 / 2 / 3 / 3;
    }
    li > small:first-child {
      grid-area: 2 / 1;
    }
  }
</style>
