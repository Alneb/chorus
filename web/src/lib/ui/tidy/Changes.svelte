<script lang="ts">
  // What was changed in the library, by whom, and taking it back.
  import { untrack } from "svelte";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { ago } from "../../format";
  import { notices } from "../../notices.svelte";
  import { event, evidence, type Ref } from "../../tidy";
  import Load from "../Load.svelte";
  import { near } from "../near";
  import Named from "./Named.svelte";
  type Event = Schemas["EventDto"];
  /** Only the changes of this one; without it, everybody's to everything. */
  const { of }: { of?: Ref } = $props();

  let events: Event[] = $state.raw([]);
  let next: Schemas["EventUid"] | null | undefined = $state();
  let mine = $state(true);
  const SIZE = 30;

  async function read(before?: Schemas["EventUid"]): Promise<Schemas["EventPage"]> {
    const it = untrack(() => of);
    const query = { limit: SIZE, ...(before === undefined ? {} : { before }), ...(untrack(() => mine) && it === undefined ? { actor: "user" as const } : {}) };
    return must(it === undefined
      ? await api.GET("/api/history", { params: { query } })
      : await api.GET("/api/library/{kind}/{id}/history", { params: { path: { kind: it.kind, id: it.id }, query } }));
  }

  async function load(): Promise<void> {
    const got = await read();
    events = got.items;
    next = got.next;
  }

  let asking = false;
  async function more(before: Schemas["EventUid"]): Promise<void> {
    if (asking) return;
    asking = true;
    const whose = mine;
    try {
      const got = await read(before);
      if (whose !== mine) return;
      events = [...events, ...got.items];
      next = got.next;
    } finally {
      asking = false;
    }
  }

  async function undo(e: Event): Promise<void> {
    must(await api.POST("/api/history/{id}/undo", { params: { path: { id: e.id } } }));
    notices.say("Taken back");
    // What was read further down stays, and so does one's place in it.
    const { items } = await read();
    const rest = events.filter((x) => !items.some((n) => n.id === x.id));
    const by = items[0]?.id;
    events = [...items, ...rest.map((x) => (x.id === e.id && by !== undefined ? { ...x, undone_by: by, undoable: false } : x))];
  }

  /** An undo is an event too, but what it took back already says so. */
  const shown = $derived(events.filter((e) => e.undoes === null || e.undoes === undefined));
  /** That a person said so is told by their name. */
  const because = (e: Event): string => e.evidence.filter((v) => v.kind !== "user").map(evidence).join(", ");
  const who = (e: Event): string => e.actor_name ?? { scan: "the scan", auto: "chorus", user: "somebody", provider: "a source" }[e.actor];
</script>

{#if of === undefined}<label class="choice"><input type="checkbox" bind:checked={mine} />Only what people did</label>{/if}
{#key mine}
  <Load {load}>
    <ul>
      {#each shown as e (e.id)}
        <li class:undone={e.undone_by !== null && e.undone_by !== undefined}>
          <span class="what">
            <span>{event(e.kind)}{#if e.into !== null && e.into !== undefined}: <Named it={e.into} />{:else if e.from !== null && e.from !== undefined}: <Named it={e.from} />{/if}</span>
            <small>{who(e)}, {ago(e.at)}{e.undone_by === null || e.undone_by === undefined ? "" : ", taken back"}{because(e) === "" ? "" : ` · ${because(e)}`}</small>
          </span>
          {#if e.undoable}<button type="button" class="quiet small" onclick={() => { notices.attempt(undo(e)); }}>Undo</button>{/if}
        </li>
      {:else}<li><small>Nothing yet.</small></li>{/each}
    </ul>
    {#if next !== null && next !== undefined}{@const before = next}<button type="button" class="quiet" onclick={() => { notices.attempt(more(before)); }} {@attach of === undefined && near(() => { notices.attempt(more(before)); })}>Show more</button>{/if}
  </Load>
{/key}

<style>
  .undone {
    color: var(--ink-soft);
  }
</style>
