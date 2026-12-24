<script lang="ts">
  // Lossy files whose song is here in a lossless one too, by folder. They are only told: whoever wants the room
  // deletes them on the server's disk.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must } from "../../data";
  import { count, size } from "../../format";
  import Load from "../Load.svelte";
  import FirstFew from "./FirstFew.svelte";
  type Spares = Schemas["SparesDto"];
  type Folder = Schemas["SpareFolderDto"];
  const load = async (): Promise<Spares> => must(await api.GET("/api/library/spare", { params: { query: { limit: 200 } } }));
  const said = (f: Folder): string => `${f.whole ? `The whole folder, ${count(f.files.length, "file")}` : count(f.files.length, "file")} · ${size(f.bytes)}`;
</script>

<Load on={changes.library} {load}>
  {#snippet children(spares)}
    {#if spares.files === 0}
      <p>No song is here both in a lossy and in a lossless file.</p>
    {:else}
      <p>{count(spares.files, "file")}, {size(spares.bytes)}. chorus deletes none of them: that is for you to do, on the server. Loves, playlists and history stay, as they belong to the song.</p>
      <FirstFew of={spares.folders}>
        {#snippet row(f)}
          <li>
            <details>
              <summary><span class="folder">{f.folder === "" ? "The library’s own folder" : f.folder}</span><small>{said(f)}</small></summary>
              <ul>
                {#each f.files as x (x.name)}
                  <li><span class="folder">{x.name}</span><small>{x.codec.toUpperCase()}{x.kbps === null || x.kbps === undefined ? "" : ` ${x.kbps}`} · {x.kept_codec.toUpperCase()} is in {x.kept}</small></li>
                {/each}
              </ul>
            </details>
          </li>
        {/snippet}
      </FirstFew>
    {/if}
  {/snippet}
</Load>

<style>
  p,
  small {
    color: var(--ink-soft);
  }
  li {
    padding-block: 8px;
  }
  summary {
    cursor: pointer;
  }
  small {
    display: block;
    overflow-wrap: anywhere;
  }
  /* Under its name, past the arrow. */
  summary small {
    margin-left: 16px;
  }
  .folder {
    overflow-wrap: anywhere;
  }
  details ul {
    padding-inline-start: 16px;
  }
</style>
