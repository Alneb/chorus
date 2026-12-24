<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Schemas } from "../lib/api/client";
  import { learn, must, playingNow, recentListens, type Track } from "../lib/data";
  import { apps } from "../lib/apps.svelte";
  import AppPlays from "../lib/ui/AppPlays.svelte";
  import { count, dayStart } from "../lib/format";
  import { days, identify } from "../lib/listening";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { joined } from "../lib/rejoined";
  import { player } from "../lib/player";
  import Load from "../lib/ui/Load.svelte";
  import Beat from "../lib/ui/Beat.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import { trackOf, unasked } from "../lib/song";
  import FindBox from "../lib/ui/FindBox.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import HistoryRow from "../lib/ui/HistoryRow.svelte";
  import { playingOn } from "../lib/ui/devices";
  import { near } from "../lib/ui/near";
  import { router } from "../lib/router.svelte";
  import SongNames from "../lib/ui/SongNames.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { sorts } from "../lib/ui/sorting.svelte";
  import { standing } from "../lib/standing.svelte";
  type Listen = Schemas["ListenDto"];

  // Nothing tells of a song that another kind of app starts, so it is asked for while somebody looks.
  let turn = $state(0);
  $effect(() => {
    const timer = setInterval(() => { if (document.visibilityState === "visible") turn++; }, 30_000);
    return () => { clearInterval(timer); };
  });

  /** When today began: the days are named anew once it is over. */
  const today = $derived.by(() => { void turn; return dayStart(Date.now()); });

  /** Every row on screen when older ones were last asked for, and those. */
  let older: Listen[] = $state.raw([]);
  let end = $state(false);
  const PAGE = 200;
  /** What the first read brings, newest first (`recentListens`). */
  const NEWEST = 500;
  /** Nothing is left to ask for: the first read was not even full, or a later one brought the last. (A guest's
   *  pages have gaps, for what they may not see: only an empty one is the end.) */
  const allRead = (shown: number): boolean => end || (!standing.guest && shown < (byTime && !finding ? NEWEST : PAGE));

  /** Another order than time is the server's, over every listen there is; it pages by place. */
  const order = $derived(sorts.of("history"));
  const byTime = $derived(sorts.usual("history"));
  async function sorted(offset: number): Promise<Listen[]> {
    const { by, reversed } = order;
    const named = by === "title" || by === "artist" || by === "album" || by === "length" ? by : "time";
    const page = must(await api.GET("/api/listens", { params: { query: { order: named, reversed, offset, limit: PAGE } } }));
    learn(page.flatMap((l) => trackOf(l.song) ?? []));
    return page;
  }
  /** Words typed; asked for once the typing rests: the plays having them, the newest first. */
  let typed = $derived(router.route.page === "history" && "find" in router.route ? router.route.find : "");
  let sought = $state(untrack(() => typed));
  const finding = $derived(sought !== "");
  $effect(() => {
    const now = typed.trim();
    const timer = setTimeout(() => { sought = now; }, now === "" ? 0 : 250);
    return () => { clearTimeout(timer); };
  });
  async function having(q: string, before?: number): Promise<Listen[]> {
    const page = must(await api.GET("/api/listens", { params: { query: { q, limit: PAGE, ...(before === undefined ? {} : { before }) } } }));
    learn(page.flatMap((l) => trackOf(l.song) ?? []));
    return page;
  }
  /** What is read, with the words it was asked for: the rows of before stay until the new ones are here. */
  async function read(): Promise<{ having: string; newest: Listen[] }> {
    const [q, first] = [sought, finding ? having(sought) : byTime ? recent() : sorted(0)];
    return { having: q, newest: await first };
  }

  $effect(() => {
    void order;
    void sought;
    older = [];
    end = false;
  });

  let asking = $state(false);
  async function more(all: readonly Listen[]): Promise<void> {
    const last = all.at(-1);
    if (last === undefined || asking) return;
    asking = true;
    try {
      await readMore(all, last);
    } finally {
      asking = false;
    }
  }
  async function readMore(all: readonly Listen[], last: Listen): Promise<void> {
    const [of, q] = [order, sought];
    const next = finding ? await having(sought, last.at) : byTime ? must(await api.GET("/api/listens", { params: { query: { before: last.at, limit: PAGE } } })) : await sorted(all.length);
    if (of !== order || q !== sought) return;
    older = joined(all, next);
    end = next.length < (standing.guest ? 1 : PAGE);
  }

  /** Listens on screen whose song nobody looked for yet are looked up now, a few at a time (the
   *  background lookup does the rest, the most played first). Asked once per text and visit. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping, never shown
  const asked = new Set<string>();
  async function lookUp(listens: readonly Listen[]): Promise<void> {
    if (standing.guest) return;
    const due = listens.filter((l) => (l.recording ?? null) === null && unasked(l.song) && !asked.has(l.key));
    let changed = false;
    for (const l of due.slice(0, 10)) {
      asked.add(l.key);
      const found = await identify(l.key).catch(() => undefined);
      changed ||= found?.outcome === "unsure";
    }
    // A sure one was said already (`identify`); a guess is shown once History is read again.
    if (changed) changes.saw("history");
  }

  async function recent(): Promise<Listen[]> {
    const newest = await recentListens();
    learn(newest.flatMap((l) => trackOf(l.song) ?? []));
    notices.attempt(lookUp(newest));
    return newest;
  }

  /** The one whose song is being looked for. */
  let looking: string | undefined = $state();
  const gone = (l: Listen): void => { older = older.filter((x) => x.id !== l.id); };

</script>

<HistoryHead page="history">
  <span class="tools"><FindBox bind:words={typed} what="your history" /><!-- Its place stays: the field doesn't move while one types in it. --><span class:away={finding} inert={finding}><SortBy view="history" /></span></span>
</HistoryHead>

<!-- What plays right now, over the list (owner, 2026-12-14, item 1): the player's own song, here or on
     another of one's devices; else what an app that only reports to the server says it plays. -->
{#snippet nowPlaying(told: string, t: Track | undefined, said: NonNullable<Schemas["NowOut"]["playing"]> | undefined)}
  <section class="playing" aria-label="Playing now">
    <div class="now">
      <a class="pic" href="/now" aria-label="Now playing"><Cover url={t?.cover_url} name={t?.album ?? said?.release ?? said?.title ?? ""} size={56} /></a>
      {#if t !== undefined}<SongNames {t} />{:else if said !== undefined}<span class="names"><b class="cut">{said.title}</b><small class="cut soft">{[said.artist, said.release ?? ""].filter((x) => x !== "").join(" · ")}</small></span>{/if}
      <small class="soft told"><b><Beat />Playing now</b><br />{told}</small>
    </div>
  </section>
{/snippet}
{#if player.playing && player.track !== undefined}
  {@render nowPlaying(playingOn(player.devices, player.elsewhere), player.track, undefined)}
{/if}
<!-- Apps of other APIs say themselves what they play, live: the same words as in "Play on". -->
{#each apps.list as app (app.device)}<section class="playing"><AppPlays {app} /></section>{/each}
{#if !(player.playing && player.track !== undefined) && apps.list.length === 0}
  <Load on={`${changes.history} ${turn}`} load={playingNow} extra>
    {#snippet meanwhile()}{/snippet}
    {#snippet children({ playing })}
      <!-- The player's own song that is paused now isn't playing, whatever was last reported of it. -->
      {#if playing && playing.title !== player.track?.title}
        {@render nowPlaying(`${playing.device ? `${playing.device}, ` : ""}since ${new Date(playing.since).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`, trackOf(playing.song), playing)}
      {/if}
    {/snippet}
  </Load>
{/if}
<Load waiting="Loading…" on={`${changes.history} ${order.by} ${String(order.reversed)} ${sought}`} load={read}>
  {#snippet children({ having: q, newest })}
    <!-- Days with their songs; anything else is one list, each row with its day. -->
    {@const byDay = byTime && q === ""}
    {@const all = joined(newest, older)}
    {@const whole = allRead(all.length)}
    {#if all.length === 0}
      <p>{q !== "" ? "Nothing you played has those words." : "Songs you play show up here."}</p>
    {:else if byDay}
      {@const named = days(all, today)}
      {#each named as [name, listens], i (name)}
        <section>
          <!-- The last day shown may go on below what was read: no count until it is whole. -->
          <h2>{name} {#if i < named.length - 1 || whole}<small>{count(listens.length, "listen")}</small>{/if}</h2>
          <ol>{#each listens as l (l.id)}<HistoryRow {l} byDay bind:looking {gone} />{/each}</ol>
        </section>
      {/each}
    {:else}
      <section>
        <h2>{q === "" ? "Every listen" : `Having “${q.replaceAll("\"", "")}”`} <small>{count(all.length, "listen")}{whole ? "" : " shown"}</small></h2>
        <ol>{#each all as l (l.id)}<HistoryRow {l} byDay={false} bind:looking {gone} />{/each}</ol>
      </section>
    {/if}
    {#if all.length > 0 && !whole}
      <p><button type="button" class="quiet" disabled={asking} {@attach near(() => { notices.attempt(more(all)); })} onclick={() => { notices.attempt(more(all)); }}>{byTime || q !== "" ? "Show older" : "Show more"}</button></p>
    {/if}
  {/snippet}
</Load>

<style>
  .tools {
    display: flex;
    /* The field at the edge: no hole beside it while the order is away. */
    flex-direction: row-reverse;
    flex: 0 1 auto;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  /* The field gives way first: an order cut in the middle says nothing. */
  .tools > span {
    flex: none;
  }
  .away {
    visibility: hidden;
  }
  section,
  p {
    padding: 0 28px 26px;
  }
  /* The day stays in sight while its songs go by. */
  h2 {
    position: sticky;
    z-index: 1;
    top: 0;
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin: 0 -10px 4px;
    padding: 10px;
    background: var(--panel);
  }
  h2 small {
    font-size: var(--size-small);
    color: var(--ink-soft);
    font-weight: 500;
  }
  .names {
    display: grid;
    min-width: 0;
  }
  .names small {
    color: var(--ink-soft);
  }
  .playing {
    padding-block: 6px 20px;
  }
  .now {
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr) auto;
    gap: 14px;
    align-items: center;
    padding: 12px 16px 12px 12px;
    border-radius: var(--radius-panel);
    background: var(--hover);
  }
  .now .pic {
    --cover-radius: 8px;
  }
  .told {
    text-align: end;
  }
  .told b {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    color: var(--accent);
  }
  .soft {
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    .tools {
      flex: 1 1 auto;
      flex-direction: row;
    }
    .tools > :global(.find) {
      flex: 1 1 auto;
    }
    section,
    p {
      padding-inline: 18px;
    }
    h2 {
      margin-inline: -18px;
      padding-inline: 18px;
    }
    .now {
      grid-template-columns: 56px minmax(0, 1fr);
      gap: 4px 14px;
    }
    .now .pic {
      grid-row: 1 / 3;
    }
    .told {
      text-align: start;
    }
    .told br {
      display: none;
    }
    .told b {
      margin-inline-end: 6px;
    }
  }
</style>
