<script lang="ts">
  import { api } from "../../api/client";
  import { must, mustBeDone, Refused } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { signOut } from "../../session";
  import { ask } from "../ask.svelte";
  import Load from "../Load.svelte";
  const { user, admin }: { user: string; admin: boolean } = $props();
  let current = $state("");
  let fresh = $state("");
  /** A second press would be told that the password it just changed is wrong. */
  let changing = $state(false);

  const methods = async (): Promise<boolean> => must(await api.GET("/api/auth/methods")).methods.includes("password");

  async function change(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    if (changing) return;
    changing = true;
    try {
      const answer = await api.PUT("/api/me/password", { body: { current, new: fresh } });
      if (answer.response.status === 401) throw new Refused("“Password now” isn’t right.", 401);
      mustBeDone(answer);
      current = fresh = "";
      notices.say("Your password is changed.");
    } finally {
      changing = false;
    }
  }

  async function everywhere(): Promise<void> {
    const text = "Every browser has to sign in again, this one too. Apps and devices keep working.";
    if (!(await ask.sure({ title: "Sign out everywhere?", text, action: "Sign out" }))) return;
    const { sessions } = must(await api.POST("/api/me/logout"));
    notices.say(`Signed out of ${count(sessions, "browser")}.`);
    window.location.assign("/");
  }
</script>

<fieldset>
  <legend>Account</legend>
  <p>Signed in as <b>{user}</b>{admin ? ", an administrator" : ""}.</p>
  <button type="button" class="quiet" onclick={() => void signOut()}>Sign out</button>
  <button type="button" class="quiet" onclick={() => { notices.attempt(everywhere()); }}>Sign out everywhere</button>
  <Load load={methods}>
    {#snippet children(has)}
      {#if has}
        <details><summary>Change the password</summary><form onsubmit={(e) => { notices.attempt(change(e)); }}>
          <input hidden name="username" autocomplete="username" value={user} />
          <input class="field" type="password" aria-label="Password now" placeholder="Password now" autocomplete="current-password" bind:value={current} />
          <input class="field" type="password" aria-label="New password" placeholder="New password" autocomplete="new-password" bind:value={fresh} />
          <button type="submit" class="quiet" disabled={fresh === "" || changing}>Change password</button>
        </form></details>
      {/if}
    {/snippet}
  </Load>
</fieldset>

<style>
  form {
    display: flex;
    flex-wrap: wrap;
    flex-basis: 100%;
    gap: 10px;
  }
</style>
