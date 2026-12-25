<script lang="ts">
  // The server's own settings. Each change is kept with when, and can be undone.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import Load from "../Load.svelte";
  import DownloadOptions from "./DownloadOptions.svelte";
  import PlaylistFiles from "./PlaylistFiles.svelte";
  type Options = Schemas["ServerSettingsDto"];
  type Key = Schemas["ServerSettingKey"];
  type Value = Schemas["SettingValue"];
  const NAMES: Record<Key, string> = {
    library_read_only: "Never write in the music folders", playlist_files: "Keep every playlist as a file too", playlist_import_at_scan: "Import playlist files with each scan", playlist_dir: "Folder for playlist files", stream_cache_gb: "Room for streamed songs, in GB (0: keep none)",
    transcode_cache_mib: "Room for converted songs, in MB", art_cache_mib: "Room for covers, in MB", scan_every_hours: "Scan the library every … hours (0: only when files change)",
    playlist_sync_secs: "Look at the playlist files every … seconds", outbox_interval_secs: "Send scrobbles every … seconds",
    download_dir: "Folder for downloaded songs", download_pattern: "Where each download goes", download_format: "Format for downloads", lyrics_lookup: "Look up lyrics the files don’t have", cover_lookup: "Look up covers that are missing", people_lookup: "Look up who played on the albums", magazine_lookup: "Read what music magazines praise", invidious_sites: "Invidious sites, in the order to ask them", path_rules: "Rules for where files belong", path_rule_sets: "Rules saved under a name",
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

  const lock = (o: Options, key: Key): string | undefined => o.locked?.find((l) => l.key === key)?.flag;
  const say = (v: Value): string => (v === true ? "on" : v === false ? "off" : v === null ? "unset" : Array.isArray(v) ? v.map((s) => s.name).join(", ") || "none" : String(v));
  const whole = (text: string): number => Math.max(0, Math.round(Number(text)));
</script>

{#snippet number(key: "stream_cache_gb" | "transcode_cache_mib" | "art_cache_mib" | "scan_every_hours" | "playlist_sync_secs" | "outbox_interval_secs", max: number, now: number | undefined)}
  {#if now !== undefined}<label class="choice">{NAMES[key]}<input class="field" type="number" min={key.endsWith("_secs") ? 1 : 0} {max} value={now} onchange={(e) => { notices.save(e.currentTarget, now, change({ [key]: whole(e.currentTarget.value) })); }} /></label>{/if}
{/snippet}
{#snippet turn(key: "library_read_only" | "playlist_files" | "playlist_import_at_scan" | "lyrics_lookup" | "cover_lookup" | "people_lookup" | "magazine_lookup", o: Options)}
  {@const flag = lock(o, key)}
  <label class="choice"><input type="checkbox" checked={o[key]} disabled={flag !== undefined} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, change({ [key]: e.currentTarget.checked })); }} /><span>{NAMES[key]}{#if flag !== undefined}<small> held by <code>{flag}</code></small>{/if}</span></label>
{/snippet}

<Load {load}>
  {#if page !== undefined}
    {@const o = page.settings}
    <fieldset>
      <legend>Files</legend>
      {@render turn("library_read_only", o)}
      {@render number("scan_every_hours", 8760, o.scan_every_hours)}
      {@render number("stream_cache_gb", 100000, o.stream_cache_gb)}
    </fieldset>
    <DownloadOptions {o} names={NAMES} {change} />
    <fieldset>
      <legend>When YouTube refuses the server</legend>
      <label class="choice sites">{NAMES.invidious_sites}
        <textarea class="field" rows="3" value={o.invidious_sites ?? ""} placeholder="https://invidious.example.org" autocomplete="off" spellcheck="false" autocapitalize="off" onchange={(e) => { const sites = e.currentTarget.value.trim(); notices.attempt(change({ invidious_sites: sites === "" ? null : sites })); }}></textarea></label>
      <small>One address per line. Invidious is another front page for YouTube that anybody can run; a site sees which songs are played or downloaded through it. Many public ones don’t let programs in. When none has the song, your YouTube cookies are used, if there are any.</small>
    </fieldset>
    <fieldset>
      <legend>Playlists</legend>
      {@render turn("playlist_files", o)}
      {@render turn("playlist_import_at_scan", o)}
      <label class="choice">{NAMES.playlist_dir}
        <input class="field" value={o.playlist_dir ?? ""} placeholder="Playlists, in each member’s own library" spellcheck="false" onchange={(e) => { const dir = e.currentTarget.value.trim(); notices.attempt(change({ playlist_dir: dir === "" ? null : dir })); }} /></label>
      <PlaylistFiles />
    </fieldset>
    <fieldset>
      <legend>Covers</legend>
      {@render turn("cover_lookup", o)}
      <small>At the Cover Art Archive, a free collection: for albums without one, new releases and suggestions. It is sent the album’s MusicBrainz id. For suggestions it doesn’t have, also at Deezer and Apple, which are sent the artist and the title. Suggestions get theirs when the day’s list is made.</small>
    </fieldset>
    <fieldset>
      <legend>Musicians</legend>
      {@render turn("people_lookup", o)}
      <small>Who played, produced and recorded each album and song, as Discogs says. Once a month the server reads their public file, some 11 GB, and keeps only what is about your albums. Nothing is sent.</small>
    </fieldset>
    <fieldset>
      <legend>Music magazines</legend>
      {@render turn("magazine_lookup", o)}
      <small>People choose magazines under Discover and see the albums these praise that fit what they play. The server reads the public list of each chosen magazine once a day. Nothing about anybody is sent.</small>
    </fieldset>
    <fieldset>
      <legend>Lyrics</legend>
      {@render turn("lyrics_lookup", o)}
      <small>At LRCLIB, a free collection: it is sent the artist, title, album and length of a song. When it has none, from the song’s page at Genius.</small>
    </fieldset>
    <fieldset>
      <details>
        <summary>Rarely changed <small>room for covers and converted songs, how often things are done</small></summary>
        {@render number("art_cache_mib", 100000000, o.art_cache_mib)}
        {@render number("transcode_cache_mib", 100000000, o.transcode_cache_mib)}
        {@render number("playlist_sync_secs", 86400, o.playlist_sync_secs)}
        {@render number("outbox_interval_secs", 3600, o.outbox_interval_secs)}
      </details>
    </fieldset>
    {#if page.history.length > 0}
      <fieldset>
        <details>
        <summary>What was changed <small>{count(page.history.length, "change")}, each can be undone</small></summary>
        <ul>
          {#each page.history.filter((h) => h.changes.length > 0) as h (h.id)}
            <li><span class="what">{#each h.changes as c (c.key)}<span>{NAMES[c.key]}: {say(c.before)} → {say(c.after)}</span>{/each}<small>{ago(h.at)}{h.undone ? ", undone" : ""}</small></span>
              {#if !h.undone}<button type="button" class="quiet small" onclick={() => { notices.attempt(undo(h.id)); }}>Undo</button>{/if}</li>
          {/each}
        </ul>
        </details>
      </fieldset>
    {/if}
  {/if}
</Load>

<style>
  .sites {
    display: grid;
    gap: 6px;
  }
</style>
