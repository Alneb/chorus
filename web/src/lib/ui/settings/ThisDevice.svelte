<script lang="ts">
  // What this device keeps (the app only): the loved songs, the smart cache and its size, the
  // quality of new downloads, and how it stands.
  import { notices } from "../../notices.svelte";
  import { BUDGETS, offline, type PinRef, type Quality } from "../../offline.svelte";
  import type { Schemas } from "../../api/client";
  import { count } from "../../format";
  import KeepHere from "../KeepHere.svelte";
  import { group, track } from "../../data";
  import { router } from "../../router.svelte";
  const QUALITIES: { value: Quality; name: string }[] = [
    { value: "original", name: "As the file is" },
    { value: "high", name: "High" },
    { value: "normal", name: "Normal" },
    { value: "low", name: "Low (saves space)" },
  ];
  const v = $derived(offline.view);
  async function shown(album: Schemas["ReleaseGroupUid"]): Promise<Schemas["ReleaseUid"]> {
    const { edition, rule_pick } = (await group(album)).default;
    return edition ?? rule_pick;
  }
  /** To the page of what is kept; an album's is its default edition's. */
  async function open(pin: PinRef): Promise<void> {
    switch (pin.kind) {
      case "album":
        router.go({ page: "album", id: await shown(pin.id) });
        break;
      case "track":
        router.go({ page: "song", id: (await track(pin.id)).recording });
        break;
      case "loved":
        router.go({ page: "loved" });
        break;
      case "artist":
        router.go({ page: "artist", id: pin.id });
        break;
      case "playlist":
        router.go({ page: "playlist", id: pin.id });
    }
  }
  const gb = (bytes: number): string => `${String(bytes / 2 ** 30)} GB`;
</script>

{#if offline.available && v !== undefined}
  <fieldset>
    <legend>On this device</legend>
    <p class="soft">{v.line}</p>
    {#if v.kept.length > 0 || v.here.length > 0}
      <ul>
        {#each v.kept as k (`${k.pin.kind}:${k.pin.id}`)}
          <li>
            <span class="what"><button type="button" class="cut" onclick={() => { notices.attempt(open(k.pin)); }}><b>{k.title}</b></button>
              <small class="soft">{k.here === k.songs ? count(k.songs, "song") : `${String(k.here)} of ${count(k.songs, "song")} here`}</small></span>
            <span class="figures">{k.size}</span>
            <KeepHere kind={k.pin.kind} id={k.pin.id} title={k.title} />
          </li>
        {/each}
        <li><span class="what"><b>Everything else</b><small class="soft">Songs about to play or played recently; the oldest make room</small></span><span class="figures">{v.loose}</span></li>
      </ul>
    {/if}
    <label class="choice">
      <input type="checkbox" checked={offline.kept("loved", "")} onchange={(e) => { notices.attempt(offline.keep("loved", "", e.currentTarget.checked)); }} />
      Keep every loved song
    </label>
    <label class="choice">
      <input type="checkbox" checked={v.settings.smart} onchange={(e) => { notices.attempt(offline.set({ ...v.settings, smart: e.currentTarget.checked })); }} />
      Keep what is about to play and what played recently
    </label>
    {#if v.settings.smart}
      <label class="choice">
        Up to
        <select value={v.settings.smart_bytes} onchange={(e) => { notices.attempt(offline.set({ ...v.settings, smart_bytes: Number(e.currentTarget.value) })); }}>
          {#each BUDGETS as b (b)}<option value={b}>{gb(b)}</option>{/each}
        </select>
      </label>
    {/if}
    <label class="choice">
      New downloads
      <select value={v.settings.quality} onchange={(e) => { const q = QUALITIES.find((x) => x.value === e.currentTarget.value); if (q !== undefined) notices.attempt(offline.set({ ...v.settings, quality: q.value })); }}>
        {#each QUALITIES as q (q.value)}<option value={q.value}>{q.name}</option>{/each}
      </select>
    </label>
    {#if v.problem !== null}<p role="alert">{v.problem}</p>{/if}
  </fieldset>
{/if}

<style>
  ul {
    display: grid;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 48px;
    border-top: 1px solid var(--line);
  }
  .what button {
    justify-self: start;
    max-width: 100%;
  }
  .what button:hover {
    text-decoration: underline;
  }
  .what {
    display: grid;
    flex: 1;
    min-width: 0;
  }
</style>
