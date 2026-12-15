<script lang="ts">
  // What the words most likely mean, large, with one press to play it.
  import { album as openAlbum, artistInfo, artist as openArtist, learn } from "../data";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { href } from "../router.svelte";
  import type { Top } from "../search";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import Latin from "./Latin.svelte";
  import { songTo } from "./links";

  const { top }: { top: Top } = $props();
  let face: string | undefined = $state();
  $effect(() => {
    face = undefined;
    if (top.kind !== "artist") return;
    let current = true;
    void artistInfo(top.artist.id).then((i) => { if (current) face = i.picture?.url ?? undefined; }, () => undefined);
    return () => { current = false; };
  });

  const shown = $derived.by(() => {
    switch (top.kind) {
      case "artist":
        return { name: top.artist.name, what: "Artist", cover: face, to: { page: "artist", id: top.artist.id } as const };
      case "album":
        return { name: top.album.name, what: `Album · ${top.album.artist}`, cover: top.album.cover_url, to: { page: "album", id: top.album.id } as const };
      case "song":
        return { name: top.song.title, what: `Song · ${top.song.artist}`, cover: top.song.cover_url, to: songTo(top.song.recording) };
    }
  });

  async function play(): Promise<void> {
    if (top.kind === "song") {
      player.play({ kind: "tracks" }, [top.song.id]);
      return;
    }
    if (top.kind === "album") {
      const { tracks } = await openAlbum(top.album.id);
      learn(tracks);
      player.play({ kind: "album", id: top.album.id }, tracks.map((t) => t.id));
      return;
    }
    const { albums } = await openArtist(top.artist.id);
    const pages = await Promise.all(albums.map((a) => openAlbum(a.id)));
    const tracks = pages.flatMap((p) => p.tracks);
    learn(tracks);
    player.play({ kind: "artist", id: top.artist.id }, tracks.map((t) => t.id));
  }
</script>

<div class="top">
  <span class="pic"><Cover url={shown.cover} name={shown.name} size={112} round={top.kind === "artist"} /></span>
  <a href={shown.to === undefined ? undefined : href(shown.to)}><b>{shown.name}<Latin text={shown.name} /></b></a>
  <small class="cut">{shown.what}</small>
  <button type="button" class="play" aria-label="Play {shown.name}" onclick={() => { notices.attempt(play()); }}><Icon name="play" fill /></button>
</div>

<style>
  .top {
    position: relative;
    display: grid;
    align-content: start;
    gap: 4px;
    height: 100%;
    padding: 18px;
    border-radius: var(--radius-panel);
    background: var(--hover);
  }
  .pic {
    width: 112px;
    margin-bottom: 12px;
  }
  b {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    font: var(--weight-title) 27px/1.2 var(--font-title);
    letter-spacing: -0.03em;
  }
  /* The whole card opens it; Play sits above the link. */
  a::after {
    content: "";
    position: absolute;
    inset: 0;
  }
  small {
    padding-inline-end: 60px;
    color: var(--ink-soft);
  }
  .play {
    position: absolute;
    z-index: 1;
    inset: auto 18px 18px auto;
    display: grid;
    place-items: center;
    width: 50px;
    height: 50px;
    border-radius: 50%;
    background: var(--fill);
    color: var(--on-fill);
  }
  @media (max-width: 720px) {
    .top {
      grid-template-columns: 76px minmax(0, 1fr) 50px;
      align-content: center;
      align-items: center;
      gap: 0 14px;
      padding: 12px;
    }
    .pic {
      grid-row: span 2;
      width: 76px;
      margin: 0;
    }
    a {
      align-self: end;
    }
    b {
      font-size: 21px;
    }
    small {
      grid-column: 2;
      align-self: start;
      padding: 0;
    }
    .play {
      position: relative;
      inset: auto;
      grid-area: 1 / 3 / span 2;
    }
  }
</style>
