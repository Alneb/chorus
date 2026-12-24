<script lang="ts">
  // The songs of one edition: their order, and taking some to another edition or one of their own.
  import { SvelteSet } from "svelte/reactivity";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { clock, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { href, router } from "../../router.svelte";
  import { ask } from "../ask.svelte";
  import Choose from "./Choose.svelte";
  type Track = Schemas["EditionTrackDto"];
  const { release, media, done }: { release: Schemas["ReleaseUid"]; media: readonly Schemas["MediumDto"][]; done: () => void } = $props();
  const picked = new SvelteSet<Track["id"]>();
  let choosing = $state(false);

  const move = async (id: Track["id"], to: Schemas["TrackMove"]): Promise<void> => { must(await api.POST("/api/library/tracks/{id}/move", { params: { path: { id } }, body: to })); };

  async function place(t: Track, disc: number, position: number): Promise<void> {
    await move(t.id, { release, disc, position });
    done();
  }

  async function own(): Promise<void> {
    const made = must(await api.POST("/api/library/releases/{id}/split", { params: { path: { id: release } }, body: { tracks: [...picked] } }));
    done();
    router.go({ page: "edit", of: { kind: "release", id: made.edition.id } });
  }

  async function away(to: Schemas["ReleaseUid"], name: string): Promise<void> {
    if (!(await ask.sure({ title: `Move ${count(picked.size, "song")} to “${name}”?`, text: "They go to the end of it. You can take each back under Changes.", action: "Move" }))) return;
    for (const m of media) for (const t of m.tracks) if (picked.has(t.id)) await move(t.id, { release: to, disc: 1 });
    done();
  }
</script>

{#each media as m (m.position)}
  {#if media.length > 1}<h3>Disc {m.position}</h3>{/if}
  <ul>
    {#each m.tracks as t (t.id)}
      <li>
        <input type="checkbox" aria-label="Choose {t.title}" checked={picked.has(t.id)} onchange={(e) => { if (e.currentTarget.checked) picked.add(t.id); else picked.delete(t.id); }} />
        <input class="field number" type="number" min="1" aria-label="Number of {t.title}" value={t.position} onchange={(e) => { const n = Math.round(Number(e.currentTarget.value)); if (n > 0) notices.attempt(place(t, m.position, n)); }} />
        <span class="what"><a href={href({ page: "edit", of: { kind: "recording", id: t.recording } })}>{t.title}</a></span><small>{clock(t.duration_ms)}</small>
      </li>
    {/each}
  </ul>
{/each}
<button type="button" class="quiet" disabled={picked.size === 0} onclick={() => { notices.attempt(own()); }}>Make an edition of the chosen ones</button>
<button type="button" class="quiet" disabled={picked.size === 0} aria-expanded={choosing} onclick={() => { choosing = !choosing; }}>Move them to another edition…</button>
{#if choosing && picked.size > 0}<Choose kind="release" start="" not={release} choose={(ref, name) => { if (ref.kind === "release") notices.attempt(away(ref.id, name)); }} />{/if}

<style>
  /* On a phone a long name goes on below itself, its length stays beside it. */
  ul li {
    flex-wrap: nowrap;
  }
  h3 {
    flex-basis: 100%;
    font-weight: 600;
  }
  .number {
    width: 70px;
  }
  a:hover {
    text-decoration: underline;
  }
  [type="checkbox"] {
    width: 18px;
    height: 18px;
    accent-color: var(--accent);
  }
</style>
