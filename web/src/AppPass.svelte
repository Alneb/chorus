<script lang="ts">
  // /app-pass: the chorus app can't sign in at a login page in front of this server, the person's browser can. The app
  // opens this page with a key of its own; the answer goes back to it in a link only that key opens
  // (docs/design/APP.md §5).
  import { onMount } from "svelte";
  import { api } from "./lib/api/client";
  import PasswordLogin from "./lib/PasswordLogin.svelte";
  import { refusalWords } from "./lib/pairing";
  import { prefs } from "./lib/prefs.svelte";
  import { resolveEntry, type Entry } from "./lib/session";
  import SignInFrame from "./lib/SignInFrame.svelte";
  import Icon from "./lib/ui/Icon.svelte";

  prefs.apply();
  const key = new URLSearchParams(window.location.search).get("key") ?? "";
  let entry: Entry | undefined = $state();
  let problem = $state("");
  let busy = $state(false);
  /** The link back to the app, once there is one. */
  let back = $state("");

  onMount(() => {
    void resolveEntry(window.location.pathname + window.location.search).then(
      (e) => {
        if (e.kind === "redirect") window.location.assign(e.to);
        entry = e;
      },
      () => {
        entry = { kind: "problem", message: "chorus can't be reached. Check the connection and reload the page." };
      },
    );
  });

  async function give(): Promise<void> {
    busy = true;
    problem = "";
    const { data, error, response } = await api.POST("/api/auth/app-pass", { body: { key } }).finally(() => (busy = false));
    if (data === undefined) {
      if (response.status === 404) problem = "This server has no pass for apps yet. Whoever runs it sets one: see “Apps behind a login gate” in chorus's deployment guide.";
      else problem = response.status === 400 ? "Open this page from the chorus app." : refusalWords(response.status, error.error);
      return;
    }
    back = `chorus://pass?sealed=${data.sealed}`;
    window.location.assign(back);
  }
</script>

<svelte:head><title>Let the app through · chorus</title></svelte:head>

<SignInFrame title="Let the app through" note={entry?.kind === "signed-in" ? `Signed in as ${entry.me.user}` : undefined}>
  {#if entry === undefined}
    <p>Checking who you are…</p>
  {:else if entry.kind === "redirect"}
    <p>Taking you to the sign-in page…</p>
  {:else if entry.kind === "password-form"}
    <PasswordLogin />
  {:else if entry.kind === "problem"}
    <p role="alert">{entry.message}</p>
  {:else}
    {#if back === ""}
      <p>The chorus app on this phone wants to pass the login page in front of your server. Say yes only if you just started this in the app.</p>
    {:else}
      <p role="status">Back to the app. If it didn't open by itself, press the button.</p>
    {/if}
    {#if problem !== ""}<p role="alert">{problem}</p>{/if}
    {#if back === ""}
      <button type="button" class="go" disabled={busy} onclick={() => void give()}><Icon name="check" />Let it through</button>
    {:else}
      <a class="go" href={back}>Open the app</a>
    {/if}
  {/if}
</SignInFrame>

<style>
  .go {
    justify-content: center;
  }
</style>
