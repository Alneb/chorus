# Outside services

Which services on the internet chorus asks, what each one is sent, and who holds the keys. For administrators and for
anyone who wants to know what leaves the server.

**Only the server talks to outside services, and it holds every key.** An app asks its server and never sees a key. A link
that a person follows opens in their own browser. Every service is optional: without it, its part is missing and the rest
works.

## What the server asks

| Service | For | It is sent | On by default | Key | Pace | Stored |
|---|---|---|---|---|---|---|
| [MusicBrainz](https://musicbrainz.org) | Matching plays, albums, artists and credits | Artists, titles, ISRCs, its own ids | yes (`--musicbrainz`) | none; a contact in the User-Agent | 1 a second | yes |
| [LRCLIB](https://lrclib.net) | [Lyrics](LYRICS.md) of songs whose files have no synced ones | Artist, title, album, length | yes (`--lrclib`) | none | 1 a second | yes |
| [Genius](https://genius.com) | [Lyrics](LYRICS.md) of songs that have none anywhere else, when somebody looks at them | Artist and title, in the page's address; to its search with your access token | yes (`--genius`) | none | 1 every 2 seconds | yes |
| [Wikidata, Wikipedia, Commons](https://www.wikidata.org) | [Texts](ARTIST-INFO.md) about artists, albums and songs, portraits | Item ids; a song's MusicBrainz work id; for an artist MusicBrainz doesn't identify, the name and up to three albums | yes (`--wikidata`) | none | 4 a second | yes, with author and licence |
| [ListenBrainz](https://labs.api.listenbrainz.org) | Similar artists, new releases, genres, an artist's best-known songs | MusicBrainz ids; nothing for new releases | yes (`--similar-artists`) | none | 1 a second | yes |
| [Cover Art Archive](https://coverartarchive.org) | [Covers](COVER-ART.md) of albums without one | MusicBrainz album ids | yes (`--cover-art-archive`, or in the settings) | none | 4 a second | yes |
| [Deezer](https://developers.deezer.com) and [Apple](https://performance-partners.apple.com/search-api), their shops' search | [Covers](COVER-ART.md) of suggested songs and albums that have none | Artist and title | yes (with `--cover-art-archive`, or in the settings) | none | 1 every 3 seconds | the address |
| [fanart.tv](https://fanart.tv) | Portraits of artists | MusicBrainz artist ids | with a key | `--fanart-key-file` | 4 a second | yes |
| [AcoustID](https://acoustid.org) | Which recording a song [sounds like](FINGERPRINTS.md), when a person asks; with `--identify-untagged` also for [files without tags](TAGS-AND-RENAMER.md#files-without-tags) | The fingerprint and the length | with a key and `--fpcalc` | `--acoustid-key-file`; from 2027 also `--acoustid-user-key-file` | 3 a second | only a link that a person makes |
| [Discogs](https://www.discogs.com) | Albums and artists, when a person looks; with `--identify-untagged` also albums of [files without tags](TAGS-AND-RENAMER.md#files-without-tags) | What they type, an id, or the names of the file's folders | with a token | `--discogs-token-file` | 1 a second | only links |
| [Last.fm](https://www.last.fm) | [Genres](GENRES.md) of music that has none from anybody else, and [related artists](DISCOVERY.md) | Names of artists, albums and songs, MusicBrainz ids of artists | with an API account | the server's API account (below) | 1 a second | the genres and artists, for 30 days |
| YouTube Music, YouTube, SoundCloud, Bandcamp | Songs to [stream or download](DISCOVERY.md) | Searches, song and video ids | with the extractor (`--discover`) | none | limited per service | what a person keeps; the genres on Bandcamp's pages of it |
| [Invidious](https://invidious.io) sites that the operator lists | [YouTube's songs](DISCOVERY.md#4-providers-and-the-extractor-sidecar) when YouTube refuses the server | Video ids of what people play or download | no (`--invidious`) | none | 6 songs a minute, 40 downloads an hour | what a person keeps |
| [SponsorBlock](https://sponsor.ajay.app) | The parts of a video that aren't music | The first characters of a hash of the video's id | no (`--sponsorblock`) | none | one question for such a song | no |
| [PyPI](https://pypi.org) | New versions of the extractor's packages | Their names | with the extractor (`--extract-updates`) | none | once a day | the packages |
| Music magazines: [Bandcamp Daily](https://daily.bandcamp.com), [Stereogum](https://www.stereogum.com), [The Quietus](https://thequietus.com), [Angry Metal Guy](https://www.angrymetalguy.com), [Heavy Blog Is Heavy](https://heavyblogisheavy.com), [Everything Is Noise](https://everythingisnoise.net), [The Progressive Aspect](https://theprogressiveaspect.net) | [Albums they praise](DISCOVERY.md#magazines), for the users who chose them | Nothing: their public lists are read | only those somebody chose; `magazine_lookup` turns all off | none | each list once a day; a Bandcamp column's page once, 3 seconds apart | artist, title, genre and address of a review, for 90 days |
| Spotify's picture server | Pictures that a [catalogue file](CATALOGUE.md) names | The picture's id | with a catalogue file | none | 4 a second | yes |

The catalogue file itself is on the server's disk, so nobody is asked when it is searched.

## What a person connects

| Service | For | Key | Kept |
|---|---|---|---|
| ListenBrainz, or a compatible server | Sending plays and loves, importing history | The person's own token | Sealed in the database |
| Last.fm, or a compatible server | The same | The person approves chorus on its page; the server's API account signs | Session key and API account sealed in the database; the account can also come from start options |
| A sign-in service (OIDC) | Signing in | The client secret | In a file on the server (`--oidc-client-secret-file`) |

[Scrobbles](SCROBBLES.md) explains how keys are sealed, and [Sign-in](AUTH.md) what the sign-in service is asked.

## Accounts you can sign up for

None is needed to start.

| Account | Gives | Where to get it |
|---|---|---|
| Last.fm API account | People can send their plays there, and with Last.fm Pro music gets genres and more related artists; enter it in the server's settings | last.fm/api/account/create |
| Discogs token | Looking up albums and artists | discogs.com/settings/developers |
| AcoustID application key | Naming songs by their sound | acoustid.org/new-application |
| fanart.tv key | Portraits | fanart.tv/get-an-api-key |

Set `--musicbrainz-contact` too. It isn't an account: it is how MusicBrainz reaches you when your server asks too much.
Without it, the project's address is sent.

Keep each key in a file that only the server can read. Don't put one in a command line or a repository.

## Terms that shape the code

- **Discogs:** an answer is shown only while it is at most six hours old, and isn't stored. "Data provided by Discogs"
  with a link stands beside it.
- **Last.fm:** no lasting copy of its data, so genres from it are forgotten after 30 days, and at once without an API
  account. Its terms are for non-commercial use.
- **SponsorBlock:** its data is licensed CC BY-NC-SA, for non-commercial use, so it is off until you turn it on.
- **Music magazines:** only names and the article's address are kept, never its text, and a page links to the article.
  `robots.txt` is read before each list. Pitchfork, NME and Jenesaispop aren't among them: their terms forbid reading by
  programs or keeping copies on a server. The seven had no such terms when they were chosen (2026-12-25).
- **User-Agent:** MusicBrainz, LRCLIB, Wikimedia and ListenBrainz want to know who asks. chorus sends its own name and the
  contact you set, never a person who uses the server.
- **"Wait":** a service that answers with `Retry-After` is left alone until then.

## Adding a service

1. Put the adapter in `chorus-metadata-sources` (facts, pictures) or `chorus-providers` (streams, lyrics, plays), behind a
   start option.
2. If it needs a key, the option names a file.
3. If it learns something about people or their library, leave it off by default unless there is a stated reason.
4. Add a row here and in [Credits](../CREDITS.md).
