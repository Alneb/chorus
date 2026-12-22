<script lang="ts" module>
  import type { Schemas as S } from "../api/client";
  /** Lyrics already shown in this tab, by recording: opening the panel again is instant. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- a plain cache, never rendered from
  const shown = new Map<string, S["LyricsDto"] | undefined>();
</script>

<script lang="ts">
  // The words, following the song when they are timed. A click on a line goes there.
  import { api, type Schemas } from "../api/client";
  import { must, type Track } from "../data";
  import { player } from "../player";
  import { lineAt, lineStart } from "../view";
  import Load from "./Load.svelte";
  import Latin from "./Latin.svelte";

  const { track, big = false }: { track: Track; big?: boolean } = $props();
  type Version = Schemas["LyricsDto"];

  const best = (all: readonly Version[]): Version | undefined => {
    const original = all.filter((v) => v.kind === "original");
    return original.find((v) => v.content.type === "synced") ?? original[0] ?? all[0];
  };

  const load = $derived.by(() => {
    const path = { path: { id: track.recording } };
    const id = track.recording;
    return async (): Promise<Version | undefined> => {
      if (shown.has(id)) return shown.get(id);
      const v = await ask();
      shown.set(id, v);
      return v;
    };
    async function ask(): Promise<Version | undefined> {
      const here = best(must(await api.GET("/api/library/recordings/{id}/lyrics", { params: path })).versions);
      if (here !== undefined && here.content.type !== "plain") return here;
      // None, or untimed: the server looks them up; what it has stays if it finds nothing.
      const found = await api.POST("/api/library/recordings/{id}/lyrics/fetch", { params: path });
      return found.data === undefined ? here : (best(found.data.lyrics.versions) ?? here);
    }
  });

  let box: HTMLElement | undefined = $state();
  let touched = 0;

  function follow(line: number): void {
    const el = box?.children.item(line);
    if (!(el instanceof HTMLElement) || Date.now() - touched < 4000) return;
    const pane = el.closest("[data-lyrics]");
    if (!(pane instanceof HTMLElement)) return;
    const top = el.getBoundingClientRect().top - pane.getBoundingClientRect().top + pane.scrollTop;
    pane.scrollTo({ top: top - pane.clientHeight * 0.35, behavior: "smooth" });
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="lyrics" class:big data-lyrics onwheel={() => (touched = Date.now())} ontouchmove={() => (touched = Date.now())}>
  {#key track.recording}
    <Load {load}>
      {#snippet children(v)}
        {#if v === undefined}
          <p class="none">No lyrics found for this song.</p>
        {:else if v.content.type === "instrumental"}
          <p class="none">Instrumental.</p>
        {:else if v.content.type === "plain"}
          <div class="plain">{#each v.content.lines as line, i (i)}<p>{line}<Latin text={line} line /></p>{/each}</div>
        {:else}
          {@const lines = v.content.lines}
          {@const starts = lines.map((l) => l.at_ms)}
          {@const on = lineAt(starts, v.offset_ms, player.position)}
          <div bind:this={box} class="timed" {@attach () => { follow(on); }}>
            {#each lines as line, i (i)}
              <button type="button" class:on={i === on} class:past={i < on} aria-current={i === on} onclick={() => { player.seek(lineStart(line.at_ms, v.offset_ms)); }}>
                {line.text === "" ? "♪" : line.text}<Latin text={line.text} line />
              </button>
            {/each}
          </div>
        {/if}
      {/snippet}
    </Load>
  {/key}
</div>

<style>
  .lyrics {
    position: relative;
    height: 100%;
    overflow: auto;
    scrollbar-width: none;
    font: 700 19px/1.32 var(--font-title);
  }
  .big {
    font-size: clamp(26px, 3.3vw, 56px);
    line-height: 1.2;
  }
  .none {
    padding: 12px 0;
    color: var(--ink-soft);
    font: inherit;
    font-size: var(--size-text);
  }
  .plain p {
    user-select: text;
    min-height: 0.8em;
    padding: 0.16em 0;
  }
  .timed {
    padding-bottom: 50%;
  }
  .timed button {
    display: block;
    width: 100%;
    padding: 0.26em 0;
    color: var(--ink-soft);
    opacity: 0.75;
    text-wrap: pretty;
  }
  .timed button:hover,
  .timed .on {
    color: var(--ink);
    opacity: 1;
  }
  .timed .past {
    opacity: 0.5;
  }
</style>
