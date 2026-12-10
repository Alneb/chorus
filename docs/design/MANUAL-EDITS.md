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
5. **Hiding is the user's, showing is the scanner's.** `hidden: true` locks the recording hidden. `hidden: false` removes the lock; the next settle shows it only if it has a present copy, so a song without audio can't be "shown".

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

A `PATCH` with several fields makes one event per field, in one transaction, so each can be
undone alone. The answer is the entity's page, as `GET` returns it.

## As built (slice 1, `e174400`)
- **Store:** `chorus_store::Edit` (14 variants) and `WriteTx::edit(&Edit, &Actor) -> event id` (`crates/chorus-store/src/edit.rs`, a child module of `merge` so it shares the undo log). New undo step `Step::Updated { table, key, before }`. Undoing an edit re-settles the library and records the sync changes.
- **The lock in practice:** `settle_library` no longer shows a recording with a `hidden` lock. Without that one guard, the edit's own settle un-hid the song at once: checked by mutation.
- **Journal:** an edit's payload is `{entity, id, field, value}` (plus `copy` for a copy). The journal's base query reads `id` when there is no `from`, and names artists too. A copy's edit is journalled on its recording, since the journal's entities don't include copies.
- **Schema (pre-deploy edit of 0001):** `user_override.entity` accepts `copy`.
- **API:** five `PATCH` routes (`edits.rs`). Bodies in `chorus_wire::edits` tell "absent" (leave it) from `null` (clear it): `Option<Option<T>>` with a `present` deserializer. A just-hidden recording is still answered once (`recording_page_as` with `Include`).
- **Client core:** `Api::edit_{artist,release,release_group,recording,copy}`.
- **Tests:** `crates/chorus-api/tests/edits.rs` covers each edit; rescans keep them; undo; refusals (bad date, lower-case country, blank barcode, empty body, unknown id, non-curator); the change log.

## Default-edition pin (built, session 008)
`PATCH /api/library/release-groups/{id}` takes `{"default_edition": <edition uuid> | null}`. This is `Edit::PinDefaultEdition`. The pin is its own lock (`release_group.default_pinned`, which `settle_library` already respects), so no `user_override` row is written. The edition must belong to the album (another album's edition gives 400; a merged-away uuid follows its survivor). `null` unpins it and the rule picks again. Undo restores both columns and re-settles. Tests: `the_default_edition_pins_and_unpins` (pin, kept through a rescan, foreign edition refused, undo, unpin).

## Artist merge (built, session 008)
`POST /api/merges` with `{"kind": "artist"}` on both sides. It is the generic merge (`merge.rs`) with `ARTIST_REFS`; the foreign-key test checks that list against the schema like the others. Three things are artist-specific:

- **Credits.** `artist_credit.key` spells its parts with artist row ids (`library.rs::credit_key_of`), so after the parts move each credit naming the survivor is re-keyed (`Step::Updated`). A credit whose new key another credit already has (two "Burial"s told apart by MBID, now one) is *folded*: its users (`CREDIT_REFS`: recording, release, release group, track) move with the new `Move::Strict` (a row that can't move is an error, never deleted), then its parts and its row are deleted and logged, parts first so an undo restores the credit before them.
- **Relations.** A relation between the two artists would point from the survivor to itself, which the schema's `CHECK (from_artist <> to_artist)` refuses. `UPDATE OR IGNORE` leaves that row behind and the usual twin cleanup deletes it, logged.
- **MBIDs.** The merged-away artist's MBID is kept as an `external_id` (`mb`, source `user`) of the survivor, and `resolve_artist` looks there after `artist.mbid` misses. Without it, a rescan of a file tagged with the old MBID recreated the old artist, silently undoing the merge (a mutation check shows it). Its names stay too: they are copied as non-primary aliases, so the name-key lookup finds the survivor.

Sync: the old artist is a delete; the survivor and every release and recording crediting it are upserts. An undo does the same for both. The undo is exact (the store test compares every row of the artist, credit, relation and catalogue tables).

## Later slices
- **Move a track** to another release or medium.
- **Split or join a credit.**
- **Journalling per-user changes** (undo of a like or star), as decided by the owner in session 007.

_Written in [session-008](../memory/sessions/session-008-2026-12-10.md) — 2026-12-10._
_Updated in [session-008](../memory/sessions/session-008-2026-12-10.md) — 2026-12-10 (slice 1 as built)._
_Updated in [session-008](../memory/sessions/session-008-2026-12-10.md) — 2026-12-10 (pin, artist merge)._
