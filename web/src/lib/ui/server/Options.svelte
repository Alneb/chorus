<script lang="ts">
  // The server's own settings. Each change is kept with when, and can be undone.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must } from "../../data";
  import { FORMAT_ORDER, formatOf } from "../../downloads";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { href } from "../../router.svelte";
  import Load from "../Load.svelte";
  type Options = Schemas["ServerSettingsDto"];
  type Key = Schemas["ServerSettingKey"];
  type Value = Schemas["SettingValue"];
  const NAMES: Record<Key, string> = {
    library_read_only: "Never write in the music folders", playlist_files: "Keep every playlist as a file too", playlist_import_at_scan: "Import playlist files with each scan", playlist_dir: "Folder for playlist files", stream_cache_gb: "GB kept of songs you streamed (0: none)",
    transcode_cache_mib: "MiB kept of converted songs", art_cache_mib: "MiB kept of covers", scan_every_hours: "Hours between scans of the library (0: only when files change)",
    playlist_sync_secs: "Seconds between playlist file checks", outbox_interval_secs: "Seconds between scrobble deliveries",
    download_dir: "Folder for downloaded songs", download_pattern: "Where each download goes", download_format: "Format for downloads", lyrics_lookup: "Look up lyrics the files don’t have", path_rules: "Rules for where files belong",
  };
  let page: Schemas["ServerSettingsPage"] | undefined = $state.raw();
  let patternDraft: string | null = $state(null);
  let preview: Schemas["PatternPreview"] | undefined = $state.raw();

  async function look(pattern: string, format: Schemas["DownloadFormat"]): Promise<void> {
    try {
      preview = must(await api.POST("/api/downloads/preview", { body: { pattern, format } }));
    } catch {
      preview = undefined;
    }
  }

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

  const patternText = $derived(patternDraft ?? page?.settings.download_pattern ?? "");
  const formatChoice = (v: string): Schemas["DownloadFormat"] => FORMAT_ORDER.find((f) => f === v) ?? "original";
  $effect(() => {
    if (page === undefined) return;
    const fallback = page.settings.download_pattern_default ?? page.settings.download_pattern ?? "";
    const pattern = patternText.trim() === "" ? fallback : patternText.trim();
    const format = page.settings.download_format ?? "original";
    const timer = setTimeout(() => { look(pattern, format).catch(() => undefined); }, 250);
    return () => { clearTimeout(timer); };
  });
</script>

{#snippet number(key: "stream_cache_gb" | "transcode_cache_mib" | "art_cache_mib" | "scan_every_hours" | "playlist_sync_secs" | "outbox_interval_secs", max: number, now: number | undefined)}
  <label class="choice">{NAMES[key]}<input class="field" type="number" min={key.endsWith("_secs") ? 1 : 0} {max} value={now} onchange={(e) => { notices.attempt(change({ [key]: whole(e.currentTarget.value) })); }} /></label>
{/snippet}
{#snippet turn(key: "library_read_only" | "playlist_files" | "playlist_import_at_scan" | "lyrics_lookup", o: Options)}
  {@const flag = lock(o, key)}
  <label class="choice"><input type="checkbox" checked={o[key]} disabled={flag !== undefined} onchange={(e) => { notices.attempt(change({ [key]: e.currentTarget.checked })); }} /><span>{NAMES[key]}{#if flag !== undefined}<small> held by <code>{flag}</code></small>{/if}</span></label>
{/snippet}

<Load {load}>
  {#if page !== undefined}
    {@const o = page.settings}
    <fieldset>
      <legend>Files</legend>
      {@render turn("library_read_only", o)}
      {@render number("scan_every_hours", 8760, o.scan_every_hours)}
      {@render number("stream_cache_gb", 100000, o.stream_cache_gb)}
      {@render number("transcode_cache_mib", 100000000, o.transcode_cache_mib)}
      {@render number("art_cache_mib", 100000000, o.art_cache_mib)}
    </fieldset>
    <fieldset>
      <legend>Downloads</legend>
      <label class="choice">{NAMES.download_dir}
        <input class="field" value={o.download_dir ?? ""} placeholder="The first music folder" spellcheck="false" onchange={(e) => { const dir = e.currentTarget.value.trim(); notices.attempt(change({ download_dir: dir === "" ? null : dir })); }} /></label>
      <label class="choice">{NAMES.download_pattern}
        <input class="field" value={patternText} placeholder={o.download_pattern_default} spellcheck="false" oninput={(e) => { patternDraft = e.currentTarget.value; }} onchange={(e) => { const pattern = e.currentTarget.value.trim(); notices.attempt(change({ download_pattern: pattern === "" ? null : pattern }).then(() => { patternDraft = null; })); }} /></label>
      {#if preview !== undefined}
        <p role="status">
          {#if preview.problem !== null && preview.problem !== undefined}<span class="problem">{preview.problem}</span>
          {:else if preview.example !== null && preview.example !== undefined}<small>Example: <code>{preview.folder !== null && preview.folder !== undefined ? `${preview.folder}/${preview.example}` : preview.example}</code></small>{/if}
        </p>
      {/if}
      <details>
        <summary>What the pattern can say</summary>
        <small class="hint"><code>{"{source}"}</code>, <code>{"{albumartist}"}</code>, <code>{"{artist}"}</code>, <code>{"{album}"}</code>, <code>{"{year}"}</code>, <code>{"{disc}"}</code>, <code>{"{track}"}</code>, <code>{"{title}"}</code>, <code>{"{genre}"}</code>. <code>[…]</code> is left out when empty; a number can pad as <code>{"{track:02}"}</code>.</small>
      </details>
      <label class="choice">{NAMES.download_format}
        <select class="field" value={o.download_format ?? "original"} onchange={(e) => { notices.attempt(change({ download_format: formatChoice(e.currentTarget.value) })); }}>
          {#each FORMAT_ORDER as f (f)}<option value={f}>{formatOf(f).name}</option>{/each}
        </select></label>
      <small>{formatOf(o.download_format).cost} <a href={href({ page: "downloads" })}>See the Downloads page</a>.</small>
    </fieldset>
    <fieldset>
      <legend>Playlists</legend>
      {@render turn("playlist_files", o)}
      {@render turn("playlist_import_at_scan", o)}
      <label class="choice">{NAMES.playlist_dir}
        <input class="field" value={o.playlist_dir ?? ""} placeholder="Playlists, in the first music folder" spellcheck="false" onchange={(e) => { const dir = e.currentTarget.value.trim(); notices.attempt(change({ playlist_dir: dir === "" ? null : dir })); }} /></label>
      {@render number("playlist_sync_secs", 86400, o.playlist_sync_secs)}
      <form onsubmit={(e) => { notices.attempt(bring(e)); }}>
        <input class="field" aria-label="A folder of playlists on the server" placeholder="Bring in a folder of playlists" spellcheck="false" bind:value={dir} />
        <button type="submit" class="quiet" disabled={dir.trim() === ""}>Bring in</button>
      </form>
      <button type="button" class="quiet" onclick={() => { notices.attempt(sync()); }}>Check the playlist files now</button>
    </fieldset>
    <fieldset>
      <legend>Scrobbles</legend>
      {@render number("outbox_interval_secs", 3600, o.outbox_interval_secs)}
    </fieldset>
    <fieldset>
      <legend>Lyrics</legend>
      {@render turn("lyrics_lookup", o)}
      <small>At LRCLIB, a free collection: it is sent the artist, title, album and length of a song.</small>
    </fieldset>
    {#if page.history.length > 0}
      <fieldset>
        <legend>What was changed</legend>
        <ul>
          {#each page.history.filter((h) => h.changes.length > 0) as h (h.id)}
            <li><span class="what">{#each h.changes as c (c.key)}<span>{NAMES[c.key]}: {say(c.before)} → {say(c.after)}</span>{/each}<small>{ago(h.at)}{h.undone ? ", undone" : ""}</small></span>
              {#if !h.undone}<button type="button" class="quiet small" onclick={() => { notices.attempt(undo(h.id)); }}>Undo</button>{/if}</li>
          {/each}
        </ul>
      </fieldset>
    {/if}
  {/if}
</Load>

<style>
  .hint {
    color: var(--ink-soft);
    line-height: 1.4;
  }
  .problem {
    color: var(--accent);
  }
</style>
