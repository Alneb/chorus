package org.chorus.android.ui

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import org.chorus.android.Remedy
import org.chorus.android.said
import uniffi.chorus.Added
import uniffi.chorus.Folder
import uniffi.chorus.Place
import uniffi.chorus.Playlist
import uniffi.chorus.Reached
import uniffi.chorus.Trouble

// What a person does with playlists. On failure they hear why.

/** `within`: the folder it goes into; it is made all the same when it can't be put there. */
fun Model.makePlaylist(name: String, with: Place?, within: Folder? = null, made: (String) -> Unit = {}) = attempt {
  val new = core.makePlaylist(name, with)
  val id = new.playlist
  said.value = (within?.let { putIn(id, name, it) } ?: "Made $name") + new.leftOut()
  withContext(Dispatchers.Main) { made(id) }
}

fun Model.makeSmartPlaylist(name: String, within: Folder? = null, made: (String) -> Unit) = attempt {
  val id = core.makeSmartPlaylist(name)
  within?.let { said.value = putIn(id, name, it) }
  withContext(Dispatchers.Main) { made(id) }
}

/** Somebody's public playlist at ListenBrainz becomes one here, which the server keeps as theirs. */
fun Model.followPlaylist(address: String, made: (String) -> Unit) = slowly("Reading the playlist…") {
  val id = core.followPlaylist(address)
  withContext(Dispatchers.Main) { made(id) }
}

/** A playlist just made goes into its folder; what to say of it. */
private suspend fun Model.putIn(id: String, name: String, folder: Folder): String = try {
  core.putInFolder(id, folder.id)
  "Made $name in ${folder.name}"
} catch (e: Trouble) {
  "Made $name, but not in ${folder.name}: ${e.said()}"
}

fun Model.addTo(playlist: Playlist, place: Place) = attempt {
  val added = core.addToPlaylist(playlist.id, place)
  backTaking("Added to ${playlist.name}" + added.leftOut()) { attempt { core.takeOut(playlist.id, added.entries) } }
}

private fun Added.leftOut() = when (unknown) {
  0u -> ""
  1u -> ", without 1 song the server doesn’t name now"
  else -> ", without $unknown songs the server doesn’t name now"
}

/** Not twice by mistake; twice when asked. */
fun Model.hasAlready(playlist: Playlist, name: String, place: Place) {
  val text = "${playlist.name} has $name already"
  remedy.value = Remedy(text, "Add again") { addTo(playlist, place) }
  said.value = text
}

/** The server knows where it stood: without it there is no way back to offer. */
fun Model.takeOut(playlist: String, entry: String, name: String) = attempt {
  core.takeOut(playlist, listOf(entry))
  val text = "Taken out: $name"
  if (status.value.reached == Reached.HERE) backTaking(text) { attempt { core.putBack(playlist) } } else said.value = text
}

/** On failure the page is read again, so the row goes back where the server has it. */
fun Model.moveInPlaylist(id: String, entry: String, before: String?) = attempt {
  try {
    core.moveInPlaylist(id, entry, before)
  } finally {
    turn.update { it + 1 }
  }
}

/** Look at a playlist in another order; the same one again turns round. It plays in the order shown. */
fun Model.sortPlaylist(id: String, by: String) = attempt { core.sortPlaylist(id, by) }

/** The order on the screen becomes the playlist's own. */
fun Model.saveOrder(id: String) = slowly("Saving the order…") {
  core.saveOrder(id)
  said.value = "Saved. “Changes” in the playlist’s menu takes it back."
}

/** To the top of the person's own lists, or no longer: nobody else sees it. */
fun Model.pinPlaylist(id: String, on: Boolean) = attempt { core.pinPlaylist(id, on) }

fun Model.renamePlaylist(id: String, name: String) = attempt { core.renamePlaylist(id, name) }

fun Model.deletePlaylist(id: String, gone: () -> Unit) = attempt {
  core.deletePlaylist(id)
  backTaking("Deleted. For 30 days it can also come back at the end of your playlists.") { attempt { core.restorePlaylist(id, true) } }
  withContext(Dispatchers.Main) { gone() }
}

fun Model.copyPlaylist(id: String, name: String, made: (String) -> Unit) = slowly("Copying the playlist…") {
  val copy = core.copyPlaylist(id, name)
  withContext(Dispatchers.Main) { made(copy) }
}

fun Model.lovePlaylist(id: String) = slowly("Loving its songs…") { said.value = core.lovePlaylist(id) }

/** Which song a line of a playlist is; `asked`: what the playlist says of it. */
fun Model.whichLine(asked: String, words: String, playlist: String, entry: String) =
  Question.Song(if (asked == "") "" else "The playlist says $asked", words) { title, play ->
    core.pickEntry(playlist, entry, play)
    said.value = "“$title” it is"
  }
