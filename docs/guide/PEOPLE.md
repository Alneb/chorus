# People

How to give people access to your server and decide what they may do. For administrators. The page is
**Server → People & apps**, in the web app and the desktop app.

Everybody has their own history, loves, ratings, playlists and settings. The library itself is shared.

## Add a person
1. Open **Server → People & apps** and go to **Add a person**.
2. Enter a **Name** and a **Password**.
3. Choose **Somebody who shares your library** or **A guest, for a friend**.
4. Press **Add**.
5. Press **Copy address and name** and send it to them. Give them the password separately; they can change it under
   **Settings → Account**.

If your server signs people in through another service, accounts are made at the first sign-in, see
[Sign-in methods](#sign-in-methods).

## What each person may do
| | Guest | Listener | May tidy the library | Administrator |
|---|---|---|---|---|
| Search and play from the streaming services | yes | yes | yes | yes |
| Own loves, playlists and history | yes | yes | yes | yes |
| Play the library, share playlists, keep music on a phone | | yes | yes | yes |
| Statistics, ListenBrainz and Last.fm, other music apps | | yes | yes | yes |
| Download to the server, correct the library, write tags, move files | | | yes | yes |
| Folders, people and settings of the server | | | | yes |

To change it, open the person's menu:

| Action | What it does |
|---|---|
| **May tidy the library**, **May no longer tidy the library** | Gives or takes the right to change what everybody sees |
| **Make administrator…**, **No longer an administrator** | Gives or takes all rights |
| **Make them a guest…**, **Open the library to them…** | Closes or opens the library |

An app doesn't get these rights by itself. To manage the server from the desktop app, switch on **Manage the server from
it too** when it signs in, or choose **Let it manage the server** in its menu under **Settings → Apps & passwords**.

## Guests
A guest is a friend who may use your server without seeing your music. They search the streaming services, play and love
songs, and keep playlists and a history of their own.

- They can't see or play your library, download to the server, or join shared playlists.
- They can't connect scrobbling services or apps other than chorus's own.
- What they play goes through your server, so it uses your connection: at most 60 new songs an hour.

## Forgotten passwords, lost devices
| To | Do this |
|---|---|
| Set a new password for somebody | **Set a password…** in their menu |
| End their sign-ins in browsers | **Sign out of every browser** in their menu |
| Stop one app or phone | **Remove** in its menu, under **Everybody's apps**, or in your own **Settings → Apps & passwords** |
| Stop somebody at once, and keep everything of theirs | **Lock out…**. **Let in again** undoes it |

If no administrator can sign in, use the server's command line: `chorusd user passwd <name>` sets a password and
`chorusd user admin <name>` makes somebody an administrator.

## Delete and restore an account
**To delete an account**, choose **Delete the account…** in the person's menu. They are signed out at once. After 30
days their playlists, loves, history and settings are erased. Playlists they shared go to somebody who shares them.

**To restore it** within the 30 days, press **Bring back** beside the name. Their phones and apps must sign in again.

## Sign-in methods
| Method | How people sign in |
|---|---|
| chorus's own passwords (the default) | With their name and password |
| A sign-in service (OpenID Connect) | They are sent to the service, for example Authelia or Keycloak. The account appears at the first sign-in |
| A reverse proxy | The proxy has signed them in already |

[Sign-in](../DEPLOY.md#sign-in) describes how to set each one up. With the second and third, groups can decide who is an
administrator, a member or a guest. The page then says **by their group at the sign-in service**, and a change you make
here lasts only if the group says the same.

Apps get a key of their own when they sign in, in every method. It works until you remove the app, lock the
person out, or delete the account.

## Limitations
- Everybody who isn't a guest shares the whole library. Separate libraries for each person don't exist yet [G-041].
