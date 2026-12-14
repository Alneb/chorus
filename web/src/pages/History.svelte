<script lang="ts">
  import { api, type Schemas } from "../lib/api/client";
  import { learn, must, playingNow, recentListens, recording, track, type Track } from "../lib/data";
  import { menuAt } from "../lib/ui/actions";
  import { count } from "../lib/format";
  import { placed } from "../lib/found";
  import { days, identify } from "../lib/listening";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import Load from "../lib/ui/Load.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import { chooseGuess, guessed, trackOf, unasked } from "../lib/song";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import { href, router } from "../lib/router.svelte";
  type Listen = Schemas["ListenDto"];

  const services = { listenbrainz: "ListenBrainz", lastfm: "Last.fm" } as const;

  /** Where a listen was not delivered yet, and why; nothing when every service has it. */
  function undelivered(l: Listen): string | undefined {
    const late = (l.deliveries ?? []).filter((d) => d.state !== "sent");
    const says = { pending: "waits to be sent", held: "is held until you sign in again", failed: "refused it", sent: "has it" } as const;
    return late.length === 0 ? undefined : late.map((d) => `${services[d.service]} ${says[d.state]}${d.reason ? ` (${d.reason})` : ""}`).join("; ");
  }

  let older: Listen[] = $state.raw([]);
  let end = $state(false);

  async function more(before: number): Promise<void> {
    const next = must(await api.GET("/api/listens", { params: { query: { before, limit: 200 } } }));
    older = [...older, ...next];
    end = next.length === 0;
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
    const id = sure?.id ?? (song === null || song === undefined ? undefined : (await recording(song)).appearances[0]?.track);
    if (id === undefined) menuAt(at, { kind: "listen", listen: l, gone: gone(l) });
    else menuAt(at, { kind: "songs", tracks: [sure ?? (await track(id))], place: { in: "listen", listen: l, gone: gone(l) } });
  }

  let looking: string | undefined = $state();

  /** A listen known by name only: find its song, then do what a known one does. */
  async function find(l: Listen, then: "open" | "play"): Promise<void> {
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

<HistoryHead page="history" />
<Load on={changes.history} load={playingNow}>
  {#snippet meanwhile()}{/snippet}
  {#snippet children({ playing })}
    {#if playing}
      <p class="now"><Icon name="play" /> <span class="cut"><b>{playing.title}</b> <span class="soft">{playing.artist}{playing.device ? ` · on ${playing.device}` : ""}</span></span></p>
    {/if}
  {/snippet}
</Load>
<Load on={changes.history} load={recent}>
  {#snippet children(newest)}
    {@const all = [...newest, ...older]}
    {#each days(all) as [name, listens] (name)}
      <section>
        <h2>{name} <small>{count(listens.length, "song")}</small></h2>
        <ol>
          {#each listens as l (l.id)}
            {@const id = l.recording}
            {@const t = trackOf(l.song)}
            {@const guess = l.song}
            <li oncontextmenu={(e) => { notices.attempt(choose(e, l)); }}>
              <small class="figures">{new Date(l.at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}</small>
              <button type="button" class="pic" tabindex="-1" aria-label="Play {l.title}" onclick={() => { if (t !== undefined) player.play({ kind: "tracks" }, [t.id]); else notices.attempt(find(l, "play")); }}>
                <Cover url={t?.cover_url} name={t?.album ?? l.release ?? l.title} size={36} />
              </button>
              {#if t !== undefined}
                <a class="cut" href={href({ page: "song", id: t.recording })}>{l.title}</a>
              {:else if id === null || id === undefined}
                <button type="button" class="cut" disabled={looking !== undefined} onclick={() => { notices.attempt(find(l, "open")); }}>{looking === l.id ? "Looking for it…" : l.title}</button>
              {:else}
                <a class="cut" href={href({ page: "song", id })}>{l.title}</a>
              {/if}
              <span class="soft cut">{#if t?.artist_id !== null && t?.artist_id !== undefined}<a href={href({ page: "artist", id: t.artist_id })}>{l.artist}</a>{:else}{l.artist}{/if}{#if guessed(guess)} <button type="button" class="doubt" title="This is the best guess. See what else it could be." aria-label="{l.title} is the best guess: see what else it could be" onclick={(e) => { chooseGuess(e, guess, (x) => link(l, x)); }}>?</button>{/if}</span>
              <span class="soft cut album">{#if t !== undefined}<a href={href({ page: "album", id: t.album_id })}>{l.release ?? t.album}</a>{:else}{l.release ?? ""}{/if}</span>
              {#if undelivered(l) !== undefined}<span class="late" title={undelivered(l)} aria-label={undelivered(l)} role="img">!</span>{:else}<span></span>{/if}
              <button type="button" class="round" aria-label="More about {l.title}" onclick={(e) => { notices.attempt(choose(e, l)); }}><Icon name="more" /></button>
            </li>
          {/each}
        </ol>
      </section>
    {:else}
      <p>Songs you play show up here.</p>
    {/each}
    {@const last = all.at(-1)}
    {#if last !== undefined && !end}
      <p><button type="button" class="quiet" onclick={() => { notices.attempt(more(last.at)); }}>Show older</button></p>
    {/if}
  {/snippet}
</Load>

<style>
  section,
  p {
    padding: 8px 28px 18px;
  }
  li {
    display: grid;
    grid-template-columns: 52px 36px minmax(0, 2fr) minmax(0, 1.4fr) minmax(0, 1.4fr) 18px 40px;
    gap: 14px;
    align-items: center;
    min-height: 38px;
    margin: 0 -10px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  li:hover {
    background: var(--hover);
  }
  li > .cut:is(a, button) {
    max-width: 100%;
    font-weight: 700;
  }
  li > .cut:is(a, button):hover {
    text-decoration: underline;
  }
  .now {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .late {
    font-weight: 700;
    text-align: center;
    color: var(--ink-soft);
  }
  .soft {
    color: var(--ink-soft);
  }
  .soft a:hover {
    text-decoration: underline;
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
  @media (max-width: 720px) {
    section,
    p {
      padding-inline: 18px;
    }
    li {
      grid-template-columns: 46px 36px 1fr 1fr 18px 40px;
    }
    .album {
      display: none;
    }
  }
</style>
