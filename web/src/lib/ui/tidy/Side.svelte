<script lang="ts">
  // One side of a question: its picture (which plays it), its name, and what tells it from the other.
  import type { Schemas } from "../../api/client";
  import { album, artistInfo, group, recording, track } from "../../data";
  import { clock, count } from "../../format";
  import { player } from "../../player";
  import { KINDS, named, origin, type Ref } from "../../tidy";
  import Cover from "../Cover.svelte";
  import Icon from "../Icon.svelte";
  const { it }: { it: Schemas["SideDto"] } = $props();
  const at = $derived<Ref>(it.now?.id ?? it.subject);

  interface Shown {
    cover?: string | null | undefined;
    songs: Schemas["TrackUid"][];
  }

  /** Its picture and what its play button plays. */
  async function shown(ref: Ref): Promise<Shown> {
    switch (ref.kind) {
      case "recording": {
        const first = (await recording(ref.id)).appearances[0];
        return first === undefined ? { songs: [] } : { cover: (await track(first.track)).cover_url, songs: [first.track] };
      }
      case "release": {
        const { album: a, tracks } = await album(ref.id);
        return { cover: a.cover_url, songs: tracks.map((t) => t.id) };
      }
      case "release_group": {
        const to = (await group(ref.id)).group.default_edition;
        return to === null || to === undefined ? { songs: [] } : await shown({ kind: "release", id: to });
      }
      case "artist": return { cover: (await artistInfo(ref.id)).picture?.url, songs: [] };
      case "genre": return { songs: [] };
    }
  }

  const found = $derived(shown(at).catch((): Shown => ({ songs: [] })));
  const link = $derived(named(at).catch(() => undefined));
  const name = $derived(it.now?.title ?? KINDS[at.kind]);
  const facts = $derived.by(() => {
    const f = it.now;
    if (f === null || f === undefined) return [];
    const length = f.duration_ms === null || f.duration_ms === undefined ? "" : clock(f.duration_ms);
    // Somebody may be here by a credit alone.
    const songs = f.id.kind === "recording" ? "" : f.count === 0 ? "No song here" : count(f.count, "song");
    return [f.year === null || f.year === undefined ? "" : String(f.year), songs, length].filter((x) => x !== "");
  });
</script>

<div class="side">
  {#await found}<span class="pic"><Cover url={undefined} {name} size={88} round={at.kind === "artist"} /></span>{:then f}
    {#if f.songs.length === 0}<span class="pic"><Cover url={f.cover} {name} size={88} round={at.kind === "artist"} /></span>{:else}
      <button type="button" class="pic" data-play aria-label="Play {name}" onclick={() => { player.play({ kind: "tracks" }, f.songs); }}>
        <Cover url={f.cover} {name} size={88} /><span class="p"><Icon name="play" fill size={16} /></span>
      </button>
    {/if}
  {/await}
  <div class="what">
    {#if it.now !== null && it.now !== undefined && origin(it.now) !== ""}<small class="from">{origin(it.now)}</small>{/if}
    {#if it.now === null || it.now === undefined}<b>It isn’t in the library any more</b>{:else}
      {#await link}<b>{name}</b>{:then l}{#if l === undefined}<b>{name}</b>{:else}<a href={l.to}><b>{name}</b></a>{/if}{/await}
      {#if typeof it.now.artist === "string"}<span>{it.now.artist}</span>{/if}
      {#if it.now.albums.length > 0}<small>{at.kind === "artist" ? "Albums:" : "on"} {it.now.albums.join(", ")}</small>{/if}
      <small class="figures">{facts.join(" · ")}</small>
    {/if}
  </div>
</div>

<style>
  .side {
    display: grid;
    grid-template-columns: 88px minmax(0, 1fr);
    gap: 14px;
    align-items: center;
  }
  .pic {
    position: relative;
    display: block;
    width: 88px;
  }
  .p {
    position: absolute;
    inset-inline-end: 6px;
    bottom: 6px;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    background: var(--panel);
  }
  .what {
    display: grid;
    gap: 2px;
    overflow-wrap: anywhere;
  }
  .from {
    color: var(--ink-soft);
  }
  a:hover {
    text-decoration: underline;
  }
  @media (max-width: 720px) {
    .side {
      grid-template-columns: 64px minmax(0, 1fr);
    }
    .pic {
      width: 64px;
    }
  }
</style>
