<script lang="ts" module>
  import type { Schemas as S } from "../api/client";
  /** Lyrics already shown in this tab, by recording: opening the panel again is instant. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- a plain cache, never rendered from
  const shown = new Map<string, S["LyricsDto"][]>();
</script>

<script lang="ts">
  // The words, following the song when they are timed. A click on a line goes there.
  import { api, type Schemas } from "../api/client";
  import { must, type Track } from "../data";
  import { InTurn } from "../inTurn";
  import { player } from "../player";
  import { lineAt, lineStart } from "../view";
  import Load from "./Load.svelte";
  import Latin from "./Latin.svelte";
  import { menu, type Item } from "./menu.svelte";
  import { onlyTaps } from "./tap";
  import { notices } from "../notices.svelte";
  import { standing } from "../standing.svelte";
  import { moved, versionName, writable } from "../words";

  const { track, big = false }: { track: Track; big?: boolean } = $props();
  type Version = Schemas["LyricsDto"];

  /** The one its listener chose, else the timed original. */
  const best = (all: readonly Version[]): Version | undefined => {
    if (all[0]?.first === true) return all[0];
    const original = all.filter((v) => v.kind === "original");
    return original.find((v) => v.content.type === "synced") ?? original[0] ?? all[0];
  };

  const load = $derived.by(() => {
    const path = { path: { id: track.recording } };
    const id = track.recording;
    return async (): Promise<Version[]> => {
      const all = shown.get(id) ?? (await ask());
      shown.set(id, all);
      return all;
    };
    async function ask(): Promise<Version[]> {
      const here = must(await api.GET("/api/library/recordings/{id}/lyrics", { params: path })).versions;
      const one = best(here);
      if (one !== undefined && one.content.type !== "plain") return here;
      // None, or untimed: the server looks them up; what it has stays if it finds nothing.
      const found = await api.POST("/api/library/recordings/{id}/lyrics/fetch", { params: path });
      return found.data === undefined || found.data.lyrics.versions.length === 0 ? here : found.data.lyrics.versions;
    }
  });

  /** What its listener said since it was read, for this recording. */
  let said: { of: string; versions: Version[] } | undefined = $state.raw();
  /** The song whose timing is being set. */
  let adjusting: Track["recording"] | undefined = $state();

  const turns = new InTurn();
  /** Shown at once; the server's answer follows, or what was there when it fails. */
  function say(all: Version[], v: Version, offset_ms: number, first: boolean): void {
    const of = track.recording;
    const now = all.map((x) => (x.id === v.id ? { ...x, offset_ms, first } : first ? { ...x, first: false } : x));
    said = { of, versions: first ? now.toSorted((a, b) => Number(b.first === true) - Number(a.first === true)) : now };
    const mine = said.versions;
    const send = async (): Promise<void> => {
      try {
        const r = must(await api.PUT("/api/library/recordings/{id}/lyrics", { params: { path: { id: of } }, body: { version: v.id, offset_ms, first } }));
        shown.set(of, r.versions);
        // A press meanwhile has said something newer.
        if (said?.of === of && said.versions === mine) said = { of, versions: r.versions };
      } catch (e) {
        if (said?.of === of && said.versions === mine) said = { of, versions: all };
        throw e;
      }
    };
    // Two presses reach the server in their order.
    notices.attempt(turns.run(of, send));
  }

  /** The person's own words while they are written, and the song they are for. */
  let writing: { of: Track["recording"]; text: string } | undefined = $state();
  let saving = $state(false);

  async function write(of: Track["recording"], text: string | null): Promise<void> {
    saving = true;
    try {
      const r = must(await api.PUT("/api/library/recordings/{id}/lyrics/own", { params: { path: { id: of } }, body: { text } }));
      shown.set(of, r.versions);
      said = { of, versions: r.versions };
      writing = undefined;
    } finally {
      saving = false;
    }
  }

  /** What most songs never need, in one menu after the last line. */
  function choices(all: Version[], v: Version, own: Version | undefined): Item[] {
    const of = track.recording;
    return [
      ...(standing.guest ? [] : [{ label: own === undefined ? "Correct the words" : "Edit my words", act: () => { writing = { of, text: writable(own ?? v) }; } }]),
      ...(v.content.type === "synced" ? [{ label: "The words come too early or too late", act: () => { adjusting = of; } }] : []),
      ...(all.length > 1 ? all.map((x, i) => ({ label: versionName(x), checked: x.id === v.id, ...(i === 0 ? { group: "Show" } : {}), act: () => { say(all, x, x.offset_ms, true); } })) : []),
    ];
  }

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
      {#snippet children(read)}
        {@const all = said?.of === track.recording ? said.versions : read}
        {@const v = best(all)}
        {@const own = all.find((x) => x.source === "user")}
        {#if writing?.of === track.recording}
          {@const w = writing}
          <form class="write" onsubmit={(e) => { e.preventDefault(); notices.attempt(write(w.of, w.text)); }}>
            <textarea class="field" aria-label="Your words for this song" aria-describedby="how-words" spellcheck="false" {@attach (el) => { el.focus(); }} bind:value={writing.text}></textarea>
            <p id="how-words">Only you see them. A line that starts with its time, as in [01:23.50], follows the song.</p>
            <div>
              <button type="submit" class="go" disabled={saving || w.text.trim() === ""}>Save</button>
              <button type="button" class="quiet" onclick={() => { writing = undefined; }}>Cancel</button>
              {#if own !== undefined}<button type="button" class="quiet" disabled={saving} onclick={() => { notices.attempt(write(w.of, null)); }}>Delete yours</button>{/if}
            </div>
          </form>
        {:else if v === undefined}
          <p class="none">No lyrics found for this song.</p>
          {#if !standing.guest}<button type="button" class="quiet own" onclick={() => { writing = { of: track.recording, text: "" }; }}>Write them yourself</button>{/if}
        {:else if v.content.type === "instrumental"}
          <p class="none">Instrumental.</p>
        {:else if v.content.type === "plain"}
          <div class="plain">{#each v.content.lines as line, i (i)}<p>{line}<Latin text={line} line /></p>{/each}</div>
        {:else}
          {@const lines = v.content.lines}
          {@const starts = lines.map((l) => l.at_ms)}
          {@const on = lineAt(starts, v.offset_ms, player.position)}
          <div bind:this={box} class="timed" {@attach onlyTaps("[data-lyrics]")} {@attach () => { follow(on); }}>
            {#each lines as line, i (i)}
              <button type="button" class:on={i === on} class:past={i < on} aria-current={i === on} onclick={() => { player.seek(lineStart(line.at_ms, v.offset_ms)); }}>
                {line.text === "" ? "♪" : line.text}<Latin text={line.text} line />
              </button>
            {/each}
          </div>
        {/if}
        {#if writing?.of !== track.recording && v !== undefined}
          {@const items = choices(all, v, own)}
          {#if items.length > 0}<button type="button" class="change" aria-haspopup="menu" onclick={(e) => { menu.open(e, items, "Lyrics"); }}>Change the lyrics…</button>{/if}
          {#if adjusting === track.recording && v.content.type === "synced"}
            <div class="timing" role="group" aria-label="When the words come">
              <span class="figures" aria-live="polite">{moved(v.offset_ms)}</span>
              <button type="button" class="quiet small" onclick={() => { say(all, v, v.offset_ms + 250, v.first === true); }}>Sooner</button>
              <button type="button" class="quiet small" onclick={() => { say(all, v, v.offset_ms - 250, v.first === true); }}>Later</button>
              <button type="button" class="go" onclick={() => { adjusting = undefined; }}>Done</button>
            </div>
          {/if}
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
  /* The words' own buttons are lines of the song. */
  .own {
    font: inherit;
    font-size: var(--size-text);
  }
  .write {
    display: grid;
    grid-template-rows: 1fr auto auto;
    gap: 8px;
    height: 100%;
    /* Room for the ring of what has the focus. */
    padding: 3px;
    font: inherit;
    font-size: var(--size-text);
  }
  .write textarea {
    min-height: 200px;
    height: auto;
    padding: 9px 14px;
    font: 0.9rem/1.5 ui-monospace, monospace;
    resize: none;
  }
  .write p {
    color: var(--ink-soft);
    font-weight: 400;
  }
  .write div {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .change {
    margin-top: 20px;
    padding: 12px 0;
    color: var(--ink-soft);
    font: inherit;
    font-size: var(--size-text);
    font-weight: 400;
    text-decoration: underline;
  }
  .change:hover {
    color: var(--ink);
  }
  /* The line that sounds can come up to the middle, also the last. */
  .timed + .change {
    margin-bottom: 50%;
  }
  .timing {
    position: sticky;
    bottom: 8px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: var(--panel, var(--ground));
    font: inherit;
    font-size: var(--size-text);
  }
  .timing span {
    flex: 1 0 100%;
    text-align: center;
  }
  .timing .go {
    margin-left: auto;
  }
  .plain p {
    user-select: text;
    min-height: 0.8em;
    padding: 0.16em 0;
  }
  .timed:last-child {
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
