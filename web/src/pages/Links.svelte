<script lang="ts">
  // The listens a person may want to check: links that may be wrong, then what other players sent that
  // has no sure song, each beside chorus's best guess (owner, 2026-12-22).
  import { untrack } from "svelte";
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must } from "../lib/data";
  import { count } from "../lib/format";
  import { linkText } from "../lib/listening";
  import { notices } from "../lib/notices.svelte";
  import { clear, together } from "../lib/besides";
  import { href } from "../lib/router.svelte";
  import { chooseGuess, guessed, trackOf } from "../lib/song";
  import Choose from "../lib/ui/tidy/Choose.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { near } from "../lib/ui/near";
  import Paired from "../lib/ui/Paired.svelte";
  type Text = Schemas["UnlinkedDto"];
  type Suspect = Schemas["SuspectDto"];
  type Recording = Schemas["RecordingUid"];
  type Open = Exclude<Schemas["TextState"], "linked">;

  const SIZE = 50;
  let texts: Text[] = $state.raw([]);
  let total = $state(0);
  let suspects: Suspect[] = $state.raw([]);
  /** The server names no more than this; so many of them are drawn at first. */
  const MOST = 1000;
  const SHOWN = 20;
  let drawn = $state(SHOWN);
  let capped = $state(false);
  let open: string | undefined = $state();
  /** The states a person may look through, those with something to do first; linked songs are only counted. */
  const STATES: { state: Open; name: string; about: string }[] = [
    { state: "guessed", name: "Best guess", about: "chorus plays this song for it, but isn’t sure. Yes settles it for every listen; “Not this one” leaves them without a song." },
    { state: "not_found", name: "Not found", about: "Nobody has it under this name. chorus looks again every two weeks, or you choose the song." },
    { state: "waiting", name: "Still to look for", about: "Nothing for you to do. The most played come first." },
    { state: "failed", name: "Trying again", about: "A streaming service didn’t answer. chorus asks again within a day." },
    { state: "kept", name: "Left out", about: "You said the guess was wrong, so these play nothing." },
  ];
  let shown: Open = $state("guessed");
  let progress: Schemas["TextProgressDto"] | undefined = $state();
  const all = $derived(progress === undefined ? 0 : Object.values(progress).reduce((n, m) => n + m, 0));
  const none = $derived(progress !== undefined && all === 0);
  const part = (n: number): string => `${String((100 * n) / Math.max(1, all))}%`;
  const groups = $derived(together(texts, (t) => trackOf(t.song)?.recording));
  /** Guesses here that agree in all that is known: one press for all of them. */
  const plain = $derived(texts.filter((t) => { const song = guessed(t.song) ? t.song.track : undefined; return song !== undefined && clear(t.text, song); }));
  const about = $derived(STATES.find((s) => s.state === shown)?.about);

  async function page(offset: number): Promise<Text[]> {
    const of = shown;
    const got = must(await api.GET("/api/listens/unlinked", { params: { query: { state: of, limit: SIZE, offset } } }));
    if (of === shown) ({ total, progress } = got);
    return got.items;
  }

  async function load(): Promise<void> {
    texts = await page(0);
    // Nothing waits any more: open on the first state that has something to show.
    const first = STATES.find((s) => (progress?.[s.state] ?? 0) > 0);
    if (total === 0 && first !== undefined) {
      shown = first.state;
      texts = await page(0);
    }
  }

  /** Read apart: every link is looked at for it, and the rest of the page shouldn't wait for that. */
  async function check(): Promise<void> {
    suspects = must(await api.GET("/api/listens/suspicious", { params: { query: { limit: MOST } } }));
    capped = suspects.length === MOST;
  }

  const reload = async (): Promise<void> => { await Promise.all([load(), check()]); };

  async function show(next: Open): Promise<void> {
    shown = next;
    open = undefined;
    const first = await page(0);
    if (next === shown) texts = first;
  }

  let asking = false;
  async function more(): Promise<void> {
    if (asking) return;
    asking = true;
    const of = shown;
    try {
      const next = await page(texts.length);
      // Another list was opened, or some of these were answered meanwhile.
      if (of === shown) texts = [...texts, ...next.filter((n) => !texts.some((t) => t.key === n.key))];
    } finally {
      asking = false;
    }
  }

  /** The texts were answered: they leave the page and are counted where they went. */
  function gone(keys: readonly string[], to: "linked" | "kept"): void {
    const before = texts.length;
    texts = texts.filter((t) => !keys.includes(t.key));
    const left = before - texts.length;
    total -= left;
    if (progress !== undefined && left > 0 && to !== shown) progress = { ...progress, [shown]: progress[shown] - left, [to]: progress[to] + left };
    suspects = suspects.filter((s) => !keys.includes(s.key));
    open = undefined;
    changes.saw("history");
  }

  async function link(these: readonly { key: string; recording: Recording }[]): Promise<void> {
    let listens = 0;
    const done: string[] = [];
    try {
      for (const { key, recording } of these) { listens += await linkText(key, recording); done.push(key); }
    } finally {
      if (done.length > 0) gone(done, "linked");
    }
    notices.say(`Linked ${count(listens, "listen")}`, { label: "Undo", act: async () => { for (const key of done) await unlink(key, false); await reload(); } });
    // The page is empty, the list may not be.
    if (texts.length === 0 && total > 0) texts = await page(0);
  }

  async function unlink(key: string, keep: boolean): Promise<void> {
    must(await api.DELETE("/api/listens/links/{key}", { params: { path: { key }, query: { keep } } }));
    changes.saw("history");
  }

  /** A linked text that is another song. */
  async function wrong(s: Suspect): Promise<void> {
    await unlink(s.key, true);
    gone([s.key], "kept");
    notices.say("No longer linked", { label: "Undo", act: async () => { await linkText(s.key, s.recording); await reload(); } });
  }

  /** The guess is another song, and no row of the others is it either. */
  async function notThis(these: readonly Text[]): Promise<void> {
    const done: string[] = [];
    try {
      for (const t of these) { await unlink(t.key, true); done.push(t.key); }
    } finally {
      if (done.length > 0) gone(done, "kept");
    }
    notices.say("Left out: it plays nothing now", { label: "Undo", act: async () => { for (const key of done) await unlink(key, false); await reload(); } });
  }

  async function again(): Promise<void> {
    const { linked, musicbrainz } = must(await api.POST("/api/listens/resolve"));
    notices.say(`${linked === 0 ? "Nothing new was found" : `Linked ${count(linked, "text")}`}${musicbrainz ? "; MusicBrainz is being asked too" : ""}.`);
    await reload();
  }
</script>

<HistoryHead page="links" />
<!-- Not again when another state is opened: `show` reads that one. -->
<Load waiting="Reading your history…" load={() => untrack(load)}>
  <section>
    <h2>Songs you played elsewhere</h2>
    {#if none}
      <p>Nothing yet. Songs you play in another app show up here once it <a href={href({ page: "settings", tab: "history" })}>scrobbles to chorus or your history is brought in</a>.</p>
    {:else if progress !== undefined}
      <p>
        {progress.linked.toLocaleString()} of {count(all, "song")} found{progress.guessed > 0 ? `, ${progress.guessed.toLocaleString()} more with a best guess` : ""}{progress.waiting > 0 ? `; ${progress.waiting.toLocaleString()} still to look for` : ""}.
        <button type="button" class="quiet small" onclick={() => { notices.attempt(again()); }}>Look again</button>
      </p>
      <div class="bar" aria-hidden="true"><i style:width={part(progress.linked)}></i><i class="maybe" style:width={part(progress.guessed)}></i></div>
    {/if}
  </section>
  {#if !none}<Load waiting="Checking what is linked. This can take a few seconds…" load={() => untrack(check)}>
    {#if suspects.length > 0}
      <section>
        <h2>Is this the same song? <small>{suspects.length.toLocaleString()}{capped ? " or more" : ""}</small></h2>
        <p>chorus linked these itself and has a doubt. “Same song” keeps the link. “Another song” takes it off: those listens then play nothing until you choose a song.</p>
        <ul>
          {#each suspects.slice(0, drawn) as s (s.key)}
            <Paired sent={[s]} song={s.track ?? undefined}>
              {#snippet none()}<b>{s.recording_title}</b><br />{s.recording_artist}{/snippet}
              {#snippet acts()}
                <button type="button" class="quiet small" onclick={() => { notices.attempt(link([s])); }}>Same song</button>
                <button type="button" class="quiet small" onclick={() => { notices.attempt(wrong(s)); }}>Another song</button>
              {/snippet}
            </Paired>
          {/each}
        </ul>
        {#if suspects.length > drawn}<button type="button" class="quiet more" onclick={() => { drawn += SHOWN * 2; }}>Show more</button>{/if}
      </section>
    {/if}
  </Load>{/if}
  {#if !none}<section>
    {#if progress !== undefined && progress.linked < all}
      <div class="states" role="group" aria-label="Show">
        {#each STATES.filter((s) => s.state === shown || (progress?.[s.state] ?? 0) > 0) as s (s.state)}
          <button type="button" class="quiet small" aria-pressed={s.state === shown} onclick={() => { notices.attempt(show(s.state)); }}>{s.name} <small>{progress[s.state].toLocaleString()}</small></button>
        {/each}
      </div>
      <p>{about}</p>
    {/if}
    {#if plain.length > 1}
      <p class="all">{count(plain.length, "guess", "guesses")} below have the same name and artist as what you played.
        <button type="button" class="quiet small" onclick={() => { notices.attempt(link(plain.flatMap((t) => { const song = trackOf(t.song); return song === undefined ? [] : [{ key: t.key, recording: song.recording }]; }))); }}>Yes to these {plain.length.toLocaleString()}</button></p>
    {/if}
    <ul>
      {#each groups as g (g[0]?.key)}
        {@const t = g[0]}
        {@const song = t?.song}
        {#if t !== undefined}
          <Paired sent={g} song={trackOf(song)}>
            {#snippet none()}{#if t.musicbrainz?.outcome === "matched"}MusicBrainz knows it as “{t.musicbrainz.title}” by {t.musicbrainz.artist}; nothing here plays it yet.{:else if shown === "waiting"}Not looked for yet{:else}No song{/if}{/snippet}
            {#snippet acts()}
              {#if guessed(song)}
                <button type="button" class="quiet small" onclick={() => { notices.attempt(link(g.map((x) => ({ key: x.key, recording: song.track.recording })))); }}>Yes</button>
                {#if song.others.length > 1}<button type="button" class="quiet small" aria-haspopup="menu" onclick={(e) => { chooseGuess(e, song, t.text, (chosen) => link(g.map((x) => ({ key: x.key, recording: chosen.recording })))); }}>Another</button>{/if}
                <button type="button" class="quiet small" onclick={() => { notices.attempt(notThis(g)); }}>Not this one</button>
              {/if}
              <button type="button" class="quiet small" aria-expanded={open === t.key} onclick={() => { open = open === t.key ? undefined : t.key; }}>{guessed(song) ? "Search" : "Choose the song"}</button>
            {/snippet}
          </Paired>
          {#if open === t.key}<li class="search"><Choose kind="recording" start="{t.text.artist} {t.text.title}" choose={(it) => { const { id, kind } = it; if (kind === "recording") notices.attempt(link(g.map((x) => ({ key: x.key, recording: id })))); }} /></li>{/if}
        {/if}
      {:else}
        <li class="empty">{all === progress?.linked ? "Every listen has its song." : "Nothing here."}</li>
      {/each}
    </ul>
    {#if texts.length < total}<button type="button" class="quiet more" onclick={() => { notices.attempt(more()); }} {@attach near(() => { notices.attempt(more()); })}>Show more</button>{/if}
  </section>{/if}
</Load>

<style>
  section {
    padding: 8px 28px 24px;
  }
  p {
    margin: 8px 0;
    color: var(--ink-soft);
  }
  a {
    text-decoration: underline;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .search,
  .empty {
    padding: 14px 0;
  }
  .bar {
    display: flex;
    max-width: 480px;
    height: 8px;
    overflow: hidden;
    border-radius: 4px;
    background: var(--hover);
  }
  .bar i {
    background: var(--accent);
  }
  .bar .maybe {
    background: color-mix(in oklab, var(--accent) 45%, var(--panel));
  }
  .states {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .states [aria-pressed="true"] {
    background: color-mix(in oklab, var(--ink) 14%, transparent);
    color: var(--ink);
  }
  .more {
    margin-top: 14px;
  }
  @media (max-width: 720px) {
    section {
      padding-inline: 18px;
    }
  }
</style>
