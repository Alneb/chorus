package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import uniffi.chorus.Card
import uniffi.chorus.Far
import uniffi.chorus.GuestShelf
import uniffi.chorus.Place

/** A guest's account (docs/design/GUESTS.md): the server refuses it everything made from the library, so
 *  nothing here leads there. */
val LocalGuest = staticCompositionLocalOf { false }

/** The tabs of a guest. The settings are a button of their Home, as everybody's. */
val GUEST_TABS: List<Triple<Screen, Glyph, String>> = listOf(
  Triple(Screen.Home, Glyph.HOME, "Home"),
  Triple(Screen.Search, Glyph.SEARCH, "Search"),
  Triple(Screen.Library, Glyph.LIST, "Library"),
  Triple(Screen.Open(Place.Loved), Glyph.HEART, "Loved"),
  Triple(Screen.History, Glyph.HISTORY, "History"),
)

val GUEST_PAGES: List<Screen> = GUEST_TABS.map { it.first }

private val GUEST_KINDS = listOf("Albums", "Artists", "Playlists")

/** What a guest saved and loves, read again after a change; `null` until it is known. */
@Composable
fun guestShelf(silent: (String?) -> Unit = {}): GuestShelf? {
  val model = LocalModel.current
  val turn by model.turn.collectAsStateWithLifecycle()
  return asked<GuestShelf?>(turn, null, "guest shelf", silent) { model.core.guestShelf("") }
}

fun Model.keepAlbum(album: Far, on: Boolean) = attempt {
  core.keepGuestAlbum(album.at, on)
  said.value = if (on) "Saved." else "Not in your library any more."
}

private const val HOME_SONGS = 6
private const val HOME_CARDS = 12

/** Everybody's Home, of a guest's own things alone: the shelves made from what they played, then their playlists and
 *  the albums they saved in place of the library's. */
@Composable
fun GuestHome() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val past by model.past.collectAsStateWithLifecycle()
  val lists by model.lists.collectAsStateWithLifecycle()
  val heard by model.player.collectAsStateWithLifecycle()
  val forgotten by model.forgotten.collectAsStateWithLifecycle()
  val owner = LocalLifecycleOwner.current
  val playing = playingSong()
  val shelf = guestShelf()
  val saved = shelf?.albums.orEmpty()
  fun read() = model.core.home(0uL, utcOffset())
  var home by remember { mutableStateOf(read()) }
  LaunchedEffect(heard.player.song?.id) {
    owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
      launch { model.readPast() }
      model.readHeard()
      home = withContext(Dispatchers.Default) { read() }
    }
  }
  val songs = remember(past, forgotten) {
    past.listens.filter { it.id !in forgotten }.mapNotNull { it.song }.distinctBy { it.id }.take(HOME_SONGS)
  }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (_, tile) = tiles(maxWidth)
    val state = rememberPlace()
    ToTop { state.animateScrollToItem(0) }
    LazyColumn(Modifier.fillMaxSize(), state, PaddingValues(bottom = 20.dp)) {
      item("head") {
        Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = 4.dp, top = 10.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
          Text(greetingNow(), Modifier.weight(1f).semantics { heading() }, style = Type.title)
          Press(Glyph.MIX, "Start a radio from the song you played last", {
            val last = songs.firstOrNull()
            if (last == null) model.said.value = "Play a song first: the radio starts from what you played last."
            else model.radio(Place.Song(last.id))
          })
          Press(Glyph.SHUFFLE, "Shuffle the songs you love", { model.play(Place.Loved, null, true) })
          Press(Glyph.SETTINGS, "Settings", { nav.go(Screen.Settings) })
        }
        Newer()
      }
      if (songs.isNotEmpty()) {
        item("lately") { Section("Played lately") }
        items(songs, { "song ${it.id}" }) { SongLine(it, playing == it.id, { model.play(Place.Song(it.id)) }) }
      } else past.problem?.let { why -> item("problem") { Soft(why) } }
      if (home.songs.isNotEmpty()) {
        item("often") { MonthHead() }
        itemsIndexed(home.songs, { _, s -> "often ${s.song.id}" }) { i, s -> OftenLine(s, i) }
      }
      home.week?.let { week -> item("week") { YourWeek(week) } }
      if (lists.playlists.isNotEmpty()) {
        item("lists") { Section("Your playlists") }
        items(lists.playlists.take(HOME_CARDS), { "list ${it.id}" }) { p -> PlaylistLine(p) { nav.open(Place.Playlist(p.id)) } }
      }
      if (saved.isNotEmpty()) item("albums") {
        Section("Your albums")
        LazyRow(contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
          items(saved.take(HOME_CARDS)) { card -> CardTile(card, tile, false) { nav.follow(card.to) } }
        }
      }
      // Once it is known that they have nothing yet.
      val nothing = songs.isEmpty() && lists.playlists.isEmpty() && saved.isEmpty() && shelf?.songs?.isEmpty() == true
      if (nothing && past.read) item("how") { GuestStart() }
    }
  }
}

/** The Library of a guest: the albums they saved, the artists of those and of the songs they love, their playlists. */
@Composable
fun GuestLists() {
  val part by LocalModel.current.part.collectAsStateWithLifecycle()
  var kind by rememberSaveable { mutableIntStateOf(0) }
  var silent by remember { mutableStateOf<String?>(null) }
  val mine = guestShelf { silent = it }
  Column(Modifier.fillMaxSize()) {
    Text("Your library", Modifier.padding(horizontal = GUTTER, vertical = 12.dp).semantics { heading() }, style = Type.title)
    Chips(GUEST_KINDS, kind, Modifier.padding(bottom = 8.dp)) { kind = it }
    val why = silent
    when {
      kind == 2 -> Kind(PLAYLISTS, part.lists, part.at)
      mine != null -> GuestCards(if (kind == 0) mine.albums else mine.artists, round = kind == 1)
      why != null -> Soft(why)
      else -> Asking(true, "Reading your library")
    }
  }
}

@Composable
private fun GuestCards(cards: List<Card>, round: Boolean) {
  val nav = LocalNav.current
  if (cards.isEmpty()) return Soft(if (round) "The artists of the albums you save and the songs you love show up here." else "Save an album with its heart and it shows up here.")
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (columns, size) = tiles(maxWidth)
    LazyVerticalGrid(
      GridCells.Fixed(columns),
      Modifier.fillMaxSize(),
      contentPadding = PaddingValues(GUTTER, 0.dp, GUTTER, GUTTER),
      horizontalArrangement = Arrangement.spacedBy(14.dp),
      verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
      items(cards) { card -> CardTile(card, size, round) { nav.follow(card.to) } }
    }
  }
}

/** Under an empty search, in place of suggestions, and on a Home with nothing yet: suggestions are made from the library. */
@Composable
fun GuestStart() = Column(Modifier.padding(horizontal = GUTTER, vertical = 8.dp), Arrangement.spacedBy(12.dp)) {
  val soft = LocalColours.current.soft
  Text("Type the name of a song, an album or an artist.", color = soft)
  Text("Songs you love are under Loved, albums you save under Library.", color = soft)
  Text("“Add to a playlist” is in the menu of every song.", color = soft)
}
