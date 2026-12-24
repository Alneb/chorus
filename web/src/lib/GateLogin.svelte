<script lang="ts">
  // The app's login at an Authelia in front of the server (docs/design/APP.md §5): name and password, then the
  // security key, or a code. The web view can't ask for a key itself, so the core does (apps/chorus/src/gate.rs).
  import { Channel, invoke } from "@tauri-apps/api/core";
  import { onDestroy, tick } from "svelte";
  import { isWrong, keyWords, pinWords, wrongWords, type After, type AtKey, type More, type Proof } from "./gate";
  import Icon from "./ui/Icon.svelte";
  import Problem from "./ui/Problem.svelte";

  interface Props {
    host: string;
    /** The way is open with this header. Answers what is wrong with it, if anything. */
    pass: (gate: string) => Promise<string | undefined>;
  }
  const { host, pass }: Props = $props();

  let user = $state("");
  let password = $state("");
  let remember = $state(true);
  let code = $state("");
  let pin = $state("");
  let more: More | undefined = $state();
  /** A code or the password is typed instead of using the key. */
  let types = $state(false);
  let busy = $state(false);
  let at: AtKey | undefined = $state();
  let problem: string | undefined = $state();
  let field: HTMLInputElement | undefined = $state();

  const typed = $derived(more !== undefined && (more.code || more.password));

  onDestroy(() => void invoke("gate_cancel"));

  async function go(proof: Proof, step: () => Promise<After>): Promise<void> {
    if (busy) return;
    busy = true;
    problem = undefined;
    let asksKey = false;
    try {
      const after = await step();
      if (after.kind === "open") {
        password = "";
        problem = await pass(after.gate);
      } else {
        more = after;
        types = !after.key;
        asksKey = proof === "password" && after.key && (after.prefers_key || !after.code);
      }
    } catch (e) {
      problem = isWrong(e) ? wrongWords(e, proof, host) : "Something went wrong.";
    } finally {
      busy = false;
      at = undefined;
      pin = "";
    }
    if (asksKey) await byKey();
    else {
      await tick();
      field?.focus();
    }
  }

  const byKey = (): Promise<void> =>
    go("key", () => {
      const says = new Channel<AtKey>();
      says.onmessage = (it) => {
        at = it;
        if (it.kind === "pin") {
          pin = "";
          void tick().then(() => field?.focus());
        }
      };
      return invoke<After>("gate_key", { says });
    });

  function first(e: SubmitEvent): void {
    e.preventDefault();
    void go("password", () => invoke<After>("gate_password", { user, password, remember }));
  }

  function second(e: SubmitEvent): void {
    e.preventDefault();
    if (more?.code === true) void go("code", () => invoke<After>("gate_code", { code }));
    else void go("second password", () => invoke<After>("gate_second_password", { password }));
  }

  function sendPin(e: SubmitEvent): void {
    e.preventDefault();
    void invoke("gate_pin", { pin });
    at = { kind: "looking" };
  }

  function other(): void {
    if (busy) void invoke("gate_cancel");
    problem = undefined;
    types = !types;
  }
</script>

<div class="gate">
  <div>
    <h2>{more === undefined ? "Sign in" : "One more step"}</h2>
    <p class="soft">{host}</p>
  </div>
  {#if more === undefined}
    <form onsubmit={first}>
      <label>User name <input bind:value={user} autocomplete="username" autocapitalize="off" spellcheck="false" required disabled={busy} /></label>
      <label>Password <input bind:this={field} bind:value={password} type="password" autocomplete="current-password" required disabled={busy} /></label>
      <label class="check"><input type="checkbox" bind:checked={remember} disabled={busy} />Stay signed in</label>
      <Problem says={problem} />
      <button type="submit" class="go" disabled={busy}>{busy ? "Signing in…" : "Sign in"}</button>
    </form>
  {:else if !more.key && !typed}
    <p>Your second step only works in a browser.</p>
  {:else if types}
    <form onsubmit={second}>
      {#if more.code}
        <label>One-time code <input bind:this={field} bind:value={code} inputmode="numeric" autocomplete="one-time-code" placeholder="123456" required disabled={busy} /></label>
      {:else}
        <label>Password <input bind:this={field} bind:value={password} type="password" autocomplete="current-password" required disabled={busy} /></label>
      {/if}
      <Problem says={problem} />
      <button type="submit" class="go" disabled={busy}>{busy ? "Checking…" : "Continue"}</button>
    </form>
  {:else if at?.kind === "pin"}
    <form onsubmit={sendPin}>
      <label>Your key’s PIN <input bind:this={field} bind:value={pin} type="password" autocomplete="off" required /></label>
      <Problem says={pinWords(at)} />
      <button type="submit" class="go">Continue</button>
    </form>
  {:else}
    <Problem says={problem} />
    <button type="button" class="go key" disabled={busy} onclick={() => void byKey()}>
      <Icon name="key" size={22} /><span aria-live="polite">{busy ? keyWords(at) : "Use your security key"}</span>
    </button>
  {/if}
  {#if more?.key === true && typed}
    <button type="button" class="quiet" onclick={other}>{types ? "Use your security key" : more.code ? "Use a code" : "Use your password"}</button>
  {/if}
</div>

<style>
  .gate,
  form {
    display: grid;
    gap: 16px;
  }
  h2 {
    font-size: 23px;
  }
  .soft {
    color: var(--ink-soft);
    overflow-wrap: anywhere;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .go {
    justify-content: center;
    min-height: 48px;
  }
  .key {
    gap: 12px;
    min-height: 64px;
  }
  .quiet {
    justify-self: start;
  }
</style>
