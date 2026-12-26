package org.chorus.android.ui

import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.withLock
import org.chorus.android.Model
import org.chorus.android.Past
import org.chorus.android.note
import org.chorus.android.said
import uniffi.chorus.Listen
import uniffi.chorus.Place
import uniffi.chorus.Song
import uniffi.chorus.Trouble
import uniffi.chorus.WasSong

// What was played: read page by page, taken out, and played again.

/** What was played, for the home screen. Without the server it stays as it was. */
suspend fun Model.readHeard() {
  try {
    core.readHeard()
  } catch (e: Trouble) {
    note("what was played: ${e.said()}")
  }
}

/** The newest listens, before those already read. */
suspend fun Model.readPast() = reading { past ->
  val new = core.history("", null)
  // The two meet, or what was read before is too old to follow on.
  val rest = past.listens.dropWhile { it.id != new.lastOrNull()?.id }.drop(1)
  Past(new + rest, read = true, end = if (rest.isEmpty()) new.isEmpty() else past.end)
}

suspend fun Model.readOlder() = reading { past ->
  val older = core.history("", past.listens.lastOrNull()?.atMs)
  past.copy(listens = past.listens + older, end = older.isEmpty(), problem = null)
}

/** The next page of what was played that has these words. */
suspend fun Model.seekPast(words: String, found: Past): Past = try {
  val older = core.history(words, found.listens.lastOrNull()?.atMs)
  Past(found.listens + older, read = true, end = older.isEmpty())
} catch (e: Trouble) {
  found.copy(read = true, problem = e.said())
}

private suspend fun Model.reading(next: suspend (Past) -> Past) = pages.withLock {
  try {
    past.value = next(past.value)
  } catch (e: Trouble) {
    past.update { it.copy(read = true, problem = e.said()) }
  }
}

fun Model.forget(listen: Listen) = attempt {
  core.forgetListen(listen.id)
  pages.withLock { past.update { p -> p.copy(listens = p.listens.filter { it.id != listen.id }) } }
  forgotten.update { it + listen.id }
  said.value = "Taken out of your history"
}

/** Play a listen, looking for its song first when only its name is known. */
fun Model.play(listen: Listen) {
  val song = listen.song
  if (song != null) return play(Place.Song(song.id))
  said.value = "Looking for ${listen.title}…"
  attempt {
    val start = core.looksFor()
    val found = core.findListen(listen.key)
    // Something else was started before it was found.
    if (!core.stillWanted(start)) return@attempt
    val problem = found?.let { core.play(Place.Song(it.song), null, false) }
    said.value = when {
      problem != null -> problem
      found == null -> "“${listen.title}” wasn’t found on the streaming services."
      found.sure -> null
      else -> "Playing the best guess: “${found.title}” by ${found.artist}."
    }
  }
}

/** The listens with the words of this one are the song `play`. */
suspend fun Model.listenIs(listen: Listen, title: String, play: String) {
  val done = core.listenIs(listen.key, play)
  settled(listen, done, "“$title” it is" + if (done.listens > 1u) ", all ${done.listens} times you played it" else "")
}

/** They are another song than the one shown, and nobody says which. */
suspend fun Model.listenIsNot(listen: Listen) = settled(listen, core.listenIsNot(listen.key), "It plays nothing now")

/** Show what was said about a listen's song wherever it stands, and offer to take it back. */
private suspend fun Model.settled(listen: Listen, done: WasSong, says: String) {
  shown(listen.key, done.song, guess = false)
  backTaking(says) {
    attempt {
      core.listenWas(listen.key, done.before)
      shown(listen.key, listen.song, listen.guess)
    }
  }
}

private suspend fun Model.shown(key: String, song: Song?, guess: Boolean) {
  val now = { l: Listen -> l.of(key, song, guess) }
  pages.withLock { past.update { p -> p.copy(listens = p.listens.map(now)) } }
  saidOf.emit(now)
}

/** This listen, with what the words `key` are now. The album goes with the song unless it was heard with one. */
fun Listen.of(key: String, song: Song?, guess: Boolean): Listen = when {
  this.key != key -> this
  album == (this.song?.album ?: "") -> copy(song = song, guess = guess, album = song?.album ?: "")
  else -> copy(song = song, guess = guess)
}
