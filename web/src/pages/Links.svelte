<script lang="ts">
  // Listens chorus is not sure about, then those without a song, by how far chorus is with them.
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must } from "../lib/data";
  import { ago, count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { href } from "../lib/router.svelte";
  import Choose from "../lib/ui/tidy/Choose.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  type Text = Schemas["UnlinkedDto"];
  type Suspect = Schemas["SuspectDto"];
  type Recording = Schemas["RecordingUid"];
  type Open = Exclude<Schemas["TextState"], "linked">;

  const SIZE = 50;
  let texts: Text[] = $state.raw([]);
  let total = $state(0);
  let suspects: Suspect[] = $state.raw([]);
  let open: string | undefined = $state();
  /** The states a person may look through, and what each means; linked songs are only counted. */
  const STATES: { state: Open; name: string; about: string }[] = [
    { state: "waiting", name: "Waiting", about: "Not looked for yet. The most played come first; there is nothing for you to do." },
    { state: "guessed", name: "Best guess", about: "Several songs could be it. chorus plays the likeliest one with a “?”, and you can choose the right one." },
    { state: "not_found", name: "Not found", about: "MusicBrainz and the streaming services don’t have it under this name. chorus looks again every two weeks." },
    { state: "failed", name: "Trying again", about: "A streaming service didn’t answer. chorus asks again within a day." },
    { state: "kept", name: "Left out", about: "You said these have no song here." },
  ];
  let shown: Open = $state("waiting");
  let progress: Schemas["TextProgressDto"] | undefined = $state();
  const all = $derived(progress === undefined ? 0 : Object.values(progress).reduce((n, m) => n + m, 0));
  const about = $derived(STATES.find((s) => s.state === shown)?.about);

  async function page(offset: number): Promise<Text[]> {
    const got = must(await api.GET("/api/listens/unlinked", { params: { query: { state: shown, limit: SIZE, offset } } }));
    ({ total, progress } = got);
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
    suspects = must(await api.GET("/api/listens/suspicious", { params: { query: { limit: 100 } } }));
  }

  async function show(next: Open): Promise<void> {
    shown = next;
    open = undefined;
    texts = await page(0);
  }

  async function more(): Promise<void> {
    texts = [...texts, ...(await page(texts.length))];
  }

  function gone(key: string): void {
    const before = texts.length;
    texts = texts.filter((t) => t.key !== key);
    const left = before - texts.length;
    total -= left;
    if (progress !== undefined && left > 0) progress = { ...progress, [shown]: progress[shown] - left, linked: progress.linked + left };
    suspects = suspects.filter((s) => s.key !== key);
    open = undefined;
    changes.saw("history");
  }

  async function link(key: string, recording: Recording): Promise<void> {
    const done = must(await api.PUT("/api/listens/links/{key}", { params: { path: { key } }, body: { recording } }));
    gone(key);
    notices.say(`Linked ${count(done.listens, "listen")}`, { label: "Undo", act: async () => { await unlink(key, false); await load(); } });
  }

  async function unlink(key: string, keep: boolean): Promise<void> {
    must(await api.DELETE("/api/listens/links/{key}", { params: { path: { key }, query: { keep } } }));
    changes.saw("history");
  }

  async function wrong(s: Suspect): Promise<void> {
    await unlink(s.key, true);
    gone(s.key);
    notices.say("No longer linked", { label: "Undo", act: async () => { must(await api.PUT("/api/listens/links/{key}", { params: { path: { key: s.key } }, body: { recording: s.recording } })); await load(); } });
  }

  async function again(): Promise<void> {
    const { linked, musicbrainz } = must(await api.POST("/api/listens/resolve"));
    notices.say(`${linked === 0 ? "Nothing new was found" : `Linked ${count(linked, "text")}`}${musicbrainz ? "; MusicBrainz is being asked too" : ""}.`);
    await load();
  }
</script>

<HistoryHead page="links" />
<Load {load}>
  {#if suspects.length > 0}
    <section>
      <h2>Is this the same song? <small>{count(suspects.length, "text")}</small></h2>
      <ul>
        {#each suspects as s (s.key)}
          <li>
            <span class="what"><b class="cut">{s.text.title}</b><small class="cut">{s.text.artist} · {count(s.listens, "listen")}</small></span>
            <span class="what"><a class="cut" href={href({ page: "song", id: s.recording })}><b>{s.recording_title}</b></a><small class="cut">{s.recording_artist}</small></span>
            <button type="button" class="quiet small" onclick={() => { notices.attempt(link(s.key, s.recording)); }}>Yes</button>
            <button type="button" class="quiet small" onclick={() => { notices.attempt(wrong(s)); }}>No</button>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
  <section>
    <h2>Songs you played elsewhere</h2>
    {#if progress !== undefined}
      <p>
        {progress.linked.toLocaleString()} of {count(all, "song")} found{progress.waiting > 0 ? `; ${progress.waiting.toLocaleString()} still to look for` : "; every one was looked for"}.
        <button type="button" class="quiet small" onclick={() => { notices.attempt(again()); }}>Look again</button>
      </p>
      <progress max={all} value={all - progress.waiting} aria-label="Songs looked for"></progress>
      <div class="states" role="group" aria-label="Show">
        {#each STATES.filter((s) => s.state === shown || (progress?.[s.state] ?? 0) > 0) as s (s.state)}
          <button type="button" class="quiet small" aria-pressed={s.state === shown} onclick={() => { notices.attempt(show(s.state)); }}>{s.name} <small>{progress[s.state].toLocaleString()}</small></button>
        {/each}
      </div>
      <p>{about}</p>
    {/if}
    <ul>
      {#each texts as t (t.key)}
        <li>
          <span class="what"><b class="cut">{t.text.title}</b><small class="cut">{[t.text.artist, t.text.release].filter((x) => typeof x === "string" && x !== "").join(" · ")}</small>
            {#if t.musicbrainz?.outcome === "matched"}<small class="cut">MusicBrainz knows it as “{t.musicbrainz.title}” by {t.musicbrainz.artist}</small>{/if}</span>
          <small>{count(t.listens, "listen")}, last {ago(t.last_at)}</small>
          <button type="button" class="quiet small" aria-expanded={open === t.key} onclick={() => { open = open === t.key ? undefined : t.key; }}>Choose the song</button>
          {#if open === t.key}<Choose kind="recording" start="{t.text.artist} {t.text.title}" choose={(song) => { if (song.kind === "recording") notices.attempt(link(t.key, song.id)); }} />{/if}
        </li>
      {:else}
        <li>{all === progress?.linked ? "Every listen has its song." : "Nothing here."}</li>
      {/each}
    </ul>
    {#if texts.length < total}<button type="button" class="quiet" onclick={() => { notices.attempt(more()); }}>Show more</button>{/if}
  </section>
</Load>

<style>
  section {
    padding: 8px 28px 24px;
  }
  p {
    margin: 8px 0;
    color: var(--ink-soft);
  }
  li {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 14px;
    align-items: center;
    min-height: 56px;
    padding: 7px 0;
    border-bottom: 1px solid var(--line);
  }
  progress {
    width: 100%;
    max-width: 480px;
    height: 6px;
    accent-color: var(--accent);
  }
  .states {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 14px;
  }
  .states [aria-pressed="true"] {
    background: color-mix(in oklab, var(--accent) 26%, var(--panel));
    color: var(--ink);
  }
  .what {
    display: grid;
    flex: 1 1 200px;
    min-width: 0;
  }
  a:hover {
    text-decoration: underline;
  }
  section > .quiet {
    margin-top: 14px;
  }
  @media (max-width: 720px) {
    section {
      padding-inline: 18px;
    }
  }
</style>
