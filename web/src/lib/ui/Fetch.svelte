<script lang="ts">
  // "Download" on an album's or a playlist's page: what only streams becomes files in the library. One
  // round button that says how far it is, and that it worked (owner, 2026-12-16: "the UI does not give
  // any feedback and I don't know if it worked"). A right click or a long press offers the formats.
  import { api, type Schemas } from "../api/client";
  import { curation } from "../curation.svelte";
  import { must } from "../data";
  import { downloading } from "../downloading.svelte";
  import { progress } from "../downloadProgress";
  import { FORMAT_ORDER, forget, formatOf } from "../downloads";
  import { batchOf } from "../fetching";
  import { count } from "../format";
  import { notices } from "../notices.svelte";
  import { router } from "../router.svelte";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";

  interface Props {
    title: string;
    /** Its songs that have their place here. */
    songs: readonly Schemas["RecordingUid"][];
    /** How many of its songs are no files yet. */
    missing: number;
    start: (format?: Schemas["DownloadFormat"]) => Promise<void>;
  }
  const { title, songs, missing, start }: Props = $props();

  let rows: readonly Schemas["DownloadDto"][] = $state.raw([]);
  let asked = $state(0);
  let asking = $state(false);
  $effect(() => {
    void downloading.list;
    void asked;
    if (!curation.allowed) return;
    let current = true;
    api.GET("/api/downloads").then((got) => { if (current) rows = must(got).items; }).catch(() => undefined);
    return () => { current = false; };
  });

  const batch = $derived(batchOf(rows, new Set(songs)));
  const busy = $derived(asking || batch.going.length > 0);
  const now = $derived(downloading.now !== undefined && songs.includes(downloading.now.recording) ? (progress(downloading.now.bytes, downloading.now.total) ?? 0) / 100 : 0);
  const share = $derived(batch.total === 0 ? 0 : (batch.done + now) / batch.total);
  const said = $derived(batch.going.length > 0 ? `${String(batch.done + 1)} of ${String(batch.total)}` : asking ? "Getting it ready…" : batch.failed > 0 ? `${String(batch.failed)} failed` : "");

  // It says so when the last one is in.
  let was = 0;
  $effect(() => {
    const left = batch.going.length;
    if (was > 0 && left === 0 && batch.failed === 0) notices.say(`“${title}” is downloaded: it’s in the library.`);
    was = left;
  });

  async function go(format?: Schemas["DownloadFormat"]): Promise<void> {
    asking = true;
    try {
      await start(format);
    } finally {
      asking = false;
      asked++;
    }
  }
  function formats(e: MouseEvent): void {
    menu.open(e, [
      { label: "Download", icon: "get", act: () => { notices.attempt(go()); } },
      ...FORMAT_ORDER.map((f, i) => ({ label: `As ${formatOf(f).name}`, split: i === 0, act: () => { notices.attempt(go(f)); } })),
    ]);
  }
  function click(e: MouseEvent): void {
    if (!busy) {
      notices.attempt(go());
      return;
    }
    menu.open(e, [
      { label: "See the downloads", icon: "list", act: () => { router.go({ page: "downloads" }); } },
      { label: "Stop", icon: "close", act: () => { notices.attempt(Promise.all(batch.going.map((r) => forget(r))).then(() => { asked++; })); } },
    ]);
  }
</script>

{#if curation.allowed && (missing > 0 || busy)}
  <button type="button" class="round" class:busy aria-label={busy ? `Downloading ${title}: ${said}` : `Download ${title}`}
    title={busy ? "Downloading" : `Download ${count(missing, "song")} into the library. Right click for the formats`} onclick={click} oncontextmenu={formats}>
    {#if busy}
      <svg viewBox="0 0 36 36" width="26" height="26" aria-hidden="true" class:unknown={batch.total === 0}>
        <circle cx="18" cy="18" r="15" /><circle class="far" cx="18" cy="18" r="15" pathLength="100" stroke-dasharray="{Math.max(6, share * 100)} 100" />
        <path d="M18 11v12M13 18.5l5 5 5-5" />
      </svg>
    {:else}<Icon name="get" size={24} />{/if}
  </button>
{:else if batch.done > 0 && missing === 0}
  <span class="in" role="img" aria-label="Downloaded" title="Downloaded: it’s in the library"><Icon name="got" size={24} /></span>
{/if}
{#if said !== ""}<small role="status">{#if batch.failed > 0 && !busy}<a href="/downloads">{said}</a>{:else}{said}{/if}</small>{/if}

<style>
  svg {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2.6;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  circle:not(.far) {
    stroke: var(--hover);
  }
  .far {
    rotate: -90deg;
    transform-origin: center;
    transition: stroke-dasharray 0.4s;
  }
  .unknown .far {
    animation: turn 1.1s linear infinite;
  }
  @keyframes turn {
    to {
      rotate: 270deg;
    }
  }
  .in {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    color: var(--accent);
  }
  small {
    white-space: nowrap;
  }
  a {
    color: inherit;
    text-decoration: underline;
  }
</style>
