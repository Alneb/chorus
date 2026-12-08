<script lang="ts">
  // The password form (mode `local` only). Bare HTML on purpose: real design waits for M7.
  import { api } from "./api/client";

  let username = $state("");
  let password = $state("");
  let error = $state("");
  let busy = $state(false);

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    busy = true;
    error = "";
    const { response, error: refused } = await api.POST("/auth/login", { body: { username, password } });
    busy = false;
    if (response.status === 204) {
      window.location.reload();
      return;
    }
    error = refused?.error ?? `Sign-in failed (${String(response.status)}).`;
  }
</script>

<form onsubmit={(e) => void submit(e)}>
  <h2>Sign in</h2>
  <p>
    <label>Username <input name="username" autocomplete="username" required bind:value={username} /></label>
  </p>
  <p>
    <label
      >Password <input
        name="password"
        type="password"
        autocomplete="current-password"
        required
        bind:value={password}
      /></label
    >
  </p>
  {#if error !== ""}
    <p role="alert">{error}</p>
  {/if}
  <p><button type="submit" disabled={busy}>Sign in</button></p>
</form>
