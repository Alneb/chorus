<script lang="ts">
  // The apps and phones that use this account.
  import { api, type Schemas } from "../../api/client";
  import { must, mustBeDone } from "../../data";
  import { ago } from "../../format";
  import { notices } from "../../notices.svelte";
  import { QUALITIES } from "../../quality";
  import { standing } from "../../standing.svelte";
  import { ask } from "../ask.svelte";
  import Load from "../Load.svelte";
  import { menu } from "../menu.svelte";
  type Device = Schemas["DeviceDto"];
  /** The person is an administrator: their chorus apps may be let manage the server too. */
  let { admin = false }: { admin?: boolean } = $props();
  const manages = (d: Device): boolean => d.scopes.includes("admin");
  type Kind = Device["kind"];
  const KINDS: Record<Kind, string> = {
    chorus_app: "chorus app", subsonic_app: "music app", scrobbler: "scrobbler", capture: "recorder", jellyfin_app: "Jellyfin app", server: "server",
  };

  let devices: Device[] = $state.raw([]);
  /** Shown once, right after making it, or when asked for. */
  let secret: { name: string; user: string; password: string } | { name: string; key: string } | undefined = $state.raw();
  let name = $state("");
  let kind: "subsonic_app" | "scrobbler" = $state("subsonic_app");

  const load = async (): Promise<void> => {
    devices = must(await api.GET("/api/devices")).filter((d) => !d.revoked);
  };

  async function show(d: { id: Device["id"]; name: string }): Promise<void> {
    const p = must(await api.GET("/api/devices/{id}/password", { params: { path: { id: d.id } } }));
    secret = { name: d.name, user: p.username, password: p.app_password };
  }

  async function add(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const made = must(await api.POST("/api/devices", { body: { name: name.trim(), kind } }));
    if (made.app_password === null || made.app_password === undefined) secret = { name: made.device_name, key: made.api_key };
    else await show({ id: made.device_id, name: made.device_name });
    name = "";
    await load();
  }

  /** Its own sound quality, for an app that can't choose one itself. */
  async function choose(e: MouseEvent, d: Device): Promise<void> {
    // The button is only known now, not after the answer.
    menu.open(e, []);
    const params = { path: { id: d.id } };
    const { quality: own } = must(await api.GET("/api/devices/{id}/stream-quality", { params }));
    const set = (quality: Schemas["StreamQuality"] | null): void => {
      notices.attempt(api.PUT("/api/devices/{id}/stream-quality", { params, body: { quality } }).then(must));
    };
    menu.open(e, [
      { label: "As in Sound quality", checked: own === null || own === undefined, act: () => { set(null); } },
      ...QUALITIES.map(([q, label]) => ({ label, checked: own?.wifi === q && own.mobile === q, act: () => { set({ wifi: q, mobile: q }); } })),
    ]);
  }

  /** Let a chorus app manage the server (the Server page in the app), or stop it. */
  async function manage(d: Device): Promise<void> {
    const on = !manages(d);
    if (on && !(await ask.sure({ title: `Let “${d.name}” manage the server?`, text: "It can then change server settings, people and folders, like you can here. Turn it off any time; a lost phone should be removed.", action: "Allow" }))) return;
    must(await api.POST("/api/devices/{id}/admin", { params: { path: { id: d.id } }, body: { admin: on } }));
    await load();
  }

  async function remove(d: Device): Promise<void> {
    if (!(await ask.sure({ title: `Remove “${d.name}”?`, text: "It can no longer sign in. What it played stays in your history.", action: "Remove" }))) return;
    mustBeDone(await api.DELETE("/api/devices/{id}", { params: { path: { id: d.id } } }));
    if (secret?.name === d.name) secret = undefined;
    await load();
  }
</script>

<!-- Subsonic and scrobbling speak of the library: closed to a guest, whose apps are chorus's own. -->
{#if !standing.guest}<fieldset>
  <legend>A password for another app</legend>
  <p><small>Music apps that speak Subsonic (Symfonium, Feishin, Tempo…) sign in with your user name and a password of their own, made here. Each app gets its own, so removing one leaves the others working. A scrobbler gets a key instead.</small></p>
  <form onsubmit={(e) => { notices.attempt(add(e)); }}>
    <input class="field" aria-label="Name of the app" placeholder="Symfonium on my phone" maxlength="80" bind:value={name} />
    <select class="field" aria-label="Kind" bind:value={kind}><option value="subsonic_app">Music app (Subsonic)</option><option value="scrobbler">Scrobbler</option></select>
    <button type="submit" class="quiet" disabled={name.trim() === ""}>Make a password</button>
  </form>
  {#if secret !== undefined}
    <div class="secret" role="status">
      <p>For <b>{secret.name}</b>:</p>
      {#if "key" in secret}{@render copy("Key", secret.key)}<p><small>Copy it now; it is not shown again.</small></p>
      {:else}{@render copy("Server", window.location.origin)}{@render copy("User", secret.user)}{@render copy("Password", secret.password)}{/if}
      <button type="button" class="quiet small" onclick={() => { secret = undefined; }}>Done</button>
    </div>
  {/if}
</fieldset>{/if}

{#snippet copy(label: string, value: string)}
  <p>{label} <code>{value}</code> <button type="button" class="quiet small" onclick={() => { notices.attempt(navigator.clipboard.writeText(value).then(() => { notices.say(`${label} copied.`); })); }}>Copy</button></p>
{/snippet}

<fieldset>
  <legend>Your apps and devices</legend>
  <p><small>Everything signed in as you, apart from browsers. Remove one you no longer use, or a lost phone: it is signed out at once.</small></p>
  <Load {load}>
    <ul>
      {#each devices as d (d.id)}
        <li>
          <b class="cut">{d.name}</b><small>{KINDS[d.kind]}{manages(d) ? " · manages the server" : ""} · {d.last_seen_at === null || d.last_seen_at === undefined ? "never used" : `used ${ago(d.last_seen_at)}`}</small>
          {#if d.kind === "chorus_app" && (admin || manages(d))}<button type="button" class="quiet small" onclick={() => { notices.attempt(manage(d)); }}>{manages(d) ? "Stop managing the server" : "Let it manage the server"}</button>{/if}
          {#if d.legacy_login}<button type="button" class="quiet small" onclick={() => { notices.attempt(show(d)); }}>Show password</button>{/if}
          {#if d.kind !== "scrobbler"}<button type="button" class="quiet small" onclick={(e) => { notices.attempt(choose(e, d)); }}>Sound quality…</button>{/if}
          <button type="button" class="quiet small" onclick={() => { notices.attempt(remove(d)); }}>Remove</button>
        </li>
      {:else}
        <li><small>None yet.</small></li>
      {/each}
    </ul>
  </Load>
</fieldset>

<style>
  li small {
    flex: 1;
  }
  .secret {
    flex-basis: 100%;
    display: grid;
    justify-items: start;
    gap: 6px;
    padding: 14px 16px;
    border: 1px solid var(--accent);
    border-radius: var(--radius-control);
  }
  code {
    font-size: 15px;
    user-select: all;
  }
</style>
