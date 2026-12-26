<script lang="ts">
  // One song: who made it, the albums it is on, its other versions, and the files and streams it can play from.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { copies, recording, seen, songInfo, track, type Track } from "../lib/data";
  import { clock, count, spelt } from "../lib/format";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { byTie } from "../lib/songTies";
  import { menuAt } from "../lib/ui/actions";
  import { notices } from "../lib/notices.svelte";
  import About from "../lib/ui/About.svelte";
  import Copies from "../lib/ui/Copies.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Credit from "../lib/ui/Credit.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import People from "../lib/ui/People.svelte";
  import PlayedOften from "../lib/ui/PlayedOften.svelte";
  import Source from "../lib/ui/Source.svelte";
  import Stars from "../lib/ui/Stars.svelte";
  import Versions from "../lib/ui/Versions.svelte";
  const { id }: { id: Schemas["RecordingUid"] } = $props();

  type Page = Awaited<ReturnType<typeof recording>>;
  interface All { r: Page; plays: Track | undefined }
  const some = (t: Schemas["TrackUid"]): Promise<Track | undefined> => track(t).catch(() => undefined);
  /** The song and what of it plays. One a page showed already isn't asked for: its cover is there at once. */
  async function withTrack(r: Page): Promise<All> {
    const at = r.appearances[0]?.track;
    return { r, plays: seen(id) ?? (at === undefined ? undefined : await some(at)) };
  }
  const load = async (): Promise<All> => withTrack(await recording(id));
  async function last(): Promise<All | undefined> {
    const r = await recording.last(id);
    return r === undefined ? undefined : withTrack(r);
  }
  /** Which of these songs are here. The page doesn't wait for them. */
  const here = (songs: readonly Schemas["OtherVersion"][]): Schemas["TrackUid"][] => songs.flatMap((v) => (v.track === null || v.track === undefined ? [] : [v.track]));
  const tracks = async (ids: readonly Schemas["TrackUid"][]): Promise<Track[]> => (await Promise.all(ids.map(some))).filter((t) => t !== undefined);
  const said = (v: string | null | undefined): string => (v === null || v === undefined || v === "unknown" || v === "original" ? "" : spelt(v));
  const year = (t: Track | undefined): string => (t?.year === null || t?.year === undefined ? "" : ` (${String(t.year)})`);

  const capital = (x: string): string => x.charAt(0).toUpperCase() + x.slice(1);

  const of = $derived({ kind: "recording", id } as const);

  async function more(e: MouseEvent, at: Schemas["TrackUid"]): Promise<void> {
    const where = menu.place(e);
    menuAt(where, { kind: "songs", tracks: [await track(at)], place: { in: "list" } });
  }

  /** Each album once: its editions with the same name and place look the same here (owner, 2026-12-26). */
  const places = (all: readonly Schemas["AppearanceDto"][]): Schemas["AppearanceDto"][] =>
    all.filter((a, i) => i === all.findIndex((b) => b.group === a.group && b.edition_title === a.edition_title && b.disc === a.disc && b.number === a.number));
</script>

<Load on={changes.library} {load} {last}>
  {#snippet meanwhile()}
    {@const t = seen(id)}
    {#if t === undefined}<p class="wait" role="status">Loading…</p>
    {:else}
      <PageHead title={t.title} cover={t.cover_url ?? null}>
        {#snippet picture()}<Cover url={t.cover_url} name={t.album} size={216} />{/snippet}
        <p role="status">Loading…</p>
      </PageHead>
    {/if}
  {/snippet}
  {#snippet children({ r, plays })}
    {@const others = here(r.versions ?? [])}
    {@const medleys = [{ title: "Songs in it", songs: r.medley_songs ?? [] }, { title: "Medleys with it", songs: r.medleys ?? [] }]}
    {@const made = [...medleys, ...byTie(r.related ?? [])].map(({ title, songs }) => ({ title, ids: here(songs) })).filter((m) => m.ids.length > 0)}
    {@const first = r.appearances[0]}
    {@const song = r.versions?.find((v) => v.is_song)}
    <PageHead title={r.title} cover={plays?.cover_url ?? null}>
      {#snippet picture()}<Cover url={plays?.cover_url} name={plays?.album ?? r.title} size={216} />{/snippet}
      <p><Credit credit={r.credit} /></p>
      {#if song !== undefined}<p class="on">{capital(said(r.version) === "" ? "another" : said(r.version))} version of <a href={href({ page: "song", id: song.id })}>{song.title}</a></p>{/if}
      <p class="on facts">
        {#if first !== undefined}<span>From <a href={href({ page: "album", id: first.edition })}>{first.edition_title}</a>{year(plays)}</span>{/if}
        <span>{clock(r.duration_ms)}</span>
        {#if plays !== undefined}<Source streamed={plays.streamed} also={plays.also_streams} track={plays.id} song={plays.recording} named />{/if}
      </p>
      <PlayedOften of={{ kind: "song", id }} />
      <Stars {of} title={r.title} />
      {#snippet acts()}
        <button type="button" class="go" disabled={first === undefined} onclick={() => { if (first !== undefined) player.play({ kind: "tracks" }, [first.track]); }}>
          <Icon name="play" fill />Play
        </button>
        <Heart {of} title={r.title} />
        <button type="button" class="round" aria-haspopup="menu" aria-label="More about {r.title}" disabled={first === undefined} onclick={(e) => { if (first !== undefined) notices.attempt(more(e, first.track)); }}><Icon name="more" /></button>
      {/snippet}
    </PageHead>
    {#snippet these(ids: readonly Schemas["TrackUid"][])}
      <Load on={changes.library} load={() => tracks(ids)}>
        {#snippet meanwhile()}<div class="rows" style:--n={ids.length}></div>{/snippet}
        {#snippet children(all)}<SongTable tracks={all} play={(i) => { const t = all[i]; if (t !== undefined) player.play({ kind: "tracks" }, [t.id]); }} />{/snippet}
      </Load>
    {/snippet}
    {#if others.length > 0}
      <section class="others">
        <h2>Other versions here <small>{count(others.length, "version")}</small></h2>
        {@render these(others)}
      </section>
    {/if}
    {#each made as m (m.title)}
      <section class="others">
        <h2>{m.title}</h2>
        {@render these(m.ids)}
      </section>
    {/each}
    <Load extra load={() => songInfo(id)} last={() => songInfo.last(id)}>{#snippet children(info)}<About {info} name={r.title} title="The story of the song" />{/snippet}</Load>
    {#if r.appearances[0] !== undefined}<People release={r.appearances[0].edition} song={id} />{/if}
    <div class="parts">
      {#if said(r.version) !== "" || r.roles.length > 0 || (r.isrc ?? null) !== null || (r.mbid ?? null) !== null}<section>
        <h2>Details</h2>
        <dl>
          {#if said(r.version) !== ""}<dt>Version</dt><dd>{said(r.version)}</dd>{/if}
          {#each r.roles as p, i (i)}<dt class="role">{p.role.replaceAll("_", " ")}</dt><dd><a href={href({ page: "artist", id: p.artist })}>{p.credited_as ?? p.name}</a>{#if (p.what ?? []).length > 0 || p.source === "musicbrainz"} <small>{[...(p.what ?? []), ...(p.source === "musicbrainz" ? ["from MusicBrainz"] : [])].join(" · ")}</small>{/if}</dd>{/each}
          {#if r.isrc !== null && r.isrc !== undefined}<dt>ISRC</dt><dd class="figures">{r.isrc}</dd>{/if}
          {#if r.mbid !== null && r.mbid !== undefined}
            <dt>MusicBrainz</dt><dd><a href="https://musicbrainz.org/recording/{r.mbid}" target="_blank" rel="noreferrer">Its page</a></dd>
          {/if}
        </dl>
      </section>{/if}
      <section>
        <h2>On these albums</h2>
        <ul>
          {#each places(r.appearances) as a (a.track)}
            <li><a href={href({ page: "album", id: a.edition })}>{a.edition_title}</a>{#if a.number !== null && a.number !== undefined}<small>song {a.number}{a.disc > 1 ? `, disc ${String(a.disc)}` : ""}</small>{/if}</li>
          {/each}
        </ul>
      </section>
    </div>
    <Load on={changes.library} load={() => copies(id)}>{#snippet children(list)}<Copies recording={id} copies={list} albums={r.appearances} />{/snippet}</Load>
    <Versions recording={id} />
  {/snippet}
</Load>

<style>
  .wait {
    padding: 14px var(--side);
    color: var(--ink-soft);
    animation: late 0s 0.5s both;
  }
  @keyframes late {
    from {
      opacity: 0;
    }
  }
  /* About what the versions take, so that nothing below them jumps. */
  .rows {
    height: calc(var(--n) * 52px);
  }
  .on {
    color: var(--ink-soft);
  }
  .on a {
    color: var(--ink);
    font-weight: 600;
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 18px;
    align-items: center;
  }
  .others {
    padding: 8px 0 14px;
  }
  .others h2 {
    padding: 0 var(--side) 6px;
  }
  .parts section {
    padding: 18px 20px 20px;
    border-radius: var(--radius-panel);
    background: var(--card);
  }
  .parts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
    gap: 16px;
    padding: 8px var(--side) 18px;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 9px 22px;
    margin-top: 12px;
  }
  dt,
  small {
    color: var(--ink-soft);
  }
  .role::first-letter {
    text-transform: uppercase;
  }
  ul {
    display: grid;
    gap: 9px;
    margin-top: 12px;
  }
  small {
    margin-inline-start: 10px;
  }
  a:hover {
    text-decoration: underline;
  }
</style>
