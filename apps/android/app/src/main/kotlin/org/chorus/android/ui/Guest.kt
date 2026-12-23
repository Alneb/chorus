package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.Place

/** A guest's account (docs/design/GUESTS.md): the server refuses it everything made from the library, so
 *  nothing here leads there. */
val LocalGuest = staticCompositionLocalOf { false }

/** The tabs of a guest: Search first, for there is no library to come home to. */
val GUEST_TABS: List<Triple<Screen, Glyph, String>> = listOf(
  Triple(Screen.Search, Glyph.SEARCH, "Search"),
  Triple(Screen.Library, Glyph.LIST, "Playlists"),
  Triple(Screen.Open(Place.Loved), Glyph.HEART, "Loved"),
  Triple(Screen.History, Glyph.HISTORY, "History"),
  Triple(Screen.Settings, Glyph.SETTINGS, "Settings"),
)

val GUEST_PAGES: List<Screen> = GUEST_TABS.map { it.first }

/** The Library of a guest: their playlists. */
@Composable
fun GuestLists() {
  val nav = LocalNav.current
  val part by LocalModel.current.part.collectAsStateWithLifecycle()
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.padding(start = GUTTER, end = 4.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
      Text("Playlists", Modifier.weight(1f), style = Type.title)
      Press(Glyph.KEEP, "Downloads", { nav.go(Screen.Aside(Side.DOWNLOADS)) })
    }
    Kind(PLAYLISTS, part.lists, part.at)
  }
}

/** Under an empty search, in place of suggestions: those are made from the library. */
@Composable
fun GuestStart() = Column(Modifier.padding(horizontal = GUTTER, vertical = 8.dp), Arrangement.spacedBy(12.dp)) {
  val soft = LocalColours.current.soft
  Text("Type the name of a song, an album or an artist. It plays from YouTube Music and other streaming services.", color = soft)
  Text("Love a song with its heart, and it is under Loved.", color = soft)
  Text("Collect songs in playlists: “Add to a playlist” is in the menu of every song.", color = soft)
}
