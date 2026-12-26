<script lang="ts">
  // Where listens are sent, and bringing in a history from elsewhere.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must, mustBeDone } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { saveFrom } from "../../saveFrom";
  import { ask } from "../ask.svelte";
  import Icon from "../Icon.svelte";
  import Load from "../Load.svelte";
  import { menu } from "../menu.svelte";
  import Bandcamp from "./Bandcamp.svelte";
  import ExportSteps from "./ExportSteps.svelte";
  type Account = Schemas["SinkDto"];
  type Import = Schemas["ImportStatus"];
  type Format = Schemas["ImportFormat"];
  const NAMES: Record<Account["protocol"], string> = { listenbrainz: "ListenBrainz", lastfm: "Last.fm" };
  const FORMATS: [Format, string][] = [["spotify", "Spotify"], ["youtube_music", "YouTube Music"], ["listenbrainz", "ListenBrainz"], ["lastfm", "Last.fm"], ["maloja", "Maloja"]];

  const { admin }: { admin: boolean } = $props();

  let all: Schemas["SinkList"] | undefined = $state.raw();
  let token = $state("");
  let url = $state("");
  let appKey = $state("");
  let appSecret = $state("");
  let opened: string | undefined = $state();
  let imports: Import[] = $state.raw([]);
  let format: Format = $state("spotify");
  let files: FileList | undefined = $state();
  let sending = $state(false);

  const load = async (): Promise<void> => {
    all = must(await api.GET("/api/sinks"));
    imports = must(await api.GET("/api/imports"));
  };

  function waiting(a: Account): string {
    const of = (state: Schemas["DeliveryState"]): number => a.listens.filter((s) => s.state === state).reduce((n, s) => n + s.count, 0);
    return [
      a.state === "needs_auth" ? "wants a new sign-in" : a.enabled ? "on" : "off",
      of("sent") > 0 ? `${count(of("sent"), "listen")} sent` : "",
      of("pending") + of("held") > 0 ? `${count(of("pending") + of("held"), "listen")} waiting` : "",
      of("failed") > 0 ? `${count(of("failed"), "listen")} refused` : "",
      a.last_ok_at === null || a.last_ok_at === undefined ? "" : `last sent ${ago(a.last_ok_at)}`,
    ].filter((x) => x !== "").join(" · ");
  }

  const at = (a: Account): { params: { path: { account: Account["id"] } } } => ({ params: { path: { account: a.id } } });

  async function turn(a: Account): Promise<void> {
    must(a.enabled ? await api.POST("/api/sinks/{account}/disable", at(a)) : await api.POST("/api/sinks/{account}/enable", at(a)));
    await load();
  }

  async function again(a: Account): Promise<void> {
    const { due } = must(await api.POST("/api/sinks/{account}/retry", at(a)));
    notices.say(due === 0 ? "Nothing was waiting." : `Sending ${count(due, "listen")} again.`);
  }

  async function takeAlong(): Promise<void> {
    // Asked first: a download that fails says nothing of why.
    const { response } = await api.GET("/api/data", { parseAs: "stream" });
    await response.body?.cancel().catch(() => undefined);
    if (response.ok) saveFrom(response.url);
    else notices.say("The server can't send it now.");
  }

  /** Send the past there: `n` listens, those that came from that very service among them only when asked for. */
  async function sendPast(a: Account, n: number, back: boolean): Promise<void> {
    const service = NAMES[a.protocol];
    const text = back
      ? `${a.account_name} has no listens at ${service}. These were imported from there once, and go back now.`
      : `They go to ${a.account_name}, the newest first. What you play meanwhile still goes at once. What came from ${service} stays out: it is there already.`;
    if (!(await ask.sure({ title: `Send ${count(n, "listen")} to ${service}?`, text, action: "Send them" }))) return;
    const { queued, minutes } = must(await api.POST("/api/sinks/{account}/past", { params: { ...at(a).params, query: { from_there: back } } }));
    notices.say(queued === 0 ? "All of them are there already, or on their way." : `${count(queued, "listen")} on the way. It takes about ${count(minutes, "minute")}.`);
    await load();
  }

  /** What is seldom done, away from what is pressed often. The past is offered only when there is some to send. */
  async function more(e: MouseEvent, a: Account): Promise<void> {
    const place = menu.place(e);
    const past = a.protocol === "listenbrainz" ? (await api.GET("/api/sinks/{account}/past", at(a))).data : undefined;
    const { listens, from_there: back } = past ?? { listens: 0, from_there: 0 };
    menu.show(place, [
      ...(listens > 0 ? [{ label: "Send past listens…", note: `${count(listens, "listen")} it doesn’t have from here`, act: () => { notices.attempt(sendPast(a, listens, false)); } }] : []),
      ...(back > 0 ? [{ label: "Fill the empty account…", note: `${count(listens + back, "listen")}, also those that came from there`, act: () => { notices.attempt(sendPast(a, listens + back, true)); } }] : []),
      { label: "Disconnect…", split: listens + back > 0, act: () => { notices.attempt(remove(a)); } },
    ], a.account_name);
  }

  async function remove(a: Account): Promise<void> {
    const text = `Listens are no longer sent to ${a.account_name}. What it already has stays there, and your history stays here.`;
    if (!(await ask.sure({ title: `Disconnect ${NAMES[a.protocol]}?`, text, action: "Disconnect" }))) return;
    mustBeDone(await api.DELETE("/api/sinks/{account}", at(a)));
    await load();
  }

  async function addToken(): Promise<void> {
    const server = url.trim();
    must(await api.PUT("/api/sinks/listenbrainz/token", { body: { token: token.trim(), url: server === "" ? null : server } }));
    token = url = "";
    await load();
  }

  async function lastfm(): Promise<void> {
    const begun = must(await api.POST("/api/sinks/lastfm/start", { body: {} }));
    opened = begun.token;
    window.open(begun.url, "_blank", "noopener");
  }

  async function setApp(): Promise<void> {
    mustBeDone(await api.PUT("/api/admin/lastfm", { body: { api_key: appKey.trim(), shared_secret: appSecret.trim() } }));
    appKey = appSecret = "";
    await load();
  }

  async function finish(of: string): Promise<void> {
    must(await api.POST("/api/sinks/lastfm/finish", { body: { token: of } }));
    opened = undefined;
    await load();
  }

  /** The server reads the files after the answer; its progress is asked for until it is done. */
  async function bring(): Promise<void> {
    if (files === undefined) return;
    const form = new FormData();
    for (const f of files) form.append("file", f);
    sending = true;
    try {
      const job = must(await api.POST("/api/imports", { params: { query: { format } }, body: { file: [] }, bodySerializer: () => form }));
      files = undefined;
      let now = job;
      while (now.state === "running") {
        imports = [now, ...imports.filter((i) => i.id !== job.id)];
        await new Promise((r) => setTimeout(r, 1500));
        now = must(await api.GET("/api/imports/{id}", { params: { path: { id: job.id } } }));
      }
      await load();
      changes.saw("history");
    } finally {
      sending = false;
    }
  }

  function told(i: Import): string {
    if (i.state === "failed") return i.error ?? "It failed.";
    const sum = (of: (r: Schemas["ImportFileReport"]) => number): number => i.reports.reduce((n, r) => n + of(r), 0);
    const ignored = i.reports.filter((r) => r.ignored).length;
    return [
      i.state === "running" ? `reading, ${count(i.reports.length, "file")} of ${String(i.files)} done` : "",
      count(sum((r) => r.stored), "new listen"),
      sum((r) => r.already_there) > 0 ? `${sum((r) => r.already_there).toLocaleString()} already here` : "",
      sum((r) => r.deleted_before ?? 0) > 0 ? `${sum((r) => r.deleted_before ?? 0).toLocaleString()} you had deleted` : "",
      sum((r) => r.not_listens) > 0 ? `${sum((r) => r.not_listens).toLocaleString()} played too little` : "",
      ignored > 0 ? `${count(ignored, "file")} of another kind` : "",
    ].filter((x) => x !== "").join(" · ");
  }
</script>

{#snippet accounts(of: Account["protocol"])}
  {@const mine = all?.accounts.filter((a) => a.protocol === of) ?? []}
  {#if mine.length > 0}
    <ul>
      {#each mine as a (a.id)}
        <li>
          <span class="what"><b class="cut">{a.account_name}</b><small>{waiting(a)}</small>{#if a.last_error !== null && a.last_error !== undefined}<small class="cut">{a.last_error.text}</small>{/if}</span>
          <button type="button" class="quiet small" onclick={() => { notices.attempt(turn(a)); }}>{a.enabled ? "Pause" : "Turn on"}</button>
          <button type="button" class="quiet small" onclick={() => { notices.attempt(again(a)); }}>Send again</button>
          <button type="button" class="quiet small" aria-label="More about {a.account_name}" title="More" aria-haspopup="menu" onclick={(e) => { notices.attempt(more(e, a)); }}><Icon name="more" size={17} /></button>
        </li>
      {/each}
    </ul>
  {:else}<p>Not connected. Your listens stay on this server.</p>{/if}
{/snippet}

{#snippet byToken()}
  <p>Copy your token from <a href="https://listenbrainz.org/settings/" target="_blank" rel="noopener">your ListenBrainz settings page</a>.</p>
  <form onsubmit={(e) => { notices.submit(e, () => addToken()); }}>
    <input class="field" type="password" aria-label="ListenBrainz token" placeholder="ListenBrainz token" autocomplete="off" bind:value={token} />
    <button type="submit" class="quiet" disabled={token.trim() === ""}>Connect</button>
    <details><summary>It is another server than listenbrainz.org</summary><input class="field" type="url" aria-label="Address of the server" placeholder="https://" bind:value={url} /></details>
  </form>
{/snippet}

<Load {load}>
  <fieldset>
    <legend>Last.fm</legend>
    {@render accounts("lastfm")}
    {#if all?.lastfm_available === true}
      {#if opened !== undefined}
        {@const of = opened}
        <p>Allow it on the page that opened, then:</p>
        <button type="button" class="go" onclick={() => { notices.attempt(finish(of)); }}>I allowed it</button>
      {:else}
        <button type="button" class={all.accounts.some((a) => a.protocol === "lastfm") ? "quiet" : "go"} onclick={() => { notices.attempt(lastfm()); }}>{all.accounts.some((a) => a.protocol === "lastfm") ? "Connect another account" : "Connect Last.fm"}</button>
      {/if}
    {:else if all !== undefined}
      {#if admin}
        <p>One step first, once for everybody here: this server needs a key of its own. <a href="https://www.last.fm/api/account/create" target="_blank" rel="noopener">Make one at Last.fm</a> (any name will do) and copy its key and shared secret here.</p>
        <form onsubmit={(e) => { notices.submit(e, () => setApp()); }}>
          <input class="field" type="text" aria-label="Last.fm API key" placeholder="API key" autocomplete="off" bind:value={appKey} />
          <input class="field" type="password" aria-label="Last.fm shared secret" placeholder="Shared secret" autocomplete="off" bind:value={appSecret} />
          <button type="submit" class="quiet" disabled={appKey.trim() === "" || appSecret.trim() === ""}>Save</button>
        </form>
      {:else}
        <p>It can’t be connected yet: an administrator has to give this server a Last.fm key, here on this page.</p>
      {/if}
    {/if}
  </fieldset>
  <fieldset>
    <legend>ListenBrainz</legend>
    {@render accounts("listenbrainz")}
    {#if all?.accounts.some((a) => a.protocol === "listenbrainz") === true}
      <details><summary>Connect another account</summary>{@render byToken()}</details>
    {:else}{@render byToken()}{/if}
  </fieldset>
  <Bandcamp />
  <fieldset>
    <legend>Bring in your history</legend>
    <p>What you heard before chorus counts here too: in your statistics, and in what is suggested to you. What is already here is not added twice.</p>
    <div class="segments from" role="group" aria-label="Where it comes from">{#each FORMATS as [f, name] (f)}<button type="button" aria-pressed={format === f} onclick={() => { format = f; }}>{name}</button>{/each}</div>
    <ExportSteps of={format} />
    <form onsubmit={(e) => { notices.submit(e, () => bring()); }}>
      <input class="field file" type="file" multiple aria-label="Export files" bind:files />
      <button type="submit" class="quiet" disabled={sending || files === undefined || files.length === 0}>{sending ? "Reading…" : "Import"}</button>
    </form>
    {#if all?.accounts.some((x) => x.protocol === "listenbrainz") === true}<p><small>They stay in chorus. To have them at ListenBrainz too, choose “Send past listens…” in the ⋯ menu of your account above when the import is done.</small></p>{/if}
    {#if imports.length > 0}
      <ul>{#each imports.slice(0, 5) as i (i.id)}<li><span class="what"><b>{FORMATS.find(([f]) => f === i.format)?.[1]}, {ago(i.started_at)}</b><small>{told(i)}</small></span></li>{/each}</ul>
    {/if}
  </fieldset>
  <fieldset>
    <legend>Download your data</legend>
    <p>Your listening history, your playlists and what you love, in one ZIP file that other music programs and another chorus can read. It holds no music and no passwords.</p>
    <button type="button" class="quiet" onclick={() => { notices.attempt(takeAlong(), "Putting your data together…"); }}>Download</button>
  </fieldset>
</Load>

<style>
  /* Five are too many for one line of a phone. */
  .from {
    flex-wrap: wrap;
  }
  .file {
    height: auto;
    padding: 9px 12px;
  }
  .file::file-selector-button {
    margin-right: 10px;
    padding: 4px 11px;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--hover);
    color: var(--ink);
    font: inherit;
  }
</style>
