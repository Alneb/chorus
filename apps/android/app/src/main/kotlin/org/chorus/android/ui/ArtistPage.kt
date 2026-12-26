package org.chorus.android.ui

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.chorus.About
import uniffi.chorus.AllAlbums
import uniffi.chorus.At
import uniffi.chorus.Card
import uniffi.chorus.Cards
import uniffi.chorus.Heap
import uniffi.chorus.Listed
import uniffi.chorus.Page
import uniffi.chorus.Place
import uniffi.chorus.Ranked
import uniffi.chorus.Song

/** A source that is slow goes on looking after the page was answered. */
private const val AGAIN_MS = 5_000L

/** An artist of the library: their songs, a list at a time, and all their albums, wherever those are (the web's
 *  Artist.svelte). Without the server it is what this phone has, and words for the rest. */
@Composable
internal fun ArtistPage(place: Place.Artist, page: Page, list: LazyListState) {
  val model = LocalModel.current
  val core = model.core
  val nav = LocalNav.current
  val playing = playingSong()
  val away = LocalAway.current
  // Under this name what the server says of them is kept until they come back.
  val id = Screen.Open(place).text()
  val known = rememberPopular(id) { core.popular(place.id) }
  val most = asked<List<Ranked>>(place, emptyList(), "most $id") { core.mostOf(place.id) }
  var silent by rememberSaveable(place.id) { mutableStateOf<String?>(null) }
  val albums = allAlbums(place, { silent = it })
  val also = asked<List<Song>>(place, emptyList(), "also $id") { core.alsoOn(place.id) }
  val near = asked<List<Card>>(place, emptyList(), "near $id") { core.related(place.id) }
  val about = asked<About?>(place, null, "about $id") { core.about(place) }
  val wrote = asked<Heap?>(place, null, "wrote $id") { core.wrote(place.id) }
  val songs = rememberArtistSongs(place, known, most, page.songs.size)
  val records = rememberDiscography(place.id, page, albums?.albums.orEmpty())
  var words by rememberSaveable { mutableStateOf("") }
  val first = remember(page) { rows(page, "").take(FIRST_FEW) }
  val shown = remember(page, words) { rows(page, words) }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (columns, tile) = tiles(maxWidth)
    LazyColumn(Modifier.fillMaxSize().keyboardAway(), list, PaddingValues(bottom = 20.dp)) {
      item("head") {
        Head(place, page, null, {}, page.songs.isNotEmpty() || !known.songs.isNullOrEmpty()) { shuffle ->
          // With nothing of theirs here, what they are best known for plays.
          if (page.songs.isNotEmpty()) model.play(place, null, shuffle) else model.playListed(known.songs.orEmpty(), null, shuffle, place)
        }
      }
      artistSongs(page.title, songs, playing, model) { all ->
        if (all && page.songs.size >= LONG) item("find") { Find(words, "Find in ${page.title}") { words = it } }
        items(if (all) shown else first, { "here ${it.key}" }, { "song" }) { row ->
          if (row is Entry.Is) PageSong(place, page, row.i, row.song, row.song.id == playing)
        }
        if (all && shown.isEmpty() && words != "") item("no words") { Soft("No song here has those words.") }
      }
      discography(records, page.title, columns, tile)
      if (!records.onlyOurs) albumsWord(albums, silent, away)?.let { item("albums word") { Soft(it) } }
      alsoOn(also, playing) { i, s -> model.play(Place.Picked(also.map { it.id }), At(i.toUInt(), s.id), false) }
      if (near.isNotEmpty()) item("near") { CardShelf(Cards("Related artists", near, true), tile) }
      about?.let {
        if (it.ties.isNotEmpty()) item("ties") { Ties(it.ties) }
        item("about") { AboutIt(it, page.title) }
      }
      wrote?.let { w -> item("wrote") { Line("Songs they wrote", w.note, { nav.open(w.place) }) } }
    }
  }
}

private fun LazyListScope.alsoOn(songs: List<Song>, playing: String?, play: (Int, Song) -> Unit) {
  if (songs.isEmpty()) return
  item("also") { Section("Also on") }
  itemsIndexed(songs, { _, s -> "also ${s.id}" }, { _, _ -> "song" }) { i, s -> SongLine(s, s.id == playing, { play(i, s) }, under = s.album) }
}

/** Their albums from everywhere: as they were known at the last visit, then as they are told now. */
@Composable
private fun allAlbums(place: Place.Artist, silent: (String?) -> Unit): AllAlbums? {
  val core = LocalModel.current.core
  var turn by remember(place) { mutableIntStateOf(0) }
  val told = asked<AllAlbums?>(place to turn, null, "albums ${place.id}", silent) { core.elsewhere(place.id) }
  LaunchedEffect(told) {
    if (told?.complete != false || turn > 0) return@LaunchedEffect
    delay(AGAIN_MS)
    turn++
  }
  return told
}

/** What is to be said under an artist's albums of those from elsewhere; nothing when all are told. */
fun albumsWord(told: AllAlbums?, silent: String?, away: Boolean): String? = when {
  told != null && told.silent == "" -> if (told.complete) null else "There may be more albums than these."
  away -> "Their other albums are looked up once your server is reached."
  told != null -> "Their other albums can’t be looked up now. ${told.silent}"
  silent != null -> "Their other albums can’t be looked up now. $silent"
  else -> "Looking for their other albums…"
}

/** The songs an artist is best known for; `null` while nobody has said. `again`: asks once more. */
internal class Popular(val songs: List<Listed>?, val silent: String?, val again: () -> Unit)

@Composable
internal fun rememberPopular(id: String, ask: suspend () -> List<Listed>): Popular {
  // Kept with the page: come back to, it stands as it did while it is asked again.
  var silent by rememberSaveable(id) { mutableStateOf<String?>(null) }
  var turn by remember(id) { mutableIntStateOf(0) }
  val songs = asked<List<Listed>?>(id to turn, null, "popular $id", { silent = it }, ask)
  return Popular(songs, silent) {
    silent = null
    turn++
  }
}
