<script lang="ts">
  import { api, type Schemas } from "../../api/client";
  import { must, mustBeDone } from "../../data";
  import { count, day } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Icon from "../Icon.svelte";
  import Load from "../Load.svelte";
  import { menu } from "../menu.svelte";
  type User = Schemas["UserDto"];
  const { me }: { me: string } = $props();

  let users: User[] = $state.raw([]);
  let name = $state("");
  let password = $state("");
  let guest = $state(false);
  /** Whose password is being typed. */
  let changing: User["id"] | undefined = $state();
  let next = $state("");

  const load = async (): Promise<void> => { users = must(await api.GET("/api/admin/users")); };
  const at = (u: User): { params: { path: { user: User["id"] } } } => ({ params: { path: { user: u.id } } });

  async function add(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    must(await api.POST("/api/admin/users", { body: { name: name.trim(), password: password === "" ? null : password, guest } }));
    notices.say(password === "" ? `${name.trim()} is added. Set a password for them to sign in with.` : `${name.trim()} can sign in now.`);
    name = password = "";
    guest = false;
    await load();
  }

  async function setPassword(e: SubmitEvent, u: User): Promise<void> {
    e.preventDefault();
    mustBeDone(await api.PUT("/api/admin/users/{user}/password", { ...at(u), body: { password: next } }));
    changing = undefined;
    next = "";
    notices.say(`${u.name} has a new password`);
    await load();
  }

  async function disable(u: User): Promise<void> {
    const text = "They are signed out everywhere and their apps must be set up again. Their playlists and history stay.";
    if (!u.disabled && !(await ask.sure({ title: `Lock ${u.name} out?`, text, action: "Lock out" }))) return;
    must(await api.PUT("/api/admin/users/{user}/disabled", { ...at(u), body: { disabled: !u.disabled } }));
    await load();
  }

  async function signOut(u: User): Promise<void> {
    const { sessions } = must(await api.POST("/api/admin/users/{user}/logout", at(u)));
    notices.say(`Signed ${u.name} out of ${count(sessions, "browser")}`);
  }

  const role = (u: User): string => [u.disabled ? "locked out" : u.admin ? "administrator" : u.guest === true ? "guest, without the library" : u.curator ? "may tidy the library" : "listener", count(u.devices, "app"), u.has_password ? "" : "no password", `since ${day(u.created_at)}`].filter((x) => x !== "").join(" · ");

  async function setGuest(u: User): Promise<void> {
    const on = u.guest !== true;
    const text = on
      ? "They can search the streaming services, play songs, love them, and keep playlists and a history of their own. They can’t see or play your library, download to this server, or join shared playlists. What they play goes through this server, at most 60 new songs an hour."
      : "They will see and play the whole library, like everybody who isn’t a guest.";
    if (!(await ask.sure({ title: on ? `Make ${u.name} a guest?` : `Open the library to ${u.name}?`, text, action: on ? "Make them a guest" : "Open the library" }))) return;
    mustBeDone(await api.PUT("/api/admin/users/{user}/guest", { ...at(u), body: { guest: on } }));
    await load();
  }

  async function setAdmin(u: User): Promise<void> {
    const text = "They can change everything here: people and their passwords, the music folders, every setting. They can also take this away from you.";
    if (!u.admin && !(await ask.sure({ title: `Make ${u.name} an administrator?`, text, action: "Make administrator" }))) return;
    mustBeDone(await api.PUT("/api/admin/users/{user}/admin", { ...at(u), body: { admin: !u.admin } }));
    await load();
  }

  function more(e: MouseEvent, u: User): void {
    menu.open(e, [
      { label: "Set a password…", act: () => { changing = u.id; next = ""; } },
      ...(u.admin || u.guest === true ? [] : [{
        label: u.curator ? "May no longer tidy the library" : "May tidy the library",
        act: () => { notices.attempt((async () => { must(await api.PUT("/api/admin/users/{user}/curate", { ...at(u), body: { curator: !u.curator } })); await load(); })()); },
      }]),
      ...(u.name === me ? [] : [
        ...(u.admin || u.curator === true ? [] : [{ label: u.guest === true ? "Open the library to them…" : "Make them a guest…", act: () => { notices.attempt(setGuest(u)); } }]),
        ...(u.guest === true ? [] : [{ label: u.admin ? "No longer an administrator" : "Make administrator…", act: () => { notices.attempt(setAdmin(u)); } }]),
        { label: "Sign out of every browser", act: () => { notices.attempt(signOut(u)); } },
        { label: u.disabled ? "Let in again" : "Lock out…", act: () => { notices.attempt(disable(u)); } },
      ]),
    ]);
  }
</script>

<fieldset>
  <legend>People</legend>
  <Load {load}>
    <ul>
      {#each users as u (u.id)}
        <li>
          <span class="what"><b class="cut">{u.name}</b><small>{role(u)}</small></span>
          <button type="button" class="round" aria-label="More about {u.name}" onclick={(e) => { more(e, u); }}><Icon name="more" /></button>
          {#if changing === u.id}
            <form onsubmit={(e) => { notices.attempt(setPassword(e, u)); }}>
              <input class="field" type="password" aria-label="New password for {u.name}" placeholder="New password" autocomplete="new-password" bind:value={next} />
              <button type="submit" class="quiet" disabled={next === ""}>Set</button>
            </form>
          {/if}
        </li>
      {/each}
    </ul>
    <form onsubmit={(e) => { notices.attempt(add(e)); }}>
      <input class="field" aria-label="Name of a new person" placeholder="Name" autocomplete="off" bind:value={name} />
      <input class="field" type="password" aria-label="Their password" placeholder="Password" autocomplete="new-password" bind:value={password} />
      <label class="choice guest"><input type="checkbox" bind:checked={guest} />A guest: they search, play and keep their own lists, and never see the library</label>
      <button type="submit" class="quiet" disabled={name.trim() === ""}>Add a person</button>
    </form>
  </Load>
</fieldset>

<style>
  .guest {
    flex: 1 1 100%;
  }
</style>
