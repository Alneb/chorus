<script lang="ts">
  // "Download" on an album's or a playlist's page: what only streams becomes files in the library. One
  // round button that says how far it is, and that it worked (owner, 2026-12-16: "the UI does not give
  // any feedback and I don't know if it worked"). In the app it is also the button for this device: where
  // both can be meant, a press asks which. A right click or a long press offers everything.
  import type { Schemas } from "../api/client";
  import { curation } from "../curation.svelte";
  import { downloading } from "../downloading.svelte";
  import { FORMAT_ORDER, forget, formatOf } from "../downloads";
  import { batchOf } from "../fetching";
  import { count } from "../format";
  import { notices } from "../notices.svelte";
  import { offline, type PinKind } from "../offline.svelte";
  import { router } from "../router.svelte";
  import Icon from "./Icon.svelte";
  import Ring from "./Ring.svelte";
  import { menu, type Item } from "./menu.svelte";

  interface Props {
    title: string;
    /** Its songs that have their place here. */
    songs: readonly Schemas["RecordingUid"][];
    /** How many of its songs are no files yet. */
    missing: number;
    start: (format?: Schemas["DownloadFormat"]) => Promise<void>;
    /** What the app keeps on this device for it. */
    pin?: { kind: PinKind; id: string } | undefined;
  }
  const { title, songs, missing, start, pin }: Props = $props();

  let asking = $state(false);
  const batch = $derived(batchOf(downloading.rows, new Set(songs)));
  const busy = $derived(asking || batch.going.length > 0);
  /** What goes on with the song the server is at, else with the first of those that wait. */
  const at = $derived(batch.going.find((r) => r === downloading.now?.recording) ?? batch.going[0]);
  const mark = $derived(at === undefined ? undefined : downloading.mark(at));
  const share = $derived.by(() => {
    if (batch.total === 0 || mark === undefined) return undefined;
    const now = mark.kind === "going" ? mark.share : 0;
    // One song alone turns while nobody can tell; among several, those that came are told.
    return now === undefined && batch.done === 0 ? undefined : (batch.done + (now ?? 0)) / batch.total;
  });
  const said = $derived(batch.going.length > 0 ? `${String(batch.done + 1)} of ${String(batch.total)}` : asking ? "Getting it ready…" : batch.failed > 0 ? `${String(batch.failed)} failed` : "");

  const toServer = $derived(curation.adds && missing > 0 && !downloading.readOnly);
  const device = $derived(offline.available ? pin : undefined);
  const kept = $derived(device !== undefined && offline.kept(device.kind, device.id));
  /** How much of it is on this device, while that isn't all. */
  const coming = $derived.by(() => {
    if (!kept) return undefined;
    const k = offline.view?.kept.find((x) => x.pin.kind === device?.kind && x.pin.id === device.id);
    return k === undefined || k.here >= k.songs ? undefined : { ...k, share: k.here / k.songs };
  });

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
    }
  }
  function keep(): void {
    if (device === undefined) return;
    notices.say(kept ? "Removed from this device" : "Downloading to this device");
    notices.attempt(offline.keep(device.kind, device.id, !kept));
  }
  const here = (): Item[] =>
    device === undefined ? [] : [{ label: kept ? "Remove from this device" : "To this device, to play without a connection", icon: kept ? "kept" : "keep", act: keep }];
  function all(e: MouseEvent): void {
    menu.open(e, [
      ...(toServer ? [{ label: "To the server, as files for everybody here", icon: "get" as const, act: () => { notices.attempt(go()); } }] : []),
      ...here(),
      ...(toServer ? FORMAT_ORDER.map((f, i) => ({ label: `As ${formatOf(f).name}`, ...(i === 0 ? { group: "To the server, in one format" } : {}), act: () => { notices.attempt(go(f)); } })) : []),
    ], "Download");
  }
  function click(e: MouseEvent): void {
    if (busy) {
      menu.open(e, [
        { label: "See the downloads", icon: "list", act: () => { router.go({ page: "downloads" }); } },
        { label: "Stop", icon: "close", act: () => { notices.attempt(Promise.all(batch.going.map((r) => forget(r)))); } },
        ...here(),
      ]);
    } else if (toServer && device !== undefined) {
      menu.open(e, [
        { label: "To the server, as files for everybody here", icon: "get", act: () => { notices.attempt(go()); } },
        ...here(),
      ], "Download");
    } else if (toServer) notices.attempt(go());
    else keep();
  }
  const name = $derived.by(() => {
    if (busy) return `Downloading ${title} to the server: ${said}. ${mark?.says ?? ""}`;
    if (coming !== undefined) return `Downloading ${title} to this device: ${String(coming.here)} of ${String(coming.songs)}`;
    if (kept && !toServer) return `${title} is on this device: remove it`;
    if (toServer && device === undefined) return `Download ${title}`;
    return toServer ? `Download ${title}: choose where to` : `Download ${title} to this device`;
  });
  const hint = $derived.by(() => {
    if (busy) return mark?.says ?? "Asking the server…";
    if (coming !== undefined) return `Downloading to this device: ${String(coming.here)} of ${count(coming.songs, "song")}`;
    if (kept) return toServer ? "On this device; on the server it still streams" : "On this device; press to remove";
    if (toServer && device === undefined) return `Download ${count(missing, "song")} to the server. Right click for the formats`;
    return toServer ? "Download to the server or to this device" : "Download to this device";
  });
</script>

{#if (busy && curation.adds) || toServer || device !== undefined}
  <button type="button" class="round" class:on={kept && !busy} aria-label={name} title={hint} aria-haspopup={busy || (toServer && device !== undefined) ? "menu" : undefined} onclick={click} oncontextmenu={all}>
    {#if busy}
      <Ring size={26} {share} />
    {:else if coming !== undefined}
      <Ring size={26} share={coming.share} />
    {:else}<Icon name={kept ? "kept" : "get"} size={24} />{/if}
  </button>
{:else if batch.done > 0 && missing === 0}
  <span class="in" role="img" aria-label="Downloaded" title="Downloaded: it’s in the library"><Icon name="got" size={24} /></span>
{/if}
{#if said !== ""}<small role="status">{#if batch.failed > 0 && !busy}<a href="/downloads">{said}</a>{:else}{said}{/if}</small>{/if}

<style>
  .on {
    color: var(--accent);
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
