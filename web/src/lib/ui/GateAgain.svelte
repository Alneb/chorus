<script lang="ts">
  // The login page in front of the server wants somebody again: past it without leaving what is open or playing.
  import { invoke } from "@tauri-apps/api/core";
  import { Dialog } from "bits-ui";
  import GateLogin from "../GateLogin.svelte";
  import Problem from "./Problem.svelte";

  let { open = $bindable(false) }: { open?: boolean } = $props();
  let line = $state("");
  let problem: string | undefined = $state();

  async function pass(gate: string): Promise<string | undefined> {
    try {
      await invoke("pass_gate", { gate });
      open = false;
      line = "";
      return undefined;
    } catch (e) {
      const said = typeof e === "object" && e !== null && "message" in e && typeof e.message === "string" ? e.message : undefined;
      return said ?? "The login page still answers.";
    }
  }

  async function send(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    problem = await pass(line);
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="palette-behind" />
    <Dialog.Content class="ask-dialog" aria-label="Sign in to reach your server" aria-describedby={undefined}>
      <div class="inside sign-in">
        {#await invoke<{ host: string } | null>("gate_find", { server: null })}
          <p role="status">Looking for the login page…</p>
        {:then found}
          {#if found !== null}
            <GateLogin host={found.host} {pass} />
          {:else}
            <form onsubmit={(e) => void send(e)}>
              <label>The login page’s header and token <input bind:value={line} type="password" placeholder="X-Token: …" autocomplete="off" required /></label>
              <Problem says={problem} />
              <button type="submit" class="go">Continue</button>
            </form>
          {/if}
        {:catch}
          <p role="alert">The login page doesn’t answer.</p>
        {/await}
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  .inside {
    padding: 24px;
  }
  form {
    display: grid;
    gap: 16px;
  }
</style>
