# Artist and album information

What chorus says about an artist or album beyond its facts [G-247]: a biography or description,
links to pages about it, and an artist's portrait [G-102]. Pictures (which one wins, how they are
kept) are in [COVER-ART](COVER-ART.md) §Fetched pictures; this document is about texts and links.

## Where it comes from

1. An artist or album is matched with MusicBrainz (METADATA §6.4). Its own record is fetched with
   `url-rels`; every page it names becomes one `link` claim, `"<kind> <url>"` (`official homepage`,
   `discogs`, `wikidata`…). Pages marked ended are left out.
2. A `wikidata` link names an item. With `--wikidata` on, the pass links our artist or album to
   that item (`source_link.method = 'record'`: "another source's record, itself linked, names it")
   and reads the item's article in the first configured language that has one.
3. The introduction of that Wikipedia article is stored as a claim of source `wikidata`, field
   `biography` (artists) or `description` (albums), with a `link` claim for the article's page.

Everything is a claim, so the sources explorer (`M` in the TUI) shows it, a person's override wins,
and "this match is wrong" takes it away: lifting the MusicBrainz link drops the Wikidata link it led
to, that source's claims and the fetched pictures.

## Outside the library

The pages of artists and albums the library doesn't have show the same text and links [G-373]
(`metadata/about.rs`, `whole/about.rs`), asked for when the page is open and after its albums or songs.

- **Which of MusicBrainz's it is.** A MusicBrainz page says so. For another page MusicBrainz is asked
  who it links the address to; else the one artist of that name credited on an album of the page (three
  titles are tried); an album is the only one of its title, artist and kind. When two fit, nothing is
  shown. The name alone never decides.
- **Kept like the rest:** the records in `source_record` for 30 days; "nobody's" in `lookup_cache` for a
  week, then longer.
- **At most ten seconds.** After that the answer is 409 and the question goes on, so the next visit has
  the text. A source that is down is 409 too, never "nothing is known".
- **No streaming provider is asked:** of their pages only what was read in the last ten minutes is used.
- **Nothing of Discogs** but the link MusicBrainz names.

## Decisions

- **Off by default.** `--wikidata`, `--cover-art-archive` and `--fanart-key-file` each send ids of
  what is in the library to another service. MusicBrainz's own links need no new flag.
- **Ids only, never names.** An item is reached by its link. Searching Wikidata by name would pick
  the wrong one of two artists called Nirvana.
- **Languages:** `--info-languages en,es`, the first that has an article; default `en`.
- **The whole introduction, as plain text,** asked for with `exintro` and `explaintext`. Longer than
  12,000 bytes is cut at a paragraph.
- **The digest is kept, not the item.** `source_record` holds the item's id, name and article, not
  the full document (megabytes of awards and identifiers).
- **Attribution travels with the text:** every client shows the source, the language, the licence
  (CC BY-SA 4.0) and the page. Subsonic has no fields for them, so its text ends with them.
- **Online only for clients.** These are long texts read now and then; the mirror doesn't hold them.

## Surfaces

| Where | What |
|---|---|
| `GET /api/library/artists/{id}/info` | `InfoDto`: `mbid`, `text`, `links`, `picture` (its `url` signed, under `/artist-image/{id}`) |
| `GET /api/library/release-groups/{id}/info` | the same for an album, without a picture (it has its cover) |
| `GET /api/discover/artist/info?at=`, `GET /api/discover/album/info?at=` | the same for any page of an artist or album, `picture` empty |
| Subsonic `getArtistInfo`, `getArtistInfo2` | `biography`, `musicBrainzId`; an album's or song's id names its main artist |
| Subsonic `getAlbumInfo`, `getAlbumInfo2` | `notes`, `musicBrainzId` |
| client-core | `artist_info`, `release_group_info`, `found_artist_info`, `found_album_info`, `info_lines` (wrapped lines for a text client) |
| TUI | `g i` on an artist, an album or a song (its album) |
| `chorusd metadata gather` | runs the background pass once |

**Image URLs in Subsonic's answers** [G-333]: three sizes of the portrait or cover, as addresses the native
API signs (good for one to two weeks, no key in them), under the address the app reached the server by.

**Refreshing** [G-334]. A kept record is read again when something asks for it after 30 days. A pass with
no new album to ask about also reads again the linked records kept longest, a few at a time, once they are
90 days old. One the source no longer has keeps what it said.

## Not done

- **Similar artists.** None of these sources gives them; they are discovery's [G-181], and Subsonic's `getArtistInfo(2)` passes on those the library has.

## Prior art

- **Navidrome** (GPL-3.0): external "agents" in a configured order for biographies and images. Taken:
  an ordered, switchable list. Avoided: values with no source shown.
- **Jellyfin** (GPL-2.0-or-later; studied, not copied): one provider's biography stored as the
  field's value. Avoided: a later provider overwrites it with no trace.
- **Wikimedia's APIs:** `wbgetentities`, `prop=extracts` (TextExtracts) and `prop=imageinfo`, used as
  documented. No client library: three GET requests don't justify a dependency.
