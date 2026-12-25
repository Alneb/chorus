<script lang="ts">
  // The apps and phones that use this account.
  import { ANDROID_APP } from "../../androidApp";
  import { api, type Schemas } from "../../api/client";
  import { inApp } from "../../app";
  import { copyText } from "../../copied";
  import { must, mustBeDone } from "../../data";
  import { ago } from "../../format";
  import { notices } from "../../notices.svelte";
  import { QUALITIES } from "../../quality";
  import { standing } from "../../standing.svelte";
  import { ask } from "../ask.svelte";
  import Icon from "../Icon.svelte";
  import Load from "../Load.svelte";
  import { menu, type Item, type Place } from "../menu.svelte";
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
  let chosen: "subsonic_app" | "scrobbler" = $state("subsonic_app");
  // Music apps play files, and a guest has none (docs/design/GUESTS.md).
  const kind = $derived(standing.guest ? "scrobbler" : chosen);

  const load = async (): Promise<void> => {
    devices = must(await api.GET("/api/devices")).filter((d) => !d.revoked);
  };

  async function show(d: { id: Device["id"]; name: string }): Promise<void> {
    const p = must(await api.GET("/api/devices/{id}/password", { params: { path: { id: d.id } } }));
    secret = { name: d.name, user: p.username, password: p.app_password };
  }

  async function add(): Promise<void> {
    const made = must(await api.POST("/api/devices", { body: { name: name.trim(), kind } }));
    if (made.app_password === null || made.app_password === undefined) secret = { name: made.device_name, key: made.api_key };
    else await show({ id: made.device_id, name: made.device_name });
    name = "";
    await load();
  }

  const choices = (at: Place, d: Device): Item[] => [
    ...(d.legacy_login ? [{ label: "Show its password", act: () => { notices.attempt(show(d)); } }] : []),
    ...(d.kind === "scrobbler" ? [] : [{ label: "Sound quality…", act: () => { notices.attempt(choose(at, d)); } }]),
    ...(d.kind === "chorus_app" && (admin || manages(d)) ? [{ label: manages(d) ? "Stop managing the server" : "Let it manage the server", act: () => { notices.attempt(manage(d)); } }] : []),
    { label: "Remove", split: true, act: () => { notices.attempt(remove(d)); } },
  ];

  /** Its own sound quality, for an app that can't choose one itself. */
  async function choose(at: Place, d: Device): Promise<void> {
    const params = { path: { id: d.id } };
    const { quality: own } = must(await api.GET("/api/devices/{id}/stream-quality", { params }));
    const set = (quality: Schemas["StreamQuality"] | null): void => {
      notices.attempt(api.PUT("/api/devices/{id}/stream-quality", { params, body: { quality } }).then(must));
    };
    menu.show(at, [
      { label: "As in Settings, Playing", checked: own === null || own === undefined, act: () => { set(null); } },
      ...QUALITIES.map(([q, label]) => ({ label, checked: own?.wifi === q && own.mobile === q, act: () => { set({ wifi: q, mobile: q }); } })),
    ], `Sound quality for ${d.name}`);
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

<fieldset>
  <legend>Your apps and devices</legend>
  <a class="go" href="/pair"><Icon name="device" />Pair a phone or computer</a>
  {#if !inApp}<p><small>No app yet? <a href={ANDROID_APP}>Download chorus for Android</a>, open the file and allow it to be installed. Then enter this address in it: {window.location.origin}. For a computer, take it from <a href="https://github.com/Alneb/chorus/releases/latest" target="_blank" rel="noopener">the newest release</a>.</small></p>{/if}
  <p><small>The chorus app shows a code when you set it up: type it there to let the app in.</small></p>
  <p><small>Everything signed in as you, apart from browsers. A lost phone? Remove it here.</small></p>
  <Load {load}>
    <ul>
      {#each devices as d (d.id)}
        <li>
          <b class="cut">{d.name}</b><small>{KINDS[d.kind]}{manages(d) ? " · manages the server" : ""} · {d.last_seen_at === null || d.last_seen_at === undefined ? "never used" : `used ${ago(d.last_seen_at)}`}</small>
          <button type="button" class="round" aria-label="More about {d.name}" aria-haspopup="menu" onclick={(e) => { const at = menu.place(e); menu.show(at, choices(at, d), d.name); }}><Icon name="more" /></button>
        </li>
      {:else}
        <li><small>None yet.</small></li>
      {/each}
    </ul>
  </Load>
</fieldset>

<fieldset>
  <legend>Connect another app</legend>
  {#if standing.guest}<p><small>An app that notes what you play elsewhere signs in with a key made here, as if chorus were ListenBrainz. The address for Pano Scrobbler is {window.location.origin}, for Web Scrobbler {window.location.origin}/1/submit-listens.</small></p>
  {:else}<p><small>Other music apps (Symfonium, Feishin, Tempo…) sign in with your user name and a password made here, one for each app.</small></p>{/if}
  <form onsubmit={(e) => { notices.submit(e, () => add()); }}>
    <input class="field" aria-label="Name of the app" placeholder={standing.guest ? "Web Scrobbler" : "Symfonium on my phone"} maxlength="80" bind:value={name} />
    {#if !standing.guest}<select class="field" aria-label="Kind" bind:value={chosen}><option value="subsonic_app">Music app</option><option value="scrobbler">Scrobbler (gets a key)</option></select>{/if}
    <button type="submit" class="quiet" disabled={name.trim() === ""}>{kind === "scrobbler" ? "Make a key" : "Make a password"}</button>
  </form>
  {#if secret !== undefined}
    <div class="secret" role="status">
      <p>For <b>{secret.name}</b>:</p>
      {#if "key" in secret}{@render copy("Key", secret.key)}<p><small>Copy it now; it is not shown again.</small></p>
      {:else}{@render copy("Server", window.location.origin)}{@render copy("User", secret.user)}{@render copy("Password", secret.password)}{/if}
      <button type="button" class="quiet small" onclick={() => { secret = undefined; }}>Done</button>
    </div>
  {/if}
</fieldset>

{#snippet copy(label: string, value: string)}
  <p>{label} <code>{value}</code> <button type="button" class="quiet small" onclick={() => { notices.attempt(copyText(value).then(() => { notices.say(`${label} copied.`); })); }}>Copy</button></p>
{/snippet}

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
