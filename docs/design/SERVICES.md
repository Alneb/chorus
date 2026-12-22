# Outside services: who is asked, with what, and who holds the key

**The rule** [G-223]: only the server talks to outside services, and it holds every key. A client asks its server and
gets the answer; it never sees a key and never reaches a service itself (a link that a person follows opens in
their browser). Everything here is optional: without a service, its part is missing and the rest works.

## What the server asks

| Service | For | It is sent | On | Key | Pace | Kept |
|---|---|---|---|---|---|---|
| [MusicBrainz](https://musicbrainz.org) | which song a play is; albums, artists, credits | artists, titles, ISRCs, its own ids | yes (`--musicbrainz`) | none; a contact in the User-Agent | 1 a second | yes, CC0 |
| [LRCLIB](https://lrclib.net) | words of songs whose files have none | artist, title, album, length | yes (`--lrclib`) | none | 1 a second | yes |
| [Wikidata, Wikipedia, Commons](https://www.wikidata.org) | texts about artists and albums, portraits | item ids; the name and up to three albums of an artist MusicBrainz doesn't have | yes (`--wikidata`) | none | 4 a second | yes, with author and licence |
| [ListenBrainz data](https://labs.api.listenbrainz.org) | similar artists; the list of new releases, once a day | MusicBrainz artist ids; nothing for the list | yes (`--similar-artists`) | none | 1 a second | yes, CC0 |
| [Cover Art Archive](https://coverartarchive.org) | covers of albums without one | MusicBrainz album ids | no (`--cover-art-archive`) | none | 4 a second | yes |
| [fanart.tv](https://fanart.tv) | portraits of artists | MusicBrainz artist ids | with a key | `--fanart-key-file` | 4 a second | yes |
| [AcoustID](https://acoustid.org) | which recording a song sounds like, when a person asks | the fingerprint and the length | with a key and `fpcalc` | `--acoustid-key-file`; from 2027-01-01 also `--acoustid-user-key-file` | 3 a second | the link |
| [Discogs](https://www.discogs.com) | albums and artists, when a person looks | what they type, or an id | with a token | `--discogs-token-file` | 60 a minute | only the link ([its terms](#terms-that-shape-the-code)) |
| YouTube Music, YouTube | songs to stream or download | searches, video ids | with the extractor (`--discover`) | none | 5 and 2 a second | what a person keeps |
| SoundCloud, Bandcamp | the same | searches, track ids | the same | none | 2 a second each | the same |
| [SponsorBlock](https://sponsor.ajay.app) | the parts of a video that aren't music | the first letters of a hash of the video's id | no (`--sponsorblock`) | none | with each such song | no |
| [PyPI](https://pypi.org) | new versions of the extractor's parts | their names | with the extractor (`--extract-updates`) | none | once a day | the packages |
| Spotify's picture server | the pictures a [catalogue file](CATALOGUE.md) names | the picture's id | with a catalogue file | none | 4 a second | yes |

The catalogue file itself is on the server's disk: nobody is asked.

## What a person connects

| Service | For | Key | Where it is |
|---|---|---|---|
| ListenBrainz (or a server like it) | plays and loves sent on, history imported | the person's own token | sealed in the database |
| Last.fm (or a server like it) | the same | the person approves chorus on its page; the **server's** API account signs | the session key sealed in the database; the API account sealed too, or in start flags |
| A sign-in service (OIDC) | logging in | the client's secret | a file of the server (`--oidc-client-secret-file`) |

[SCROBBLES](SCROBBLES.md) says how they are sealed, and [AUTH](AUTH.md) what the sign-in service is asked.

## What a server's owner can sign up for

None of it is needed to start. Each is free for one's own server:

1. **A Last.fm API account** (last.fm/api/account/create), so people can send their plays there. It is entered in Settings.
2. **A Discogs token** (discogs.com/settings/developers), to look albums and artists up there.
3. **An AcoustID application key** (acoustid.org/new-application), to name songs by their sound.
4. **A fanart.tv key** (fanart.tv/get-an-api-key), for portraits.
5. **A contact for MusicBrainz** (`--musicbrainz-contact`): not a sign-up, but it is how MusicBrainz reaches whoever runs a server
   that asks too much. Without one, the project's address is sent.

A key belongs in a file only the server reads: never in the repository, a command line, a log or an answer of the API.

## Terms that shape the code

- **Discogs:** an answer isn't shown when more than six hours older than Discogs' own, and isn't kept. "Data provided by
  Discogs" with a link stands beside it.
- **SponsorBlock:** CC BY-NC-SA, so it is off until an owner turns it on.
- **MusicBrainz, LRCLIB, Wikimedia, ListenBrainz** ask for a User-Agent that says who is asking. chorus names itself and
  the contact the owner gave, never a person who uses the server.
- **A service that says "wait"** is left alone until then: every client of ours keeps its `Retry-After`.

## Adding one
Its adapter goes in `chorus-metadata-sources` (facts, pictures) or `chorus-providers` (streams, words, plays), behind a start
flag. It gets a row here and in [CREDITS](../CREDITS.md). If it needs a key, the flag names a file. If it learns something about
people or their library, it is off until the owner turns it on, or the owner of the project decided otherwise.
