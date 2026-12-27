package org.chorus.android.ui

import org.chorus.android.DEVICE
import org.chorus.android.Model
import org.chorus.android.SEVERAL
import uniffi.chorus.KeepChoice
import uniffi.chorus.Place
import uniffi.chorus.Reached

// Music brought to this phone, and to the server.

private const val ASKING = "Asking the server to download…"

fun Model.changeKeeping(to: KeepChoice) = attempt { core.changeKeeping(to) }

/** Keep `what` on this phone, or no longer: said with the press, before a song has moved. `here`: it plays there already. */
fun Model.keep(place: Place, on: Boolean, what: String, here: Boolean = false) {
  awaited = if (!on) null else if (awaited == null) what else SEVERAL
  backTaking(keepSays(what, on, here, away = status.value.reached != Reached.HERE)) { attempt { core.keep(place, !on) } }
  attempt { core.keep(place, on) }
}

/** `n`: how many of their songs have to come. */
fun Model.keepAll(places: List<Place>, n: Int) {
  awaited = SEVERAL
  said.value = if (n == 0) "They stay on this $DEVICE." else keepSays(songs(n), true, here = false, away = status.value.reached != Reached.HERE)
  attempt { core.keepAll(places) }
  // One after the other: each has the server ask other services.
  if (status.value.reached == Reached.HERE) attempt { for (p in places) if (p is Place.Album) core.completeAlbum(p.id) }
}

/** The answer to a press on "Download to this phone", or on what takes that back. */
fun keepSays(what: String, on: Boolean, here: Boolean, away: Boolean): String = when {
  !on -> "No longer kept on this $DEVICE: $what"
  here -> "Stays on this $DEVICE: $what"
  away -> "Comes to this $DEVICE once your server answers: $what"
  else -> "Downloading to this $DEVICE: $what"
}

/** Albums in full, also the songs of them nobody played yet; of the rest what is known. */
fun Model.ownAll(places: List<Place>) = slowly(ASKING) {
  val (albums, rest) = places.partition { it is Place.Album }
  var n = 0
  if (rest.isNotEmpty()) n += core.own(Place.Picked(core.songsOf(rest))).toInt()
  if (albums.isNotEmpty()) {
    // Those already known answer the press; the rest of each album is looked for after them.
    n += core.own(Place.Picked(core.songsOf(albums))).toInt()
    said.value = "The server is downloading $n of these songs, and looks for the rest of ${if (albums.size == 1) "the album" else "the albums"}."
    for (a in albums) core.ownAlbum((a as Place.Album).id)
  } else said.value = if (n == 0) "There is nothing to download." else "The server is downloading ${songs(n)}."
}

/** Have the server fetch the files of what only streams. */
fun Model.own(place: Place) = slowly(ASKING) {
  val n = core.own(place).toInt()
  said.value = if (n == 0) "There is nothing to download." else "The server is downloading ${songs(n)}."
}

/** The rest of an album that is kept on this phone: the server finds a place for each song, and the phone gets it then. */
fun Model.completeAlbum(id: String) {
  if (status.value.reached == Reached.HERE) attempt { core.completeAlbum(id) }
}

/** The whole of an album: what is known of it at once, then the songs nobody played yet. */
fun Model.ownAlbum(id: String) = slowly(ASKING) {
  val known = core.own(Place.Album(id)).toInt()
  if (known > 0) said.value = "The server is downloading ${songs(known)}, and looks for the rest of the album."
  val rest = core.ownAlbum(id)
  if (known == 0) said.value = rest
}
