<script lang="ts">
  // The program that fetches streams: how it is, and its own updates.
  import { api, type Schemas } from "../../api/client";
  import { cookieFile } from "../../cookies";
  import { must, mustBeDone } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Load from "../Load.svelte";
  let it: Schemas["ExtractorAdmin"] | undefined = $state.raw();
  let picker: HTMLInputElement | undefined = $state();
  let pasting = $state(false);
  let pasted = $state("");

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
    await put(file);
  }

  async function paste(): Promise<void> {
    const file = cookieFile(pasted, Date.now());
    if (file === undefined) {
      notices.say("There are no cookies of somebody signed in to YouTube in that.");
      return;
    }
    await put(file);
    pasted = "";
    pasting = false;
  }

  async function put(file: File | string): Promise<void> {
    it = must(await api.PUT("/api/admin/extractor/cookies", { body: "", bodySerializer: () => file, headers: { "Content-Type": "text/plain" } }));
    notices.say(tried(it.youtube_cookies));
  }

  async function remove(): Promise<void> {
    it = must(await api.DELETE("/api/admin/extractor/cookies"));
  }

  function cookies(c: Schemas["YoutubeCookies"] | null | undefined): string {
    if (c === null || c === undefined) return "none";
    return c.accepted ? `uploaded ${ago(c.uploaded_at)}` : "YouTube no longer accepts them";
  }

  /** What the server's try of them right after the upload says. */
  function tried(c: Schemas["YoutubeCookies"] | null | undefined): string {
    if (c?.accepted === false) return "YouTube doesn't accept these cookies. Export new ones from a private window.";
    if ((c?.used ?? 0) === 0) return "Uploaded, but they couldn't be tried yet";
    return (c?.failed ?? 0) === 0 ? "Uploaded: YouTube accepts them" : "Uploaded, but YouTube didn't play a song with them";
  }

  function uses(c: Schemas["YoutubeCookies"]): string {
    const used = c.used ?? 0;
    if (used === 0) return "Not needed yet.";
    const failed = c.failed ?? 0;
    const last = c.last_used_at === null || c.last_used_at === undefined ? "" : `, last ${ago(c.last_used_at)}`;
    return `Asked with them ${count(used, "time")}${last}: ${failed === 0 ? "all worked" : `${count(failed, "time")} it failed`}.`;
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
        <p class="wide">YouTube cookies: {cookies(it.youtube_cookies)}{#if it.youtube_cookies !== null && it.youtube_cookies !== undefined}<small class="under">{uses(it.youtube_cookies)}</small>{#if it.youtube_cookies.everyday}<small class="under">They come from a browser you use every day, which renews its cookies: these stop working soon. Export them from a private window, and close it without signing out.</small>{/if}{/if}<small class="under">Used only when YouTube refuses chorus. Use a spare account: YouTube can restrict it.</small></p>
        <button type="button" class="quiet small" onclick={() => { picker?.click(); }}>Upload…</button>
        <button type="button" class="quiet small" aria-expanded={pasting} onclick={() => { pasting = !pasting; pasted = ""; }}>Paste…</button>
        <input type="file" accept=".txt,text/plain" hidden aria-label="YouTube cookies file" bind:this={picker} onchange={(e) => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; notices.attempt(upload(file)); }} />
        {#if it.youtube_cookies !== null && it.youtube_cookies !== undefined}<button type="button" class="quiet small" onclick={() => { notices.attempt(remove()); }}>Remove</button>{/if}
        {#if (it.youtube_cookies?.failures ?? []).length > 0}
          <details><summary>Why the last ones failed</summary>
            <ul>{#each it.youtube_cookies?.failures ?? [] as f, i (i)}<li><span class="what"><span>{f.why}</span><small>{ago(f.at)}</small></span></li>{/each}</ul>
          </details>
        {/if}
        {#if pasting}
          <form class="wide" onsubmit={(e) => { notices.submit(e, () => paste()); }}>
            <ol>
              <li>Open a private window on a computer and sign in to <a href="https://www.youtube.com" target="_blank" rel="noopener">youtube.com</a> with the spare account.</li>
              <li>Press F12, open <b>Network</b>, and reload the page.</li>
              <li>Right-click the first line, <b>www.youtube.com</b>, and choose <b>Copy</b>, <b>Copy as cURL</b>. Paste it here.</li>
              <li>Close that window without signing out.</li>
            </ol>
            <textarea class="field" rows="4" aria-label="YouTube cookies" placeholder="The copied request, or the text of a cookies.txt" autocomplete="off" spellcheck="false" autocapitalize="off" bind:value={pasted}></textarea>
            <button type="submit" class="go" disabled={pasted.trim() === ""}>Use these</button>
          </form>
        {/if}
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
