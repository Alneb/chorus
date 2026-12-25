# People

How to give people access to your server and decide what they may do. For administrators. The page is
**Server → People & apps**, in the web app and the desktop app.

Everybody has their own history, loves, ratings, playlists and settings, and [a library of their own](#separate-libraries).
You can let people share yours instead.

## Add a person
1. Open **Server → People & apps** and go to **Add a person**.
2. Enter a **Name** and a **Password**.
3. Choose **Somebody with a library of their own**, **Somebody who shares your library** or **A guest, for a friend**.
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
| Share playlists, keep music on a phone, statistics, ListenBrainz and Last.fm | yes | yes | yes | yes |
| Download and upload into their own library, use other music apps | | yes | yes | yes |
| Download to a library they share | | | yes | yes |
| Correct names, write tags, move files | | | yes | yes |
| Folders, people and settings of the server | | | | yes |

To change it, open the person's menu:

| Action | What it does |
|---|---|
| **May tidy the library**, **May no longer tidy the library** | Gives or takes the right to change what everybody sees |
| **Make administrator…**, **No longer an administrator** | Gives or takes all rights |
| **Make them a guest…**, **Make them a member…** | A member may save files on the server, in a library of their own |
| **Share “…” with them…** | They see and play that library instead of their own |

An app doesn't get these rights by itself. To manage the server from the desktop app, switch on **Manage the server from
it too** when it signs in, or choose **Let it manage the server** in its menu under **Settings → Apps & passwords**.

## Guests
A guest is a friend who may use your server without seeing your music. They have the same pages as you, with a library of
their own that starts empty and fills with what they love and save from the streaming services.

- They don't see your library, and nothing they do changes it. You can share a playlist with them.
- They can't save files on your server. In the chorus app they can keep songs on their phone or computer.
- They listen in chorus's own apps only. An app that only reports what they hear elsewhere works for them too: see [Let
  other apps send plays to chorus](HISTORY-AND-SCROBBLING.md#let-other-apps-send-plays-to-chorus).
- They keep everything when they become members.
- What they play goes through your server, so it uses your connection.

## Separate libraries
Somebody with a library of their own has their own music, search, statistics and downloads on your server. They don't see
what you have, and you don't see theirs in your lists. They may upload and download music into it.

A new member gets one by themselves when they first sign in. Its folder has their name and is made in `/libraries` on the
server, see [Installation](../DEPLOY.md#folders-for-everybodys-music). If it can't be made, the People page says why.

**To let somebody share yours**, choose **Share “…” with them…** in their menu. **To give somebody a folder that has music
in it already**, choose **A library of their own…** there and type its path.

| To | Do this |
|---|---|
| Copy music into somebody's library | **Put into another library…** in the menu of a song, album, artist or playlist (web and desktop). Nothing is deleted |
| Limit how much it may hold | **Space limit…** in the library's menu, under **Libraries** on the same page |
| Choose where its downloads go | **Where downloads go…** in the same menu |

- A song that somebody else here has too is copied and not downloaded again. A disk with btrfs or XFS keeps the sound of
  both files once.
- Names of songs, albums and artists are the server's: a correction shows for everybody.
- An administrator can read every file on the server's disk.

[Separate libraries](../design/LIBRARIES.md) has the details.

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
- Songs can be copied into another library, but not moved: chorus doesn't delete the first files [G-041].
