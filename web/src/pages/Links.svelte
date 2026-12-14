<script lang="ts">
  // Listens chorus is not sure about, then those it is still finding or that nobody has.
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

  const SIZE = 50;
  let texts: Text[] = $state.raw([]);
  let total = $state(0);
  let suspects: Suspect[] = $state.raw([]);
  let open: string | undefined = $state();
  const LOOKED: Record<Schemas["StreamLookup"], string> = {
    found: "Found", unsure: "Several songs on the streaming services could be it", no_result: "Not on any streaming service", no_name: "No title or artist to look for", failed: "The last look-up broke off; it is tried again",
  };

  async function load(): Promise<void> {
    const page = must(await api.GET("/api/listens/unlinked", { params: { query: { limit: SIZE } } }));
    texts = page.items;
    total = page.total;
    suspects = must(await api.GET("/api/listens/suspicious", { params: { query: { limit: 100 } } }));
  }

  async function more(): Promise<void> {
    const page = must(await api.GET("/api/listens/unlinked", { params: { query: { limit: SIZE, offset: texts.length } } }));
    texts = [...texts, ...page.items];
  }

  function gone(key: string): void {
    const before = texts.length;
    texts = texts.filter((t) => t.key !== key);
    total -= before - texts.length;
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
    <h2>Still being identified <small>{count(total, "song")}</small></h2>
    <p>Songs you played elsewhere. chorus looks them up in MusicBrainz and on the streaming services by itself, the most played first; you don’t have to do anything. <button type="button" class="quiet small" onclick={() => { notices.attempt(again()); }}>Look again</button></p>
    <ul>
      {#each texts as t (t.key)}
        <li>
          <span class="what"><b class="cut">{t.text.title}</b><small class="cut">{[t.text.artist, t.text.release].filter((x) => typeof x === "string" && x !== "").join(" · ")}</small>
            {#if t.musicbrainz?.outcome === "matched"}<small class="cut">MusicBrainz knows it as “{t.musicbrainz.title}” by {t.musicbrainz.artist}</small>{/if}
            {#if t.streams !== null && t.streams !== undefined}<small class="cut">{LOOKED[t.streams]}</small>{/if}</span>
          <small>{count(t.listens, "listen")}, last {ago(t.last_at)}</small>
          <button type="button" class="quiet small" aria-expanded={open === t.key} onclick={() => { open = open === t.key ? undefined : t.key; }}>Choose the song</button>
          {#if open === t.key}<Choose kind="recording" start="{t.text.artist} {t.text.title}" choose={(song) => { if (song.kind === "recording") notices.attempt(link(t.key, song.id)); }} />{/if}
        </li>
      {:else}
        <li>Every listen has its song.</li>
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
