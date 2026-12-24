<script lang="ts">
  // Look something of one kind up in the library and choose it.
  import { untrack } from "svelte";
  import { edition, genres, search } from "../../data";
  import { clock, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { says } from "../../search";
  import { KINDS, type Kind, type Ref } from "../../tidy";
  import Load from "../Load.svelte";
  const { kind, start, not, choose }: { kind: Kind; start: string; not?: string; choose: (ref: Ref, name: string) => void } = $props();
  interface Found { id: string; name: string; about: string; ref: () => Promise<Ref> }
  let typed = $state(untrack(() => start));
  let q = $state(untrack(() => start));

  async function find(text: string): Promise<Found[]> {
    if (kind === "genre") {
      return (await genres()).filter((g) => says(text, g.name)).map((g) => ({ id: g.id, name: g.name, about: count(g.songs, "song"), ref: () => Promise.resolve({ kind: "genre", id: g.id }) }));
    }
    const r = await search(text);
    switch (kind) {
      case "recording":
        return r.tracks.map((t) => ({ id: t.recording, name: t.title, about: `${t.artist} · ${t.album} · ${clock(t.duration_ms)}`, ref: () => Promise.resolve({ kind: "recording", id: t.recording }) }));
      case "artist":
        return r.artists.map((a) => ({ id: a.id, name: a.name, about: `${a.album_count.toLocaleString()} albums`, ref: () => Promise.resolve({ kind: "artist", id: a.id }) }));
      case "release":
        return r.albums.map((a) => ({ id: a.id, name: a.name, about: `${a.artist} · ${a.track_count.toLocaleString()} songs`, ref: () => Promise.resolve({ kind: "release", id: a.id }) }));
      case "release_group":
        return r.albums.map((a) => ({ id: a.id, name: a.name, about: a.artist, ref: async () => ({ kind: "release_group", id: (await edition(a.id)).edition.group }) }));
    }
  }

  async function take(f: Found): Promise<void> {
    choose(await f.ref(), f.name);
  }
</script>

<div>
  <form onsubmit={(e) => { e.preventDefault(); q = typed; }}>
    <input class="field" aria-label="Look for the {KINDS[kind]}" bind:value={typed} autocomplete="off" />
    <button type="submit" class="quiet small">Search</button>
  </form>
  {#if q.trim() !== ""}{#key q}
    <Load load={() => find(q)}>
      {#snippet children(all)}
        {#each all.filter((f, i) => f.id !== not && all.findIndex((x) => x.id === f.id) === i).slice(0, 8) as f (f.id)}
          <button type="button" class="pick" onclick={() => { notices.attempt(take(f)); }}><b class="cut">{f.name}</b><small class="cut">{f.about}</small></button>
        {:else}<p><small>Your library has nothing like it.</small></p>{/each}
      {/snippet}
    </Load>
  {/key}{/if}
</div>

<style>
  div {
    flex-basis: 100%;
    padding-bottom: 8px;
  }
  form {
    display: flex;
    gap: 10px;
    align-items: center;
    margin-bottom: 6px;
  }
  input {
    flex: 1;
  }
</style>
