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
  import Libraries from "./Libraries.svelte";
  type User = Schemas["UserDto"];
  const { me }: { me: string } = $props();

  let users: User[] = $state.raw([]);
  let libraries: Schemas["LibraryDto"][] = $state.raw([]);
  /** Where a new library's folder may be made; the server found no place, or is from before libraries. */
  let beside: string | undefined = $state();
  /** The folder of a new person's library, once it is typed over. */
  let typed: string | undefined = $state();
  let name = $state("");
  let password = $state("");
  /** What a new person may do; nobody is given the library by not looking. */
  let kind: "guest" | "member" | "own" | undefined = $state();
  /** Who was just added, with what they need to sign in. */
  let added: { name: string; password: string } | undefined = $state.raw();
  const address = window.location.origin;
  /** Whose password is being typed. */
  let changing: User["id"] | undefined = $state();
  let next = $state("");

  const OWN_IS = "Music of their own: they add to it, and neither of you sees the other’s.";
  const GUEST_CAN = "They have everything you have, with a library of their own that starts empty: they find music on the streaming services, love it, and keep albums, playlists and a history.";
  const GUEST_CANNOT = "They don’t see your library, and can’t save files on this server. In the chorus app they can keep songs on their own device.";
  const GUEST_COSTS = "What they play goes through this server.";

  const folderFor = (who: string): string => (beside === undefined || who === "" ? "" : `${beside === "/" ? "" : beside}/${who}`);
  const folder = $derived(typed ?? folderFor(name.trim()));
  const names = $derived(new Map<string, string>(users.map((u) => [u.id, u.name])));
  const libraryOf = (u: User): Schemas["LibraryDto"] | undefined => libraries.find((l) => l.people.includes(u.id));

  function shown(all: Schemas["LibrariesDto"]): void {
    libraries = all.libraries;
    beside = all.beside ?? undefined;
  }

  const load = async (): Promise<void> => {
    const [people, all] = await Promise.all([api.GET("/api/admin/users"), api.GET("/api/admin/libraries")]);
    users = must(people);
    // A server from before libraries has no such list, and its people are here all the same.
    if (all.data !== undefined || all.response.status !== 404) shown(must(all));
  };
  const at = (u: User): { params: { path: { user: User["id"] } } } => ({ params: { path: { user: u.id } } });

  async function add(): Promise<void> {
    // Somebody with a library of their own is a guest until it is there: never a look at another's.
    const made = must(await api.POST("/api/admin/users", { body: { name: name.trim(), password: password === "" ? null : password, guest: kind !== "member" } }));
    const [own, path] = [kind === "own", folder];
    added = { name: made.name, password };
    name = password = "";
    kind = typed = undefined;
    await load();
    if (own) await makeLibrary(made, path);
    await load();
  }

  async function makeLibrary(u: Pick<User, "id" | "name">, path: string): Promise<void> {
    const answer = await api.POST("/api/admin/libraries", { body: { name: u.name, path: path.trim(), person: u.id } });
    if (answer.data === undefined) notices.say(`${u.name} is a guest for now: their library could not be made. Try again in their menu.`);
    shown(must(answer));
  }

  async function ownLibrary(u: User): Promise<void> {
    const text = `${OWN_IS} It is made if it isn’t there; music already in it is read. Their playlists and history stay.`;
    const path = await ask.name({ title: `A library of their own for ${u.name}`, text, action: "Make it", name: folderFor(u.name), what: "Folder" });
    if (path === undefined) return;
    await makeLibrary(u, path);
    await load();
  }

  async function useLibrary(u: User, l: Schemas["LibraryDto"]): Promise<void> {
    const text = `${u.name} sees and plays what is in it, and no longer what is in ${libraryOf(u)?.name ?? "their old one"}. No file is moved.`;
    if (!(await ask.sure({ title: `Give ${u.name} the library “${l.name}”?`, text, action: "Give it" }))) return;
    mustBeDone(await api.PUT("/api/admin/users/{user}/library", { ...at(u), body: { library: l.id } }));
    await load();
  }

  async function setPassword(u: User): Promise<void> {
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
    const own = libraryOf(u);
    const text = [
      `Now: ${u.name} is signed out everywhere and can’t sign in, and nothing more is sent to their ListenBrainz or Last.fm.`,
      `On ${date(Date.now() + LEAVING_FOR)}: their playlists, loves, history and settings are erased, and the keys to those services. A playlist they share goes to somebody in it.`,
      ...(own?.people.length === 1 && libraries.length > 1 ? [`The library “${own.name}” and its files stay, for nobody to see until you give it to somebody.`] : []),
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

  const role = (u: User): string => [u.disabled ? "locked out" : u.admin ? "administrator" : u.guest === true ? "guest, saves no files here" : u.curator ? "may tidy the library" : "listener", libraries.length > 1 && u.guest !== true ? `library: ${libraryOf(u)?.name ?? "none"}` : "", count(u.devices, "app"), typeof (u.admin ? u.admin_by_group : u.guest_by_group) === "boolean" ? "by their group at the sign-in service" : "", u.signs_in_again === true ? "their apps wait until they sign in again" : "", u.has_password ? "" : "no password", `since ${day(u.created_at).replace(/^(To|Yester)day$/u, (d) => d.toLowerCase())}`].filter((x) => x !== "").join(" · ");

  async function setGuest(u: User): Promise<void> {
    const on = u.guest !== true;
    const text = on
      ? `${GUEST_CAN} ${GUEST_CANNOT} What waits in their player is taken out. ${GUEST_COSTS}`
      : `They will see and play the whole library${libraries.length > 1 ? ` “${(libraryOf(u) ?? libraries[0])?.name ?? ""}”` : ""}, like everybody who isn’t a guest.`;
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
      ...(libraries.length > 0 && u.guest !== true && libraryOf(u) !== libraries[0] ? [] : [{ label: "A library of their own…", act: () => { notices.attempt(ownLibrary(u)); } }]),
      ...(u.guest === true ? [] : libraries.filter((l) => l !== libraryOf(u)).map((l) => ({ label: `Give them “${l.name}”…`, act: () => { notices.attempt(useLibrary(u, l)); } }))),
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
            <form onsubmit={(e) => { notices.submit(e, () => setPassword(u)); }}>
              <input class="field" type="password" aria-label="New password for {u.name}" placeholder="New password" autocomplete="new-password" bind:value={next} />
              <button type="submit" class="quiet" disabled={next === ""}>Set</button>
            </form>
          {/if}
        </li>
      {/each}
    </ul>
  </Load>
</fieldset>
{#if libraries.length > 1}<Libraries all={libraries} {names} changed={shown} />{/if}
<fieldset>
  <legend>Add a person</legend>
  <form onsubmit={(e) => { notices.submit(e, () => add()); }}>
    <input class="field" aria-label="Name of a new person" placeholder="Name" autocomplete="off" bind:value={name} />
    <input class="field" type="password" aria-label="Their password" placeholder="Password" autocomplete="new-password" bind:value={password} />
    <label class="choice kind"><input type="radio" name="kind" value="guest" bind:group={kind} /><span><b>A guest, for a friend</b><small>{GUEST_CAN} {GUEST_CANNOT} {GUEST_COSTS}</small></span></label>
    <label class="choice kind"><input type="radio" name="kind" value="member" bind:group={kind} /><span><b>Somebody who shares your library</b><small>They see and play the whole library, with playlists, loves and a history of their own. They can’t change the library or the server until you let them.</small></span></label>
    <label class="choice kind"><input type="radio" name="kind" value="own" bind:group={kind} /><span><b>Somebody with a library of their own</b><small>{OWN_IS} A song both of you have takes its room once where the disk can share it.</small></span></label>
    {#if kind === "own"}
      <label class="folder">Its folder on the server <input class="field" autocomplete="off" spellcheck="false" placeholder="/libraries/{name.trim() === "" ? "name" : name.trim()}" value={folder} oninput={(e) => { typed = e.currentTarget.value; }} /></label>
    {/if}
    <button type="submit" class="quiet" disabled={name.trim() === "" || kind === undefined || (kind === "own" && folder.trim() === "")}>Add {name.trim() === "" ? "a person" : name.trim()}</button>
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
  .folder {
    flex: 1 1 100%;
    display: grid;
    gap: 4px;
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
