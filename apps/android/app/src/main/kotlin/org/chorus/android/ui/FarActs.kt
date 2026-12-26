package org.chorus.android.ui

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import org.chorus.android.Remedy
import org.chorus.android.said
import uniffi.chorus.Card
import uniffi.chorus.KnownAlbum
import uniffi.chorus.Listed
import uniffi.chorus.Own
import uniffi.chorus.Place
import uniffi.chorus.To
import uniffi.chorus.Trouble

// What is done with albums and artists the library doesn't have, and with all albums of an artist.

/** What can be done with an album or an artist that isn't here, on its page and on its cover (the web's foundMenu.ts). An
 *  artist's songs here are those they are known for. `songs`: as the page lists them; `null`: they are asked for. */
fun farChoices(what: To, name: String, model: Model, menus: MenuHost, songs: List<Listed>?): List<Choice> {
  val album = what as? To.Album
  val at = album?.at ?: (what as? To.Artist)?.at ?: return emptyList()
  fun gathered(then: (Place) -> Unit) {
    if (songs != null) model.placeAll(songs, then)
    else model.slowly(if (album != null) "Asking for its songs…" else "Asking for their songs…") {
      val all = if (album != null) model.core.farAlbum(at).songs else model.core.farSongs(at)
      model.placeAll(all, then)
    }
  }
  return listOfNotNull(
    Choice(Glyph.QUEUE, "Play next", group = Group.QUICK) { gathered { model.enqueue(it, true, name) } },
    Choice(Glyph.LIST, "Add to queue", group = Group.QUICK) { gathered { model.enqueue(it, false, name) } },
    Choice(Glyph.PLUS, "Add to a playlist", group = Group.QUICK) { gathered { menus.ask(Question.Which(name, it)) } },
    when {
      !model.core.adds() -> null
      album != null -> Choice(Glyph.GET, "Download to the server", group = Group.LIBRARY) { model.slowly("Asking the server to download…") { model.said.value = model.core.ownFar(at) } }
      else -> Choice(Glyph.GET, "Download all their albums", group = Group.LIBRARY) { model.ownEvery(null, name, menus) { model.core.farArtist(at).albums } }
    },
    wantChoice(what, name, album == null, model),
    linkChoice(what, model),
  )
}

/** The menu of a card or a line of something that isn't here; nothing opens for what is. */
fun MenuHost.far(card: Card, model: Model) {
  if (card.to !is To.Here) open(card.title, card.note, card.cover, farChoices(card.to, card.title, model, this, null))
}

/** The address of its page on the server, for a browser. */
fun linkChoice(what: To, model: Model) = Choice(Glyph.LINK, "Copy link", group = Group.MORE) { model.copyLink(what) }

/** Failures in a row after which the services are left alone. */
private const val ENOUGH = 3

private class Run(val name: String) {
  @Volatile var stopped = false
}

/** One artist at a time: the streaming services are asked as gently as by a person who opens the albums. */
@Volatile private var going: Run? = null

/** Of all their albums, those the server has no file of, without live albums and compilations. */
fun lacking(albums: List<KnownAlbum>): List<KnownAlbum> = albums.filter { !it.held && it.kind < 2u }

/** "2 songs of the library that only stream, and 3 albums you don’t have, singles and EPs included". */
fun everyAlbumSays(streamed: Int, albums: Int): String = listOfNotNull(
  "${songs(streamed)} of the library that only ${if (streamed == 1) "streams" else "stream"}".takeIf { streamed > 0 },
  "${if (albums == 1) "1 album" else "$albums albums"} you don’t have, singles and EPs included".takeIf { albums > 0 },
).joinToString(", and ")

private fun Model.stoppable(text: String, run: Run) {
  remedy.value = Remedy(text, "Stop") { run.stopped = true }
  said.value = text
}

/** Download all albums of an artist: what only streams here, then each album that isn't here, one after the other.
 *  `ours`: the artist in the library. */
fun Model.ownEvery(ours: Place.Artist?, name: String, menus: MenuHost, albums: suspend () -> List<KnownAlbum>) = slowly("Asking for their albums…") {
  going?.let { return@slowly stoppable("Still asking for the albums of ${it.name}.", it) }
  val missing = lacking(albums())
  val streamed = ours?.let { core.page(it) }?.songs?.count { it.own == Own.CAN } ?: 0
  if (missing.isEmpty() && streamed == 0) {
    said.value = "There is nothing to download."
    return@slowly
  }
  val text = "The server downloads ${everyAlbumSays(streamed, missing.size)}." +
    if (missing.isEmpty()) "" else " Live albums and compilations are left out. The albums are looked for one after the other: keep chorus open until it says that all are asked for."
  withContext(Dispatchers.Main) {
    menus.ask(Question.Sure("Download all albums by $name?", text, "Download") { attempt { every(ours.takeIf { streamed > 0 }, name, missing) } })
  }
}

private suspend fun Model.every(ours: Place.Artist?, name: String, albums: List<KnownAlbum>) {
  // Another was begun while this one asked.
  if (going != null) return
  val run = Run(name)
  going = run
  var (asked, without, row) = Triple(0, 0, 0)
  var why = ""
  try {
    if (ours != null) asked += core.own(ours).toInt()
    for ((i, album) in albums.withIndex()) {
      if (run.stopped || row == ENOUGH) break
      stoppable("Album ${i + 1} of ${albums.size}: ${album.card.title}", run)
      try {
        val got = core.ownEach(album.at)
        asked += got.songs.toInt()
        if (got.nothing) without++
        row = 0
      } catch (e: Trouble) {
        why = e.said()
        without++
        row++
      }
    }
  } finally {
    going = null
  }
  val end = when {
    run.stopped -> "Stopped. "
    row == ENOUGH -> "Stopped: the last albums couldn’t be asked for. $why "
    else -> ""
  }
  val left = if (without == 0) "" else " ${if (without == 1) "1 album" else "$without albums"} couldn’t be found now."
  val got = if (asked == 0) "No song by $name was found to download." else "The server is downloading ${songs(asked)} by $name."
  said.value = "$end$got$left"
}
