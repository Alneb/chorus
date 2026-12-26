<script lang="ts">
  // "Add to a playlist": found by its name, the pinned ones and those added to last on top, and those that have the song say so.
  import { Dialog } from "bits-ui";
  import { playlists, type Playlist } from "../data";
  import { count } from "../format";
  import { notices } from "../notices.svelte";
  import { add, editable, holding, pinnedFirst } from "../playlists";
  import { namedLists } from "../search";
  import { newPlaylist } from "./actions";
  import { adding } from "./adding.svelte";
  import Icon from "./Icon.svelte";
  import Load from "./Load.svelte";
  import PlaylistPicture from "./PlaylistPicture.svelte";

  const tracks = $derived(adding.tracks);
  const what = $derived(tracks === undefined ? "" : tracks.length === 1 ? (tracks[0]?.title ?? "") : count(tracks.length, "song"));
  let words = $derived.by(() => { void tracks; return ""; });
  const lately = (p: Playlist): number => p.last_added_at ?? p.updated_at;

  async function mine(): Promise<{ lists: Playlist[]; has: readonly string[] }> {
    const one = tracks?.length === 1 ? tracks[0] : undefined;
    const [all, has] = await Promise.all([playlists(), one === undefined ? [] : holding(one.recording)]);
    return { lists: pinnedFirst(all.playlists.filter(editable).toSorted((a, b) => lately(b) - lately(a))), has };
  }

  const close = (): void => { adding.tracks = undefined; };

  function choose(p: Playlist, has: boolean): void {
    const songs = tracks;
    if (songs === undefined) return;
    close();
    if (has) notices.say(`${p.name} has “${what}” already`, { label: "Add again", act: () => add(p, songs) });
    else notices.attempt(add(p, songs));
  }

  function make(): void {
    const songs = tracks;
    const name = words.trim();
    close();
    notices.attempt(newPlaylist(songs, "New playlist", name === "" ? undefined : name));
  }

  /** The arrows go through the playlists; from the box, Enter takes the first. */
  function keys(e: KeyboardEvent & { currentTarget: HTMLElement }): void {
    const rows = [...e.currentTarget.querySelectorAll<HTMLElement>("input, .pick")];
    const at = rows.findIndex((r) => r === document.activeElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      rows[at + (e.key === "ArrowDown" ? 1 : -1)]?.focus();
    } else if (e.key === "Enter" && at === 0) {
      e.preventDefault();
      rows[words.trim() === "" ? 0 : 1]?.click();
    }
  }
</script>

<Dialog.Root bind:open={() => tracks !== undefined, (open) => { if (!open) close(); }}>
  <Dialog.Portal>
    <!-- On a phone the keyboard would cover the list: it comes when the box is touched. -->
    <Dialog.Overlay class="palette-behind" />
    <Dialog.Content class="ask-dialog add-dialog" aria-describedby={undefined} onOpenAutoFocus={(e) => { if (matchMedia("(hover: none)").matches) e.preventDefault(); }}>
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="all" onkeydown={keys}>
        <Dialog.Title level={2} class="add-title"><span class="cut">Add {tracks?.length === 1 ? `“${what}”` : what} to</span></Dialog.Title>
        <input class="field" type="search" placeholder="Find a playlist" aria-label="Find a playlist" bind:value={words} />
        <Load load={mine}>
          {#snippet children({ lists, has })}
            {@const shown = words.trim() === "" ? lists : namedLists(words, lists)}
            <div class="lists">
              {#each shown as p (p.id)}
                {@const there = has.includes(p.id)}
                <button type="button" class="pick" onclick={() => { choose(p, there); }}>
                  <span class="pic"><PlaylistPicture of={p} name={p.name} size={40} /></span>
                  <span class="names"><b class="cut">{p.name}</b><small>{there ? "Has it already" : count(p.entries, "song")}</small></span>
                  {#if there}<Icon name="check" size={18} />{/if}
                </button>
              {/each}
              <button type="button" class="pick" onclick={make}>
                <span class="plus"><Icon name="plus" size={20} /></span>
                <span class="names"><b class="cut">{words.trim() === "" ? "New playlist…" : `New playlist “${words.trim()}”…`}</b></span>
              </button>
            </div>
          {/snippet}
        </Load>
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  :global(.add-dialog) {
    top: 12vh;
  }
  .all {
    display: grid;
    gap: 14px;
    padding: 20px 12px 12px;
  }
  :global(.add-title) {
    min-width: 0;
    padding: 0 8px;
    font-size: 18px;
    font-weight: 700;
  }
  .field {
    margin: 0 8px;
  }
  .lists {
    overflow: auto;
    max-height: min(420px, 56vh);
  }
  .pick {
    display: flex;
    gap: 12px;
    align-items: center;
    width: 100%;
    padding: 7px 8px;
    border-radius: var(--radius-control);
    text-align: start;
  }
  .pick:hover,
  .pick:focus-visible {
    background: var(--hover);
  }
  .pic {
    flex: none;
    width: 40px;
  }
  .names {
    display: grid;
    flex: 1;
    min-width: 0;
  }
  small {
    color: var(--ink-soft);
  }
  .plus {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 6px;
    background: var(--hover);
  }
</style>
