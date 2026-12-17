<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { inApp } from "./lib/app";
  import AppSignIn from "./lib/AppSignIn.svelte";
  import { messageOf } from "./lib/data";
  import PasswordLogin from "./lib/PasswordLogin.svelte";
  import { prefs } from "./lib/prefs.svelte";
  import { lastSignedIn, resolveEntry, SIGNED_OUT, type Entry } from "./lib/session";
  import SignInFrame from "./lib/SignInFrame.svelte";
  import Shell from "./Shell.svelte";

  let entry: Entry | undefined = $state();
  /** In the app without a login: its own sign-in screen instead of the server's pages. */
  let appSignIn = $state(false);
  prefs.apply();

  onMount(() => {
    if (inApp) {
      // What this device has is on screen at once, whatever the core and the server still have to find out.
      const before = lastSignedIn();
      if (before !== undefined) entry = { kind: "signed-in", me: before };
      void invoke<unknown>("account").then(
        (who) => {
          if (who === null) {
            entry = undefined;
            appSignIn = true;
          } else void enter();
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
    // Without this the app showed nothing but "chorus answered 503" when it was opened without a connection.
    const before = inApp ? lastSignedIn() : undefined;
    await resolveEntry(here === SIGNED_OUT ? undefined : here).then(
      (e) => {
        // OIDC modes: no chorus login page, straight to the identity provider; but not right
        // after signing out, or the provider's still-open session signs the person back in.
        if (inApp && (e.kind === "redirect" || e.kind === "password-form")) {
          // The server no longer takes this app's key: the app's own sign-in, not a browser's.
          entry = undefined;
          appSignIn = true;
          return;
        }
        if (e.kind === "problem" && before !== undefined) return;
        if (e.kind === "redirect" && window.location.pathname !== SIGNED_OUT) window.location.assign(e.to);
        // The same person as before: nothing to draw again.
        if (before === undefined || JSON.stringify(entry) !== JSON.stringify(e)) entry = e;
      },
      (e: unknown) => {
        if (before === undefined) entry = { kind: "problem", message: messageOf(e) };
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
{:else if inApp}
  <SignInFrame><p role="status">Opening…</p></SignInFrame>
{/if}

<style>
  .quiet,
  .go {
    justify-self: start;
  }
</style>
