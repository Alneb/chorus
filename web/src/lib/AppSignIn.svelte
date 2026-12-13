<script lang="ts">
  // The apps' connect screen (docs/design/APP.md §5): the server's address, then every way in it
  // offers, then the code to approve when the way needs one. The core checks and stores the key.
  //   1. address: what `server_offers` answers; a login page answering instead asks for the
  //      gate's token (Authelia in front, latchkey tokens let apps through).
  //   2. ways: the identity provider's code, a password (servers without an IdP), a code someone
  //      signed in approves at <server>/pair, or a device key made elsewhere.
  //   3. code: shown big, with the page to open; cancel goes back to the ways.
  import { Channel, invoke } from "@tauri-apps/api/core";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { onDestroy } from "svelte";

  interface Offers {
    password: boolean;
    pairing: boolean;
    idp: string | null;
  }
  interface Connect {
    offers: Offers;
    device_name: string;
  }
  type Trouble = { kind: "gated" } | { kind: "bad_url" | "failed"; message: string };
  interface Shown {
    page: string;
    code: string;
    complete: string | null;
    expires_in: number;
  }
  type WayKind = "idp" | "password" | "pair" | "key";
  type Chosen =
    | { kind: "idp" }
    | { kind: "pair" }
    | { kind: "password"; user: string; password: string }
    | { kind: "key"; key: string };

  let step: "address" | "ways" | "code" = $state("address");
  let server = $state("");
  let gate = $state("");
  let gateAsked = $state(false);
  let connect: Connect | undefined = $state();
  let way: WayKind = $state("pair");
  let name = $state("");
  /** Ask to manage the server too (the owner: "admin in apps too"); granted to admins only. */
  let manage = $state(false);
  let user = $state("");
  let password = $state("");
  let key = $state("");
  let shown: Shown | undefined = $state();
  let left = $state(0);
  let busy = $state(false);
  let problem: string | undefined = $state();

  const host = $derived.by(() => {
    try {
      return new URL(withScheme(server)).host;
    } catch {
      return server;
    }
  });
  const ways = $derived.by((): { kind: WayKind; label: string }[] => {
    if (connect === undefined) return [];
    const o = connect.offers;
    return [
      ...(o.idp === null ? [] : [{ kind: "idp" as const, label: `Sign in at ${o.idp}` }]),
      ...(o.password ? [{ kind: "password" as const, label: "Password" }] : []),
      ...(o.pairing ? [{ kind: "pair" as const, label: "Approve from a signed-in device" }] : []),
      { kind: "key" as const, label: "Device key" },
    ];
  });

  /** "music.example.org" is taken as https; a typed scheme is kept. */
  function withScheme(s: string): string {
    const t = s.trim();
    return /^https?:\/\//i.test(t) ? t : `https://${t}`;
  }

  function isGated(e: unknown): e is Extract<Trouble, { kind: "gated" }> {
    return typeof e === "object" && e !== null && "kind" in e && e.kind === "gated";
  }

  function said(e: unknown): string {
    if (typeof e === "string") return e;
    if (typeof e === "object" && e !== null && "message" in e && typeof e.message === "string") return e.message;
    return "Something went wrong.";
  }

  async function look(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    busy = true;
    problem = undefined;
    try {
      connect = await invoke<Connect>("server_offers", { server: withScheme(server), gate: gateAsked ? gate : null });
      name = connect.device_name;
      way = ways[0]?.kind ?? "key";
      step = "ways";
    } catch (e) {
      if (isGated(e)) {
        problem = gateAsked
          ? "The login page still answers: check the token header."
          : "A login page answers in front of this server. Apps get through it with a token; paste its header below.";
        gateAsked = true;
      } else {
        problem = said(e);
      }
    } finally {
      busy = false;
    }
  }

  function chosen(): Chosen {
    switch (way) {
      case "password":
        return { kind: "password", user, password };
      case "key":
        return { kind: "key", key };
      case "idp":
        return { kind: "idp" };
      case "pair":
        return { kind: "pair" };
    }
  }

  let ticking: ReturnType<typeof setInterval> | undefined;
  function stopTicking(): void {
    if (ticking !== undefined) clearInterval(ticking);
    ticking = undefined;
  }
  onDestroy(stopTicking);

  async function signIn(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    busy = true;
    problem = undefined;
    const prompts = new Channel<Shown>();
    prompts.onmessage = (p) => {
      shown = p;
      left = p.expires_in;
      step = "code";
      stopTicking();
      ticking = setInterval(() => {
        left = Math.max(0, left - 1);
      }, 1000);
    };
    try {
      await invoke("log_in", {
        server: withScheme(server),
        gate: gateAsked ? gate : null,
        way: chosen(),
        name,
        admin: way !== "key" && manage,
        prompts,
      });
      window.location.reload();
    } catch (e) {
      const why = said(e);
      if (why !== "cancelled") problem = why;
      step = "ways";
      shown = undefined;
    } finally {
      stopTicking();
      busy = false;
    }
  }

  function cancel(): void {
    void invoke("log_in_cancel");
  }

  async function copy(text: string): Promise<void> {
    await navigator.clipboard.writeText(text).catch(() => undefined);
  }

  function clock(s: number): string {
    return `${String(Math.floor(s / 60))}:${String(s % 60).padStart(2, "0")}`;
  }
</script>

{#if step === "address"}
  <form onsubmit={(e) => void look(e)}>
    <p class="lead">Connect to your chorus server.</p>
    <label>
      Server address
      <input
        bind:value={server}
        inputmode="url"
        autocomplete="url"
        autocapitalize="off"
        spellcheck="false"
        placeholder="music.example.org"
        required
        disabled={busy}
      />
    </label>
    {#if gateAsked}
      <label>
        Login gate token header
        <input bind:value={gate} placeholder="X-Latchkey-Token: lk_…" autocomplete="off" spellcheck="false" disabled={busy} />
        <small>
          From the login page's token manager. It goes with every request, so the app gets past the login page; the
          server still asks who you are.
        </small>
      </label>
    {/if}
    {#if problem !== undefined}<p role="alert">{problem}</p>{/if}
    <button type="submit" class="go" disabled={busy}>{busy ? "Connecting…" : "Connect"}</button>
    {#if !gateAsked}
      <button type="button" class="quiet small" onclick={() => (gateAsked = true)}>The server is behind a login page</button>
    {/if}
  </form>
{:else if step === "ways" && connect !== undefined}
  <form onsubmit={(e) => void signIn(e)}>
    <p class="lead">
      <span>Sign in to <strong>{host}</strong></span>
      <button type="button" class="quiet small" onclick={() => ((step = "address"), (problem = undefined))}>Change</button>
    </p>
    <div class="ways" role="radiogroup" aria-label="How to sign in">
      {#each ways as w (w.kind)}
        <button
          type="button"
          role="radio"
          aria-checked={way === w.kind}
          class:on={way === w.kind}
          onclick={() => ((way = w.kind), (problem = undefined))}>{w.label}</button
        >
      {/each}
    </div>
    {#if way === "idp"}
      <p class="say">You get a code to enter at {connect.offers.idp}, where you sign in as usual.</p>
    {:else if way === "pair"}
      <p class="say">You get a code. On a phone or computer already signed in, open the page shown and enter it.</p>
    {:else if way === "password"}
      <label>User name <input bind:value={user} autocomplete="username" autocapitalize="off" required disabled={busy} /></label>
      <label>
        Password <input bind:value={password} type="password" autocomplete="current-password" required disabled={busy} />
      </label>
    {:else}
      <label>
        Device key
        <input bind:value={key} placeholder="chk_…" autocomplete="off" spellcheck="false" required disabled={busy} />
        <small>Made under Settings → Apps and devices on the web, or by <code>chorusd device add</code>.</small>
      </label>
    {/if}
    {#if way !== "key"}
      <label>
        This device's name
        <input bind:value={name} autocomplete="off" disabled={busy} />
        <small>How it shows in your devices and in remote control.</small>
      </label>
      <label class="check">
        <input type="checkbox" bind:checked={manage} disabled={busy} />
        <span>Also manage the server from this device <small>(administrators only; it can be taken back on the web)</small></span>
      </label>
    {/if}
    {#if problem !== undefined}<p role="alert">{problem}</p>{/if}
    <button type="submit" class="go" disabled={busy}>{busy ? "Signing in…" : way === "idp" || way === "pair" ? "Get a code" : "Sign in"}</button>
  </form>
{:else if step === "code" && shown !== undefined}
  <div class="code-step">
    <p class="lead">Open this page and enter the code:</p>
    <p class="page">{shown.page}</p>
    <button type="button" class="code figures" title="Copy" onclick={() => void copy(shown?.code ?? "")}>{shown.code}</button>
    <div class="row">
      <button type="button" class="go" onclick={() => void openUrl(shown?.complete ?? shown?.page ?? "")}>Open the page</button>
      <button type="button" class="quiet" onclick={cancel}>Cancel</button>
    </div>
    <p class="say" aria-live="polite">
      {left > 0 ? `Waiting for approval… the code expires in ${clock(left)}.` : "The code expired."}
    </p>
  </div>
{/if}

<style>
  form,
  .code-step {
    display: grid;
    gap: 14px;
  }
  label {
    display: grid;
    gap: 5px;
    color: var(--ink-soft);
    font-weight: 600;
  }
  input {
    height: 46px;
    padding: 0 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--hover);
    color: var(--ink);
  }
  small,
  .say {
    color: var(--ink-soft);
    font-weight: 400;
  }
  .lead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin: 0;
  }
  .go {
    justify-content: center;
  }
  .quiet.small {
    justify-self: start;
  }
  .check {
    display: flex;
    align-items: baseline;
    gap: 10px;
    font-weight: 500;
    color: var(--ink);
  }
  .check input {
    height: auto;
  }
  .ways {
    display: grid;
    gap: 6px;
  }
  .ways button {
    min-height: 44px;
    padding: 0 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    text-align: left;
    font-weight: 600;
  }
  .ways button.on {
    border-color: var(--fill);
    background: color-mix(in oklab, var(--fill) 14%, transparent);
  }
  .page {
    margin: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .code {
    justify-self: center;
    padding: 10px 18px;
    border-radius: var(--radius-control);
    background: var(--hover);
    font: var(--weight-title) 34px / 1 var(--font-title);
    letter-spacing: 0.14em;
  }
  .row {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
  }
</style>
