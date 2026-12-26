package org.chorus.android.ui

import org.chorus.android.Model
import uniffi.chorus.Place
import uniffi.chorus.Song

// Hearts, stars, hate, and what is never to play again.

fun Model.love(song: Song) = attempt { core.love(song.id, !song.loved) }

fun Model.loveAll(songs: List<String>) = attempt {
  val had = lists.value.songs.filter { it.loved }.map { it.id }.toSet()
  for (id in songs) core.love(id, true)
  backTaking("Loved ${songs(songs.size)}") { attempt { for (id in songs - had) core.love(id, false) } }
}

fun Model.hate(song: Song) = attempt {
  core.hate(song.id, !song.hated)
  backTaking("${if (song.hated) "No longer hated" else "Hated"}: ${song.title}") {
    attempt { if (song.loved) core.love(song.id, true) else core.hate(song.id, song.hated) }
  }
}

fun Model.rate(place: Place, stars: Int) = attempt { core.rate(place, stars.toUByte()) }

fun Model.star(place: Place, on: Boolean) = attempt { core.star(place, on) }

/** A song, an album or an artist never plays again unless it is picked, or may. */
fun Model.turnAway(place: Place, on: Boolean, name: String) = attempt {
  turn(place, on)
  val unless = if (place is Place.Artist) "them" else "it"
  backTaking(if (on) "$name won’t play again unless you pick $unless." else "$name can play again.") { attempt { turn(place, !on) } }
}

private suspend fun Model.turn(place: Place, on: Boolean) = if (place is Place.Artist) core.refuse(place.id, on) else core.hide(place, on)
