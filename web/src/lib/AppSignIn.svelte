<script lang="ts">
  // The apps' way in (docs/design/APP.md §5), one step to a screen; the Kotlin app has the same (SignIn.kt).
  //   address: the server, and headers for a login page that lets apps through by a token. A login page
  //            that answers instead of chorus opens the app's own login where it is an Authelia, else that part.
  //   ways:    the browser first (the login people know: Authelia, or chorus's own page), a name and
  //            password where the server keeps its own, a code for another device, a device key.
  //   wait:    until the browser, or somebody signed in, has said yes. The core checks and stores the key.
  import { Channel, invoke } from "@tauri-apps/api/core";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { onDestroy } from "svelte";
  import { ADMIN, headerLines, wayAfterGate, waysIn, type Header, type Offers, type WayIn } from "./signing";
  import { copyText } from "./copied";
  import GateLogin from "./GateLogin.svelte";
  import Icon from "./ui/Icon.svelte";
  import Problem from "./ui/Problem.svelte";

  interface Connect {
    offers: Offers;
    host: string;
    device_name: string;
  }
  interface Shown {
    page: string;
    code: string;
    complete: string | null;
    expires_in: number;
  }

  let server = $state("");
  let headers: Header[] = $state([]);
  /** A login page answered: the headers are what gets past it. */
  let gated = $state(false);
  /** The Authelia in front of the server, while its login is open. */
  let authelia: { host: string } | undefined = $state();
  /** The header that login gave. */
  let passed = $state("");
  let connect: Connect | undefined = $state();
  let way: WayIn | undefined = $state();
  let name = $state("");
  let manage = $state(false);
  let user = $state("");
  let password = $state("");
  let key = $state("");
  let shown: Shown | undefined = $state();
  let left = $state(0);
  let copied = $state(false);
  let busy = $state(false);
  let problem: string | undefined = $state();

  const ways = $derived(connect === undefined ? [] : waysIn(connect.offers));
  const gate = $derived(headerLines(passed === "" ? headers : [...headers, { name: "", value: passed }]));

  function said(e: unknown): string {
    if (typeof e === "string") return e;
    if (typeof e === "object" && e !== null && "message" in e && typeof e.message === "string") return e.message;
    return "This app failed without saying why. Close it, open it and try again.";
  }

  async function look(event?: SubmitEvent): Promise<void> {
    event?.preventDefault();
    // What another server's login page gave stays there.
    if (event !== undefined) passed = "";
    busy = true;
    problem = undefined;
    try {
      connect = await invoke<Connect>("server_offers", { server, gate });
      name = connect.device_name;
      way = undefined;
    } catch (e) {
      if (typeof e === "object" && e !== null && "kind" in e && e.kind === "gated") {
        if (gate === null) authelia = await atGate();
        if (authelia !== undefined) return;
        problem = gate === null ? undefined : "The login page still answers. Check the header and its token.";
        gated = true;
        if (headers.length === 0) headers = [{ name: "", value: "" }];
      } else problem = said(e);
    } finally {
      busy = false;
    }
  }

  async function atGate(): Promise<{ host: string } | undefined> {
    return await invoke<{ host: string } | null>("gate_find", { server }).then((found) => found ?? undefined, () => undefined);
  }

  /** Past the login page: on with the server itself. */
  async function pass(header: string): Promise<string | undefined> {
    passed = header;
    await look();
    if (connect !== undefined) {
      authelia = undefined;
      way = wayAfterGate(connect.offers);
      if (way !== undefined) void signIn();
      return undefined;
    }
    passed = "";
    return problem ?? "The login page still answers.";
  }

  /** The other way past it. */
  function byToken(): void {
    authelia = undefined;
    problem = undefined;
    gated = true;
    if (headers.length === 0) headers = [{ name: "", value: "" }];
  }

  function pick(w: WayIn): void {
    way = w;
    problem = undefined;
    // Nothing to fill in: on it goes.
    if (w.kind === "browser" || w.kind === "code") void signIn();
  }

  function back(): void {
    problem = undefined;
    if (way !== undefined) way = undefined;
    else connect = undefined;
  }

  let ticking: ReturnType<typeof setInterval> | undefined;
  onDestroy(() => {
    clearInterval(ticking);
  });

  function show(p: Shown): void {
    shown = p;
    left = p.expires_in;
    clearInterval(ticking);
    ticking = setInterval(() => {
      left = Math.max(0, left - 1);
    }, 1000);
    if (way?.kind === "browser") open();
  }

  function open(): void {
    void openUrl(shown?.complete ?? shown?.page ?? "").catch((e: unknown) => (problem = said(e)));
  }

  async function signIn(event?: SubmitEvent): Promise<void> {
    event?.preventDefault();
    if (way === undefined) return;
    busy = true;
    problem = undefined;
    const prompts = new Channel<Shown>();
    prompts.onmessage = show;
    const chosen = way.kind === "password" ? { kind: "password", user: user.trim(), password } : way.kind === "key" ? { kind: "key", key } : { kind: way.by };
    try {
      await invoke("log_in", { server, gate, way: chosen, name, admin: way.kind !== "key" && manage, prompts });
      window.location.reload();
    } catch (e) {
      const why = said(e);
      if (why !== "cancelled") problem = why;
      if (way.kind === "browser" || way.kind === "code") way = undefined;
    } finally {
      clearInterval(ticking);
      shown = undefined;
      busy = false;
    }
  }

  function cancel(): void {
    void invoke("log_in_cancel");
  }

  async function copy(): Promise<void> {
    await copyText(shown?.code ?? "").then(() => (copied = true), () => (problem = "The code couldn’t be copied. Type it over."));
  }

  function clock(s: number): string {
    return `${String(Math.floor(s / 60))}:${String(s % 60).padStart(2, "0")}`;
  }
</script>

{#snippet title(text: string)}
  <div class="title">
    <button type="button" class="round" aria-label="Back" disabled={busy && shown === undefined} onclick={shown === undefined ? back : cancel}><Icon name="back" /></button>
    <h2>{text}</h2>
  </div>
{/snippet}

{#if authelia !== undefined}
  <div class="sign-in">
    <GateLogin host={authelia.host} {pass} />
    <button type="button" class="quiet small" onclick={byToken}>Use a token instead</button>
  </div>
{:else if connect === undefined}
  <form class="sign-in" onsubmit={(e) => void look(e)}>
    <label>
      Your server's address
      <input bind:value={server} inputmode="url" autocomplete="url" autocapitalize="off" spellcheck="false" placeholder="music.example.org" required disabled={busy} />
    </label>
    {#if headers.length > 0}
      <fieldset>
        <legend>Headers sent with every request</legend>
        <p class="soft">
          {gated
            ? "A login page answers in front of this server. It lets apps through by a token in a header: paste it here, as the login page's token page shows it."
            : "For a login page in front of the server that lets apps through by a token."}
        </p>
        {#each headers as h, i (h)}
          <div class="header">
            <input aria-label="Name of header {i + 1}" bind:value={h.name} placeholder="X-Token" autocomplete="off" autocapitalize="off" spellcheck="false" disabled={busy} />
            <input aria-label="Value of header {i + 1}" bind:value={h.value} type="password" placeholder="Value" autocomplete="off" disabled={busy} />
            <button type="button" class="round" aria-label="Remove header {i + 1}" onclick={() => { headers.splice(i, 1); }}><Icon name="close" size={16} /></button>
          </div>
        {/each}
      </fieldset>
    {/if}
    <Problem says={problem} />
    <button type="submit" class="go" disabled={busy}>{busy ? "Looking…" : "Continue"}</button>
    <button type="button" class="quiet small" onclick={() => { headers.push({ name: "", value: "" }); }}>
      <Icon name="plus" size={16} />{headers.length === 0 ? "Custom headers" : "Another header"}
    </button>
  </form>
{:else if shown !== undefined}
  <div class="sign-in">
    {#if way?.kind === "browser"}
      {@render title("Go on in the browser")}
      <p class="soft">Sign in there if it asks, then press Approve. There is nothing to type: the page shows this code.</p>
    {:else}
      {@render title("Enter this code")}
      <p class="soft">On a phone or computer where you are signed in, open <b>{shown.page}</b></p>
    {/if}
    <button type="button" class="code figures" title="Copy" onclick={() => void copy()}>{shown.code}</button>
    <Problem says={problem} />
    {#if way?.kind === "browser"}<button type="button" class="go" onclick={open}><Icon name="globe" />Open the browser again</button>{/if}
    <p class="soft" role="status">
      {copied ? "Copied. " : ""}{left > 0 ? "Waiting for your approval…" : "The code ran out."}
      {#if left > 0}<span class="figures" aria-hidden="true">{clock(left)}</span>{/if}
    </p>
  </div>
{:else if way?.kind === "password" || way?.kind === "key"}
  <form class="sign-in" onsubmit={(e) => void signIn(e)}>
    {@render title(way.label)}
    {#if way.kind === "password"}
      <label>User name <input bind:value={user} autocomplete="username" autocapitalize="off" spellcheck="false" required disabled={busy} /></label>
      <label>Password <input bind:value={password} type="password" autocomplete="current-password" required disabled={busy} /></label>
    {:else}
      <label>
        Device key
        <input bind:value={key} type="password" placeholder="chk_…" autocomplete="off" required disabled={busy} />
        <small>Made on the web under Settings → Apps and devices.</small>
      </label>
    {/if}
    <Problem says={problem} />
    <button type="submit" class="go" disabled={busy}>{busy ? "Signing in…" : "Sign in"}</button>
  </form>
{:else}
  <div class="sign-in">
    {@render title(connect.host)}
    <Problem says={problem} />
    <ul class="ways">
      {#each ways as w, i (w.kind)}
        <li>
          <button type="button" class:first={i === 0} disabled={busy} onclick={() => { pick(w); }}>
            <Icon name={w.icon} size={22} />
            <span><b>{w.label}</b><small>{w.note}</small></span>
            <Icon name="forth" size={18} />
          </button>
        </li>
      {/each}
    </ul>
    <details>
      <summary>This device: {name}</summary>
      <label>Its name in your devices <input bind:value={name} autocomplete="off" maxlength="80" disabled={busy} /></label>
      <label class="check"><input type="checkbox" bind:checked={manage} disabled={busy} /><span>Manage the server from it too<small>{ADMIN}</small></span></label>
    </details>
  </div>
{/if}

<style>
  .soft,
  small {
    color: var(--ink-soft);
    font-weight: 400;
  }
  .soft b {
    color: var(--ink);
    overflow-wrap: anywhere;
  }
  .title {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-inline-start: -8px;
  }
  .title h2 {
    font-size: 23px;
    overflow-wrap: anywhere;
  }
  .go {
    justify-content: center;
    min-height: 48px;
  }
  .small {
    justify-self: start;
  }
  fieldset {
    display: grid;
    gap: 10px;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    padding: 0;
    color: var(--ink-soft);
    font-weight: 600;
  }
  .header {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr) auto;
    align-items: center;
    gap: 8px;
  }
  .ways {
    display: grid;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .ways button {
    display: grid;
    grid-template-columns: auto 1fr auto;
    align-items: center;
    gap: 14px;
    width: 100%;
    min-height: 62px;
    padding: 10px 14px;
    border-radius: var(--radius-panel);
    background: var(--hover);
    text-align: start;
  }
  .ways button:hover {
    background: color-mix(in oklab, var(--ink) 14%, transparent);
  }
  .ways span {
    display: grid;
    gap: 1px;
  }
  .ways .first,
  .ways .first:hover {
    background: var(--fill);
    color: var(--on-fill);
  }
  .ways .first small {
    color: inherit;
  }
  details {
    color: var(--ink-soft);
  }
  summary {
    padding-block: 6px;
    cursor: pointer;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  details label {
    margin-top: 10px;
  }
  .check {
    display: flex;
    align-items: baseline;
    gap: 10px;
  }
  .check span {
    display: grid;
    color: var(--ink);
  }
  .code {
    justify-self: stretch;
    padding: 18px 12px;
    border-radius: var(--radius-panel);
    background: var(--hover);
    font: var(--weight-title) 34px / 1 var(--font-title);
    letter-spacing: 0.12em;
    text-align: center;
  }
</style>
