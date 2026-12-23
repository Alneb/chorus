<script lang="ts">
  // What others wrote about an album or artist, with its source, and the pages about it.
  import type { Schemas } from "../api/client";
  const { info }: { info: Schemas["InfoDto"] } = $props();
  let open = $state(false);
  let block: HTMLElement | undefined = $state();
  /** Closed again from far down, its beginning is on screen. */
  function turn(): void {
    open = !open;
    if (!open) block?.scrollIntoView({ block: "nearest" });
  }
  const text = $derived(info.text?.text ?? "");
  const long = $derived(text.length > 480);
  const PAGES: Record<string, string> = { "official homepage": "Home page", allmusic: "AllMusic", imdb: "IMDb", youtube: "YouTube", soundcloud: "SoundCloud", lastfm: "Last.fm" };
  const name = (kind: string): string => PAGES[kind] ?? kind.charAt(0).toUpperCase() + kind.slice(1);
</script>

{#if text !== "" || info.links.length > 0}
  <section bind:this={block}>
    <h2>About</h2>
    {#if text !== ""}
      <div class="text" class:short={long && !open}>
        {#each text.split("\n").filter((p) => p.trim() !== "") as p, i (i)}<p>{p}</p>{/each}
      </div>
      <p class="from">
        {#if long}<button type="button" aria-expanded={open} onclick={turn}>{open ? "Show less" : "Read on"}</button>{/if}
        <small>From {#if info.text?.page === null || info.text?.page === undefined}{name(info.text?.source ?? "")}{:else}<a href={info.text.page} target="_blank" rel="noreferrer">{name(info.text.source)}</a>{/if}{#if info.text?.licence !== null && info.text?.licence !== undefined}, {info.text.licence}{/if}</small>
      </p>
    {/if}
    {#if info.links.length > 0}
      <ul>{#each info.links as l (l.url)}<li><a href={l.url} target="_blank" rel="noreferrer">{name(l.kind)}</a></li>{/each}</ul>
    {/if}
  </section>
{/if}

<style>
  section {
    max-width: 78ch;
    padding: 14px 28px 20px;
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
  ul {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
    margin-top: 12px;
  }
  @media (max-width: 720px) {
    section {
      padding-inline: 18px;
    }
  }
</style>
