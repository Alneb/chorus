<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { inApp } from "./lib/app";
  import AppSignIn from "./lib/AppSignIn.svelte";
  import { messageOf } from "./lib/data";
  import PasswordLogin from "./lib/PasswordLogin.svelte";
  import { prefs } from "./lib/prefs.svelte";
  import { resolveEntry, SIGNED_OUT, type Entry } from "./lib/session";
  import Shell from "./Shell.svelte";

  let entry: Entry | undefined = $state();
  /** In the app without a login: its own sign-in screen instead of the server's pages. */
  let appSignIn = $state(false);
  prefs.apply();

  onMount(() => {
    if (inApp) {
      void invoke<unknown>("account").then(
        (who) => {
          if (who === null) appSignIn = true;
          else void enter();
        },
        (e: unknown) => {
          entry = { kind: "problem", message: messageOf(e) };
        },
      );
    } else {
      void enter();
    }
  });

  async function enter(): Promise<void> {
    const here = window.location.pathname;
    await resolveEntry(here === SIGNED_OUT ? undefined : here).then(
      (e) => {
        // OIDC modes: no chorus login page, straight to the identity provider; but not right
        // after signing out, or the provider's still-open session signs the person back in.
        if (e.kind === "redirect" && window.location.pathname !== SIGNED_OUT) window.location.assign(e.to);
        entry = e;
      },
      (e: unknown) => {
        entry = { kind: "problem", message: messageOf(e) };
      },
    );
  }
</script>

{#if entry?.kind === "signed-in"}
  <Shell me={entry.me} />
{:else if appSignIn}
  <main>
    <div>
      <h1>chorus</h1>
      <AppSignIn />
    </div>
  </main>
{:else if entry !== undefined}
  <main>
    <div>
      <h1>chorus</h1>
      {#if entry.kind === "redirect" && window.location.pathname === SIGNED_OUT}
        {@const to = entry.to}
        <p>You're signed out of chorus.</p>
        <button type="button" onclick={() => { window.location.assign(to); }}>Sign in again</button>
      {:else if entry.kind === "redirect"}
        <p>Taking you to the sign-in page…</p>
      {:else if entry.kind === "password-form"}
        <PasswordLogin />
      {:else}
        <p role="alert">{entry.message}</p>
        <button type="button" class="quiet" onclick={() => { window.location.reload(); }}>Try again</button>
      {/if}
    </div>
  </main>
{/if}

<style>
  main {
    display: grid;
    place-items: center;
    height: 100dvh;
    padding: 20px;
  }
  div {
    display: grid;
    gap: 18px;
    width: min(100%, 380px);
    padding: 34px;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: var(--panel);
  }
  h1 {
    font-size: 46px;
  }
  .quiet {
    justify-self: start;
  }
</style>
