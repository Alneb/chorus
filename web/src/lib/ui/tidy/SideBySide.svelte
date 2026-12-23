<script lang="ts">
  // An edition's songs beside what the sources' records of it say, track by track; what differs stands out.
  import { api, type Schemas } from "../../api/client";
  import { edition, must } from "../../data";
  import { clock } from "../../format";
  import { apart, here, lines, there, type Line } from "../../sideBySide";
  import { source } from "../../tidy";
  import Load from "../Load.svelte";
  type Record = Schemas["RecordRefDto"];
  const { release, records }: { release: Schemas["ReleaseUid"]; records: readonly Record[] } = $props();

  const read = async ({ source: from, kind, external_id }: Record): Promise<Schemas["RecordDto"]> =>
    must(await api.GET("/api/metadata/records/{source}/{kind}/{external_id}", { params: { path: { source: from, kind, external_id } } }));
  async function load(): Promise<Line[]> {
    const [mine, ...theirs] = await Promise.all([edition(release), ...records.map(read)]);
    return lines([here(mine.media), ...theirs.map((r) => there(r.tracks))]);
  }
  const same = (l: Line): boolean => l.songs.slice(1).every((s) => { const d = apart(l.songs[0], s); return !d.title && !d.length; });
</script>

<Load {load} waiting="Asking for their songs…">
  {#snippet children(all)}
    {@const discs = new Set(all.map((l) => l.disc)).size > 1}
    {@const differ = all.filter((l) => !same(l)).length}
    <p role="status"><small>{all.every((l) => l.songs.slice(1).every((x) => x === undefined)) ? "It doesn’t say which songs are on it." : differ === 0 ? "Every song agrees." : `${String(differ)} of ${String(all.length)} songs differ.`}</small></p>
    <div class="wide">
      <table>
        <thead><tr><th scope="col"><span class="hidden">Number</span></th><th scope="col">Here</th>{#each records as r (r.source + r.external_id)}<th scope="col">{source(r.source)}</th>{/each}</tr></thead>
        <tbody>
          {#each all as l (`${String(l.disc)} ${String(l.position)}`)}
            <tr>
              <th scope="row">{discs ? `${String(l.disc)}-` : ""}{l.position}</th>
              {#each l.songs as s, i (i)}
                {@const d = i === 0 ? { title: false, length: false } : apart(l.songs[0], s)}
                <td>{#if s === undefined}<small>missing</small>{:else}<span class:differs={d.title}>{s.title}</span>{#if s.length !== null} <small class:differs={d.length}>{clock(s.length)}</small>{/if}{/if}</td>
              {/each}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/snippet}
</Load>

<style>
  .wide {
    overflow-x: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th,
  td {
    min-width: 120px;
    padding: 6px 12px 6px 0;
    border-top: 1px solid var(--line);
    text-align: start;
    vertical-align: top;
    overflow-wrap: anywhere;
  }
  th {
    color: var(--ink-soft);
    font-weight: 400;
  }
  tr > :first-child {
    min-width: 0;
    width: 40px;
    font-variant-numeric: tabular-nums;
  }
  .differs {
    color: var(--accent);
    font-weight: 600;
  }
</style>
