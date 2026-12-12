<script lang="ts">
  // The password form (mode `local` only).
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
  <label>Username <input name="username" autocomplete="username" required bind:value={username} /></label>
  <label>Password <input name="password" type="password" autocomplete="current-password" required bind:value={password} /></label>
  {#if error !== ""}<p role="alert">{error}</p>{/if}
  <button type="submit" class="go" disabled={busy}>Sign in</button>
</form>

<style>
  form {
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
  .go {
    justify-content: center;
    padding: 0 22px;
    margin-top: 6px;
  }
</style>
