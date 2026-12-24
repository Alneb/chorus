<script lang="ts">
  import { Command, Dialog } from "bits-ui";
  import { tick } from "svelte";
  import { messageOf, playlists, search, type Playlist } from "../data";
  import { count } from "../format";
  import { player } from "../player";
  import { router } from "../router.svelte";
  import { namedLists } from "../search";
  import { standing } from "../standing.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import PlaylistPicture from "./PlaylistPicture.svelte";
  import { begunWith, matching } from "./matching";
  import { commands, palette } from "./palette.svelte";

  type Found = Awaited<ReturnType<typeof search>>;
  let typed = $state("");
  let found: Found | undefined = $state.raw();
  /** Why the library wasn't searched. */
  let trouble: string | undefined = $state();
  /** What Enter does. */
  let chosen = $state("");
  /** Chosen by the arrows or the pointer since the last key typed. */
  let picked = false;
  const shown = $derived(palette.open ? matching(commands(), typed) : []);

  let lists: readonly Playlist[] = $state.raw([]);
  const listed = $derived(palette.open ? namedLists(typed, lists).slice(0, 4) : []);
  $effect(() => {
    if (palette.open) playlists().then((r) => { lists = r.playlists; }, () => undefined);
  });

  // The library answers a moment after the last key; a late answer to older words is dropped.
  $effect(() => {
    const q = typed.trim();
    found = trouble = undefined;
    picked = false;
    if (q === "" || !palette.open || standing.guest) return;
    let current = true;
    const timer = setTimeout(() => {
      search(q).then((r) => { if (current) void answered(r, q); }, (e: unknown) => { if (current) trouble = messageOf(e); });
    }, 180);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  });

  /** The music comes above the commands, so Enter goes to it, unless the words begin a command's name. */
  async function answered(r: Found, q: string): Promise<void> {
    found = r;
    await tick();
    const [song, album, artist] = [r.tracks[0], r.albums[0], r.artists[0]];
    const music = song ? `song ${song.id}` : album ? `album ${album.id}` : artist && `artist ${artist.id}`;
    const first = begunWith(shown, q)?.label ?? music;
    if (first !== undefined && !picked) chosen = first;
  }

  const title = $derived(standing.guest ? "Do something" : "Do something, or find music");

  function run(act: () => void): void {
    palette.open = false;
    act();
  }
</script>

{#snippet hit(value: string, title: string, about: string, url: string | null | undefined, act: () => void)}
  <Command.Item {value} onSelect={() => { run(act); }} class="palette-item">
    <span class="pic"><Cover {url} name={title} size={34} /></span>
    <span class="cut"><b>{title}</b> <small>{about}</small></span>
  </Command.Item>
{/snippet}

<Dialog.Root bind:open={palette.open} onOpenChangeComplete={(open) => { if (!open) typed = ""; }}>
  <Dialog.Portal>
    <Dialog.Overlay class="palette-behind" />
    <Dialog.Content class="palette" aria-describedby={undefined}>
      <Dialog.Title class="palette-title">{title}</Dialog.Title>
      <Command.Root shouldFilter={false} loop label="Commands" bind:value={chosen} onkeydown={(e) => { if (e.key.startsWith("Arrow")) picked = true; }} onpointermove={() => { picked = true; }}>
        <label class="ask">
          <Icon name="search" />
          <Command.Input bind:value={typed} placeholder={title} autocomplete="off" spellcheck={false} />
        </label>
        <Command.List class="palette-list">
          <Command.Viewport>
            {#if found !== undefined}
              {#each found.tracks.slice(0, 5) as t (t.id)}
                {@render hit(`song ${t.id}`, t.title, t.artist, t.cover_url, () => { player.play({ kind: "search", query: typed }, [t.id]); })}
              {/each}
              {#each found.albums.slice(0, 4) as a (a.id)}
                {@render hit(`album ${a.id}`, a.name, `Album · ${a.artist}`, a.cover_url, () => { router.go({ page: "album", id: a.id }); })}
              {/each}
              {#each found.artists.slice(0, 3) as a (a.id)}
                {@render hit(`artist ${a.id}`, a.name, "Artist", undefined, () => { router.go({ page: "artist", id: a.id }); })}
              {/each}
            {/if}
            {#each listed as p (p.id)}
              <Command.Item value={`playlist ${p.id}`} onSelect={() => { run(() => { router.go({ page: "playlist", id: p.id }); }); }} class="palette-item">
                <span class="pic"><PlaylistPicture of={p} name={p.name} size={34} /></span>
                <span class="cut"><b>{p.name}</b> <small>Playlist · {count(p.entries, "song")}</small></span>
              </Command.Item>
            {/each}
            {#each shown as c (c.label)}
              <Command.Item value={c.label} onSelect={() => { run(c.act); }} class="palette-item">
                <span class="pic"><Icon name={c.icon} /></span>
                <span class="cut">{c.label}</span>
                {#if c.key !== undefined}<kbd>{c.key}</kbd>{/if}
              </Command.Item>
            {/each}
            {#if trouble !== undefined}<p class="none" role="status">Your library wasn’t searched: {trouble}</p>{/if}
            {#if shown.length + listed.length === 0 && (found === undefined ? standing.guest : found.tracks.length + found.albums.length + found.artists.length === 0)}
              <p class="none">Nothing called “{typed}”.</p>
            {/if}
          </Command.Viewport>
        </Command.List>
      </Command.Root>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  :global(.palette-behind) {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: rgb(0 0 0 / 0.5);
  }
  :global(.palette) {
    position: fixed;
    z-index: 41;
    top: 14vh;
    left: 50%;
    width: min(600px, calc(100vw - 24px));
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: var(--panel);
    translate: -50% 0;
  }
  :global(.palette-title) {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  :global(.palette-list) {
    max-height: min(440px, 60vh);
    overflow: auto;
    padding: 8px;
  }
  :global(.palette-item) {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 44px;
    padding: 0 10px;
    border-radius: var(--radius-control);
    cursor: default;
  }
  :global(.palette-item[data-selected]) {
    background: var(--hover);
  }
  .ask {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 56px;
    padding: 0 18px;
    border-bottom: 1px solid var(--line);
    color: var(--ink-soft);
  }
  .ask :global(input) {
    flex: 1;
    height: 100%;
    border: 0;
    outline: none;
    background: none;
    color: var(--ink);
    font-size: 16px;
  }
  .ask :global(input::placeholder) {
    color: var(--ink-soft);
  }
  .pic {
    display: grid;
    flex: none;
    place-items: center;
    width: 34px;
    height: 34px;
    overflow: hidden;
    border-radius: 6px;
  }
  kbd {
    margin-left: auto;
    padding: 2px 8px;
    border: 1px solid var(--line);
    border-radius: 6px;
    color: var(--ink-soft);
    font: 600 12px/1.4 var(--font-text);
  }
  .none {
    padding: 12px 10px;
    color: var(--ink-soft);
  }
</style>
