<script lang="ts">
  // What others wrote about an album or artist, with its source, and the pages about it.
  import type { Schemas } from "../api/client";
  const { info }: { info: Schemas["InfoDto"] } = $props();
  let open = $state(false);
  const text = $derived(info.text?.text ?? "");
  const long = $derived(text.length > 480);
  const PAGES: Record<string, string> = { "official homepage": "Home page", allmusic: "AllMusic", imdb: "IMDb", youtube: "YouTube", soundcloud: "SoundCloud", lastfm: "Last.fm" };
  const name = (kind: string): string => PAGES[kind] ?? kind.charAt(0).toUpperCase() + kind.slice(1);
</script>

{#if text !== "" || info.links.length > 0}
  <section>
    <h2>About</h2>
    {#if text !== ""}
      <div class="text" class:short={long && !open}>
        {#each text.split("\n").filter((p) => p.trim() !== "") as p, i (i)}<p>{p}</p>{/each}
      </div>
      <p class="from">
        {#if long}<button type="button" onclick={() => (open = !open)}>{open ? "Show less" : "Read on"}</button>{/if}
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
  .short {
    max-height: 8em;
    overflow: hidden;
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
