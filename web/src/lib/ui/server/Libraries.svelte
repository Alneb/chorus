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

  async function remove(l: Library): Promise<void> {
    const text = `chorus forgets its ${count(l.files, "file")}. They stay on the disk, in ${l.folders.join(", ")}.`;
    if (!(await ask.sure({ title: `Take out “${l.name}”?`, text, action: "Take out" }))) return;
    changed(must(await api.DELETE("/api/admin/libraries/{id}", at(l))));
  }

  function more(e: MouseEvent, l: Library, first: boolean): void {
    menu.open(e, [
      { label: "Rename…", act: () => { notices.attempt(rename(l)); } },
      ...(first ? [] : [{ label: "Where downloads go…", act: () => { notices.attempt(folder(l)); } }]),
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
          <small class="cut">{l.people.length === 0 ? "nobody uses it" : l.people.map((p) => names.get(p) ?? "").join(", ")} · {count(l.files, "file")}, {size(l.bytes)} · {l.folders.join(", ")}</small>
        </span>
        <button type="button" class="round" aria-label="More about {l.name}" onclick={(e) => { more(e, l, i === 0); }}><Icon name="more" /></button>
      </li>
    {/each}
  </ul>
</fieldset>
