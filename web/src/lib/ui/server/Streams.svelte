<script lang="ts">
  // The program that fetches streams: how it is, and its own updates.
  import { api, type Schemas } from "../../api/client";
  import { must, mustBeDone } from "../../data";
  import { ago } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Load from "../Load.svelte";
  let it: Schemas["ExtractorAdmin"] | undefined = $state.raw();
  let picker: HTMLInputElement | undefined = $state();

  const load = async (): Promise<void> => { it = must(await api.GET("/api/admin/extractor")); };

  async function hold(on: boolean): Promise<void> {
    const reason = on ? await ask.name({ title: "Stop its updates?", text: "It keeps the version it has until you allow updates again.", action: "Stop updates", name: "" }) : undefined;
    if (on && reason === undefined) return;
    it = must(await api.POST("/api/admin/extractor/hold", { body: { hold: on, reason: reason === undefined || reason === "" ? null : reason } }));
  }

  async function check(): Promise<void> {
    mustBeDone(await api.POST("/api/admin/extractor/check"));
    notices.say("Looking for a new version");
  }

  async function upload(file: File | undefined): Promise<void> {
    if (file === undefined) return;
    if (file.size > 1024 * 1024) {
      notices.say("A cookies file may have 1 MB at most.");
      return;
    }
    it = must(await api.PUT("/api/admin/extractor/cookies", { body: "", bodySerializer: () => file, headers: { "Content-Type": "text/plain" } }));
    notices.say("Uploaded");
  }

  async function remove(): Promise<void> {
    it = must(await api.DELETE("/api/admin/extractor/cookies"));
  }

  function cookies(c: Schemas["YoutubeCookies"] | null | undefined): string {
    if (c === null || c === undefined) return "none";
    return c.accepted ? `uploaded ${ago(c.uploaded_at)}` : "YouTube no longer accepts them";
  }

  function health(e: Schemas["ExtractorStatusDto"]): string {
    switch (e.health.state) {
      case "ok": return "Works";
      case "degraded": return `Works with trouble: ${e.health.warnings.join("; ")}`;
      case "broken": return `Doesn't work: ${e.health.error}`;
    }
  }
</script>

<fieldset>
  <legend>Stream sources</legend>
  <Load {load}>
    {#if it !== undefined}
      {#if it.extractor === null || it.extractor === undefined}<p>This server has none set up.</p>
      {:else}<p>{health(it.extractor)}{#if typeof it.extractor.versions?.yt_dlp === "string"}<small> · yt-dlp {it.extractor.versions.yt_dlp}</small>{/if}</p>{/if}
      {#if it.hold !== null && it.hold !== undefined}<p class="wide"><small>Updates stopped by {it.hold.by}, {ago(it.hold.since)}{typeof it.hold.reason === "string" ? `: ${it.hold.reason}` : ""}</small></p>{/if}
      {#if it.updates}
        <button type="button" class="quiet small" onclick={() => { notices.attempt(check()); }}>Look for an update</button>
        {#if it.hold === null || it.hold === undefined}<button type="button" class="quiet small" onclick={() => { notices.attempt(hold(true)); }}>Stop updates…</button>
        {:else}<button type="button" class="quiet small" onclick={() => { notices.attempt(hold(false)); }}>Allow updates</button>{/if}
      {/if}
      {#if it.extractor !== null && it.extractor !== undefined}
        <p class="wide">YouTube cookies: {cookies(it.youtube_cookies)}<small class="under">Used only when YouTube refuses chorus. Use a spare account: YouTube can restrict it.</small></p>
        <button type="button" class="quiet small" onclick={() => { picker?.click(); }}>Upload…</button>
        <input type="file" accept=".txt,text/plain" hidden aria-label="YouTube cookies file" bind:this={picker} onchange={(e) => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; notices.attempt(upload(file)); }} />
        {#if it.youtube_cookies !== null && it.youtube_cookies !== undefined}<button type="button" class="quiet small" onclick={() => { notices.attempt(remove()); }}>Remove</button>{/if}
      {/if}
      {#if it.history.length > 0}
        <details><summary>Its updates</summary>
          <ul>{#each it.history as h, i (i)}<li><span class="what"><span>{h.detail}</span><small>{h.stage}{h.ok ? "" : ", failed"}, {ago(h.at)}</small></span></li>{/each}</ul>
        </details>
      {/if}
    {/if}
  </Load>
</fieldset>

<style>
  .wide,
  details {
    flex-basis: 100%;
  }
  .under {
    display: block;
  }
  summary {
    cursor: pointer;
  }
</style>
