# What is new: the window after an update

For developers and for who writes a release. Asked for by the owner on 2026-12-26: after an update of the server or of the Android
app, a small window with good text about the best of it, nothing in it that doesn't concern the person, and an introduction of
chorus the first time.

- **The words** are in `web/src/lib/news.json`, oldest first. The first entry is the welcome: who has seen nothing gets only that.
  Everybody else gets what came after the version their device told of last, the newest first.
- **The rules** stand twice, with tests: `web/src/lib/news.ts` for the browser and the desktop, `apps/android/core/src/news.rs` for the phone.
- **Whom it concerns:** `who` is `adds` (may have files on the server) or `listens` (may not, as every guest); `on` lists `browser`,
  `computer`, `phone`. Without them an item is for everybody. When nothing is left for somebody, no window opens.
- **Once** for each browser and phone, kept there (`chorus.news`; "news told"), not at the server: a new phone has its own things to tell.
  The phone waits until the server has said who the person is.
- **Again:** the phone has it under **Settings → What makes chorus different**.

## Writing one for a release
Add an entry only when there is something to show; a release of fixes needs none. At most four items, each a thing one can do now that
one couldn't before, said as to a friend: what it is and where it is. No fixes, no names of parts of the program, nothing for
administrators unless `who` or a new word for it keeps it from the others.
