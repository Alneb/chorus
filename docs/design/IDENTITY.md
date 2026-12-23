# Identity: one song, one album, one artist, however many copies and names

**Status:** mostly implemented (A1–A6, sessions 005–009). This started as a proposal (session 005, 2026-12-09) from the owner's request below. The design was then corrected by the prior-art survey ([research/09](../research/09-identity-prior-art.md)) and turned into the base schema ([REFACTOR-base-schema.md](../history/REFACTOR-base-schema.md)), whose §13 corrections are applied here. Each section below says what is **built**, what is **tables only** (the schema is ready, nothing fills it yet) and what is **design only**. The store side, in detail: [STORE.md](STORE.md) §"Identity from tags, and merging" and §"The journal".

## The owner's request
> "same songs, same albums, but different formats should be the same song, with a format selector on the UI, or automatic: the original ripped FLAC, a transcoded Opus, and a downloaded Opus from Spotify or YouTube. Detect different releases of the same album and group them together. Be smart about artists: group them, no duplicates. Relations between artists: A Silver Mt. Zion has a zillion slightly different names, and they are related to GY!BE and other spinoffs; Extremoduro, Robe, Extrechinato…"

## At a glance
| Part | State | Where |
|---|---|---|
| One recording, many copies, with provenance and quality | built | `copy`, `Provenance::infer`, `copy.pick_rank` |
| Same-song evidence: MBID, ISRC, position, text + duration | built | `chorus_domain::identity::judge_recordings`, `identify.rs` |
| Same-song evidence: audio fingerprints | stored, not compared yet ([FINGERPRINTS](FINGERPRINTS.md)) | `copy.fingerprint`, `file.audio_hash` [G-017] |
| Versions (live, edit, remix…) as separate recordings that point at their song; remasters merged | built; works: design only | `chorus_domain::title`, `words`, `recording.version`, chorus-store `versions.rs` |
| Format selector: default order, per-song pins, rules per network | built | `copy_preference`, `copy_rule`, COPY-RULES.md |
| How a stream is delivered, per person and per device | in progress (uncommitted) | `stream_quality`, `device_setting` |
| Editions grouped into albums, a default edition | built | `release_group`, `judge_groups`, `settle_groups` |
| One artist, many names; credits split safely | built | `artist_alias` + `NameKey`, `split`, credit rules |
| Artist merges | built by hand; automatic only by MBID and name key | `POST /api/merges`, `merge.rs` |
| Artist relations and families | members, bands and families shown from MusicBrainz's records (`artist_edge`); the other relations are tables only | `artist_graph.rs` `shared_members`, `/api/discover/artists/{id}/related`; `artist_relation`, read into artist profiles [G-018] |
| Every merge an event with evidence and undo; redirects; review inbox | built | `event`, `redirect`, `review_item`, `match_label` |
| A learned confidence scorer | hooks built, model design only (M5) | `features`, `scorer` columns |

## 1. The model (as built)
The MusicBrainz-shaped layers, all in `0001_schema.sql`:
- **artist**, with every spelling as an **alias** (`artist_alias`: text, name key, sort key, kind, source, one primary);
- **artist_credit** + parts: the credit as printed, shared between releases, release groups, recordings and tracks;
- **release_group**: the album as an idea, with its types and default edition;
- **release**: one edition (date, country, barcode, status, disambiguation);
- **medium**: one disc of an edition;
- **track**: a recording on a medium, with the title, number and credit **as printed on that release**;
- **recording**: the song as performed, with its version;
- **copy**: one playable source of a recording (a library file, a cached or remote stream, a CD track, or a segment of any of them);
- **file**, **library_dir**, **library_root**: where copies come from.

What was missing when this proposal was written, and how it was solved:
- *Deciding that two copies are the same thing when their tags differ:* identity no longer comes from tags. Tag keys are evidence; the identify stage judges candidate pairs (§2).
- *Merge/split with history:* the journal (§6).
- *Artist relations:* a typed table (§5) for what a person states, not filled yet; who is in which band is read from the kept MusicBrainz records. [G-018]
- *A per-play format choice:* copy pins and rules (§3).

## 2. Copies of one song
- **Built:** one **recording** holds every copy of it: the ripped FLAC, its Opus transcode, a YouTube- or Spotify-sourced Opus, and (schema only) a CD track or a stream-only remote.
- **Provenance**, as built (`copy.provenance`): `rip`, `rip_verified`, `transcode` (with `provenance_of` pointing at the source copy, so a transcode of a lossy copy can be flagged), `download`, `purchase`, `stream_cache`, `stream`, `upload`, `capture`, `unknown`. Beside it, **`copy.service`** (`Service`, migration 0008; the owner, 2026-12-14: "have we set the origin flag in the database to know where they are coming from?") names the service a download or a purchase came from: `spotify`, `ytmusic`, `youtube`, `soundcloud`, `bandcamp`, `deezer`, `tidal`, `qobuz`, `itunes`, or NULL. Remote copies still carry `provider` + `provider_ref` (where they *play* from, a different question). Both come from the path's shape (`Origin::infer`, STORE.md §"Provenance from the path's shape") and from chorus's own downloads, which know the provider they streamed from. `CopyDto.service` carries it (client-core's copy facts and format selector name it too); the web's copy list does not show it yet [G-411], and songs chorus downloaded before migration 0008 keep a NULL service (the download row forgot its provider once done) until the owner sets it [G-412].
- **Prior art** ([research/09](../research/09-identity-prior-art.md) §B): beets, Picard, Navidrome and Jellyfin keep a file's provenance in its tags or path and store no service beside it; chorus records `copy.service` on the copy instead of rewriting tags, and `Origin::infer` reads the folder layout the owner chose on 2026-12-14. No code reused.
- **Quality** (built): lossless or lossy (a generated column from the codec), codec, bitrate, sample rate, bit depth, channels. A measured "true quality" (spectral cutoff detection catches a "FLAC" that is really an upsampled MP3) has its column (`copy.quality`) and is design only.
- **Same-song evidence**, strongest first:
  1. **same MBID or a shared ISRC: built.** ISRC is **positive-only, and a recording can have many** (§13 correction): all of them are `external_id` rows; `recording.isrc` is only a lookup cache of the first one. Two different ISRCs prove nothing: they merge only within 2 s when a title says remaster, otherwise review.
  2. **same audio fingerprint** (AcoustID/Chromaprint; also proves a transcode is of *this* master): **stored, not compared yet.** `copy.fingerprint` and `file.audio_hash` are filled in the background, and AcoustID answers on demand ([FINGERPRINTS](FINGERPRINTS.md)); no merge uses them. [G-017, G-072]
  3. **same release + disc/number:** built as part of the tag key (the track position is in the recording's key, so "Untitled" tracks on one album don't merge).
  4. **normalised artists + title core + version, duration within 2 s:** built (`judge_recordings`); within 5 s the albums decide (an album of the same name on both, or one is only a single or an upload named after the song), else it goes to review; with a length unknown (Bandcamp) the album names alone decide.

  Each merge stores its evidence and confidence; low confidence goes to review (§6).
- **Different versions stay different** (built): a live take, a radio edit, a remix and a re-recording are different *recordings*, with `recording.version` (`original`, `live`, `edit`, `remix`, `demo`, `re_recording`, `acoustic`, `instrumental`, `a_cappella`, `karaoke`, `dj_mix`, `other`) parsed from title decorations (`Title::parse`).
- **A remaster is the same recording** (§13 correction: this section first listed it among the different ones). `remaster` is not a version; a " - 2011 Remaster" suffix is dropped from the core title, and the printed title stays on the track.
- **Versions linked to each other:** the proposal's `VersionOf` became `recording_relation` (`edit_of`, `remix_of`, `instrumental_of`, `a_cappella_of`, `karaoke_of`, `samples`, `dj_mix_of`, `mashup_of`) and works (`work`, `recording_work`): tables only, for MusicBrainz's own relations. **Built (2026-12-22), from names:** `version_of` (chorus-store `versions.rs`): among one artist's recordings with the same title core, every version points at the song itself (the plain, owned, oldest one). A song's page lists them, a mix takes one of them, an upload shows the song's album cover. Two plain recordings of one name on different albums are linked too, at a lower confidence; names many pieces share ("Intro") never are. The albums stay apart: "the songs should be related but not the albums besides the artist" (owner). [G-019]
- **A song on live albums only is live** (built), whatever its title says; back to `original` when it turns up on another album. What a person set stays.
- **A piece of an edition goes into it** (built, `fragments.rs`): an edition nobody knows (no MusicBrainz id, no barcode of its own) whose every song is on another edition of the album becomes further copies there, whatever its ending, year and numbers say. A complete edition that calls itself another ("Deluxe") stays, and so does a mix of its own. Two pieces of one album, neither known, are one. A stream that is several songs of the album in a row points at each (`medley_of`). Every one is a merge in the journal, so it can be undone, and is then not made again.
- **An upload is read by the songs its artist is known to have** (built, `chorus_domain::upload::read`): a known title at the start is the title; what is left is decoration, classed by one table by language (`words.rs`: live, cover, demo, video, quality…), and stays in one bracket: "Danza dell'autunno rosa (Directo Revenidas 2024, Vilaxoán)". The uploader's text stays as an alias.
- **Check it:** `python3 docs/scripts/library-health.py DB` counts what may be wrong: split editions, albums that stand twice, songs without an id, missing years, wrong versions, uploader's words.
- **Written, not compiled (2026-12-23): titles and credits that differ in how they are written.** For plain takes by one first artist within 2 s: a guest whom one source leaves out or puts in the title (a question instead when nothing but the name speaks for it; never when both name other guests); a title in two scripts ("雨 - Ame") and either half; the words an upload adds ("(Official Audio)", "Topic - "). Waves around a subtitle are read as brackets. A file numbered as in a download made before its album was out joins the album's song of its name and length.

## 3. Choosing which copy plays (the format selector)
- **Built: the default order** is one generated column, `copy.pick_rank`: lossless first, then bit depth, sample rate, bitrate. Every "which copy plays" query orders by it.
- **Built: manual choice.** The recording page lists every copy with its facts (`GET /api/library/recordings/{id}/copies`, "the format selector", best first), and `/stream/copies/{id}` plays one chosen copy. A choice is remembered as a **pin** (`copy_preference`), on every edition or on one edition.
- **Built: rules per network** (`copy_rule`, [COPY-RULES.md](COPY-RULES.md)): at an edition, an album, an artist or everything (narrower wins), on `any`, `wifi` or `mobile`, preferring a codec, lossless, the smallest, a provenance or a stream. "Always the Opus on mobile" is one rule. A rule never names a folder (folders move when the library is reorganised; a copy's origin doesn't).
- **In progress (uncommitted when this was written): how the chosen copy is delivered.** A per-person setting `stream_quality` with a preset per network (Original, High, Normal, Low, and MP3 variants for players without Opus), overridable per device (`device_setting`). This replaces the proposal's "profile per device": *which* copy is the rules' job, *how it is delivered* (original bytes or a transcode) is the setting's. A request that names a format or bitrate itself still wins.
- **Never transcode from a lossy copy when a lossless one exists; prefer an existing Opus over a fresh transcode:** the first follows from `pick_rank` (lossless ranks first, and the transcoder starts from the copy picked); the second is a copy rule (`prefer = codec opus`), not automatic.
- **Built: scrobbles, likes, ratings, stats and playlists attach to the recording, never the file**, so they survive replacing a copy. A play also records the copy heard.
- **Upgrades:** when a better copy arrives, the history stays (built, by the rule above). Retiring the old copy has its status (`copy.status = retired`) and journal kind (`copy_retire`); the cleanup suggestion the owner asked for is **design only**.

## 4. Albums and their editions
- **Built:** **release_group** = the album; **release** = an edition (the original, a remaster, a deluxe edition, a vinyl, a Japanese edition with a bonus track). Every release belongs to a group.
- **Built: one album with its editions.** The native API shows release groups with every edition (`/api/library/release-groups`), and a **default edition** chosen as: visible, then owned lossless, then most present copies, then most tracks, then the oldest. The API names the reason, and the owner can pin another edition (`default_pinned`).
- **Built: grouping without MBIDs** (`judge_groups`): a shared release-group MBID merges and two different ones never do; otherwise the same album artists and the same title core (edition decorations such as "(Deluxe Edition)" or "[Remastered 2011]" stripped by shape, not by a fixed list), then shared recordings or an edition word merges; two plain equal titles go to review. An album called like its artist has a name that says only who plays, so there an edition word asks too. An upload whose service named no album is kept as a single called like the song: it is asked about only when it is about as long as a song of the other album (`rules-v5`). Fingerprint overlap is not used yet (§2).
- **Built:** an edition's date, country, barcode, label and types are what most of its files say: each file states them as claims, and the shown value is their consensus ([METADATA](METADATA.md) §5). One folder, one album is built for the release itself (`release_in_folder`). [G-020]
- **Built: another album of the same name stays another** (chorus-store `namesake.rs`; the owner, 2026-12-23: a band's streamed album stood mixed with their first one, both called like the band). A stream of an album whose place a file of another title holds gets a release of its own; with an album called like its artist, so does a song its kept list lacks, and the files of such an album of another year. Those mixed already are parted once a provider's listing confirms it, as one undoable event.
- **Design only:** "this deluxe has 4 tracks you don't have" as a want-list item (M5/M8).

## 5. Artists: one entity, many names, and a graph
- **Built: one artist, many aliases.** Every spelling is an alias with a source; the primary alias is the main name, and a `user` alias wins (a rename makes one). Lookup is by `NameKey` (NFKC, case fold, `&` → "and", punctuation and a leading "the" dropped), so spelling variants find one artist; a name without a letter or a number ("!!!") is its own key. Sort keys come from a romanised alias when one exists; nothing transliterates.
- **Written, not compiled (2026-12-23): one artist in two spellings, several in one name.** `NameKey` keeps accents and word breaks, so sources that write them differently make two artists. `judge_artists` merges two names that are alike without them where a MusicBrainz id, a song of one length or an album is shared; alike but for accents and without that, it asks (`merge_artists`), as it does for one MusicBrainz id under two unlike names; two MusicBrainz ids, or a disambiguation written by a person, keep them apart. A name made of several known artists ("A & B", "A ft. B") gets a credit rule, which can be undone, when each of them plays alone often enough or the name says "feat."; a duo whose members don't stays one. Undoing an artist merge doesn't part songs merged after it.
- **Built: the name as printed.** Credits are shared rows with the name as credited per part, and tracks keep their printed credit, so albums show the name printed on them.
- **§13 correction:** MusicBrainz has **no alias periods** for A Silver Mt. Zion ("credited as … from 2005 to 2007" doesn't exist there). The schema keeps aliases without periods.
- **Dedup evidence:**
  1. MBID: built (merged-away MBIDs are kept, so a rescan finds the survivor);
  2. the normalised name: built (the name key);
  3. shared releases or recordings, overlapping members or labels: **design only.** The review kind `merge_artists` exists in the schema but can't be decided yet; artists are merged **by hand** (`POST /api/merges` with artists; credits are re-keyed and folded, relations cleaned, the undo exact: [MANUAL-EDITS.md](MANUAL-EDITS.md)).

  A same-name collision (two bands called "Nirvana") is told apart by `artist.disambiguation` and never merged on the name alone: the column exists; nothing fills it before MusicBrainz (M4), so today two such bands share one artist unless their files carry MBIDs.
- **Built: credits split safely** (`chorus_domain::split`): multi-value tags first, then strong separators; weak ones (`&`, `,`, `and`) never split alone, so "Earth, Wind & Fire" stays whole. The owner corrects a printed credit once with a **credit rule** ("Burial & Four Tet" is two artists; "Bob / Alice" is one band), applied on every scan.
- **Relations, as a typed graph.** `artist_relation` with kinds `member_of` (attributes: instruments, original…), `subgroup_of`, `renamed_to`, `founder_of`, `supporting_musician_of`, `tribute_to`, `collaboration`, `is_person` (a stage name → the person), `spin_off` (user-asserted only); unique per (from, to, kind); partial dates as MusicBrainz writes them. Artist profiles show them (`catalog.rs`). MusicBrainz's are read from the artists' kept records in the background and written between artists that are here (`relations.rs`); curation is missing. The same job reads works, covers, remixes and samples, one question an album. [G-018] [G-019]

  | Relation | Example |
  |---|---|
  | `member_of` | Efrim Menuck in GY!BE and in A Silver Mt. Zion; Roberto Iniesta in Extremoduro |
  | `is_person` | Robe → Roberto Iniesta |
  | `spin_off` (user-asserted) | Extrechinato y Tú ↔ Extremoduro |
  | `renamed_to` | name eras of one entity |
  | `collaboration`, `tribute_to`, `supporting_musician_of` | |

- **§13 corrections:** `SoloProjectOf` is dropped: MusicBrainz models a solo name as the person (`is_person`, Robe). MusicBrainz has **no direct GY!BE ↔ A Silver Mt. Zion link**: **families are computed** from shared members, never stored. **Built:** an artist's page names the library's artists that share people with them, and who ("Shares Efrim Menuck").
- The source is MusicBrainz's artist-artist relations first (M4), plus Wikidata; the owner can add or correct relations (curation routes: design only).
- **The UI (design only):** an artist page with "Related: members, other projects, spin-offs"; an optional **family view** (GY!BE + A Silver Mt. Zion + Thee More Shallows + Set Fire to Flames…; Extremoduro + Robe + Extrechinato y Tú…); a "play the family" radio (M9); stats that can roll up by family.

## 6. Merging safely
- **Built: every merge and split is an event** (`event`) with typed evidence, confidence, the scorer that produced it (`rules-v1` today), the actor (user, scan, auto, provider) and an exact undo (row replay; a test checks every row comes back byte for byte). It is the same journal that will record the tagger's file writes (M5): one undo mechanism for everything.
- **Built: automatic when sure, review below.** The identify stage merges on MBID, a shared ISRC, or text + duration within 2 s; doubtful pairs open a `review_item` in the quiet inbox (`/api/reviews`; accept or reject, one by one or in a batch). An undone automatic merge and a rejected review are never merged automatically again. Every decision becomes a `match_label`, training data for the learned scorer.
- **Built: the owner corrects once.** A correction is a `user` fact (a `user` alias, a `user_override` lock on a field, a credit rule, a pinned default edition, a moved track) that later scans and providers never override.
- **Built: merged identities are stable.** Redirects keep a merged-away id and uuid resolving (a 308 in the API), and a rescan of a merged-away file finds the survivor (its tag key in `recording_key`, its MBID in `external_id`). A merge survives a rescan. A moved or retagged file is found again through its MBID, ISRCs or tag key while those still match; a file that is moved *and* retagged in one go needs the audio hash (`file.audio_hash`, not filled yet), so that case is still design only. [G-017]
- **Built: nothing is lost to a cascade.** A merge moves every row that references the merged entity (listens' links, likes, ratings, stars, playlist entries, plays, copies, ids, names); a test fails when a new referencing table isn't listed.
- **Done: the prior-art survey** ([research/09](../research/09-identity-prior-art.md)): MusicBrainz's model, Discogs master/release, AcoustID, ISRC (measured), beets, Picard's clustering, Lidarr's release-group handling, Navidrome's and Jellyfin's album grouping (and their bugs), Roon (inspiration only: proprietary), and the owner's earlier code.
- **Design only (M5):** the learned confidence scorer (the hooks are built: `features` and `scorer` on events and review items, `match_label`), and automatic tag writes back into the files, switched on only at a threshold with zero wrong merges on a hand-labelled holdout set.

## Owner's answers (2026-12-09)
- **Versions:** a remaster is the **same song** as the original (merged). Live takes, radio edits and re-recordings **are still shown grouped** under the song (one entry with a versions expander, as in §2); they are only *counted* separately: each has its own scrobbles and stats, marked with its version (live, edit, re-recording). Confirmed by the owner: "they still show up grouped, just the scrobbles are marked different". (Counting apart is built; the versions are listed on each one's page.)
- **Family stats:** each artist counts on its own; a family toggle in stats/Wrapped. (Built in the statistics and "Your year", 2026-12-23: a switch counts an artist with those they share people with. The most played one heads the family and only those related to it directly join, or a chain of guests would make half a library one family. `families.rs` [G-228])
- **Merges:** automatic when sure (fingerprint, MBID), with undo and a "recent merges" list; doubtful ones go to review. (Built, except fingerprints; the journal route lists recent merges.)
- **Old copies:** a cleanup *suggestion* you confirm, tucked away in settings (not pushed at you); nothing is deleted automatically. (Design only; with the library reorganisation, M5 [G-135].)
- The owner links this to **the library's chaotic top folders** (originals, synced downloads, a sorting area, discoveries): identity and M5's organiser must untangle them together.

## Where the rest goes in the plan
- **M4 (metadata):** MusicBrainz matching for releases, recordings and works; artist relations and disambiguations; credit roles; works and covers; the `Fingerprinter` adapter and the AcoustID key.
- **M5 (acquire and organise):** the learned scorer, automatic tag writes, the cleanup suggestion for old copies, the want-list from editions.
- **M3/M6 clients:** the format selector in the UI, and the delivery setting per device (its schema is being added now).
- **M9:** the family radio and family stats.
- The schema needs no further change for any of these: the tables exist (§1–§5; [SCHEMA-AUDIT.md](../history/SCHEMA-AUDIT.md)).



## Gap found 2026-12-11
The owned library is never matched to MusicBrainz: the scanner keeps the MBIDs and ISRCs the files
already carry, and the MusicBrainz client only looks up listens the library can't link
(SCROBBLES.md). Matching releases, recordings and artists of the library itself is [G-235].

## Uploads that name no album
Two uploads of one artist and title that name no album are one song while their lengths are within the
review length, and two songs beyond it. One whose length isn't known goes to the song there is [G-479].

A file or a stream is of a recording, and every track of that recording plays from it (view `track_copy`) [G-480]:
a single and its album have one file, one download and one mark. `copy.track_id` only says where the file was found; a
track's own file goes before the others of its kind, so a remaster plays the remaster. Where the album's version
differs (another mix, a live take, another length) it is another recording, with a file of its own.

An album whose kept list has a song that is here on another release only gets its own track of it
(`listed_songs.rs`, `track.listed`): same first artist, title and version, lengths within 3 s, and every numbered song
of the album where the list has it. The track goes when nothing plays the song any more, or a file comes to its place.
