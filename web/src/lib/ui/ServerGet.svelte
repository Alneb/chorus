<script lang="ts">
  // "Download to the server" for the song that plays: one press, then waiting, how far it is, and a still
  // mark once the file is there. Its place is kept whatever plays, so what stands beside it never moves.
  // Being on this device is something else, and says so elsewhere.
  import type { Track } from "../data";
  import { curation } from "../curation.svelte";
  import { downloading } from "../downloading.svelte";
  import { progress } from "../downloadProgress";
  import { download, ownable } from "../downloads";
  import { notices } from "../notices.svelte";
  import { router } from "../router.svelte";
  import Icon from "./Icon.svelte";
  const { t }: { t: Track } = $props();
  const busy = $derived(downloading.going.has(t.recording));
  const now = $derived(downloading.now?.recording === t.recording ? progress(downloading.now.bytes, downloading.now.total) : undefined);
  const file = $derived(t.streamed === null || t.streamed === undefined || downloading.came.has(t.recording));
</script>

{#if curation.allowed}
  <span class="place">
    {#if busy}
      <button type="button" class="round" aria-label="Downloading {t.title} to the server{now === undefined ? "" : `, ${String(Math.round(now))} percent`}: see the downloads" title="Downloading to the server" onclick={() => { router.go({ page: "downloads" }); }}>
        <svg viewBox="0 0 36 36" width="24" height="24" aria-hidden="true" class:unknown={now === undefined}>
          <circle cx="18" cy="18" r="15" /><circle class="far" cx="18" cy="18" r="15" pathLength="100" stroke-dasharray="{Math.max(8, now ?? 25)} 100" /><path d="M18 11v12M13 18.5l5 5 5-5" />
        </svg>
      </button>
    {:else if file}
      <span class="in" role="img" aria-label="On the server" title="On the server"><Icon name="got" size={20} /></span>
    {:else if ownable([t]).length > 0}
      <button type="button" class="round" aria-label="Download {t.title} to the server" title="Download to the server" onclick={(e) => { e.stopPropagation(); notices.attempt(download([t])); }}><Icon name="get" size={20} /></button>
    {/if}
  </span>
{/if}

<style>
  .place {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
  }
  .in {
    display: grid;
    color: var(--ink-soft);
  }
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
  @media (prefers-reduced-motion: no-preference) {
    .unknown .far {
      animation: turn 1.1s linear infinite;
    }
  }
  @keyframes turn {
    to {
      rotate: 270deg;
    }
  }
</style>
