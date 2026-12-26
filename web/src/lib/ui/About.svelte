<script lang="ts">
  // What others wrote about an album or artist, with its source, and the pages about it.
  import type { Schemas } from "../api/client";
  import { href } from "../router.svelte";
  /** `name`: what to look for at Discogs when nobody says which page is this. */
  const { info, name: called, title = "About" }: { info: Schemas["InfoDto"]; name: string; title?: string } = $props();
  const discogs = $derived(info.discogs === "search" ? `search/${called}` : info.discogs ?? undefined);
  const links = $derived(info.links.filter((l) => discogs === undefined || l.kind !== "discogs"));
  let open = $state(false);
  let block: HTMLElement | undefined = $state();
  /** Closed again from far down, its beginning is on screen. */
  function turn(): void {
    open = !open;
    if (!open) block?.scrollIntoView({ block: "nearest" });
  }
  const labels = $derived(info.labels ?? []);
  const series = $derived(info.series ?? []);
  const text = $derived(info.text?.text ?? "");
  const long = $derived(text.length > 480);
  const PAGES: Record<string, string> = {
    "official homepage": "Home page", allmusic: "AllMusic", imdb: "IMDb", youtube: "YouTube", "youtube music": "YouTube Music", soundcloud: "SoundCloud", lastfm: "Last.fm",
    "last.fm": "Last.fm", tiktok: "TikTok", vk: "VK", "setlist.fm": "setlist.fm", "apple music": "Apple Music", "amazon music": "Amazon Music", "rate your music": "Rate Your Music",
  };
  const name = (kind: string): string => PAGES[kind] ?? kind.charAt(0).toUpperCase() + kind.slice(1);
  /** What one goes there for (the phone's: beyond.rs). */
  const LISTEN = ["spotify", "apple music", "deezer", "tidal", "qobuz", "amazon music", "youtube music", "youtube", "soundcloud", "bandcamp", "napster"];
  const FOLLOW = ["official homepage", "instagram", "facebook", "x", "threads", "bluesky", "tiktok", "vk", "telegram"];
  const purpose = (kind: string): string => (LISTEN.includes(kind) ? "Listen" : FOLLOW.includes(kind) ? "Follow" : "Read");
  const groups = $derived(["Read", "Listen", "Follow"].map((what) => ({ what, links: links.filter((l) => purpose(l.kind) === what) })).filter((g) => g.links.length > 0 || (g.what === "Read" && discogs !== undefined)));
</script>

{#if text !== "" || labels.length > 0 || series.length > 0 || links.length > 0 || discogs !== undefined}
  <section bind:this={block}>
    <h2>{title}</h2>
    {#if text !== ""}
      <div class="text" class:short={long && !open}>
        {#each text.split("\n").filter((p) => p.trim() !== "") as p, i (i)}<p>{p}</p>{/each}
      </div>
      <p class="from">
        {#if long}<button type="button" aria-expanded={open} onclick={turn}>{open ? "Show less" : "Read on"}</button>{/if}
        <small>From {#if info.text?.page === null || info.text?.page === undefined}{name(info.text?.source ?? "")}{:else}<a href={info.text.page} target="_blank" rel="noreferrer">{name(info.text.source)}</a>{/if}{#if info.text?.licence !== null && info.text?.licence !== undefined}, {info.text.licence}{/if}</small>
      </p>
    {/if}
    {#if labels.length > 0}<p class="label">Label: {#each labels as l, i (l)}{i > 0 ? ", " : ""}<a href={href({ page: "label", name: l })}>{l}</a>{/each}</p>{/if}
    {#if series.length > 0}<p class="label">Series: {#each series as s, i (s.id)}{i > 0 ? ", " : ""}<a href={href({ page: "series", id: s.id })}>{s.name}{s.number ? ` ${s.number}` : ""}</a>{/each}</p>{/if}
    {#if links.length > 0 || discogs !== undefined}
      <dl>
        {#each groups as g (g.what)}
          <dt>{g.what}</dt>
          <dd>{#if g.what === "Read" && discogs !== undefined}<a href={href({ page: "discogs", at: discogs })}>{info.discogs === "search" ? "Look on Discogs" : "Discogs"}</a>{/if}{#each g.links as l (l.url)}<a href={l.url} target="_blank" rel="noreferrer">{name(l.kind)}</a>{/each}</dd>
        {/each}
      </dl>
    {/if}
  </section>
{/if}

<style>
  section {
    max-width: 78ch;
    padding: 14px var(--side) 20px;
  }
  .text {
    display: grid;
    gap: 10px;
    margin-top: 10px;
    line-height: 1.6;
    user-select: text;
  }
  /* Whole lines, the last one with "…"; the paragraphs follow each other for that. */
  .short {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 5;
    line-clamp: 5;
    overflow: hidden;
  }
  .short p + p {
    margin-top: 10px;
  }
  .from {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 18px;
    align-items: baseline;
    margin-top: 10px;
  }
  .label {
    margin-top: 10px;
    color: var(--ink-soft);
  }
  .from button,
  a {
    font-weight: 600;
    text-decoration: underline;
  }
  .from button {
    /* A thumb's height, without moving the line. */
    padding: 12px 8px;
    margin: -12px -8px;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 9px 22px;
    margin-top: 14px;
  }
  dt {
    color: var(--ink-soft);
  }
  dd {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
  }
</style>
