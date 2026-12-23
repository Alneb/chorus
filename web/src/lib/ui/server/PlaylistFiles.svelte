<script lang="ts">
  // Playlists as files on the server: a folder of them brought in, and the kept files checked now.
  import { api } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";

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
</script>

<form onsubmit={(e) => { notices.attempt(bring(e)); }}>
  <input class="field" aria-label="A folder of playlists on the server" placeholder="Bring in a folder of playlists" spellcheck="false" bind:value={dir} />
  <button type="submit" class="quiet" disabled={dir.trim() === ""}>Bring in</button>
</form>
<button type="button" class="quiet" onclick={() => { notices.attempt(sync()); }}>Check the playlist files now</button>
