<script lang="ts">
  // Where chorus keeps its own data: the database, and caches that can be emptied at any time.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count, size } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Load from "../Load.svelte";
  type Cache = Schemas["CacheUse"];
  const NAMES: Record<Schemas["CacheName"], [string, string]> = {
    streams: ["Played streams", "Songs played from the streaming services, so they start at once next time. Songs people keep aren't in it."],
    bought: ["Bought at Bandcamp", "Albums people bought there, in their full sound. They come while a bought song first plays."],
    transcodes: ["Converted songs", "Songs converted for an app's sound quality."],
    art: ["Pictures", "Covers and artist pictures, in the sizes the apps ask for."],
  };
  let it: Schemas["Storage"] | undefined = $state.raw();
  const load = async (): Promise<void> => { it = must(await api.GET("/api/admin/storage")); };

  async function empty(c: Cache): Promise<void> {
    const [name] = NAMES[c.name];
    if (!(await ask.sure({ title: `Empty “${name}”?`, text: `${size(c.bytes)} goes. It fills again as people play and browse.`, action: "Empty" }))) return;
    it = must(await api.POST("/api/admin/storage/{cache}/empty", { params: { path: { cache: c.name } } }));
    notices.say(`${name}: emptied`);
  }
</script>

<fieldset>
  <legend>Storage</legend>
  <Load {load}>
    {#if it !== undefined}
      <ul>
        <li><span class="what"><span>The database</span><small>Everything chorus knows: the library, people, playlists, history. Back it up with the server key.</small></span><b>{size(it.database_bytes)}</b></li>
        {#each it.caches as c (c.name)}
          <li>
            <span class="what"><span>{NAMES[c.name][0]}</span><small>{NAMES[c.name][1]}</small></span>
            {#if c.limit_bytes === null || c.limit_bytes === undefined}
              <small>not used on this server</small>
            {:else}
              <span class="use"><b>{size(c.bytes)}</b> <small>of {size(c.limit_bytes)} · {count(c.files, "file")}</small>
                <meter min="0" max={c.limit_bytes} value={c.bytes}></meter></span>
              <button type="button" class="quiet small" disabled={c.files === 0} onclick={() => { notices.attempt(empty(c)); }}>Empty</button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </Load>
</fieldset>

<style>
  .use {
    display: grid;
    min-width: 150px;
  }
  meter {
    width: 100%;
    height: 6px;
  }
</style>
