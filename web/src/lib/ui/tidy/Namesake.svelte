<script lang="ts">
  // Two artists of one name taken for one: some albums go to an artist of their own.
  import { SvelteSet } from "svelte/reactivity";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { href, router } from "../../router.svelte";
  import { ask } from "../ask.svelte";
  type Album = Schemas["ReleaseGroupDto"];
  const { artist, name, albums, done }: { artist: Schemas["ArtistUid"]; name: string; albums: readonly Album[]; done: () => void } = $props();
  const picked = new SvelteSet<Album["id"]>();
  let about = $state("");
  const ready = $derived(picked.size > 0 && picked.size < albums.length && about.trim() !== "");

  async function part(): Promise<void> {
    const text = `${count(picked.size, "album")} and the songs only on ${picked.size === 1 ? "it" : "them"} go to a second “${name}” (${about.trim()}). Loves and ratings of the artist stay with this one. You can take it back under Changes.`;
    if (!(await ask.sure({ title: `Make two artists of “${name}”?`, text, action: "Make them two" }))) return;
    const made = must(await api.POST("/api/library/artists/{id}/split", { params: { path: { id: artist } }, body: { albums: [...picked], disambiguation: about.trim() } }));
    done();
    router.go({ page: "artist", id: made.id });
  }
</script>

<p class="lead">Choose the albums that are by the other one.</p>
<ul>
  {#each albums as a (a.id)}
    <li>
      <input type="checkbox" aria-label="Choose {a.title}" checked={picked.has(a.id)} onchange={(e) => { if (e.currentTarget.checked) picked.add(a.id); else picked.delete(a.id); }} />
      <span class="what"><a href={href({ page: "edit", of: { kind: "release_group", id: a.id } })}>{a.title}</a><small>{a.first_year ?? ""}</small></span>
    </li>
  {/each}
</ul>
<label class="which"><span>Which one is it?</span><input class="field" type="text" placeholder="US grunge band" bind:value={about} /></label>
<button type="button" class="quiet" disabled={!ready} onclick={() => { notices.attempt(part()); }}>Make them two artists</button>

<style>
  .lead {
    flex-basis: 100%;
    margin: 0 0 8px;
    color: var(--ink-soft);
  }
  .which {
    display: grid;
    flex-basis: 100%;
    gap: 8px;
    max-width: 420px;
    margin: 16px 0 8px;
  }
  [type="checkbox"] {
    width: 18px;
    height: 18px;
    accent-color: var(--accent);
  }
  a:hover {
    text-decoration: underline;
  }
</style>
