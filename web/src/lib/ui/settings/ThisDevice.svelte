<script lang="ts">
  // What this device keeps (the app only): the loved songs, the smart cache and its size, the
  // quality of new downloads, and how it stands.
  import { notices } from "../../notices.svelte";
  import { BUDGETS, offline, type Quality } from "../../offline.svelte";
  import { count } from "../../format";
  import KeepHere from "../KeepHere.svelte";
  import { ownFiles } from "../../ownFiles.svelte";
  import { openKept } from "../kept";
  const QUALITIES: { value: Quality; name: string }[] = [
    { value: "high", name: "Opus, 192 kbps" },
    { value: "normal", name: "Opus, 128 kbps" },
    { value: "low", name: "Opus, 64 kbps (smallest)" },
  ];
  const v = $derived(offline.view);
  const own = $derived(ownFiles.view);
  $effect(() => { ownFiles.start(); });
  function says(v: NonNullable<typeof own>): string {
    if (v.reading) return "Reading the files…";
    if (v.problem !== null) return "";
    if (v.files === 0) return "No music in it.";
    return [
      `${count(v.files, "file")}.`,
      v.known === 0 ? "" : `${count(v.known, "song")} of your library ${v.known === 1 ? "plays" : "play"} from here.`,
      v.others === 0 ? "" : `${count(v.others, "more song")} only this computer plays.`,
      v.nameless === 0 ? "" : `${count(v.nameless, "file")} can’t be played: nothing says who it is by.`,
    ].filter((x) => x !== "").join(" ");
  }
  const gb = (bytes: number): string => `${String(bytes / 2 ** 30)} GB`;
</script>

{#if offline.available && v !== undefined}
  <fieldset>
    <legend>Music on this device</legend>
    <p class="soft">{v.line}</p>
    <h3>Downloaded <small class="soft">{v.chosen}, no limit</small></h3>
    {#if v.kept.length > 0}
      <ul>
        {#each v.kept as k (`${k.pin.kind}:${k.pin.id}`)}
          <li>
            <span class="what"><button type="button" class="cut" onclick={() => { notices.attempt(openKept(k.pin)); }}><b>{k.title}</b></button>
              <small class="soft">{k.here === k.songs ? count(k.songs, "song") : `${String(k.here)} of ${count(k.songs, "song")} here`}</small></span>
            <span class="figures">{k.size}</span>
            <KeepHere kind={k.pin.kind} id={k.pin.id} title={k.title} />
          </li>
        {/each}
      </ul>
    {/if}
    <label class="choice">
      <input type="checkbox" checked={offline.kept("loved", "")} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, offline.keep("loved", "", e.currentTarget.checked)); }} />
      Download every song I love
    </label>
    {#if own?.downloads !== undefined && own.downloads !== null}
      <p class="soft">Songs, albums, artists and loved songs you download are plain files with their tags, in {own.downloads}. Other players can play them too.
        <button type="button" class="quiet small" onclick={() => { notices.attempt(ownFiles.openDownloads()); }}>Open the folder</button></p>
    {/if}
    <h3>Cache <small class="soft">{v.loose}{v.settings.smart ? ` of ${gb(v.settings.smart_bytes)}` : ""}</small></h3>
    <label class="choice">
      <input type="checkbox" checked={v.settings.smart} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, offline.set({ ...v.settings, smart: e.currentTarget.checked })); }} />
      <span>Keep recent songs<small> what is about to play and what played lately; the oldest make room</small></span>
    </label>
    {#if v.settings.smart}
      <label class="choice">
        Room for recent songs
        <select class="field" value={v.settings.smart_bytes} onchange={(e) => { notices.save(e.currentTarget, v.settings.smart_bytes, offline.set({ ...v.settings, smart_bytes: Number(e.currentTarget.value) })); }}>
          {#each BUDGETS as b (b)}<option value={b}>{gb(b)}</option>{/each}
        </select>
      </label>
      <button type="button" onclick={() => { notices.attempt(offline.emptyCache()); }}>Empty the cache</button>
    {/if}
    <label class="choice">
      Quality of new downloads
      <select class="field" value={v.settings.quality} onchange={(e) => { const q = QUALITIES.find((x) => x.value === e.currentTarget.value); if (q !== undefined) notices.save(e.currentTarget, v.settings.quality, offline.set({ ...v.settings, quality: q.value })); }}>
        {#each QUALITIES as q (q.value)}<option value={q.value}>{q.name}</option>{/each}
      </select>
    </label>
    {#if v.problem !== null}<p role="alert">{v.problem}</p>{/if}
  </fieldset>
  {#if own !== undefined}
    <fieldset>
      <legend>Music already on this computer</legend>
      {#if own.folder === null}
        <p>Pick a folder with your own music. Its songs show up under On this device and play from there, also those your library doesn’t have. No file is changed or sent anywhere.</p>
        <button type="button" onclick={() => { notices.attempt(ownFiles.pick()); }}>Pick a folder…</button>
      {:else}
        <p class="path">{own.folder}</p>
        <p class="soft" role="status">{says(own)}</p>
        {#if own.problem !== null}<p role="alert">{own.problem}</p>{/if}
        <button type="button" onclick={() => { notices.attempt(ownFiles.pick()); }}>Another folder…</button>
        <button type="button" class="quiet" disabled={own.reading} onclick={() => { notices.attempt(ownFiles.look()); }}>Read it again</button>
        <button type="button" class="quiet" onclick={() => { notices.attempt(ownFiles.forget()); }}>Don’t use it any more</button>
      {/if}
    </fieldset>
  {/if}
{/if}

<style>
  h3 {
    margin: 16px 0 4px;
  }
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
  .path {
    overflow-wrap: anywhere;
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
