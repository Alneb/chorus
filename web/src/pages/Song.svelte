<script lang="ts">
  // One song: who made it, the albums it is on, and the files and streams it can play from.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { copies, recording, track } from "../lib/data";
  import { clock } from "../lib/format";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { menuAt } from "../lib/ui/actions";
  import { notices } from "../lib/notices.svelte";
  import Copies from "../lib/ui/Copies.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Credit from "../lib/ui/Credit.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Stars from "../lib/ui/Stars.svelte";
  import Versions from "../lib/ui/Versions.svelte";
  const { id }: { id: Schemas["RecordingUid"] } = $props();

  const of = $derived({ kind: "recording", id } as const);

  async function more(e: MouseEvent, at: Schemas["TrackUid"]): Promise<void> {
    const where = menu.place(e);
    menuAt(where, { kind: "songs", tracks: [await track(at)], place: { in: "list" } });
  }
</script>

<Load on={changes.library} load={() => recording(id)}>
  {#snippet children(r)}
    {@const first = r.appearances[0]}
    <PageHead title={r.title}>
      {#snippet picture()}
        {#if first === undefined}<Cover url={undefined} name={r.title} size={216} />{:else}
          <Load on={changes.library} load={() => track(first.track)}>{#snippet children(t)}<Cover url={t.cover_url} name={t.album} size={216} />{/snippet}</Load>
        {/if}
      {/snippet}
      <p><Credit credit={r.credit} /></p>
      {#if first !== undefined}<p class="on">From <a href={href({ page: "album", id: first.edition })}>{first.edition_title}</a></p>{/if}
      <Stars {of} title={r.title} />
      {#snippet acts()}
        <button type="button" class="go" disabled={first === undefined} onclick={() => { if (first !== undefined) player.play({ kind: "tracks" }, [first.track]); }}>
          <Icon name="play" fill />Play
        </button>
        <Heart {of} title={r.title} />
        <button type="button" class="round" aria-label="More about {r.title}" disabled={first === undefined} onclick={(e) => { if (first !== undefined) notices.attempt(more(e, first.track)); }}><Icon name="more" /></button>
      {/snippet}
    </PageHead>
    <div class="parts">
      <section>
        <h2>Details</h2>
        <dl>
          <dt>Length</dt><dd>{clock(r.duration_ms)}</dd>
          {#if r.version !== null && r.version !== undefined && r.version !== "unknown"}<dt>Version</dt><dd>{r.version.replaceAll("_", " ")}</dd>{/if}
          {#each r.roles as p, i (i)}<dt class="role">{p.role.replaceAll("_", " ")}</dt><dd><a href={href({ page: "artist", id: p.artist })}>{p.credited_as ?? p.name}</a></dd>{/each}
          {#if r.isrc !== null && r.isrc !== undefined}<dt>ISRC</dt><dd class="figures">{r.isrc}</dd>{/if}
          {#if r.mbid !== null && r.mbid !== undefined}
            <dt>MusicBrainz</dt><dd><a href="https://musicbrainz.org/recording/{r.mbid}" target="_blank" rel="noreferrer">Its page</a></dd>
          {/if}
        </dl>
      </section>
      <section>
        <h2>On these albums</h2>
        <ul>
          {#each r.appearances as a (a.track)}
            <li><a href={href({ page: "album", id: a.edition })}>{a.edition_title}</a>{#if a.number !== null && a.number !== undefined}<small>song {a.number}{a.disc > 1 ? `, disc ${String(a.disc)}` : ""}</small>{/if}</li>
          {/each}
        </ul>
      </section>
    </div>
    <Load on={changes.library} load={() => copies(id)}>{#snippet children(list)}<Copies recording={id} copies={list} />{/snippet}</Load>
    <Versions recording={id} />
  {/snippet}
</Load>

<style>
  .on {
    color: var(--ink-soft);
  }
  .on a {
    color: var(--ink);
    font-weight: 600;
  }
  .parts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
    gap: 20px 40px;
    padding: 8px 28px 18px;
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
  @media (max-width: 720px) {
    .parts {
      padding-inline: 18px;
    }
  }
</style>
