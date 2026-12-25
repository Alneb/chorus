<script lang="ts">
  // The libraries of this server, once there are several: whose music lies where.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count, size } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Icon from "../Icon.svelte";
  import { menu } from "../menu.svelte";
  type Library = Schemas["LibraryDto"];
  const { all, names, changed }: {
    all: Library[];
    /** People's names by their id. */
    names: ReadonlyMap<string, string>;
    changed: (all: Schemas["LibrariesDto"]) => void;
  } = $props();
  const GB = 1e9;
  const room = (l: Library): string => (l.space_limit === null || l.space_limit === undefined ? size(l.bytes) : `${size(l.bytes)} of ${size(l.space_limit)}`);
  const at = (l: Library): { params: { path: { id: Library["id"] } } } => ({ params: { path: { id: l.id } } });

  async function set(l: Library, body: Schemas["LibraryPatch"]): Promise<void> {
    changed(must(await api.PATCH("/api/admin/libraries/{id}", { ...at(l), body })));
  }

  async function rename(l: Library): Promise<void> {
    const name = await ask.name({ title: "Rename the library", action: "Rename", name: l.name });
    if (name !== undefined) await set(l, { name });
  }

  async function folder(l: Library): Promise<void> {
    const download_dir = await ask.name({ title: `Where do ${l.name}’s downloads go?`, text: "A folder inside this library.", action: "Save", name: l.download_dir ?? l.folders[0] ?? "", what: "Folder" });
    if (download_dir !== undefined) await set(l, { download_dir });
  }

  async function limit(l: Library): Promise<void> {
    const now = l.space_limit === null || l.space_limit === undefined ? "" : String(l.space_limit / GB);
    const typed = await ask.name({ title: `How much may ${l.name} hold?`, text: "In GB; 0 for no limit. What is there stays.", action: "Save", name: now, what: "GB" });
    if (typed === undefined) return;
    const gb = Number(typed.trim().replace(",", "."));
    if (!Number.isFinite(gb) || gb < 0) throw new Error("Type a number of GB, or 0 for no limit.");
    await set(l, { space_limit: Math.round(gb * GB) });
  }

  async function remove(l: Library): Promise<void> {
    const text = `chorus forgets its ${count(l.files, "file")}. They stay on the disk, in ${l.folders.join(", ")}.`;
    if (!(await ask.sure({ title: `Take out “${l.name}”?`, text, action: "Take out" }))) return;
    changed(must(await api.DELETE("/api/admin/libraries/{id}", at(l))));
  }

  function more(e: MouseEvent, l: Library, first: boolean): void {
    menu.open(e, [
      { label: "Rename…", act: () => { notices.attempt(rename(l)); } },
      ...(first ? [] : [{ label: "Where downloads go…", act: () => { notices.attempt(folder(l)); } }, { label: "Space limit…", act: () => { notices.attempt(limit(l)); } }]),
      ...(first || l.people.length > 0 ? [] : [{ label: "Take out…", act: () => { notices.attempt(remove(l)); } }]),
    ]);
  }
</script>

<fieldset>
  <legend>Libraries</legend>
  <ul>
    {#each all as l, i (l.id)}
      <li>
        <span class="what">
          <b class="cut">{l.name}</b>
          <small class="cut">{l.people.length === 0 ? "nobody uses it" : l.people.map((p) => names.get(p) ?? "").join(", ")} · {count(l.files, "file")}, {room(l)} · {l.folders.join(", ")}</small>
        </span>
        <button type="button" class="round" aria-haspopup="menu" aria-label="More about {l.name}" onclick={(e) => { more(e, l, i === 0); }}><Icon name="more" /></button>
      </li>
    {/each}
  </ul>
</fieldset>
