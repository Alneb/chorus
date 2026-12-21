package org.chorus.android.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import uniffi.chorus.Place

/** Where a person is. The text form survives the process. */
sealed interface Screen {
  data object Home : Screen
  data object Library : Screen
  data object Search : Screen
  data object Settings : Screen
  data object History : Screen
  data object Discover : Screen
  /** An album or an artist the library may not have, by the name the server gives it. */
  data class Far(val album: Boolean, val at: String) : Screen
  data class Open(val place: Place) : Screen
}

internal fun Screen.text(): String = when (this) {
  Screen.Home -> "home"
  Screen.Library -> "library"
  Screen.Search -> "search"
  Screen.Settings -> "settings"
  Screen.History -> "history"
  Screen.Discover -> "discover"
  is Screen.Far -> "${if (album) "far-album" else "far-artist"} $at"
  is Screen.Open -> when (val p = place) {
    is Place.Album -> "album ${p.id}"
    is Place.Artist -> "artist ${p.id}"
    is Place.Playlist -> "playlist ${p.id}"
    is Place.Song -> "song ${p.id}"
    Place.Loved -> "loved"
    Place.Month -> "month"
    Place.Songs -> "songs"
  }
}

internal fun screen(text: String): Screen {
  val id = text.substringAfter(' ', "")
  return when (text.substringBefore(' ')) {
    "home" -> Screen.Home
    "search" -> Screen.Search
    "settings" -> Screen.Settings
    "history" -> Screen.History
    "discover" -> Screen.Discover
    "far-album" -> Screen.Far(true, id)
    "far-artist" -> Screen.Far(false, id)
    "album" -> Screen.Open(Place.Album(id))
    "artist" -> Screen.Open(Place.Artist(id))
    "playlist" -> Screen.Open(Place.Playlist(id))
    "song" -> Screen.Open(Place.Song(id))
    "loved" -> Screen.Open(Place.Loved)
    "month" -> Screen.Open(Place.Month)
    "songs" -> Screen.Open(Place.Songs)
    else -> Screen.Library
  }
}

/** One stack for each tab: coming back to a tab finds it as it was left. */
@Stable
class Nav(stacks: Map<Screen, List<Screen>>, tab: Screen) {
  var tab by mutableStateOf(tab)
    private set
  private var stacks by mutableStateOf(stacks)

  val stack: List<Screen> get() = stacks[tab] ?: listOf(tab)
  val here: Screen get() = stack.last()
  val deep: Boolean get() = stack.size > 1 || tab != TABS.first()

  fun go(to: Screen) {
    if (to != here) stacks = stacks + (tab to stack + to)
  }

  fun open(place: Place) = go(Screen.Open(place))

  /** `page` turned out to be `to`: going back doesn't come by it again. */
  fun instead(page: Screen, to: Screen) {
    if (here == page) stacks = stacks + (tab to stack.dropLast(1) + to)
  }

  fun back() {
    if (stack.size > 1) stacks = stacks + (tab to stack.dropLast(1)) else tab = TABS.first()
  }

  /** The tab one is on already goes back to its first page. */
  fun tab(to: Screen) {
    if (to == tab) stacks = stacks + (to to listOf(to)) else tab = to
  }

  companion object {
    val TABS = listOf(Screen.Home, Screen.Discover, Screen.Library, Screen.Search)
    val SAVER = Saver<Nav, List<String>>(
      save = { nav -> listOf(nav.tab.text()) + TABS.map { t -> (nav.stacks[t] ?: listOf(t)).joinToString("\n") { it.text() } } },
      restore = { kept ->
        Nav(TABS.zip(kept.drop(1)) { tab, stack -> tab to stack.split("\n").map(::screen) }.toMap(), screen(kept.first()))
      },
    )
  }
}

@Composable
fun rememberNav(): Nav = rememberSaveable(saver = Nav.SAVER) { Nav(emptyMap(), Nav.TABS.first()) }

val LocalNav = staticCompositionLocalOf<Nav> { error("no Nav") }
