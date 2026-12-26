package org.chorus.android.ui

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import org.chorus.android.said
import uniffi.chorus.Far
import uniffi.chorus.Listed
import uniffi.chorus.Place
import uniffi.chorus.Song
import uniffi.chorus.Stood
import uniffi.chorus.Trouble

// Into the queue, out of it, and songs that aren’t here on their way to the player.

/** Go to a row of the queue. */
fun Model.jump(entry: ULong) {
  core.jump(entry)?.let { said.value = it }
}

/** Play a list whose songs may not be here. `from`: the song tapped. */
fun Model.playListed(songs: List<Listed>, from: Int?, shuffle: Boolean, place: Place? = null) {
  val first = songs.getOrNull(from ?: 0) ?: return
  if (first.play.startsWith("find ")) said.value = "Looking for ${first.title}…"
  attempt { core.playListed(songs.map { it.play }, from?.toUInt(), shuffle, place)?.let { said.value = it } }
}

/** Give a listed song its place here, then go on with it. */
fun Model.place(listed: Listed, then: (Song) -> Unit) = slowly("Looking for ${listed.title}…") {
  val song = core.placeListed(listed.play)
  withContext(Dispatchers.Main) { then(song) }
}

/** All of them that can be had, for the queue or a playlist. */
fun Model.placeAll(songs: List<Listed>, then: (Place) -> Unit) = attempt {
  val far = songs.count { it.song == null }
  if (far > 0) said.value = "Looking for ${songs(far)}…"
  var why: Trouble? = null
  val ids = songs.mapNotNull { s ->
    s.song?.id ?: try {
      core.placeListed(s.play).id
    } catch (e: Trouble) {
      why = e
      null
    }
  }
  if (ids.isEmpty()) why?.let { throw it } ?: return@attempt
  val left = songs.size - ids.size
  withContext(Dispatchers.Main) { then(Place.Picked(ids)) }
  // Nobody has it, or nobody could say: the last reason stands for all.
  val reason = why?.let { ": ${it.said()}" } ?: "."
  if (left > 0) said.value = if (left == 1) "1 song of it couldn’t be found$reason" else "$left songs of it couldn’t be found$reason"
}

fun Model.save(album: Far, then: () -> Unit) = attempt {
  said.value = "Saving ${album.title}…"
  said.value = core.saveFar(album.at)
  withContext(Dispatchers.Main) { then() }
}

/** Play a radio around this song, album, artist, playlist or genre. */
fun Model.radio(place: Place) = slowly("Looking for songs near it…") { said.value = core.startRadio(place) }

/** Play a radio among artists who belong together, an area of the map. */
fun Model.radioAmong(artists: List<String>) = slowly("Looking for songs near them…") { said.value = core.radioAmong(artists) }

/** Play a radio of music that is new to them, from every side of their taste. */
fun Model.somethingNew() = slowly("Looking for something new…") { said.value = core.somethingNew() }

/** Into the queue, and a word that it is. */
fun Model.enqueue(place: Place, next: Boolean, name: String) {
  if (!core.enqueue(place, next)) said.value = "There is nothing to play in it."
  else backTaking(if (next) "Plays next: $name" else "In the queue: $name")
}

/** A song let go at `drop`, among the songs `around` it on the screen. */
fun Model.arrange(drop: Drop, around: List<Stood>) {
  core.arrange(drop.what, drop.beside, drop.after, around)?.let { said.value = it }
}

/** Out of the queue, and a word with the way back. */
fun Model.unqueue(entry: ULong, name: String) {
  core.unqueue(entry)
  backTaking("Out of the queue: $name")
}

fun Model.clearQueued() {
  core.clearQueued()
  backTaking("What you queued is cleared")
}
