<script lang="ts">
  // The server's own settings. Each change is kept with when, and can be undone.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import Load from "../Load.svelte";
  type Options = Schemas["ServerSettingsDto"];
  type Key = Schemas["ServerSettingKey"];
  type Value = Schemas["SettingValue"];
  const NAMES: Record<Key, string> = {
    library_read_only: "Never write in the music folders", playlist_import_at_scan: "Import playlist files with each scan", playlist_dir: "Folder for playlist files", stream_cache_gb: "GB kept of songs you streamed (0: none)",
    playlist_sync_secs: "Seconds between playlist file checks", outbox_interval_secs: "Seconds between scrobble deliveries",
  };
  let page: Schemas["ServerSettingsPage"] | undefined = $state.raw();

  const load = async (): Promise<void> => { page = must(await api.GET("/api/admin/settings")); };

  async function change(body: Schemas["ServerSettingsPatch"]): Promise<void> {
    try {
      page = must(await api.PATCH("/api/admin/settings", { body }));
    } catch (e) {
      // The boxes go back to what the server holds.
      await load();
      throw e;
    }
  }

  async function undo(id: Schemas["EventUid"]): Promise<void> {
    page = must(await api.POST("/api/admin/settings/history/{id}/undo", { params: { path: { id } } }));
  }

  let dir = $state("");
  async function bring(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const r = must(await api.POST("/api/admin/playlists/imports", { body: { dir: dir.trim() } }));
    changes.saw("playlists");
    notices.say(`${count(r.created, "playlist")} brought in, ${r.refreshed.toLocaleString()} brought up to date`);
    dir = "";
  }

  async function sync(): Promise<void> {
    const r = must(await api.POST("/api/admin/playlist-files/sync"));
    notices.say(`${count(r.written, "playlist file")} written, ${count(r.edits_read, "change")} read`);
  }

  const lock = (o: Options, key: Key): string | undefined => o.locked?.find((l) => l.key === key)?.flag;
  const say = (v: Value): string => (v === true ? "on" : v === false ? "off" : v === null ? "unset" : String(v));
  const whole = (text: string): number => Math.max(0, Math.round(Number(text)));
</script>

<fieldset>
  <legend>Server</legend>
  <Load {load}>
    {#if page !== undefined}
      {@const o = page.settings}
      {#each ["library_read_only", "playlist_import_at_scan"] as const as key (key)}
        {@const flag = lock(o, key)}
        <label class="choice wide"><input type="checkbox" checked={o[key]} disabled={flag !== undefined} onchange={(e) => { notices.attempt(change({ [key]: e.currentTarget.checked })); }} />{NAMES[key]}{#if flag !== undefined}<small>held by <code>{flag}</code></small>{/if}</label>
      {/each}
      <label class="wide">{NAMES.playlist_dir}
        <input class="field" value={o.playlist_dir ?? ""} placeholder="Playlists, in the first music folder" spellcheck="false" onchange={(e) => { const dir = e.currentTarget.value.trim(); notices.attempt(change({ playlist_dir: dir === "" ? null : dir })); }} /></label>
      {#each [["stream_cache_gb", 100000], ["playlist_sync_secs", 86400], ["outbox_interval_secs", 3600]] as const as [key, max] (key)}
        <label class="wide">{NAMES[key]}<input class="field number" type="number" min={key === "outbox_interval_secs" ? 1 : 0} {max} value={o[key]} onchange={(e) => { notices.attempt(change({ [key]: whole(e.currentTarget.value) })); }} /></label>
      {/each}
      <button type="button" class="quiet" onclick={() => { notices.attempt(sync()); }}>Check the playlist files now</button>
      <form onsubmit={(e) => { notices.attempt(bring(e)); }}>
        <input class="field" aria-label="A folder of playlists on the server" placeholder="Bring in a folder of playlists" spellcheck="false" bind:value={dir} />
        <button type="submit" class="quiet" disabled={dir.trim() === ""}>Bring in</button>
      </form>
      {#if page.history.length > 0}
        <details>
          <summary>What was changed</summary>
          <ul>
            {#each page.history.filter((h) => h.changes.length > 0) as h (h.id)}
              <li><span class="what">{#each h.changes as c (c.key)}<span>{NAMES[c.key]}: {say(c.before)} → {say(c.after)}</span>{/each}<small>{ago(h.at)}{h.undone ? ", undone" : ""}</small></span>
                {#if !h.undone}<button type="button" class="quiet small" onclick={() => { notices.attempt(undo(h.id)); }}>Undo</button>{/if}</li>
            {/each}
          </ul>
        </details>
      {/if}
    {/if}
  </Load>
</fieldset>

<style>
  .wide {
    display: flex;
    flex: 1 1 100%;
    flex-wrap: wrap;
    gap: 8px 12px;
    align-items: center;
  }
  .wide .field {
    flex: 1 1 220px;
    max-width: 460px;
  }
  .wide .number {
    flex: 0 0 120px;
  }
  details {
    flex-basis: 100%;
  }
  summary {
    cursor: pointer;
  }
</style>
