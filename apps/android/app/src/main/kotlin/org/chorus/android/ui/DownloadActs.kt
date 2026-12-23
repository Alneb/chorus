package org.chorus.android.ui

import org.chorus.android.Model
import uniffi.chorus.Album
import uniffi.chorus.KeepChoice
import uniffi.chorus.Place

// Music brought to this phone, and to the server.

fun Model.changeKeeping(to: KeepChoice) = attempt { core.changeKeeping(to) }

fun Model.keep(place: Place, on: Boolean) = attempt { core.keep(place, on) }

fun Model.keepAll(places: List<Place>) = attempt { core.keepAll(places) }

/** Albums in full, also the songs of them nobody played yet; of the rest what is known. */
fun Model.ownAll(places: List<Place>) = attempt {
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
fun Model.own(place: Place) = attempt {
  val n = core.own(place).toInt()
  said.value = if (n == 0) "There is nothing to download." else "The server is downloading ${songs(n)}."
}

/** The whole of an album: what is known of it at once, then the songs nobody played yet. */
fun Model.ownAlbum(id: String) = attempt {
  val known = core.own(Place.Album(id)).toInt()
  if (known > 0) said.value = "The server is downloading ${songs(known)}, and looks for the rest of the album."
  val rest = core.ownAlbum(id)
  if (known == 0) said.value = rest
}
