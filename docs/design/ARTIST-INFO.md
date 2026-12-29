# Artist and album information

The texts and links that chorus shows about artists, albums and songs: where they come from, how they are kept and which
interfaces return them. For administrators and developers. Portraits and covers are in [Cover art](COVER-ART.md).

## Where it comes from

1. An artist or album is [matched with MusicBrainz](METADATA.md). Every page that MusicBrainz names becomes a link: the
   official homepage, Discogs, Wikidata and so on. Pages marked as ended are left out.
2. A Wikidata link names an item. chorus reads the introduction of the item's Wikipedia article, in the first configured
   language that has one.
3. The text is kept as the artist's biography or the album's description, with a link to the article.

An artist without a match may be named by the listens: a scrobbler or ListenBrainz sends an artist's MusicBrainz id along.
When every listen under exactly that name gives one id, and no other artist here has it, the artist gets what MusicBrainz
says of it. It stays a guess: it never joins two artists, and a real match replaces it.

With the [map of music](RADIO.md#the-map-of-music), an artist without a match is also recognised by it: one artist there
has that name, and one of their best known songs is here by the same artist. When the map has a better known artist of that name, half of the songs here have to be theirs. That is a real match, which can be undone.

With the [catalogue file](CATALOGUE.md), such an artist is also recognised by their Spotify page: the file names it for a song
of theirs, and MusicBrainz says whose it is, many in one request. A refused match stays refused.

A streamed song tells its artist's page at YouTube Music. MusicBrainz is asked in the same way whose that is, so YouTube isn't
(`metadata/by_page.rs`). An artist with files here is left out: the page may be a namesake's.

An artist that MusicBrainz doesn't identify is looked for on Wikidata by exact name, and taken only when one of up to
three of their album titles in your library is by that artist and by no other of the name.

Texts and links are [claims](METADATA.md). The sources view shows where they come from, and an undone MusicBrainz link
takes the text, the links and the picture that it led to with it.

## The story of a song

A song's page shows the article about the song itself, when there is one. MusicBrainz names the
[work](METADATA.md) that a recording performs, and Wikidata's item of that work leads to the article. A cover shows the
story of the song that it covers. A medley performs several works and shows none.

It is looked up when the page is opened, with the time limit and the keeping described under
[Outside the library](#outside-the-library). Most songs have no article, and their page says nothing about it.

## Settings

| Option | Default | Meaning |
|---|---|---|
| `--wikidata` | on | Read texts and portraits from Wikidata, Wikipedia and Wikimedia Commons |
| `--info-languages` | `en` | Languages in order of preference, for example `en,es` |

[Services](SERVICES.md) lists what is sent.

- A text is the article's whole introduction, as plain text. One longer than 12,000 bytes is cut at a paragraph.
- Of a Wikidata item only its id, name and article are stored, not the whole document.
- Clients show the source, the language, the licence (CC BY-SA 4.0) and the page with every text. OpenSubsonic has no
  fields for them, so there the text ends with them.

## Outside the library

Pages of artists and albums that aren't in the library show the same texts and links, loaded after the rest of the page.

- **Which artist it is.** A MusicBrainz page says so itself. For another page, chorus asks MusicBrainz which artist the
  address belongs to, then looks for the one artist of that name who made an album on the page, trying three titles. An
  album must be the only one with its title, artist and kind. When two fit, nothing is shown.
- **Time limit.** After ten seconds the answer is 409 while the lookup goes on, so the next visit has the text. A source
  that is down also gives 409, not an empty answer.
- **Kept** for 30 days. "Not found" is kept for a week, then longer.
- No streaming provider is asked for this.

## Interfaces

| Where | What |
|---|---|
| `GET /api/library/artists/{id}/info` | `mbid`, `text`, `links` and `picture` |
| `GET /api/library/release-groups/{id}/info` | The same for an album, without a picture; and `labels`, those of its edition in front or of the first other one that names any ([Labels](STORE.md#labels)) |
| `GET /api/library/recordings/{id}/info` | `text` and `links` of [a song](#the-story-of-a-song) |
| `GET /api/discover/artist/info?at=`, `GET /api/discover/album/info?at=` | The same for a page outside the library |
| OpenSubsonic `getArtistInfo`, `getArtistInfo2` | `biography`, `musicBrainzId`, three picture sizes, and similar artists that the library has |
| OpenSubsonic `getAlbumInfo`, `getAlbumInfo2` | `notes`, `musicBrainzId`, three picture sizes |
| Terminal app | `g i` on an artist, an album or a song |
| `chorusd metadata gather` | Runs the background pass once |

Clients read these texts online; they aren't part of the [local copy](MIRROR.md). Similar artists come from ListenBrainz;
see [Discovery](DISCOVERY.md).

## Refreshing

A stored record is read again when it is asked for after 30 days. The background pass also reads linked records again
after 90 days, a few at a time. When the source no longer has one, what it said stays.
