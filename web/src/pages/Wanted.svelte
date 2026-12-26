<script lang="ts">
  // The music to get: what is missing of each album, where to buy it, and who is followed.
  import { changes } from "../lib/changes.svelte";
  import { curation } from "../lib/curation.svelte";
  import { downloading } from "../lib/downloading.svelte";
  import { downloadAlbum } from "../lib/found";
  import { notices } from "../lib/notices.svelte";
  import { href, router, type Route } from "../lib/router.svelte";
  import { forget, unfollow, wanted, type WantedAlbum } from "../lib/wanted";
  import { saidOf } from "../lib/wantedSaid";
  import { standing } from "../lib/standing.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { menu, type Item } from "../lib/ui/menu.svelte";

  let turn = $state(0);
  const today = new Date().toISOString().slice(0, 10);
  const pageOf = (a: WantedAlbum): Route => a.ours === null || a.ours === undefined ? { page: "found", what: "album", at: a.at } : { page: "album", id: a.ours };
  const by = (artist: string, date: string | null | undefined): string => [artist, date?.slice(0, 4) ?? ""].filter((x) => x !== "").join(" · ");

  async function drop(gone: readonly Promise<void>[]): Promise<void> {
    try {
      await Promise.all(gone);
    } finally {
      turn++;
    }
  }
  const remove = (albums: readonly WantedAlbum[]): void => { notices.attempt(drop(albums.map((a) => forget(a.id)))); };

  function shops(e: MouseEvent, a: WantedAlbum): void {
    menu.open(e, a.shops.map((s): Item => ({ label: s.name, icon: "link", act: () => { window.open(s.url, "_blank", "noopener"); } })), `Buy ${a.title}`);
  }
  function more(e: MouseEvent, a: WantedAlbum): void {
    menu.open(e, [
      ...(curation.adds && !downloading.readOnly && !a.better && !a.got ? [{ label: "Download to the server", icon: "get", act: () => { notices.attempt(downloadAlbum(a.at), "Asking the server to download…"); } } satisfies Item] : []),
      { label: "Take off the list", icon: "minus", act: () => { remove([a]); } },
    ], a.title);
  }
</script>

{#snippet row(a: WantedAlbum)}
  {@const said = saidOf(a, today)}
  <li class:got={a.got}>
    <Cover url={a.cover_url} name={a.title} size={52} />
    <span>
      <b class="cut"><a href={href(pageOf(a))}>{a.title}</a></b>
      <small class="cut">{by(a.artist, a.date)}</small>
      {#if said !== ""}<small>{said}</small>{/if}
    </span>
    {#if !a.got}<button type="button" class="quiet small" aria-haspopup="menu" aria-label="Buy {a.title}" onclick={(e) => { shops(e, a); }}>Buy</button>{/if}
    <button type="button" class="round" aria-haspopup="menu" aria-label="More about {a.title}" onclick={(e) => { more(e, a); }}><Icon name="more" /></button>
  </li>
{/snippet}

<LibraryHead page="wanted" />
<Load on={`${String(changes.library)}/${String(turn)}`} load={wanted}>
  {#snippet children({ albums, artists })}
    {@const open = albums.filter((a) => !a.got)}
    {@const got = albums.filter((a) => a.got)}
    {#if albums.length === 0 && artists.length === 0}
      <p class="none">Nothing wanted yet. “Add to Wanted” is in the menu of every album, and “Want their new albums” in every artist’s.</p>
    {/if}
    <!-- The phone says the same (Wanted.kt). -->
    <p class="none how">Albums you would like to have. {standing.guest ? "Take one off once you have it." : "An album is ticked off by itself once its songs are on your server."} Follow an artist and their new albums come here too. Nothing is bought or downloaded by itself: each album has links to shops.</p>
    {#if open.length > 0}<ul>{#each open as a (a.id)}{@render row(a)}{/each}</ul>{/if}
    {#if got.length > 0}
      <h2>Here now <button type="button" class="quiet small" onclick={() => { remove(got); }}>Clear</button></h2>
      <ul>{#each got as a (a.id)}{@render row(a)}{/each}</ul>
    {/if}
    {#if artists.length > 0}
      <h2>New albums by</h2>
      <ul class="who">
        {#each artists as w (w.id)}
          <li>
            <button type="button" class="name" onclick={() => { router.go(w.at.startsWith("chorus:") ? `/artist/${w.at.slice(7)}` : { page: "found", what: "artist", at: w.at }); }}>{w.name}</button>
            <button type="button" class="round" aria-label="No longer follow {w.name}" title="No longer follow" onclick={() => { notices.attempt(drop([unfollow(w.id)])); }}><Icon name="close" size={16} /></button>
          </li>
        {/each}
      </ul>
    {/if}
  {/snippet}
</Load>

<style>
  ul,
  h2,
  .none {
    padding-inline: var(--side);
  }
  .none,
  small {
    color: var(--ink-soft);
  }
  .how {
    max-width: 76ch;
    margin-top: 10px;
    margin-bottom: 14px;
    font-size: var(--size-small);
  }
  h2 {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-block: 26px 6px;
  }
  li {
    display: grid;
    grid-template-columns: 52px minmax(0, 1fr) auto auto;
    gap: 12px;
    align-items: center;
    padding-block: 7px;
  }
  span {
    display: grid;
    min-width: 0;
  }
  a:hover {
    text-decoration: underline;
  }
  .got {
    grid-template-columns: 52px minmax(0, 1fr) auto;
  }
  .got > span {
    opacity: 0.6;
  }
  .who {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    padding-bottom: 24px;
  }
  .who li {
    display: flex;
    gap: 0;
    padding: 0 0 0 14px;
    border-radius: 99px;
    background: var(--hover);
  }
  .name:hover {
    text-decoration: underline;
  }
</style>
