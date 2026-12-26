<script lang="ts">
  // Playlists from another service: its file is looked at, and one ticks those to bring in.
  import { Dialog } from "bits-ui";
  import { api, type Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { messageOf, must } from "../data";
  import { count } from "../format";
  import { notices } from "../notices.svelte";
  import { router } from "../router.svelte";
  import { bringing } from "./bringing.svelte";

  const FROM = [["spotify", "Spotify"], ["youtube", "YouTube"], ["others", "Others"]] as const;
  let from = $state<(typeof FROM)[number][0]>("spotify");
  let found = $state.raw<Schemas["ExportFound"]>();
  let ticked = $state<boolean[]>([]);
  let looking = $state(false);
  /** Of how many the first are here; `undefined`: none is on its way. */
  let done = $state<number>();
  let why = $state("");
  let link = $state("");
  /** What was chosen last, for the history in it. */
  let files: File[] = [];
  let heard = $state(false);
  let linked = $state(false);

  const chosen = $derived(ticked.flatMap((on, i) => (on ? [i] : [])));
  const songs = $derived(chosen.reduce((n, i) => n + (found?.playlists[i]?.songs ?? 0), 0));

  function again(): void {
    found = undefined;
    ticked = [];
    why = "";
  }

  function close(): void {
    bringing.open = false;
    // One that is still bringing goes on, and says so when it is over.
    if (done === undefined) again();
  }

  function form(): FormData {
    const all = new FormData();
    for (const f of files) all.append("file", f);
    return all;
  }

  async function look(some: FileList | null | undefined): Promise<void> {
    if (some === null || some === undefined || some.length === 0) return;
    files = [...some];
    linked = false;
    await show(async () => must(await api.POST("/api/playlists/exports", { body: { file: [] }, bodySerializer: form })));
  }

  async function show(ask: () => Promise<Schemas["ExportFound"]>): Promise<void> {
    again();
    looking = true;
    try {
      const all = await ask();
      if (all.playlists.length === 0 && (all.history ?? null) === null) why = "There is no playlist in that. Are you sure it is the right file?";
      else {
        found = all;
        heard = (all.history ?? null) !== null;
        ticked = all.playlists.map((p) => !p.there);
      }
    } catch (e) {
      why = messageOf(e);
    } finally {
      looking = false;
    }
  }

  async function bring(): Promise<void> {
    const of = found;
    if (of === undefined || (chosen.length === 0 && !heard)) return;
    const these = chosen;
    const made: Schemas["PlaylistDto"][] = [];
    why = "";
    done = 0;
    try {
      for (const playlist of these) {
        made.push(must(await api.POST("/api/playlists/exports/{id}", { params: { path: { id: of.id } }, body: { playlist } })));
        ticked[playlist] = false;
        done = made.length;
      }
      const format = of.history ?? null;
      if (heard && format !== null) {
        must(await api.POST("/api/imports", { params: { query: { format } }, body: { file: [] }, bodySerializer: form }));
        notices.say("Your listening history is being read. It appears under History within minutes.");
        heard = false;
      }
      const missing = made.reduce((n, p) => n + p.unresolved, 0);
      const [only] = made;
      if (made.length > 0) notices.say(`${made.length === 1 ? `“${only?.name ?? ""}” is` : `${count(made.length, "playlist")} are`} here.${missing > 0 ? ` ${count(missing, "song")} not in the library will be looked for, and stream.` : ""}`);
      again();
      bringing.open = false;
      router.go(made.length === 1 && only !== undefined ? { page: "playlist", id: only.id } : { page: "playlists" });
    } catch (e) {
      why = messageOf(e);
      bringing.open = true;
    } finally {
      done = undefined;
      changes.saw("playlists");
    }
  }
</script>

{#snippet page(to: string, name: string)}<a href={to} target="_blank" rel="noopener">{name}</a>{/snippet}

<Dialog.Root bind:open={() => bringing.open, (open) => { if (!open) close(); }}>
  <Dialog.Portal>
    <Dialog.Overlay class="palette-behind" />
    <Dialog.Content class="ask-dialog bring-dialog" aria-describedby={undefined}>
      <div class="all">
        <Dialog.Title level={2} class="bring-title">Import playlists</Dialog.Title>
        {#if found === undefined}
          <div class="from" role="radiogroup" aria-label="From">
            {#each FROM as [id, name] (id)}
              <label class:on={from === id}><input type="radio" name="bring-from" value={id} bind:group={from} />{name}</label>
            {/each}
          </div>
          {#if from === "spotify"}
            <p><b>The quick way:</b> sign in at {@render page("https://exportify.net/", "Exportify")}, press “Export All”, and choose the zip here.</p>
            <p class="soft">Or ask for “Account data” on {@render page("https://www.spotify.com/account/privacy/", "Spotify’s privacy page")}: it comes within days. The extended history has no playlists in it.</p>
          {:else if from === "youtube"}
            <ol class="steps">
              <li>On {@render page("https://takeout.google.com/", "Google Takeout")}, press “Deselect all” and tick only <b>YouTube and YouTube Music</b>.</li>
              <li>Under “All YouTube data included”, leave only <b>history</b> and <b>playlists</b> ticked. Leave <b>videos</b> off: your own videos can make it many gigabytes.</li>
              <li>Under “Multiple formats”, change the history from HTML to <b>JSON</b>. It is the surest to read.</li>
              <li>Create the export, and choose its zip here as it is.</li>
            </ol>
            <p class="soft">Google names no songs in it, only videos: their names appear here one by one.</p>
            <form class="link" onsubmit={(e) => { e.preventDefault(); linked = true; void show(async () => must(await api.POST("/api/playlists/exports/link", { body: { link } }))); }}>
              <input class="field" type="url" aria-label="Link of a playlist" placeholder="Or the link of a public or unlisted playlist" autocomplete="off" bind:value={link} />
              <button type="submit" class="quiet" disabled={looking || link.trim() === ""}>Look</button>
            </form>
          {:else}
            <p>A playlist file (<code>.m3u8</code>, <code>.xspf</code>, <code>.jspf</code>), or the <code>.csv</code> of a converter such as {@render page("https://www.tunemymusic.com/", "TuneMyMusic")} or {@render page("https://soundiiz.com/", "Soundiiz")}, for Apple Music, Deezer, Tidal and others.</p>
          {/if}
          <label class="go file" class:busy={looking}>{looking ? "Reading it…" : "Choose the file"}
            <input type="file" multiple accept=".zip,.csv,.json,.m3u,.m3u8,.xspf,.jspf" disabled={looking} onchange={(e) => { void look(e.currentTarget.files); e.currentTarget.value = ""; }} />
          </label>
        {:else}
          {#if from === "youtube" && !linked && (found.history ?? null) === null}
            <p class="soft">There is no listening history in it. To bring that too, make the export again with <b>history</b> ticked, as <b>JSON</b>.</p>
          {/if}
          {#if (found.history ?? null) !== null}
            <label class="row every"><input type="checkbox" bind:checked={heard} disabled={done !== undefined} />Your listening history in it too<small>For your statistics and suggestions. Nothing is added twice.</small></label>
          {/if}
          {#if found.playlists.length > 0}<label class="row every"><input type="checkbox" checked={chosen.length === ticked.length} indeterminate={chosen.length > 0 && chosen.length < ticked.length} disabled={done !== undefined} onchange={(e) => { ticked = ticked.map(() => e.currentTarget.checked); }} />All {count(found.playlists.length, "playlist")}</label>{/if}
          <ul>
            {#each found.playlists as p, i (i)}
              <li><label class="row"><input type="checkbox" bind:checked={ticked[i]} disabled={done !== undefined} /><span class="cut">{p.name}</span><small>{p.there ? "You have one called so · " : ""}{count(p.songs, "song")}</small></label></li>
            {/each}
          </ul>
          <div class="ends">
            <button type="button" class="quiet" disabled={done !== undefined} onclick={again}>Another file</button>
            <button type="button" class="go" disabled={(chosen.length === 0 && !heard) || done !== undefined} onclick={() => { void bring(); }}>
              {done !== undefined ? `Importing… ${String(done)} done` : chosen.length === 0 && heard ? "Import the history" : `Import ${count(chosen.length, "playlist")} (${count(songs, "song")})`}
            </button>
          </div>
        {/if}
        {#if why !== ""}<p class="why" role="alert">{why}</p>{/if}
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  :global(.bring-dialog) {
    top: 12vh;
  }
  .all {
    display: grid;
    gap: 14px;
    padding: 20px;
  }
  :global(.bring-title) {
    font-size: 18px;
    font-weight: 700;
  }
  p {
    margin: 0;
  }
  .steps {
    display: grid;
    gap: 6px;
    margin: 0;
    padding-inline-start: 22px;
    list-style: decimal;
  }
  a {
    text-decoration: underline;
  }
  .soft,
  small {
    color: var(--ink-soft);
  }
  .from {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .from label {
    padding: 6px 14px;
    border: 1px solid var(--line);
    border-radius: 999px;
    cursor: pointer;
  }
  .from label.on {
    border-color: currentColor;
    font-weight: 600;
  }
  .from label:focus-within,
  .file:focus-within {
    outline: 2px solid currentColor;
    outline-offset: 2px;
  }
  .from input,
  .file input {
    position: absolute;
    opacity: 0;
    width: 1px;
    height: 1px;
  }
  .file {
    justify-self: start;
    cursor: pointer;
  }
  .link {
    display: flex;
    gap: 10px;
  }
  .link .field {
    flex: 1;
    min-width: 0;
  }
  .busy {
    opacity: 0.6;
  }
  ul {
    overflow: auto;
    max-height: min(420px, 50vh);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .row {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 8px 0;
    cursor: pointer;
  }
  .row .cut {
    flex: 1;
    min-width: 0;
  }
  .every {
    border-bottom: 1px solid var(--line);
    font-weight: 600;
  }
  .ends {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    justify-content: flex-end;
  }
  .why {
    font-weight: 600;
  }
</style>
