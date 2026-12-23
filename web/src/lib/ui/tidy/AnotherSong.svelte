<script lang="ts">
  // A file or stream that plays another song than the one it was filed under: what song is it?
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { notices } from "../../notices.svelte";
  import { credits } from "../../tidy";
  const { song, copy, artist, done }: { song: Schemas["RecordingUid"]; copy: Schemas["CopyUid"]; artist: string; done: (made: Schemas["RecordingUid"]) => void } = $props();
  let title = $state("");
  let by = $state("");

  async function split(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const made = must(await api.POST("/api/library/recordings/{id}/copies/split", { params: { path: { id: song } }, body: { copies: [copy], title: title.trim(), artists: credits(by) } }));
    done(made.id);
  }
</script>

<form onsubmit={(e) => { notices.attempt(split(e)); }}>
  <label><small>What it plays</small><input class="field" required placeholder="Title" bind:value={title} /></label>
  <label><small>By</small><input class="field" placeholder={artist} title="Several artists: One; another" bind:value={by} /></label>
  <button type="submit" class="go" disabled={title.trim() === ""}>Make it that song</button>
  <small>Its listens go along; loves and stars stay here. You can take it back under Changes.</small>
</form>

<style>
  form {
    display: flex;
    flex: 1 1 100%;
    flex-wrap: wrap;
    gap: 18px 22px;
    align-items: end;
    padding: 14px 0 18px;
  }
  label {
    display: grid;
    flex: 1 1 260px;
    gap: 8px;
  }
</style>
