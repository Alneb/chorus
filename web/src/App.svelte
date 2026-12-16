<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { inApp } from "./lib/app";
  import AppSignIn from "./lib/AppSignIn.svelte";
  import { messageOf } from "./lib/data";
  import PasswordLogin from "./lib/PasswordLogin.svelte";
  import { prefs } from "./lib/prefs.svelte";
  import { resolveEntry, SIGNED_OUT, type Entry } from "./lib/session";
  import SignInFrame from "./lib/SignInFrame.svelte";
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
        if (inApp && (e.kind === "redirect" || e.kind === "password-form")) {
          // The server no longer takes this app's key: the app's own sign-in, not a browser's.
          appSignIn = true;
          return;
        }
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
  <SignInFrame><AppSignIn /></SignInFrame>
{:else if entry !== undefined}
  <SignInFrame>
    {#if entry.kind === "redirect" && window.location.pathname === SIGNED_OUT}
      {@const to = entry.to}
      <p>You're signed out of chorus.</p>
      <button type="button" class="go" onclick={() => { window.location.assign(to); }}>Sign in again</button>
    {:else if entry.kind === "redirect"}
      <p>Taking you to the sign-in page…</p>
    {:else if entry.kind === "password-form"}
      <PasswordLogin />
    {:else}
      <p role="alert">{entry.message}</p>
      <button type="button" class="quiet" onclick={() => { window.location.reload(); }}>Try again</button>
      {#if inApp}
        <button type="button" class="quiet" onclick={() => { appSignIn = true; }}>Sign in again</button>
      {/if}
    {/if}
  </SignInFrame>
{/if}

<style>
  .quiet,
  .go {
    justify-self: start;
  }
</style>
