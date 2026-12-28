# Guest accounts

How a guest account works: an ordinary account with an empty library, which saves no files on the server. It is for
administrators who want to let somebody listen without sharing their library, and for developers.

A guest uses the same pages, apps and operations as everybody. There are two differences:

1. **Their library starts empty and holds no files.** It fills with the songs and albums they love, save and put into
   playlists, which stream. This is a [separate library](LIBRARIES.md) without a folder.
2. **They add no files to the server:** no downloads to it, uploads or CDs. They can keep songs on
   their own phone or computer.

## Making someone a guest

| Way | How |
|---|---|
| By hand | On the Server page under People, with `chorusd user guest <name>`, or `PUT /api/admin/users/{user}/guest` |
| By a group at the sign-in service | `--oidc-guest-group` (`CHORUS_OIDC_GUEST_GROUP`) |
| By a group the proxy names | `--proxy-guest-group` (`CHORUS_PROXY_GUEST_GROUP`) |

With a guest group set, a person in none of the groups starts as a guest, and `--oidc-member-group` or
`--proxy-member-group` names the members. Administrator wins over guest, and guest over member. The rules
are in [Authentication](AUTH.md#groups).

- A guest is never an administrator or a curator.
- A guest who becomes a member keeps their playlists, loves and history. They get a
  library of their own, or have the one again that they had before.
- A member who becomes a guest starts with an empty queue. Their playlists and loves stay.

`GET /api/me` answers `"standing": "guest"`.

## What they can't do

| Refused | Why |
|---|---|
| Downloads to the server, uploads, CDs | They have no folder to put files in. What they bought on Bandcamp streams |
| Correcting the library, administration | These are a curator's and an administrator's |
| OpenSubsonic and Jellyfin apps | Those apps play files. A scrobbler (Pano Scrobbler, Web Scrobbler) works |

These answer `403` and say why, as they do to a member without the right. No operation has a rule for guests alone: the test
`crates/chorus-api/tests/it/guests.rs` walks the OpenAPI document and compares what a guest and such a member are refused.

## What a guest is not told

The rules are those of [separate libraries](LIBRARIES.md#what-is-apart). Library lists, counts and statistics hold only
what is the guest's; the walk in `own_library.rs` checks it for every operation, for a guest too. A search finds the songs
of the other libraries as well, as songs that stream.

A song they open plays as a stream, and its page names the service it comes from, such as YouTube Music. Nothing says that
the server has the file.

## The library's files

When a library on the server has a file of the song, the guest hears that file, as somebody with another library does:

- Only a file whose length differs by at most 2 seconds from the stream's. Songs over 15 minutes come from the provider.
- **Never the file itself.** It is converted to Opus, without tags, pictures or chapters, and plays while it is being
  converted. What they keep on their phone is this copy.
- **No date and no version** in the headers, so they don't say how long the song has been here.
- If the file cannot be read, the provider's stream plays.
- While no provider's stream of the song is known, the file plays however long it is.
- The words in the file are shown as lyrics that were found.

Somebody who examines the traffic with tools can still find signs that a song was already on the server, such as the
format its sound arrives in. Invite people you trust.

## What it costs

A guest's streams pass through the server, and each new song is a question to the provider from the server's address. Too
many of them make a provider refuse the server.

- A song the library has as a file asks the provider nothing; it is converted once.
- The apps ask YouTube themselves where that works ([Lookups from clients](CLIENT-LOOKUPS.md)). A browser cannot.

## Limitations

- The browser and the phone app are tested with a guest's account, the phone on an emulator. The desktop app isn't [G-442].
