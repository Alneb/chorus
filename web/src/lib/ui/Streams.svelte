<script lang="ts">
  // Songs from the stream sources, in the rows of any other song. Playing one gives it a place on the
  // server; no file is kept.
  import { api, type Schemas } from "../api/client";
  import { learn, must, type Track } from "../data";
  import { clock, provider } from "../format";
  import { marks } from "../marks.svelte";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { arranged, OWN, sameSong, trackKeys, type Choice, type Keys } from "../view";
  import { songMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Heart from "./Heart.svelte";
  import Icon from "./Icon.svelte";
  import Load from "./Load.svelte";

  type Hit = Schemas["RemoteHitDto"];
  /** `mine`: the library's answers to the same words, which stand above and aren't repeated here. */
  const { q, mine = [], choice = OWN }: { q: string; mine?: readonly Track[]; choice?: Choice } = $props();
  let busy: string | undefined = $state();
  /** The rows that got their place: from then on songs like the others. */
  let placed: Record<string, Track> = $state.raw({});

  const load = async (): Promise<Schemas["DiscoverSearch"]> =>
    must(await api.GET("/api/discover/search", { params: { query: { q, limit: 12 } } }));
  const ref = (h: Hit): string => `${h.provider} ${h.provider_ref}`;
  const keys = (h: Hit): Keys => ({ title: h.title, artist: h.artists[0] ?? null, album: h.album ?? null, year: h.year ?? null, length: h.duration_ms ?? null });
  const fresh = (h: Hit): boolean => h.hit !== null && h.hit !== undefined && !mine.some((t) => sameSong(trackKeys(t), keys(h)));

  async function fetched(h: Hit): Promise<Track> {
    const before = placed[ref(h)];
    if (before !== undefined) return before;
    if (h.hit === null || h.hit === undefined) throw new Error("only songs play");
    busy = ref(h);
    try {
      const { track } = must(await api.POST("/api/discover/materialise", { body: { hit: h.hit } }));
      learn([track]);
      placed = { ...placed, [ref(h)]: track };
      return track;
    } finally {
      busy = undefined;
    }
  }
  const play = (h: Hit): void => {
    notices.attempt(fetched(h).then((t) => { player.play({ kind: "tracks" }, [t.id]); }));
  };
  const more = (e: MouseEvent, h: Hit): void => {
    e.preventDefault();
    notices.attempt(fetched(h).then((t) => { songMenu(e, [t]); }));
  };
</script>

<Load {load}>
  {#snippet children(r)}
    {@const songs = arranged(r.hits.filter(fresh), keys, choice)}
    {#if songs.length > 0 || mine.length === 0}
      <h3>{mine.length === 0 ? "Songs" : "More songs"}</h3>
    {/if}
    <ul>
      {#each songs as h (ref(h))}
        {@const t = placed[ref(h)]}
        <li class:now={t !== undefined && player.track?.id === t.id} class:busy={busy === ref(h)} oncontextmenu={(e) => { more(e, h); }}>
          <button type="button" class="pic" aria-label="Play {h.title}" disabled={busy !== undefined} onclick={() => { play(h); }}>
            <Cover url={t?.cover_url} name={h.album ?? h.title} size={40} /><span class="p"><Icon name="play" fill size={15} /></span>
          </button>
          <span>
            <button type="button" class="title cut" disabled={busy !== undefined} onclick={() => { play(h); }}>{h.title}</button>
            <small class="cut">{h.artists.join(", ")}</small>
          </span>
          <span class="soft cut album">{h.album ?? ""}</span>
          <span class="soft cut from">{busy === ref(h) ? "Getting it ready…" : provider(h.provider)}</span>
          {#if t === undefined}
            <button type="button" class="round heart" aria-label="Love {h.title}" disabled={busy !== undefined} onclick={() => { notices.attempt(fetched(h).then((x) => { marks.love({ kind: "recording", id: x.recording }, true); })); }}><Icon name="heart" size={18} /></button>
          {:else}
            <Heart of={{ kind: "recording", id: t.recording }} title={t.title} />
          {/if}
          <span class="soft figures time">{clock(h.duration_ms)}</span>
          <button type="button" class="round" aria-label="More about {h.title}" onclick={(e) => { more(e, h); }}><Icon name="more" /></button>
        </li>
      {:else}
        {#if mine.length === 0}
          <li class="none">{r.providers.length === 0 ? "No stream sources are set up on this server." : "Nothing found."}</li>
        {/if}
      {/each}
    </ul>
    {#each r.providers.filter((p) => p.outcome !== "ok") as p (p.provider)}
      <p>{provider(p.provider)} didn’t answer: {p.message ?? p.outcome}</p>
    {/each}
  {/snippet}
</Load>

<style>
  h3 {
    padding: 14px 28px 6px;
  }
  ul {
    padding: 0 18px 24px;
  }
  li {
    display: grid;
    grid-template-columns: 40px minmax(0, 2.4fr) minmax(0, 1.6fr) 122px 40px 52px 40px;
    gap: 14px;
    align-items: center;
    height: 52px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  li:hover {
    background: var(--hover);
  }
  .now {
    background: color-mix(in oklab, var(--accent) 14%, transparent);
  }
  .now .title {
    color: var(--accent);
  }
  .busy {
    opacity: 0.7;
  }
  .pic {
    position: relative;
  }
  .p {
    position: absolute;
    inset: 0;
    display: none;
    place-items: center;
    border-radius: var(--radius-cover);
    background: color-mix(in oklab, var(--panel) 70%, transparent);
  }
  li:hover .p,
  .pic:focus-visible .p {
    display: grid;
  }
  .title {
    max-width: 100%;
    font-weight: 700;
  }
  .soft,
  p {
    color: var(--ink-soft);
  }
  .time {
    text-align: end;
  }
  p {
    padding: 0 28px 14px;
    font-size: var(--size-small);
  }
  .none {
    display: block;
    color: var(--ink-soft);
  }
  @media (max-width: 900px) {
    li {
      grid-template-columns: 40px minmax(0, 1fr) 110px 40px 52px 40px;
    }
    .album {
      display: none;
    }
  }
  @media (max-width: 720px) {
    li {
      grid-template-columns: 40px minmax(0, 1fr) 40px 40px;
      gap: 10px;
    }
    .from,
    .time {
      display: none;
    }
  }
</style>
