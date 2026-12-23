<script lang="ts">
  import { api, type Schemas } from "../lib/api/client";
  import { learn, must, playingNow, recentListens, recording, track, type Track } from "../lib/data";
  import { apps } from "../lib/apps.svelte";
  import AppPlays from "../lib/ui/AppPlays.svelte";
  import { menuAt } from "../lib/ui/actions";
  import { clock, count, day, dayStart } from "../lib/format";
  import { placed } from "../lib/found";
  import { days, identify } from "../lib/listening";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { joined } from "../lib/rejoined";
  import { player } from "../lib/player";
  import Load from "../lib/ui/Load.svelte";
  import Beat from "../lib/ui/Beat.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import { chooseGuess, guessed, trackOf, unasked } from "../lib/song";
  import FindBox from "../lib/ui/FindBox.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import { playingOn } from "../lib/ui/devices";
  import { router } from "../lib/router.svelte";
  import { albumTo, artistTo, songTo } from "../lib/ui/links";
  import { near } from "../lib/ui/near";
  import SongNames from "../lib/ui/SongNames.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { sorts } from "../lib/ui/sorting.svelte";
  import Source from "../lib/ui/Source.svelte";
  import { standing } from "../lib/standing.svelte";
  import { words } from "../lib/ui/words.svelte";
  import To from "../lib/ui/To.svelte";
  type Listen = Schemas["ListenDto"];

  const ORIGINS = { played: "Played in chorus", external: "Played elsewhere, sent by a scrobbler", imported: "Imported from an export" } as const;

  const services = { listenbrainz: "ListenBrainz", lastfm: "Last.fm" } as const;

  /** Where a listen was not delivered yet, and why; nothing when every service has it. */
  function undelivered(l: Listen): string | undefined {
    const late = (l.deliveries ?? []).filter((d) => d.state !== "sent");
    const says = { pending: "waits to be sent", held: "is held until you sign in again", failed: "refused it", sent: "has it" } as const;
    return late.length === 0 ? undefined : late.map((d) => `${services[d.service]} ${says[d.state]}${d.reason ? ` (${d.reason})` : ""}`).join("; ");
  }

  /** What is known of how it was heard: the device, and how much of it. */
  function heard(l: Listen): string {
    const part = l.heard_ms ? `${clock(l.heard_ms)} heard` : "";
    const end = l.ended === "skipped" ? "then skipped" : l.ended === "completed" ? "to the end" : "";
    return [l.device ? `on ${l.device}` : "", [part, end].filter((x) => x !== "").join(", "), l.service ?? ""].filter((x) => x !== "").join(" · ");
  }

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
  let typed = $state("");
  let sought = $state("");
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

  const gone = (l: Listen) => (): void => { older = older.filter((x) => x.id !== l.id); };

  /** A person says which song a listen is: every listen with its text follows. */
  async function link(l: Listen, t: Track): Promise<void> {
    must(await api.PUT("/api/listens/links/{key}", { params: { path: { key: l.key } }, body: { recording: t.recording } }));
    changes.saw("history");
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

  /** The listen's menu: a linked one is its song's (plus delete); one known by words only (or by a
   *  best guess, which its “?” settles), its own. The song comes with the listen; only a server
   *  before `song` needs the second request. */
  async function choose(e: MouseEvent, l: Listen): Promise<void> {
    const at = menu.place(e);
    const song = l.recording;
    const sure = l.song?.kind === "sure" ? l.song.track : undefined;
    const id = sure?.id ?? (song === null || song === undefined || standing.guest ? undefined : (await recording(song)).appearances[0]?.track);
    if (id === undefined) menuAt(at, { kind: "listen", listen: l, gone: gone(l) });
    else menuAt(at, { kind: "songs", tracks: [sure ?? (await track(id))], place: { in: "listen", listen: l, gone: gone(l) } });
  }

  let looking: string | undefined = $state();

  /** A listen known by name only: find its song, then do what a known one does. */
  async function find(l: Listen, then: "open" | "play"): Promise<void> {
    if (standing.guest) {
      words.type(`${l.artist} ${l.title}`);
      router.go({ page: "search" });
      return;
    }
    looking = l.id;
    try {
      const { track, offers } = await identify(l.key);
      if (track !== null && track !== undefined) {
        if (then === "open") router.go({ page: "song", id: track.recording });
        else player.play({ kind: "tracks" }, [track.id]);
        return;
      }
      const best = offers[0]?.hit;
      if (best === null || best === undefined) {
        notices.say(`“${l.title}” wasn’t found on the streaming services.`);
        return;
      }
      const guess = await placed(best);
      player.play({ kind: "tracks" }, [guess.id]);
      notices.say(`Playing the best guess: “${guess.title}” by ${guess.artist}.`, { label: "It’s right", act: async () => { must(await api.PUT("/api/listens/links/{key}", { params: { path: { key: l.key } }, body: { recording: guess.recording } })); changes.saw("history"); } });
    } finally {
      looking = undefined;
    }
  }
</script>

<HistoryHead page="history">
  <span class="tools"><FindBox bind:words={typed} what="your history" /><!-- Its place stays: the field doesn't move while one types in it. --><span class:away={finding} inert={finding}><SortBy view="history" /></span></span>
</HistoryHead>

{#snippet when(l: Listen, byDay: boolean)}
  {@const at = new Date(l.at)}
  <time class="figures soft" datetime={at.toISOString()} title={[at.toLocaleString("en-GB"), heard(l)].filter((x) => x !== "").join("\n")}>{byDay ? at.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" }) : day(l.at)}</time>
{/snippet}

<!-- One listen: when, its cover (plays it), its names (each goes to its page), where it played from,
     how long it is, whether a scrobble service still waits for it, its menu. -->
{#snippet row(l: Listen, byDay: boolean)}
  {@const id = l.recording}
  {@const t = trackOf(l.song)}
  {@const guess = l.song}
  <li oncontextmenu={(e) => { notices.attempt(choose(e, l)); }}>
    <button type="button" class="pic" tabindex="-1" aria-label="Play {l.title}" onclick={() => { if (t !== undefined) player.play({ kind: "tracks" }, [t.id]); else notices.attempt(find(l, "play")); }}>
      <Cover url={t?.cover_url} name={t?.album ?? l.release ?? l.title} size={40} />
    </button>
    <span class="names">
      {#if t === undefined && (id === null || id === undefined)}
        <button type="button" class="title cut" disabled={looking !== undefined} title="Find this song" onclick={() => { notices.attempt(find(l, "open")); }}>{looking === l.id ? "Looking for it…" : l.title}</button>
      {:else}
        <b class="cut"><To to={songTo(t?.recording ?? id)}>{l.title}</To></b>
      {/if}
      <small class="cut"><To to={artistTo(t?.artist_id)} artist={l.artist}>{l.artist}</To>{#if guessed(guess) && !standing.guest} <button type="button" class="doubt" title="This is the best guess. See what else it could be." aria-label="{l.title} is the best guess: see what else it could be" onclick={(e) => { chooseGuess(e, guess, (x) => link(l, x)); }}>?</button>{/if}<span class="phone-only">{(l.release ?? t?.album) ? " · " : ""}<To to={albumTo(t?.album_id)}>{l.release ?? t?.album ?? ""}</To></span>{#if l.ended === "skipped"}<span title={heard(l)}> · skipped</span>{/if}</small>
    </span>
    <span class="soft cut album"><To to={albumTo(t?.album_id)}>{l.release ?? t?.album ?? ""}</To></span>
    <span class="from">{#if l.played_from}<Source streamed={l.played_from.streamed} then />{:else if t !== undefined}<Source streamed={t.streamed} track={t.id} />{:else if l.page}<a class="soft" href={l.page} target="_blank" rel="noreferrer" title="Open where it was heard" aria-label="Open where {l.title} was heard"><Icon name="link" size={15} /></a>{:else if l.origin !== "played"}<small class="soft" title={ORIGINS[l.origin]}>{l.origin === "imported" ? "imp." : "ext."}</small>{/if}</span>
    <small class="figures soft length">{clock(t?.duration_ms)}</small>
    {#if undelivered(l) !== undefined}<span class="late" title={undelivered(l)} aria-label={undelivered(l)} role="img">!</span>{:else}<span></span>{/if}
    {@render when(l, byDay)}
    <button type="button" class="round" aria-label="More about {l.title}" onclick={(e) => { notices.attempt(choose(e, l)); }}><Icon name="more" /></button>
  </li>
{/snippet}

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
          <h2>{name} {#if i < named.length - 1 || whole}<small>{count(listens.length, "song")}</small>{/if}</h2>
          <ol>{#each listens as l (l.id)}{@render row(l, true)}{/each}</ol>
        </section>
      {/each}
    {:else}
      <section>
        <h2>{q === "" ? "Every listen" : `Having “${q}”`} <small>{count(all.length, q === "" ? "song" : "play")}{whole ? "" : " shown"}</small></h2>
        <ol class="dated">{#each all as l (l.id)}{@render row(l, false)}{/each}</ol>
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
  li {
    display: grid;
    grid-template-columns: 44px minmax(0, 2fr) minmax(0, 1.4fr) 28px 44px 18px 48px 40px;
    gap: 14px;
    align-items: center;
    min-height: 56px;
    margin: 0 -10px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  .dated li {
    grid-template-columns: 44px minmax(0, 2fr) minmax(0, 1.4fr) 28px 44px 18px 128px 40px;
  }
  .dated time {
    text-align: end;
    white-space: nowrap;
  }
  li:hover {
    background: var(--hover);
  }
  .pic {
    --cover-radius: 6px;
  }
  .names {
    display: grid;
    min-width: 0;
  }
  .names small {
    color: var(--ink-soft);
  }
  .title {
    max-width: 100%;
    font-weight: 700;
    text-align: start;
  }
  .title:hover {
    text-decoration: underline;
  }
  .from {
    display: grid;
    place-items: center;
  }
  .length {
    text-align: end;
  }
  .phone-only {
    display: none;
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
  time {
    font-size: var(--size-small);
    text-align: end;
  }
  .late {
    font-weight: 700;
    text-align: center;
    color: var(--ink-soft);
  }
  .soft {
    color: var(--ink-soft);
  }
  .doubt {
    width: 18px;
    height: 18px;
    margin-inline-start: 4px;
    border-radius: 50%;
    background: var(--hover);
    font-weight: 700;
    color: var(--ink);
  }
  /* A phone: the album joins the artist's line; time, cover, names, source, menu. */
  @media (max-width: 720px) {
    .tools {
      flex-direction: row;
    }
    section,
    p {
      padding-inline: 18px;
    }
    li,
    .dated li {
      grid-template-columns: 46px minmax(0, 1fr);
      grid-auto-flow: column;
      grid-auto-columns: auto;
      gap: 12px;
      min-height: 60px;
      padding-inline-end: 0;
    }
    h2 {
      margin-inline: -18px;
      padding-inline: 18px;
    }
    .album,
    .length,
    .from,
    li > span:empty {
      display: none;
    }
    .phone-only {
      display: inline;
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
