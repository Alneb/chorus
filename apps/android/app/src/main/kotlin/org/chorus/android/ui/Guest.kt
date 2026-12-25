package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.Model
import uniffi.chorus.Card
import uniffi.chorus.Far
import uniffi.chorus.GuestShelf
import uniffi.chorus.Place

/** A guest's account (docs/design/GUESTS.md): the server refuses it everything made from the library, so
 *  nothing here leads there. */
val LocalGuest = staticCompositionLocalOf { false }

/** The tabs of a guest: Search first, for there is no library to come home to. */
val GUEST_TABS: List<Triple<Screen, Glyph, String>> = listOf(
  Triple(Screen.Search, Glyph.SEARCH, "Search"),
  Triple(Screen.Library, Glyph.LIST, "Library"),
  Triple(Screen.Open(Place.Loved), Glyph.HEART, "Loved"),
  Triple(Screen.History, Glyph.HISTORY, "History"),
  Triple(Screen.Settings, Glyph.SETTINGS, "Settings"),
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

/** Under an empty search, in place of suggestions: those are made from the library. */
@Composable
fun GuestStart() = Column(Modifier.padding(horizontal = GUTTER, vertical = 8.dp), Arrangement.spacedBy(12.dp)) {
  val soft = LocalColours.current.soft
  Text("Type the name of a song, an album or an artist.", color = soft)
  Text("Songs you love are under Loved, albums you save under Library.", color = soft)
  Text("“Add to a playlist” is in the menu of every song.", color = soft)
}
