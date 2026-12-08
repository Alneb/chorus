<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "./lib/api/client";
  import PasswordLogin from "./lib/PasswordLogin.svelte";
  import { resolveEntry, type Entry } from "./lib/session";

  let entry: Entry | undefined = $state();

  onMount(() => {
    void resolveEntry().then((e) => {
      if (e.kind === "redirect") {
        // OIDC modes: no chorus login page, straight to the identity provider.
        window.location.assign(e.to);
      }
      entry = e;
    });
  });

  async function signOut(): Promise<void> {
    await api.POST("/auth/logout");
    window.location.reload();
  }
</script>

<main>
  <h1>Chorus</h1>
  {#if entry === undefined}
    <p>Loading…</p>
  {:else if entry.kind === "signed-in"}
    <p>Signed in as {entry.me.user}{entry.me.admin ? " (admin)" : ""}.</p>
    <button type="button" onclick={() => void signOut()}>Sign out</button>
  {:else if entry.kind === "redirect"}
    <p>Taking you to the sign-in page…</p>
  {:else if entry.kind === "password-form"}
    <PasswordLogin />
  {:else}
    <p role="alert">{entry.message}</p>
  {/if}
</main>
