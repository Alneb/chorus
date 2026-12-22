<script lang="ts">
  // Correct one song, album, edition or artist. Every change is kept and can be taken back.
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { copies, edition, forget, group, must, profile, recording } from "../lib/data";
  import { clock } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { href, router } from "../lib/router.svelte";
  import { credits, KINDS, named, words, type Ref } from "../lib/tidy";
  import { ask } from "../lib/ui/ask.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import ArtistPicture from "../lib/ui/tidy/ArtistPicture.svelte";
  import Changes from "../lib/ui/tidy/Changes.svelte";
  import Choose from "../lib/ui/tidy/Choose.svelte";
  import Claims from "../lib/ui/tidy/Claims.svelte";
  import Fields, { type Field } from "../lib/ui/tidy/Fields.svelte";
  import Songs from "../lib/ui/tidy/EditionSongs.svelte";
  import Left, { wasSplit } from "../lib/ui/tidy/Left.svelte";
  import WriteTags from "../lib/ui/tidy/WriteTags.svelte";
  const { of }: { of: Ref } = $props();

  interface Editing { title: string; artist: string; fields: Field[]; editions: Schemas["EditionDto"][]; pinned: string | undefined; media: Schemas["MediumDto"][]; appearances: Schemas["AppearanceDto"][]; copies: Schemas["CopyDto"][]; hidden: boolean }

  const VERSIONS = ["original", "live", "edit", "remix", "cover", "demo", "re_recording", "acoustic", "instrumental", "a_cappella", "karaoke", "dj_mix", "other"] as const;
  const TYPES = ["album", "single", "ep", "broadcast", "other"] as const;
  const STATUSES = ["official", "promotion", "bootleg", "pseudo", "withdrawn", "expunged", "cancelled"] as const;
  const ARTISTS = ["person", "group", "orchestra", "choir", "character", "other"] as const;
  const ORIGINS = ["rip", "rip_verified", "transcode", "download", "purchase", "capture", "unknown"] as const;

  const credited = (c: readonly Schemas["CreditPartDto"][]): string => c.map((p) => p.credited_as + p.join).join("");
  const none = { editions: [], pinned: undefined, media: [], appearances: [], copies: [], hidden: false };

  async function load(it: Ref): Promise<Editing> {
    switch (it.kind) {
      case "recording": {
        const [r, files] = await Promise.all([recording(it.id), copies(it.id)]);
        return { ...none, title: r.title, artist: credited(r.credit), appearances: r.appearances, copies: files, hidden: r.hidden ?? false,
          fields: [{ key: "title", label: "Title", now: r.title }, { key: "version", label: "Version", now: r.version ?? "", of: VERSIONS }] };
      }
      case "release": {
        const { edition: e, media } = await edition(it.id);
        return { ...none, title: e.title, artist: credited(e.credit), media, fields: [
          { key: "title", label: "Title", now: e.title }, { key: "date", label: "Date", now: e.date ?? "", hint: "2007-10-29, or only 2007" }, { key: "country", label: "Country", now: e.country ?? "", hint: "GB" },
          { key: "barcode", label: "Barcode", now: e.barcode ?? "" }, { key: "status", label: "Status", now: e.status ?? "", of: STATUSES }] };
      }
      case "release_group": {
        const g = await group(it.id);
        return { ...none, title: g.group.title, artist: credited(g.group.credit), editions: g.editions, pinned: g.group.default_edition ?? undefined, fields: [{ key: "artists", label: "By", now: g.group.credit.map((c) => c.credited_as).join("; "), hint: "One; another" }, { key: "primary_type", label: "Kind", now: g.group.primary_type ?? "", of: TYPES }] };
      }
      case "artist": {
        const a = await profile(it.id);
        return { ...none, title: a.name, artist: a.name, fields: [
          { key: "name", label: "Name", now: a.name }, { key: "sort_name", label: "Sorted as", now: a.sort_name ?? "", hint: "Beatles, The" },
          { key: "disambiguation", label: "Which one", now: a.disambiguation ?? "", hint: "US grunge band" }, { key: "kind", label: "Kind", now: a.kind ?? "", of: ARTISTS }] };
      }
    }
  }

  /** The sync stream says it too; this page doesn't wait for it. */
  function reread(): void {
    forget("library");
    changes.saw("library");
  }

  async function save(body: Record<string, unknown>): Promise<void> {
    switch (of.kind) {
      case "recording": must(await api.PATCH("/api/library/recordings/{id}", { params: { path: { id: of.id } }, body })); break;
      case "release": must(await api.PATCH("/api/library/releases/{id}", { params: { path: { id: of.id } }, body })); break;
      case "release_group": must(await api.PATCH("/api/library/release-groups/{id}", { params: { path: { id: of.id } }, body: typeof body["artists"] === "string" ? { ...body, artists: credits(body["artists"]) } : body })); break;
      case "artist": must(await api.PATCH("/api/library/artists/{id}", { params: { path: { id: of.id } }, body })); break;
    }
    notices.say("Saved");
    reread();
  }

  /** The one shown stays, and takes over what the other has. */
  async function merge(from: Ref, name: string, title: string): Promise<void> {
    const text = `“${name}” becomes part of “${title}”: its files, loves, ratings and listens go along. You can take it back under Changes.`;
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

  async function origin(copy: Schemas["CopyUid"], provenance: Schemas["Provenance"]): Promise<void> {
    must(await api.PATCH("/api/library/copies/{id}", { params: { path: { id: copy } }, body: { provenance } }));
    reread();
  }
</script>

{#key changes.own}
  <Load load={() => load(of)}>
    {#snippet children(e)}
      <PageHead title={e.title}>
        <p class="soft">Correcting this {KINDS[of.kind]}.</p>
        {#snippet acts()}<button type="button" class="quiet" onclick={() => { notices.attempt(named(of).then((n) => { router.go(n.to); })); }}>Back to it</button>{/snippet}
      </PageHead>
      <div class="settings">
        {#if of.kind === "recording"}<Left song={of.id} />{/if}
        <fieldset><legend>Details</legend><Fields fields={e.fields} {save} /></fieldset>
        {#if of.kind === "artist"}<fieldset><legend>Picture</legend><ArtistPicture id={of.id} name={e.title} done={reread} /></fieldset>{/if}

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
            <label class="choice"><input type="checkbox" checked={e.hidden} onchange={(x) => { notices.attempt(save({ hidden: x.currentTarget.checked })); }} />Hide it from everybody</label>
          </fieldset>
          <fieldset><legend>Files and streams</legend>
            <ul>
              {#each e.copies as c (c.id)}
                <li><span class="what"><span class="cut">{c.path ?? words(c.provider ?? "stream")}</span><small>{c.codec.toUpperCase()} · {clock(c.duration_ms)}</small></span>
                  <label><small>From</small> <select class="field" value={c.provenance} disabled={c.kind !== "local"} onchange={(x) => { const v = [...ORIGINS].find((o) => o === x.currentTarget.value); if (v !== undefined) notices.attempt(origin(c.id, v)); }}>
                    {#each [...new Set([...ORIGINS, c.provenance])] as o (o)}<option value={o}>{words(o)}</option>{/each}</select></label></li>
              {/each}
            </ul>
          </fieldset>
        {/if}

        <fieldset><legend>The same {KINDS[of.kind]} twice?</legend>
          <p>Find the other one. It becomes part of this one.</p>
          <Choose kind={of.kind} start={e.title} not={of.id} choose={(ref, name) => { notices.attempt(merge(ref, name, e.title)); }} />
        </fieldset>
        {#if of.kind !== "artist"}<fieldset><legend>Tags in the files</legend><WriteTags {of} /></fieldset>{/if}
        <fieldset><legend>What the sources say</legend><Claims {of} start={{ title: e.title, artist: e.artist }} /></fieldset>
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
