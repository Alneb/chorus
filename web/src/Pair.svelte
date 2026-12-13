<script lang="ts">
  // /pair: approve or deny a device pairing (docs/design/AUTH.md §"Device pairing").
  // Bare on purpose (owner, session 004): unstyled semantic HTML; design comes with M6.
  // The person must be signed in (session cookie, or the trusted proxy's user). Signed out, the
  // OIDC login comes back here with the code (`return_to`); in mode local the password form shows.
  import { onMount } from "svelte";
  import { api, type Schemas } from "./lib/api/client";
  import PasswordLogin from "./lib/PasswordLogin.svelte";
  import { resolveEntry, type Entry } from "./lib/session";

  let entry: Entry | undefined = $state();

  onMount(() => {
    void resolveEntry(window.location.pathname + window.location.search).then((e) => {
      if (e.kind === "redirect") {
        window.location.assign(e.to);
      }
      entry = e;
    });
  });

  let code = $state(new URLSearchParams(window.location.search).get("code") ?? "");
  let pending: Schemas["PendingPairing"] | null = $state(null);
  let result = $state("");

  async function show(): Promise<void> {
    pending = null;
    const { data, error } = await api.POST("/api/auth/device/pending", { body: { user_code: code } });
    if (data === undefined) {
      result = error.error;
      return;
    }
    pending = data;
    result = "";
  }

  async function decide(approve: boolean): Promise<void> {
    const path = approve ? "/api/auth/device/approve" : "/api/auth/device/deny";
    const { data, error } = await api.POST(path, { body: { user_code: code } });
    pending = null;
    if (data === undefined) {
      result = error.error;
      return;
    }
    result = approve
      ? `Approved: "${data.device_name}" will receive its key in a few seconds.`
      : `Denied: "${data.device_name}" gets no key.`;
  }
</script>

<main>
  <h1>Pair a device</h1>
  {#if entry === undefined}
    <p>Loading…</p>
  {:else if entry.kind === "redirect"}
    <p>Taking you to the sign-in page…</p>
  {:else if entry.kind === "password-form"}
    <PasswordLogin />
  {:else if entry.kind === "problem"}
    <p role="alert">{entry.message}</p>
  {:else}
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void show();
    }}
  >
    <label>Code shown on the device <input name="code" bind:value={code} autocomplete="off" /></label>
    <button type="submit">Look up</button>
  </form>
  {#if pending !== null}
    <p>
      "{pending.device_name}" ({pending.kind}) asks to use your account. It asked {pending.age} s
      ago from {pending.requested_from ?? "an unknown address"}; the code expires in
      {pending.expires_in} s. Approve only a device you are setting up right now.
    </p>
    {#if pending.admin}
      <p class="asks"><strong>It also asks to manage the server</strong> (settings, people, folders).
        Approving grants that only if you are an administrator; you can take it back under Settings → Apps and devices.</p>
    {/if}
    <button type="button" onclick={() => void decide(true)}>Approve</button>
    <button type="button" onclick={() => void decide(false)}>Deny</button>
  {/if}
  <p role="status">{result}</p>
  {/if}
</main>
