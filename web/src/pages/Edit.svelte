<script lang="ts">
  // Correct one song, album, edition, artist or genre. Every change is kept and can be taken back.
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { forget, must } from "../lib/data";
  import { editing, saveEdit } from "../lib/editing";
  import { clock } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { href, router } from "../lib/router.svelte";
  import { KINDS, named, words, type Ref } from "../lib/tidy";
  import { ask } from "../lib/ui/ask.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import AnotherSong from "../lib/ui/tidy/AnotherSong.svelte";
  import Changes from "../lib/ui/tidy/Changes.svelte";
  import Choose from "../lib/ui/tidy/Choose.svelte";
  import Claims from "../lib/ui/tidy/Claims.svelte";
  import Fields from "../lib/ui/tidy/Fields.svelte";
  import Songs from "../lib/ui/tidy/EditionSongs.svelte";
  import Namesake from "../lib/ui/tidy/Namesake.svelte";
  import OwnPicture from "../lib/ui/tidy/OwnPicture.svelte";
  import Left, { wasSplit } from "../lib/ui/tidy/Left.svelte";
  import Ties from "../lib/ui/tidy/Ties.svelte";
  import WriteTags from "../lib/ui/tidy/WriteTags.svelte";
  const { of }: { of: Ref } = $props();

  const ORIGINS = ["rip", "rip_verified", "transcode", "download", "purchase", "capture", "unknown"] as const;

  /** The sync stream says it too; this page doesn't wait for it. */
  function reread(): void {
    forget("library");
    changes.saw("library");
  }

  async function save(body: Record<string, unknown>): Promise<void> {
    const undo = await saveEdit(of, body);
    notices.say("Saved", undo === undefined ? undefined : { label: "Undo", act: async () => { await undo(); reread(); } });
    reread();
  }

  /** The one shown stays, and takes over what the other has. */
  async function merge(from: Ref, name: string, title: string): Promise<void> {
    const along = of.kind === "genre" ? "all its songs" : "its files, loves, ratings and listens";
    const text = `“${name}” becomes part of “${title}”: ${along} go along. You can take it back under Changes.`;
    if (!(await ask.sure({ title: `Make these one ${KINDS[of.kind]}?`, text, action: "Make them one" }))) return;
    must(await api.POST("/api/merges", { body: { from, into: of } }));
    reread();
  }

  async function splitEditions(editions: Schemas["ReleaseUid"][]): Promise<void> {
    if (of.kind !== "release_group") return;
    const made = must(await api.POST("/api/library/release-groups/{id}/split", { params: { path: { id: of.id } }, body: { editions } }));
    reread();
    router.go({ page: "edit", of: { kind: "release_group", id: made.group.id } });
  }

  async function splitSong(tracks: Schemas["TrackUid"][]): Promise<void> {
    if (of.kind !== "recording") return;
    const made = must(await api.POST("/api/library/recordings/{id}/split", { params: { path: { id: of.id } }, body: { tracks } }));
    reread();
    wasSplit(of.id, made.id);
    router.go({ page: "edit", of: { kind: "recording", id: made.id } });
  }

  /** The copy whose real song is being asked for. */
  let another: Schemas["CopyUid"] | undefined = $state();

  function parted(made: Schemas["RecordingUid"]): void {
    if (of.kind !== "recording") return;
    another = undefined;
    reread();
    wasSplit(of.id, made);
    router.go({ page: "edit", of: { kind: "recording", id: made } });
  }

  async function origin(copy: Schemas["CopyUid"], provenance: Schemas["Provenance"]): Promise<void> {
    must(await api.PATCH("/api/library/copies/{id}", { params: { path: { id: copy } }, body: { provenance } }));
    reread();
  }
</script>

{#key changes.own}
  <Load load={() => editing(of)}>
    {#snippet children(e)}
      <PageHead title={e.title}>
        <p class="soft">Correcting this {KINDS[of.kind]}.</p>
        {#snippet acts()}<button type="button" class="quiet" onclick={() => { notices.attempt(named(of).then((n) => { router.go(n.to); })); }}>Back to it</button>{/snippet}
      </PageHead>
      <div class="settings">
        {#if of.kind === "recording"}<Left song={of.id} />{/if}
        <fieldset><legend>Details</legend><Fields fields={e.fields} {save} /></fieldset>
        {#if of.kind === "genre"}<fieldset><legend>In the lists</legend>
          <label class="choice"><input type="checkbox" checked={e.hidden} onchange={(x) => { notices.save(x.currentTarget, e.hidden, save({ hidden: x.currentTarget.checked })); }} />Hide it from everybody</label>
        </fieldset>{/if}
        {#if of.kind === "artist" || of.kind === "release_group"}<fieldset><legend>Picture</legend><OwnPicture {of} name={e.title} done={reread} /></fieldset>{/if}
        {#if of.kind === "artist"}<fieldset><legend>Belongs with</legend><Ties id={of.id} name={e.title} ties={e.relations} say={(relation) => save({ relation })} /></fieldset>{/if}

        {#if of.kind === "release_group"}
          <fieldset><legend>Editions</legend>
            <ul>
              {#each e.editions as x (x.id)}
                <li><span class="what"><a href={href({ page: "edit", of: { kind: "release", id: x.id } })}><b>{x.title}</b></a><small>{[x.disambiguation ?? "", x.date ?? "", x.country ?? "", x.id === e.pinned ? "shown first" : ""].filter((y) => y !== "").join(" · ")}</small></span>
                  {#if e.editions.length > 1}
                    {#if x.id !== e.pinned}<button type="button" class="quiet small" onclick={() => { notices.attempt(save({ default_edition: x.id })); }}>Show this first</button>{/if}
                    <button type="button" class="quiet small" onclick={() => { notices.attempt(splitEditions([x.id])); }}>Another album</button>
                  {/if}</li>
              {/each}
            </ul>
          </fieldset>
        {:else if of.kind === "release"}
          <fieldset><legend>Songs</legend><Songs release={of.id} media={e.media} done={reread} /></fieldset>
        {:else if of.kind === "recording"}
          <fieldset><legend>On these albums</legend>
            <ul>
              {#each e.appearances as a (a.track)}
                <li><span class="what"><a href={href({ page: "edit", of: { kind: "release", id: a.edition } })}><b>{a.edition_title}</b></a><small>{a.title}{a.number === null || a.number === undefined ? "" : `, song ${a.number}`}</small></span>
                  {#if e.appearances.length > 1}<button type="button" class="quiet small" onclick={() => { notices.attempt(splitSong([a.track])); }}>That is another recording</button>{/if}</li>
              {/each}
            </ul>
            <label class="choice"><input type="checkbox" checked={e.hidden} onchange={(x) => { notices.save(x.currentTarget, e.hidden, save({ hidden: x.currentTarget.checked })); }} />Hide it from everybody</label>
          </fieldset>
          <fieldset><legend>Files and streams</legend>
            <ul>
              {#each e.copies as c (c.id)}
                <li><span class="what"><span class="cut">{c.path ?? words(c.provider ?? "stream")}</span><small>{c.codec.toUpperCase()} · {clock(c.duration_ms)}</small></span>
                  <label><small>From</small> <select class="field" value={c.provenance} disabled={c.kind !== "local"} onchange={(x) => { const v = [...ORIGINS].find((o) => o === x.currentTarget.value); if (v !== undefined) notices.save(x.currentTarget, c.provenance, origin(c.id, v)); }}>
                    {#each [...new Set([...ORIGINS, c.provenance])] as o (o)}<option value={o}>{words(o)}</option>{/each}</select></label>
                  {#if e.copies.length > 1}<button type="button" class="quiet small" aria-expanded={another === c.id} onclick={() => { another = another === c.id ? undefined : c.id; }}>That is another song</button>
                    {#if another === c.id}<AnotherSong song={of.id} copy={c.id} artist={e.artist} done={parted} />{/if}{/if}</li>
              {/each}
            </ul>
          </fieldset>
        {/if}

        {#if of.kind === "artist" && e.albums.length > 1}<fieldset><legend>Two artists with this name?</legend><Namesake artist={of.id} name={e.title} albums={e.albums} done={reread} /></fieldset>{/if}

        <fieldset><legend>The same {KINDS[of.kind]} twice?</legend>
          <p>Find the other one. It becomes part of this one.</p>
          <Choose kind={of.kind} start={e.title} not={of.id} choose={(ref, name) => { notices.attempt(merge(ref, name, e.title)); }} />
        </fieldset>
        {#if of.kind !== "artist" && of.kind !== "genre"}<fieldset><legend>Tags in the files</legend><WriteTags {of} /></fieldset>{/if}
        {#if of.kind !== "genre"}<fieldset><legend>What the sources say</legend><Claims {of} start={{ title: e.title, artist: e.artist }} /></fieldset>{/if}
        <fieldset><legend>Changes</legend><Changes {of} /></fieldset>
      </div>
    {/snippet}
  </Load>
{/key}

<style>
  .soft {
    color: var(--ink-soft);
  }
  a:hover {
    text-decoration: underline;
  }
</style>
