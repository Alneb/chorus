<script lang="ts">
  // What chorus can't decide alone, the questions that are alike together, so one answer can do for
  // all of them. A yes can be taken back; a no is final, so a no to many asks once more.
  import { tick } from "svelte";
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { curation } from "../../curation.svelte";
  import { must } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { href } from "../../router.svelte";
  import { alike, asks, type Alike } from "../../questions";
  import { event } from "../../tidy";
  import Load from "../Load.svelte";
  import Question from "./Question.svelte";
  type Review = Schemas["ReviewDto"];
  type Verdict = Schemas["Verdict"];
  /** Questions read at once, and of one kind shown at once. */
  const SIZE = 200;
  const SHOWN = 6;

  /** What a yes did, where it made no one of two. */
  const DID: Partial<Record<Review["kind"], Schemas["EventKind"]>> = { match_mb: "link_source", identify_file: "tag_write" };

  let items: Review[] = $state.raw([]);
  let total = $state(0);
  let shown: Partial<Record<string, number>> = $state({});
  let list: HTMLElement | undefined = $state();
  let busy = $state(false);
  /** The group whose "no to all" was pressed once. */
  let sure: string | undefined = $state();

  const now = $derived(items.filter((r) => !curation.later.includes(r.id)));
  const groups = $derived(alike(now));

  async function load(): Promise<void> {
    const page = must(await api.GET("/api/reviews", { params: { query: { state: "open", limit: SIZE } } }));
    items = page.items;
    total = page.total;
    curation.open = page.open;
  }

  async function gone(ids: readonly Review["id"][]): Promise<void> {
    items = items.filter((r) => !ids.includes(r.id));
    total -= ids.length;
    curation.open = Math.max(0, curation.open - ids.length);
    changes.saw("library");
    if (now.length === 0 && total > items.length) await load();
  }

  /** Put every event back, the newest first: a later merge may stand on an earlier one. */
  async function undo(events: readonly Schemas["EventUid"][]): Promise<void> {
    for (const id of [...events].reverse()) must(await api.POST("/api/history/{id}/undo", { params: { path: { id } } }));
    changes.saw("library");
    await load();
  }

  async function decide(which: readonly Review[], verdict: Verdict): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      const { decided } = must(await api.POST("/api/reviews/batch", { body: { decisions: which.map((r) => ({ id: r.id, verdict })) } }));
      const events = decided.flatMap((d) => (d.event === null || d.event === undefined ? [] : [d.event]));
      const said = which.length > 1 ? `${count(which.length, "question")} answered` : verdict === "reject" ? event("separate") : event(DID[which[0]?.kind ?? "merge_recordings"] ?? "merge");
      notices.say(said, events.length === 0 ? undefined : { label: "Undo", act: () => undo(events) });
      await gone(which.map((r) => r.id));
    } finally {
      busy = false;
    }
  }

  async function take(r: Review, record: Schemas["RecordRefDto"]): Promise<void> {
    const album = r.sides[0]?.now?.id ?? r.sides[0]?.subject;
    if (album === undefined) return;
    must(await api.POST("/api/metadata/{kind}/{id}/links", { params: { path: { kind: "release", id: album.id } }, body: { record } }));
    notices.say(event("link_source"));
    await gone([r.id]);
  }

  const questions = (): HTMLElement[] => [...(list?.querySelectorAll<HTMLElement>("[data-question]") ?? [])];
  const focusOn = (q: HTMLElement | undefined): void => {
    q?.querySelector<HTMLElement>("[data-yes], [data-later]")?.focus();
    q?.scrollIntoView({ block: "nearest" });
  };

  /** Answer, then stand on the question that took its place: a person works down the list by keys. */
  async function answer(what: () => Promise<void>): Promise<void> {
    const at = questions().findIndex((q) => q.contains(document.activeElement));
    await what();
    await tick();
    if (at >= 0) focusOn(questions()[Math.min(at, questions().length - 1)]);
  }
  const run = (what: () => Promise<void>): void => { notices.attempt(answer(what)); };
  const skip = (r: Review): void => { run(async () => { curation.later = [...curation.later, r.id]; if (now.length === 0 && total > items.length) await load(); }); };

  /** Keys inside a question; the window's own (n: the next song) wait. */
  function keys(node: HTMLElement): () => void {
    const pressed = (e: KeyboardEvent): void => {
      const q = e.target instanceof HTMLElement ? e.target.closest<HTMLElement>("[data-question]") : null;
      if (q === null || e.ctrlKey || e.metaKey || e.altKey) return;
      const press = (what: string, n = 0): void => { q.querySelectorAll<HTMLElement>(what)[n]?.click(); };
      const all = questions();
      const does: Partial<Record<string, () => void>> = {
        y: () => { press("[data-yes]"); }, n: () => { press("[data-no]"); }, l: () => { press("[data-later]"); },
        1: () => { press("[data-play]"); }, 2: () => { press("[data-play]", 1); },
        ArrowDown: () => { focusOn(all[all.indexOf(q) + 1]); }, ArrowUp: () => { focusOn(all[all.indexOf(q) - 1]); },
      };
      const act = does[e.key];
      if (act === undefined) return;
      e.preventDefault();
      e.stopPropagation();
      act();
    };
    node.addEventListener("keydown", pressed);
    return () => { node.removeEventListener("keydown", pressed); };
  }

  const answers = (g: Alike<Review>): ReturnType<typeof asks> => asks(g.items[0]?.kind ?? "merge_recordings");
</script>

<Load {load}>
  <div bind:this={list} {@attach keys}>
    {#if now.length > 0}<p class="first">A yes can be undone under Changes. A no is for good. <span class="keys">Keys: <kbd>Y</kbd> yes, <kbd>N</kbd> no, <kbd>L</kbd> later, <kbd>1</kbd> <kbd>2</kbd> play, <kbd>↑</kbd> <kbd>↓</kbd> move.</span></p>{/if}
    {#each groups as g (g.key)}
      {@const most = shown[g.key] ?? SHOWN}
      {@const open = g.items.filter((r) => r.decidable)}
      <section aria-label="{answers(g).ask} {g.title}">
        <header>
          <div><h3>{answers(g).ask}{#if g.items.length > 1} <small>{g.items.length.toLocaleString()}</small>{/if}</h3>{#if g.title !== ""}<p>{g.title}. {g.why}</p>{/if}</div>
          {#if open.length > 1}
            <div class="acts">
              <button type="button" class="quiet small" disabled={busy} onclick={() => { run(() => decide(open, "accept")); }}>{answers(g).yes}: all {open.length.toLocaleString()}</button>
              <button type="button" class="quiet small" disabled={busy} onclick={() => { if (sure !== g.key) { sure = g.key; return; } sure = undefined; run(() => decide(open, "reject")); }} onblur={() => { sure = undefined; }}>{sure === g.key ? `Press again: no to all ${open.length.toLocaleString()}, for good` : `${answers(g).no}: all`}</button>
            </div>
          {/if}
        </header>
        {#each g.items.slice(0, most) as r (r.id)}
          <Question it={r} decide={(v) => { run(() => decide([r], v)); }} take={(record) => { run(() => take(r, record)); }} later={() => { skip(r); }} />
        {/each}
        {#if g.items.length > most}<button type="button" class="quiet" onclick={() => { shown[g.key] = most + SHOWN * 2; }}>Show more like this</button>{/if}
      </section>
    {/each}
    {#if items.length === 0}
      <fieldset>
        <legend>All decided</legend>
        <p>chorus asks here when it can’t tell alone whether two songs, albums or artists are one. What it decided by itself is <a href={href({ page: "tidy", tab: "changes" })}>under Changes</a>, and can be taken back.</p>
      </fieldset>
    {/if}
    {#if items.length > now.length}<p>{count(items.length - now.length, "question")} left for later. <button type="button" class="quiet small" onclick={() => { curation.later = []; }}>Show them</button></p>{/if}
    {#if total > items.length}<p>{count(total - items.length, "more question")} after these.</p>{/if}
  </div>
</Load>

<style>
  section {
    display: grid;
    gap: 14px;
    padding: 8px 0 28px;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    gap: 10px 24px;
    align-items: end;
    justify-content: space-between;
  }
  header > div:first-child {
    flex: 1 1 320px;
  }
  h3 {
    font-weight: 600;
  }
  header p {
    margin: 2px 0 0;
  }
  p {
    color: var(--ink-soft);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  kbd {
    padding: 0 5px;
    border: 1px solid var(--line);
    border-radius: 4px;
    font: inherit;
  }
  .first {
    margin-bottom: 12px;
  }
  @media (max-width: 720px), (hover: none) {
    .keys {
      display: none;
    }
  }
</style>
