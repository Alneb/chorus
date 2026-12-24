<script lang="ts">
  // What this device keeps (the app only): the loved songs, the smart cache and its size, the
  // quality of new downloads, and how it stands.
  import { notices } from "../../notices.svelte";
  import { BUDGETS, offline, type Quality } from "../../offline.svelte";
  import { count } from "../../format";
  import KeepHere from "../KeepHere.svelte";
  import { openKept } from "../kept";
  const QUALITIES: { value: Quality; name: string }[] = [
    { value: "high", name: "Opus, 192 kbps" },
    { value: "normal", name: "Opus, 128 kbps" },
    { value: "low", name: "Opus, 64 kbps (smallest)" },
  ];
  const v = $derived(offline.view);
  const gb = (bytes: number): string => `${String(bytes / 2 ** 30)} GB`;
</script>

{#if offline.available && v !== undefined}
  <fieldset>
    <legend>Music on this device</legend>
    <p class="soft">{v.line}</p>
    {#if v.kept.length > 0 || v.here.length > 0}
      <ul>
        {#each v.kept as k (`${k.pin.kind}:${k.pin.id}`)}
          <li>
            <span class="what"><button type="button" class="cut" onclick={() => { notices.attempt(openKept(k.pin)); }}><b>{k.title}</b></button>
              <small class="soft">{k.here === k.songs ? count(k.songs, "song") : `${String(k.here)} of ${count(k.songs, "song")} here`}</small></span>
            <span class="figures">{k.size}</span>
            <KeepHere kind={k.pin.kind} id={k.pin.id} title={k.title} />
          </li>
        {/each}
        <li><span class="what"><b>Everything else</b><small class="soft">Recent songs</small></span><span class="figures">{v.loose}</span></li>
      </ul>
    {/if}
    <label class="choice">
      <input type="checkbox" checked={offline.kept("loved", "")} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, offline.keep("loved", "", e.currentTarget.checked)); }} />
      Download every song I love
    </label>
    <label class="choice">
      <input type="checkbox" checked={v.settings.smart} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, offline.set({ ...v.settings, smart: e.currentTarget.checked })); }} />
      <span>Keep recent songs too<small> what is about to play and what played lately; the oldest make room</small></span>
    </label>
    {#if v.settings.smart}
      <label class="choice">
        Room for recent songs
        <select class="field" value={v.settings.smart_bytes} onchange={(e) => { notices.save(e.currentTarget, v.settings.smart_bytes, offline.set({ ...v.settings, smart_bytes: Number(e.currentTarget.value) })); }}>
          {#each BUDGETS as b (b)}<option value={b}>{gb(b)}</option>{/each}
        </select>
      </label>
    {/if}
    <label class="choice">
      Quality of new downloads
      <select class="field" value={v.settings.quality} onchange={(e) => { const q = QUALITIES.find((x) => x.value === e.currentTarget.value); if (q !== undefined) notices.save(e.currentTarget, v.settings.quality, offline.set({ ...v.settings, quality: q.value })); }}>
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
