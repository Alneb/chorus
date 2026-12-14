<script lang="ts">
  // /pair: a person signed in here lets a new device in (docs/design/AUTH.md §"Device pairing").
  // The device shows a code (or a link with it); this page shows what asks, in words, and the
  // person approves or denies. Signed out, the login comes back here with the code (`return_to`);
  // in mode local the password form shows on the same card.
  import { onDestroy, onMount } from "svelte";
  import { api, type Schemas } from "./lib/api/client";
  import PasswordLogin from "./lib/PasswordLogin.svelte";
  import { agoWords, isWhole, kindWords, leftClock, placeWords, refusalWords, shapeCode } from "./lib/pairing";
  import { prefs } from "./lib/prefs.svelte";
  import { resolveEntry, type Entry } from "./lib/session";
  import SignInFrame from "./lib/SignInFrame.svelte";
  import Icon from "./lib/ui/Icon.svelte";

  type Pending = Schemas["PendingPairing"];
  type Step = { kind: "code" } | { kind: "ask"; pending: Pending } | { kind: "done"; approved: boolean; pending: Pending };

  prefs.apply();
  let entry: Entry | undefined = $state();
  let code = $state(shapeCode(new URLSearchParams(window.location.search).get("code") ?? ""));
  let step: Step = $state({ kind: "code" });
  let problem = $state("");
  let busy = $state(false);
  /** Seconds the code still works, counted down here between the server's answers. */
  let left = $state(0);
  let input: HTMLInputElement | undefined = $state();

  onMount(() => {
    void resolveEntry(window.location.pathname + window.location.search).then(
      (e) => {
        if (e.kind === "redirect") window.location.assign(e.to);
        entry = e;
        if (e.kind === "signed-in" && isWhole(code)) void look();
      },
      () => {
        entry = { kind: "problem", message: "chorus can't be reached. Check the connection and reload the page." };
      },
    );
  });

  const ticking = setInterval(() => {
    left = Math.max(0, left - 1);
  }, 1000);
  onDestroy(() => {
    clearInterval(ticking);
  });

  async function look(): Promise<void> {
    if (!isWhole(code)) {
      problem = "A code is eight letters, as the device shows it.";
      return;
    }
    busy = true;
    problem = "";
    const { data, error, response } = await api.POST("/api/auth/device/pending", { body: { user_code: code } }).finally(() => (busy = false));
    if (data === undefined) {
      problem = refusalWords(response.status, error.error);
      return;
    }
    left = data.expires_in;
    step = { kind: "ask", pending: data };
  }

  async function decide(approve: boolean): Promise<void> {
    busy = true;
    problem = "";
    const path = approve ? "/api/auth/device/approve" : "/api/auth/device/deny";
    const { data, error, response } = await api.POST(path, { body: { user_code: code } }).finally(() => (busy = false));
    if (data === undefined) {
      problem = refusalWords(response.status, error.error);
      return;
    }
    step = { kind: "done", approved: approve, pending: data };
  }

  function again(): void {
    code = "";
    problem = "";
    step = { kind: "code" };
    history.replaceState(null, "", "/pair");
    setTimeout(() => input?.focus());
  }
</script>

<svelte:head><title>Approve a device · chorus</title></svelte:head>

<SignInFrame title="Approve a device" note={entry?.kind === "signed-in" ? `Signed in as ${entry.me.user}` : undefined}>
  {#if entry === undefined}
    <p class="soft">Checking who you are…</p>
  {:else if entry.kind === "redirect"}
    <p class="soft">Taking you to the sign-in page…</p>
  {:else if entry.kind === "password-form"}
    <p>Sign in first. The device you are setting up will use your account.</p>
    <PasswordLogin />
  {:else if entry.kind === "problem"}
    <p role="alert">{entry.message}</p>
  {:else if step.kind === "code"}
    <form
      class="sign-in"
      onsubmit={(e) => {
        e.preventDefault();
        void look();
      }}
    >
      <p>A phone or computer you are setting up shows a code. Type it here to let it use your chorus.</p>
      <label>
        The code on the device
        <input
          bind:this={input}
          class="code figures"
          value={code}
          oninput={(e) => {
            code = shapeCode(e.currentTarget.value);
            e.currentTarget.value = code;
          }}
          placeholder="BCDF-GHJK"
          autocomplete="off"
          autocapitalize="characters"
          spellcheck="false"
          enterkeyhint="go"
          aria-describedby="code-help"
          disabled={busy}
        />
      </label>
      <small id="code-help">Eight letters; small or capital, with or without the dash.</small>
      {#if problem !== ""}<p class="problem" role="alert">{problem}</p>{/if}
      <button type="submit" class="go" disabled={busy || !isWhole(code)}>{busy ? "Looking…" : "Continue"}</button>
    </form>
  {:else if step.kind === "ask"}
    {@const p = step.pending}
    <section class="device" aria-labelledby="device-name">
      <span class="mark" aria-hidden="true"><Icon name="device" size={26} /></span>
      <div>
        <h2 id="device-name">{p.device_name}</h2>
        <p class="soft">{kindWords(p.kind)}</p>
      </div>
    </section>
    <dl>
      <dt>Code</dt>
      <dd class="figures">{p.user_code}</dd>
      <dt>Asked</dt>
      <dd>{agoWords(p.age)}</dd>
      <dt>From</dt>
      <dd>{placeWords(p.requested_from)}</dd>
      <dt>Works for</dt>
      <dd class="figures" aria-live={left < 60 ? "polite" : "off"}>{left > 0 ? `another ${leftClock(left)}` : "no longer: it ran out"}</dd>
    </dl>
    {#if p.admin}
      <p class="asks"><b>It also asks to manage the server</b> (settings, people, folders). It gets that only if you are an administrator; you can take it back under Settings → Apps &amp; passwords.</p>
    {/if}
    <p>Approve only a device you are setting up yourself, right now. It will play, love and keep music as you.</p>
    {#if problem !== ""}<p class="problem" role="alert">{problem}</p>{/if}
    <div class="row">
      <button type="button" class="go" disabled={busy || left === 0} onclick={() => void decide(true)}><Icon name="check" />Approve</button>
      <button type="button" class="quiet" disabled={busy || left === 0} onclick={() => void decide(false)}><Icon name="close" />Deny</button>
    </div>
    <button type="button" class="quiet back" onclick={again}>A different code</button>
  {:else}
    {@const p = step.pending}
    <section class="device done" class:denied={!step.approved} role="status">
      <span class="mark" aria-hidden="true"><Icon name={step.approved ? "check" : "close"} size={26} /></span>
      <div>
        <h2>{step.approved ? `${p.device_name} is in` : `${p.device_name} was turned away`}</h2>
        <p class="soft">
          {step.approved
            ? "It gets its key within a few seconds and opens your library by itself. You can close this page."
            : "It gets no key. If it was yours after all, start again on the device for a new code."}
        </p>
      </div>
    </section>
    <div class="row">
      <a class="go" href="/">Open chorus</a>
      <a class="quiet" href="/settings/apps">Your devices</a>
    </div>
    <button type="button" class="quiet back" onclick={again}>Approve another device</button>
  {/if}
</SignInFrame>

<style>
  .soft,
  small {
    color: var(--ink-soft);
  }
  .sign-in .code {
    height: 64px;
    text-align: center;
    font: var(--weight-title) 30px / 1 var(--font-title);
    letter-spacing: 0.12em;
    text-transform: uppercase;
  }
  .sign-in .code::placeholder {
    color: color-mix(in oklab, var(--ink) 25%, transparent);
  }
  .go,
  .quiet {
    justify-content: center;
  }
  .problem {
    padding: 10px 14px;
    border-radius: var(--radius-control);
    background: color-mix(in oklab, var(--accent) 16%, transparent);
  }
  .device {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .device h2 {
    font: var(--weight-title) 22px / 1.15 var(--font-title);
    overflow-wrap: anywhere;
  }
  .mark {
    display: grid;
    place-items: center;
    flex: none;
    width: 52px;
    height: 52px;
    border-radius: 50%;
    background: var(--hover);
  }
  .done .mark {
    background: var(--fill);
    color: var(--on-fill);
  }
  .done.denied .mark {
    background: var(--hover);
    color: var(--ink);
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 8px 16px;
    margin: 0;
  }
  dt {
    color: var(--ink-soft);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .asks {
    padding: 12px 14px;
    border: 1px solid var(--accent);
    border-radius: var(--radius-control);
  }
  .row {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  .back {
    justify-self: center;
  }
</style>
