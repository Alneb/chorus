# Manual library edits

The owner corrects the library by hand: a wrong title, a wrong date, a song that should not
show, a copy whose origin the scanner guessed wrong. API-SURFACE.md §Curation listed the edits;
the owner put them after the mirror redesign (session 007). This document is the design and
the record of what is built. Scope `curate`. Every edit is a journal event that `POST
/api/history/{event}/undo` reverses.

## Prior art (what we take, what we avoid)
| Project | What it does | Taken | Avoided |
|---|---|---|---|
| **Jellyfin** (GPL-2.0-only: inspiration only) | "Lock this item" plus per-field locks (`LockedFields`): a refresh never overwrites a locked field | **Per-field locks**: our `user_override` row is the lock, and the scanner consults it | Its all-or-nothing item lock: too coarse |
| **Plex** (proprietary) | Editing a field locks it (the padlock icon); unlocking lets the agent refresh it | Editing *is* locking; undoing the edit unlocks | — |
| **MusicBrainz** | Every edit is an entity-scoped record with old and new values, revertible; names are aliases with a primary one | Each edit is one event with its old values (the undo log); a rename adds a `user` alias and makes it primary, keeping the old name as an alias (tags still match it) | Voting: one owner, no edit queue |
| **beets** (MIT) | `beet modify` writes the DB (and tags); `mbsync`/re-import overwrite hand edits | Nothing | Losing hand edits on the next sync: exactly what the lock prevents |
| **chorus merges** (ours) | Merges write a typed undo log (`Step`) replayed backwards by `undo_event` | The same log, with one new step (`Updated`: a row's old column values) | — |

## Decisions
1. **An override is written into the entity's column *and* recorded in `user_override`.** Reads stay as they are (no join on every read). The row is the lock: code that recomputes a column must skip locked rows. Today the scanner writes the scalar fields below only when it creates a row, so only `hidden` needs a guard (`settle_library`).
2. **A rename is an alias, not an override.** The new name becomes the primary alias with source `user`. The old primary stays as a non-primary alias, so files tagged with the old name still match. The scanner already never replaces a primary chosen by a user or by MusicBrainz (`library.rs`, release titles). Artist and recording aliases are made primary only when the row is created.
3. **One event per edit**, with kind `rename` or `set_override`. The payload is `{entity, id, field, value}`; the undo log holds the old values. Undo restores them, re-settles the library, and records sync changes for the entity.
4. **Typed edits:** `chorus_store::Edit` is an enum, one variant per editable field. An unknown field is a compile error, never a string check at run time.
5. **Hiding and showing are the person's.** `hidden: true` hides the recording and `hidden: false` shows it again; no scan touches it. Whether a file of it is here is another fact, `owned` (DISCOVERY.md §Reachable, owned, hidden).

## The edits (slice 1, this session)
| Edit | Route (scope `curate`) | Column | Event |
|---|---|---|---|
| Rename an artist, an edition, a recording | `PATCH /api/library/{artists,releases,recordings}/{id}` `{name}` / `{title}` | the primary alias | `rename` |
| An edition's date, status, country, barcode | `PATCH /api/library/releases/{id}` | `release.*` | `set_override` |
| An album's primary type | `PATCH /api/library/release-groups/{id}` `{primary_type}` | `release_group.primary_type` | `set_override` |
| A recording's version (live, remix…) | `PATCH /api/library/recordings/{id}` `{version}` | `recording.version` | `set_override` |
| An artist's kind, sort name, disambiguation | `PATCH /api/library/artists/{id}` | `artist.*` | `set_override` |
| Hide or unhide a recording | `PATCH /api/library/recordings/{id}` `{hidden}` | `recording.hidden` + lock | `set_override` |
| A copy's provenance ("this was a CD rip") | `PATCH /api/library/copies/{id}` `{provenance}` | `copy.provenance` | `set_override` |
| The service a copy came from (`null`: none) | `PATCH /api/library/copies/{id}` `{service}` | `copy.service` | `set_override` |

A `PATCH` with several fields makes one event per field, in one transaction, so each can be
undone alone. The answer is the entity's page, as `GET` returns it. Either copy edit makes the whole
origin the owner's (`copy.origin_by`): no scan replaces it.

## As built (slice 1, `e174400`)
- **Store:** `chorus_store::Edit` (14 variants) and `WriteTx::edit(&Edit, &Actor) -> event id` (`crates/chorus-store/src/edit.rs`, a child module of `merge` so it shares the undo log). New undo step `Step::Updated { table, key, before }`. Undoing an edit re-settles the library and records the sync changes.
- **Journal:** an edit's payload is `{entity, id, field, value}` (plus `copy` for a copy). The journal's base query reads `id` when there is no `from`, and names artists too. A copy's edit is journalled on its recording, since the journal's entities don't include copies.
- **Schema (pre-deploy edit of 0001):** `user_override.entity` accepts `copy`.
- **API:** five `PATCH` routes (`edits.rs`). Bodies in `chorus_wire::edits` tell "absent" (leave it) from `null` (clear it): `Option<Option<T>>` with a `present` deserializer. A just-hidden recording is still answered once (`recording_page_as` with `Include`).
- **Client core:** `Api::edit_{artist,release,release_group,recording,copy}`.
- **Tests:** `crates/chorus-api/tests/edits.rs` covers each edit; rescans keep them; undo; refusals (bad date, lower-case country, blank barcode, empty body, unknown id, non-curator); the change log.

## Default-edition pin (built, session 008)
`PATCH /api/library/release-groups/{id}` also takes `{"artists": [{"name", "join"}]}`: who the album is by, on it and on every edition (`Edit::GroupArtists`, one event). Songs keep their own artists and files their tags; a rescan finds the album by its tag key, so the correction stands. An undo gives the old credit back; an artist made for it stays, in no list.

`PATCH /api/library/release-groups/{id}` takes `{"default_edition": <edition uuid> | null}`. This is `Edit::PinDefaultEdition`. The pin is its own lock (`release_group.default_pinned`, which `settle_library` already respects), so no `user_override` row is written. The edition must belong to the album (another album's edition gives 400; a merged-away uuid follows its survivor). `null` unpins it and the rule picks again. Undo restores both columns and re-settles. Tests: `the_default_edition_pins_and_unpins` (pin, kept through a rescan, foreign edition refused, undo, unpin).

## Artist merge (built, session 008)
`POST /api/merges` with `{"kind": "artist"}` on both sides. It is the generic merge (`merge.rs`) with `ARTIST_REFS`; the foreign-key test checks that list against the schema like the others. Three things are artist-specific:

- **Credits.** `artist_credit.key` spells its parts with artist row ids (`library.rs::credit_key_of`), so after the parts move each credit naming the survivor is re-keyed (`Step::Updated`). A credit whose new key another credit already has (two "Burial"s told apart by MBID, now one) is *folded*: its users (`CREDIT_REFS`: recording, release, release group, track) move with the new `Move::Strict` (a row that can't move is an error, never deleted), then its parts and its row are deleted and logged, parts first so an undo restores the credit before them.
- **Relations.** A relation between the two artists would point from the survivor to itself, which the schema's `CHECK (from_artist <> to_artist)` refuses. `UPDATE OR IGNORE` leaves that row behind and the usual twin cleanup deletes it, logged.
- **MBIDs.** The merged-away artist's MBID is kept as an `external_id` (`mb`, source `user`) of the survivor, and `resolve_artist` looks there after `artist.mbid` misses. Without it, a rescan of a file tagged with the old MBID recreated the old artist, silently undoing the merge (a mutation check shows it). Its names stay too: they are copied as non-primary aliases, so the name-key lookup finds the survivor.

Sync: the old artist is a delete; the survivor and every release and recording crediting it are upserts. An undo does the same for both. The undo is exact (the store test compares every row of the artist, credit, relation and catalogue tables).

## Move a track (built, session 008)
`POST /api/library/tracks/{id}/move` with `{"release": uuid, "disc": 1, "position": n?}` (`Edit::MoveTrack`). It answers with the destination edition's page.

- The disc is created when the edition doesn't have it yet (logged). Without `position` the track goes to the end of the disc. An old disc left empty is deleted (logged), so the edition doesn't show an empty disc.
- The track row itself moves: its copies, likes and playlist entries follow it, and its uuid stays.
- An edition whose last track was moved out stays, hidden, while the move stands, so undoing it finds the album, its artists and its stars again.
- The lock is `user_override('track', id, 'release')`. On a rescan, `library.rs::moved_track` keeps a locked track for the same file and recording instead of placing the file by its tags (`place_track`). A mutation check shows the move is otherwise undone by the next scan.
- Refused when the destination edition already has the recording (a track per recording per edition): merge the two tracks instead.
- If the user retags the file as another recording, the tags win again: the lock only holds for the recording that was moved.

## Credit rules: splitting and joining credits (built, session 008)
**What exists.** The scanner splits a printed credit only on strong separators (`;`, ` / `, `feat.`; `chorus_domain::split`). Weak ones (`&`, `,`, `and`, `y`) never split, because "Earth, Wind & Fire" must stay one artist. So "Burial & Four Tet" becomes one artist of that name, and a band whose name contains " / " is cut in two. Prior art: MusicBrainz artist credits (a credit is a list of artist + credited-as name + join phrase, which our parts copy); beets' `artist_credit`, where hand fixes get overwritten. We avoid the latter.

**Design.** A *credit rule* is the owner's reading of one printed text: `{"text": "Burial & Four Tet", "parts": [{"name": "Burial", "join": " & "}, {"name": "Four Tet"}]}`, or a join, `{"text": "Bob / Alice", "parts": [{"name": "Bob / Alice"}]}`.

- The parts must spell the text exactly (`split::rule_spells`), so the printed credit never changes, only which artists it names. One mechanism covers both split and join: `split::apply_rules` replaces the longest matching runs, left to right, and the last part keeps the run's own join.
- `PUT /api/library/credit-rules` (scope `curate`) writes one journal event (kind `credit_rule`) and answers `{rule, event, credits_changed}`. `GET` lists the rules (online-only in the mirror parity: clients mirror the effect, not the rule). The same text again replaces the rule.

**Applied now.** Every credit whose printed parts the rule reads differently is re-read:

- A part whose name stays keeps its artist.
- A new name means the artist already known by that name key, or a new artist (logged).
- The credit's parts are rewritten and re-keyed. If another credit already reads that way, the credit is folded into it (as in an artist merge).
- An artist no credit names any more is deleted now, logged with every row that points at it. If the scan's settle deleted it instead, unlogged, the undo would have no artist to restore the credit's parts onto; the first test run failed on exactly that, with a foreign key error at commit.

**Applied on every scan.** `WriteTx::read_credits` rewrites a file's artists and album artists by the rules before they are resolved; an MBID stays on a part that keeps its name. With no rules this costs one query per file.

**Undo.** The event's undo restores the parts, keys, folded credits and dropped artists, and removes the artists it made and the rule itself. The payload carries `credits` and `created` for the undo's sync changes.

## Found on the way: settle deleted users' marks
`settle_artists` deleted every artist no credit named, and `ON DELETE CASCADE` took a user's star, rating or exclusion of that artist with it. This contradicts the schema's own rule ("hidden, never deleted while user data points at it"). Fixed in `1f5e609`: such an artist stays, hidden. Recordings and releases were already only hidden.

## Undo of a user's own marks: the per-user journal (built, session 008)
The owner decided in session 007 that per-user changes are journalled with this step.

- **What.** Every change to a user's own like (of a library recording), album/artist star, rating or exclusion is one `mark` event: a typed `Mark` with its value before and after (`crates/chorus-store/src/mark.rs`).
- **Where.** The store's write functions journal it themselves (`set_like`, `star_*`, `set_rating`, `set_exclusion`; `Journal::Write`), so the native API, Subsonic and Last.fm-style love all journal, and a new caller can't forget to. Unlinked likes (text only) aren't journalled: they aren't the library's yet. The like-link sweep isn't journalled either, being the system's work.
- **Semantic undo.** `POST /api/me/journal/{id}/undo` sets the earlier value again through the same write path, with `Journal::Skip`, so sync changes are recorded and a like's sink jobs (Last.fm/ListenBrainz love/unlove) are queued. That's why the library journal's row replay isn't used here: it would skip the sinks. `Scrobbles::undo_mark` builds the like's full key (track text), as a like does.
- **Refusals.** An undo is refused when the entry is already undone, or when the mark has changed since (its current value isn't the entry's "after"; mutation-checked). The undo is itself an entry (`undoes`), so undoing it redoes.
- **Private.** `GET /api/me/journal` (scope `playlists`, like the marks) shows the caller's own entries only. The library journal (`/api/history`, curators) never lists `mark` events, and its undo route answers "not found" for them; someone else's entry is "not found" too. The mirror parity lists the journal as online-only.
- **Playlist edits** have their own per-playlist history (below).

## Splitting what the scanner joined (built, session 010)
The owner's call (session 010): finish Phase A with this before discovery. Undoing a merge already
existed; this covers what the scanner joined *without* a merge event, and old merges whose undo is
refused because later changes sit on top.

| Split | Route (scope `curate`) | What moves | Lock that keeps it on a rescan |
|---|---|---|---|
| A recording that is two songs | `POST /api/library/recordings/{id}/split` `{"tracks": [...]}` | the tracks, their copies; plays of those copies, playlist entries pinned to them, copy pins | `user_override('copy', id, 'recording')` = `{recording, from}` |
| An edition that is two | `POST /api/library/releases/{id}/split` `{"tracks": [...]}` | the tracks to a new edition of the same album, same discs and places | the "move a track" lock |
| An album grouping editions wrongly | `POST /api/library/release-groups/{id}/split` `{"editions": [...]}` | the editions to a new album; a default-edition pin on a moved edition is lifted | `user_override('release', id, 'release_group')` |

- **One event, kind `separate`** (`split` already names the undo of a merge). Payload
  `{entity, from, into, items, releases}`, so the journal lists it under both sides. Its undo log
  is the merge `Step` log; `POST /api/history/{event}/undo` joins them again.
- **Kept apart:** a negative `match_label` (source `user`) on the pair, which the identify rules
  already skip, so a shared ISRC or MBID never merges them back.
- **Data that knows the file follows it** (owner: "plays follow the file, everything"): plays of a
  moved copy, playlist entries pinned to it, copy pins. Likes, ratings, stars and unpinned playlist
  entries name only the song, so they stay on the original. The web lists
  the person's own ones after a split, each with a button that moves it [G-024].
- **The new recording** is named and credited as its first track prints it, keeps the original's
  version, and gets no MBID, ISRC or tag key: those stay evidence of the original.
- **The scanner:** `library.rs::split_copy` keeps a split file on its new recording while its tags
  still resolve to the original; a retagged file follows its tags again (as with a moved track).
- **Refusals:** an empty list; an item that isn't the entity's; taking every item (nothing would
  stay). An undo is refused when the split-off part has been used since (a file scanned onto it, a
  like, a rating, a playlist entry, a star): deleting it would cascade those away. Merge instead.
- **Not covered:** copies on the *same* track (same album, title and position: the same song in
  two formats); splitting an artist into two same-name artists waits for MusicBrainz ids (M4),
  since before them a new file can't be told apart (owner: "not sure"; default later). [G-021, G-022]
- Tests: `chorus-api/tests/edits.rs` (`a_recording_that_is_two_songs_splits`,
  `an_edition_splits_and_joins_again`, `an_album_splits_off_an_edition`): each split survives a
  rescan (and the identify rules, for recordings), shows in the journal and undoes.

## A playlist's history and undo (built, session 010, `168f6b1`)
The owner's call: a **history per playlist**; anyone who can edit it can undo an edit.

- **What's recorded.** Every change a person makes to a playlist's entries is one `playlist` event:
  `EntryEdit::{Added, Removed, Moved, Matched}` with what's needed to take it back:
  - added or removed entries keep their full rows (ids and places included);
  - a move keeps both sort keys;
  - a hand match keeps the recording and resolution before and after.

  The store's own write functions journal (`playlist_journal.rs`), so the native API, Subsonic's
  `updatePlaylist` and offline replays all record. The system's own changes aren't recorded:
  file sync, re-matching after scans, generated playlists.
- **Routes.**
  - `GET /api/playlists/{id}/history`, newest first, paged with `before`: anyone who can read the
    playlist; others get 404.
  - `POST /api/playlists/{id}/history/{edit}/undo`: owner and editors.
- **Semantic undo.**
  - Removed entries come back in their places with their ids.
  - Added entries go.
  - A move or a match is reversed.
  - Refused when already undone, or when those entries changed since (the row isn't as the edit
    left it).
  - The undo is itself an edit, so undoing it redoes.
- **Kept apart.** The library journal (`/api/history`) never lists these events, and its undo
  answers "not found" for them.
- **Its name and its members** [G-023]: a rename and a member change (let in, another role, taken off) are edits
  too, taken back by the owner only, and refused when changed again since. The route tells them with `?all=true`:
  an app from before them can't read them.
- **Not covered:** a move between folders, which is how the owner arranges their own page and nobody else's
  business; a deleted playlist has its own restore; a handover to another owner isn't told.
- Test: `chorus-api/tests/playlists.rs::playlist_edits_show_in_its_history_and_undo`.

_Written in session-008 — 2026-12-10._
