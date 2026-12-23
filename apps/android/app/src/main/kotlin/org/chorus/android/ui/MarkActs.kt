package org.chorus.android.ui

import org.chorus.android.Model
import uniffi.chorus.Place
import uniffi.chorus.Song

// Hearts, stars, hate, and what is kept out of shuffle.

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

/** Ask what an artist plays, and keep the answer: what a radio near it goes by. */
fun Model.changeGenres(artist: String, name: String, menus: MenuHost) = attempt {
  val now = core.artistGenres(artist).joinToString("; ")
  menus.ask(Question.Name("Genres of $name", "Save", now, "The main one first; empty: what the sources say", empty = true) { typed ->
    attempt {
      core.changeGenres(artist, typed.split(";").map { it.trim() }.filter { it != "" })
      said.value = "The genres of $name are changed."
    }
  })
}

fun Model.rate(place: Place, stars: Int) = attempt { core.rate(place, stars.toUByte()) }

fun Model.star(place: Place, on: Boolean) = attempt { core.star(place, on) }

fun Model.refuse(artist: String, name: String, on: Boolean) = attempt {
  core.refuse(artist, on)
  said.value = if (on) "$name is never suggested, shuffled or played by a radio again." else "$name is back in suggestions, shuffles and radios."
}

fun Model.hide(place: Place, on: Boolean, name: String) = attempt {
  core.hide(place, on)
  backTaking("${if (on) "Kept out of shuffles and radios" else "Back in shuffles and radios"}: $name") { attempt { core.hide(place, !on) } }
}
