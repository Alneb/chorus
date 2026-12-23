<script lang="ts">
  import { api, type Schemas } from "../../api/client";
  import { copyText } from "../../copied";
  import { must, mustBeDone } from "../../data";
  import { count, date, day } from "../../format";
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
  /** What a new person may do; nobody is given the library by not looking. */
  let kind: "guest" | "member" | undefined = $state();
  /** Who was just added, with what they need to sign in. */
  let added: { name: string; password: string } | undefined = $state.raw();
  const address = window.location.origin;
  /** Whose password is being typed. */
  let changing: User["id"] | undefined = $state();
  let next = $state("");

  const GUEST_CAN = "They can search the streaming services, play songs, love them, and keep playlists and a history of their own.";
  const GUEST_CANNOT = "They can’t see or play your library, download to this server, or join shared playlists.";
  const GUEST_COSTS = "What they play goes through this server, at most 60 new songs an hour.";

  const load = async (): Promise<void> => { users = must(await api.GET("/api/admin/users")); };
  const at = (u: User): { params: { path: { user: User["id"] } } } => ({ params: { path: { user: u.id } } });

  async function add(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const made = must(await api.POST("/api/admin/users", { body: { name: name.trim(), password: password === "" ? null : password, guest: kind === "guest" } }));
    added = { name: made.name, password };
    name = password = "";
    kind = undefined;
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
    const text = "They are signed out everywhere and their apps must be set up again. Nothing is sent to their ListenBrainz or Last.fm. Their playlists and history stay.";
    if (!u.disabled && !(await ask.sure({ title: `Lock ${u.name} out?`, text, action: "Lock out" }))) return;
    must(await api.PUT("/api/admin/users/{user}/disabled", { ...at(u), body: { disabled: !u.disabled } }));
    await load();
  }

  /** An account that is deleted stays this long, and can be brought back (`LEAVING_FOR_MS`, chorus-store). */
  const LEAVING_FOR = 30 * 86_400_000;

  async function remove(u: User): Promise<void> {
    const text = [
      `Now: ${u.name} is signed out everywhere and can’t sign in, and nothing more is sent to their ListenBrainz or Last.fm.`,
      `On ${date(Date.now() + LEAVING_FOR)}: their playlists, loves, history and settings are erased, and the keys to those services. A playlist they share goes to somebody in it.`,
      "Until then you can bring them back. What they already sent to ListenBrainz or Last.fm stays there.",
    ].join("\n\n");
    if (!(await ask.sure({ title: `Delete ${u.name}’s account?`, text, action: "Delete the account" }))) return;
    const { erase_at } = must(await api.DELETE("/api/admin/users/{user}", at(u)));
    notices.say(`${u.name}’s account is off. It is erased on ${date(erase_at)}.`);
    await load();
  }

  async function restore(u: User): Promise<void> {
    mustBeDone(await api.POST("/api/admin/users/{user}/restore", at(u)));
    await load();
    const locked = users.find((x) => x.id === u.id)?.disabled === true;
    notices.say(locked ? `${u.name} is back, and still locked out as before` : `${u.name} is back. Their apps must be set up again.`);
  }

  async function signOut(u: User): Promise<void> {
    const { sessions } = must(await api.POST("/api/admin/users/{user}/logout", at(u)));
    notices.say(`Signed ${u.name} out of ${count(sessions, "browser")}`);
  }

  /** Said where a right is switched that a group at the sign-in service gives or takes. */
  const BY_GROUP = "A group at your sign-in service decides this, and decides it again at their next sign-in. Change the group there to make it last.";

  const role = (u: User): string => [u.disabled ? "locked out" : u.admin ? "administrator" : u.guest === true ? "guest, without the library" : u.curator ? "may tidy the library" : "listener", count(u.devices, "app"), typeof (u.admin ? u.admin_by_group : u.guest_by_group) === "boolean" ? "by their group at the sign-in service" : "", u.signs_in_again === true ? "their apps wait until they sign in again" : "", u.has_password ? "" : "no password", `since ${day(u.created_at)}`].filter((x) => x !== "").join(" · ");

  async function setGuest(u: User): Promise<void> {
    const on = u.guest !== true;
    const text = on
      ? `${GUEST_CAN} ${GUEST_CANNOT} What waits in their player is taken out. ${GUEST_COSTS}`
      : "They will see and play the whole library, like everybody who isn’t a guest.";
    const lasts = typeof u.guest_by_group === "boolean" ? `\n\n${BY_GROUP}` : "";
    if (!(await ask.sure({ title: on ? `Make ${u.name} a guest?` : `Open the library to ${u.name}?`, text: text + lasts, action: on ? "Make them a guest" : "Open the library" }))) return;
    mustBeDone(await api.PUT("/api/admin/users/{user}/guest", { ...at(u), body: { guest: on } }));
    await load();
  }

  async function setAdmin(u: User): Promise<void> {
    const byGroup = typeof u.admin_by_group === "boolean";
    const title = u.admin ? `Should ${u.name} no longer be an administrator?` : `Make ${u.name} an administrator?`;
    const text = [
      ...(u.admin ? [] : ["They can change everything here: people and their passwords, the music folders, every setting. They can also take this away from you."]),
      ...(byGroup ? [BY_GROUP] : []),
    ].join("\n\n");
    if (text !== "" && !(await ask.sure({ title, text, action: byGroup ? "Change it until then" : "Make administrator" }))) return;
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
        { label: "Delete the account…", act: () => { notices.attempt(remove(u)); } },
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
          {#if typeof u.erase_at === "number"}
            <span class="what"><b class="cut">{u.name}</b><small>deleted · can’t sign in · everything of theirs is erased on {date(u.erase_at)}</small></span>
            <button type="button" class="quiet small" onclick={() => { notices.attempt(restore(u)); }}>Bring back</button>
          {:else}
            <span class="what"><b class="cut">{u.name}</b><small>{role(u)}</small></span>
            <button type="button" class="round" aria-label="More about {u.name}" onclick={(e) => { more(e, u); }}><Icon name="more" /></button>
          {/if}
          {#if changing === u.id}
            <form onsubmit={(e) => { notices.attempt(setPassword(e, u)); }}>
              <input class="field" type="password" aria-label="New password for {u.name}" placeholder="New password" autocomplete="new-password" bind:value={next} />
              <button type="submit" class="quiet" disabled={next === ""}>Set</button>
            </form>
          {/if}
        </li>
      {/each}
    </ul>
  </Load>
</fieldset>
<fieldset>
  <legend>Add a person</legend>
  <form onsubmit={(e) => { notices.attempt(add(e)); }}>
    <input class="field" aria-label="Name of a new person" placeholder="Name" autocomplete="off" bind:value={name} />
    <input class="field" type="password" aria-label="Their password" placeholder="Password" autocomplete="new-password" bind:value={password} />
    <label class="choice kind"><input type="radio" name="kind" value="guest" bind:group={kind} /><span><b>A guest, for a friend</b><small>{GUEST_CAN} {GUEST_CANNOT} {GUEST_COSTS}</small></span></label>
    <label class="choice kind"><input type="radio" name="kind" value="member" bind:group={kind} /><span><b>Somebody who shares your library</b><small>They see and play the whole library, with playlists, loves and a history of their own. They can’t change the library or the server until you let them.</small></span></label>
    <button type="submit" class="quiet" disabled={name.trim() === "" || kind === undefined}>Add {name.trim() === "" ? "a person" : name.trim()}</button>
  </form>
  {#if added !== undefined}
    {@const them = added}
    <div class="added" role="status">
      <p><b>{them.name}</b> is added. {them.password === "" ? "They have no password yet: set one in their menu above. Then" : "Now"} tell them where to sign in, in a browser or in the chorus app:</p>
      <p><code>{address}</code>, as <code>{them.name}</code>{them.password === "" ? "" : ", with the password you typed"}</p>
      <p>
        <button type="button" class="quiet small" onclick={() => { notices.attempt(copyText(`${address}\nUser name: ${them.name}`).then(() => { notices.say("Copied, without the password."); })); }}>Copy address and name</button>
        <button type="button" class="quiet small" onclick={() => { added = undefined; }}>Done</button>
      </p>
    </div>
  {/if}
</fieldset>

<style>
  .kind {
    flex: 1 1 100%;
    align-items: start;
  }
  .kind span {
    display: grid;
    gap: 2px;
  }
  .kind small {
    color: var(--ink-soft);
  }
  .added {
    flex-basis: 100%;
    display: grid;
    gap: 6px;
    padding: 14px 16px;
    border: 1px solid var(--accent);
    border-radius: var(--radius-control);
  }
  .added p {
    margin: 0;
  }
  code {
    user-select: all;
  }
</style>
