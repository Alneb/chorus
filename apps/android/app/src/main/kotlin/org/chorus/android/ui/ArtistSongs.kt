package org.chorus.android.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.chorus.android.DEVICE
import org.chorus.android.Model
import uniffi.chorus.Listed
import uniffi.chorus.Ranked

// An artist's songs, one list at a time (the web's Popular.svelte), on the page of any artist.

enum class SongList(val says: String) { POPULAR("Popular"), MOST("You play most"), HERE("In your library"), CONCERTS("Concerts") }

/** So many of a list are seen before it is asked for whole. */
internal const val FIRST_FEW = 5

/** One or two songs say nothing about what one plays most. */
private const val SOME = 2

/** The lists there are, the first to be seen first. `popular`: how many songs they are best known for, `null` while
 *  nobody has said; `failed`: nobody can say now. */
fun songLists(popular: Int?, failed: Boolean, most: Int, here: Int, away: Boolean): List<SongList> = buildList {
  val asking = popular == null && !failed && !away
  val first = asking || (popular ?: 0) > 0
  if (first) add(SongList.POPULAR)
  if (most > SOME) add(SongList.MOST)
  if (here > 0) add(SongList.HERE)
  // It says why there are none.
  if (!first && !away) add(SongList.POPULAR)
  // The server looks for them.
  if (!away) add(SongList.CONCERTS)
}

internal class ArtistSongs(val popular: Popular, val most: List<Ranked>, val here: Int, val lists: List<SongList>, val now: SongList?, val all: Boolean, val choose: (SongList) -> Unit, val more: () -> Unit)

/** `key`: whose they are. `here`: how many songs of theirs the library has. */
@Composable
internal fun rememberArtistSongs(key: Any, popular: Popular, most: List<Ranked>, here: Int): ArtistSongs {
  var chosen by rememberSaveable(key) { mutableStateOf<SongList?>(null) }
  var all by rememberSaveable(key) { mutableStateOf(false) }
  val lists = songLists(popular.songs?.size, popular.silent != null, most.size, here, LocalAway.current)
  return ArtistSongs(popular, most, here, lists, chosen?.takeIf { it in lists } ?: lists.firstOrNull(), all, { chosen = it; all = false }) { all = !all }
}

/** `here`: the rows of the library's own songs, all of them or the first few. */
internal fun LazyListScope.artistSongs(name: String, of: ArtistSongs, playing: String?, model: Model, here: LazyListScope.(all: Boolean) -> Unit) {
  val now = of.now
  if (now == null) return item("songs") {
    Section("Songs")
    Soft("Nothing of theirs is on this $DEVICE. Their songs are looked up once your server is reached.")
  }
  item("songs") {
    Section("Songs")
    Chips(of.lists.map { it.says }, of.lists.indexOf(now), Modifier.padding(bottom = 8.dp)) { of.choose(of.lists[it]) }
  }
  val known = of.popular.songs
  when (now) {
    SongList.POPULAR -> when {
      known == null && of.popular.silent == null -> item("popular coming") {
        // As tall as its first rows: what is under it doesn't jump.
        Box(Modifier.fillMaxWidth().height(300.dp)) { Asking(true, "Looking up the songs they are best known for", Modifier.padding(GUTTER, 8.dp)) }
      }
      known == null -> item("popular silent") {
        Column {
          Soft("The songs they are best known for can’t be looked up now. ${of.popular.silent}")
          Quiet("Try again", Modifier.padding(horizontal = GUTTER), onClick = of.popular.again)
        }
      }
      known.isEmpty() -> item("popular none") { Soft("Nobody can tell which songs they are best known for.") }
      else -> {
        itemsIndexed(if (of.all) known else known.take(FIRST_FEW), { i, _ -> "popular $i" }, { _, _ -> "song" }) { i, s -> ListedLine(s, playing) { model.playListed(known, i, false) } }
        more(known.size, of)
      }
    }
    SongList.MOST -> item("most") { Column { Ranks(of.most) } }
    SongList.HERE -> {
      here(of.all)
      more(of.here, of)
    }
    SongList.CONCERTS -> item("concerts") { Concerts(name) }
  }
}

private fun LazyListScope.more(songs: Int, of: ArtistSongs) {
  if (songs > FIRST_FEW) item("more songs") { Quiet(if (of.all) "Show less" else "See more", Modifier.padding(GUTTER, 8.dp), onClick = of.more) }
}

/** The whole concerts of an artist on YouTube, to listen to. Shown when somebody asks for them: every search counts
 *  against what YouTube lets the server ask. */
@Composable
private fun Concerts(name: String) {
  val model = LocalModel.current
  val playing = playingSong()
  var turn by remember(name) { mutableIntStateOf(0) }
  var silent by remember(name) { mutableStateOf<String?>(null) }
  val found = asked<List<Listed>?>(name to turn, null, "concerts $name", { silent = it }) { model.core.concerts(name) }
  val why = silent
  Column {
    when {
      found == null && why != null -> {
        Soft(why)
        Quiet("Try again", Modifier.padding(horizontal = GUTTER)) {
          silent = null
          turn++
        }
      }
      found == null -> {
        Asking(true, "Looking on YouTube", Modifier.padding(GUTTER, 8.dp))
        Soft("Looking for whole concerts on YouTube…")
      }
      found.isEmpty() -> Soft("YouTube has no whole concert of theirs.")
      else -> found.forEachIndexed { i, s -> ListedLine(s, playing) { model.playListed(found, i, false) } }
    }
  }
}
