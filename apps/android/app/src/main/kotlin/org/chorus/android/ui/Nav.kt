package org.chorus.android.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
  /** An album or an artist the library may not have, by the name the server gives it. */
  data class Far(val album: Boolean, val at: String) : Screen
  data class Open(val place: Place) : Screen
  /** A page of Discogs: `master/7`, `search/some words`. */
  data class Discogs(val at: String) : Screen
  /** A page about `id`: a song, a playlist, or nothing in particular. */
  data class Aside(val what: Side, val id: String = "") : Screen
}

enum class Side { DETAILS, SHARING, LISTENBRAINZ, RULES, CHANGES, UNKNOWN, DELETED, SCROBBLERS, MARKS, IMPORTS, BRING, DOWNLOADS, OWN_MUSIC, HOLES, WANTED, BANDCAMP, YOUTUBE, WISHES, HOME, SOUND, GATE, MORE, CORRECT, SERVER, SERVICES }

internal fun Screen.text(): String = when (this) {
  Screen.Home -> "home"
  Screen.Library -> "library"
  Screen.Search -> "search"
  Screen.Settings -> "settings"
  Screen.History -> "history"
  is Screen.Far -> "${if (album) "far-album" else "far-artist"} $at"
  is Screen.Aside -> "$what $id"
  is Screen.Discogs -> "discogs $at"
  is Screen.Open -> when (val p = place) {
    is Place.Album -> "album ${p.id}"
    is Place.Artist -> "artist ${p.id}"
    is Place.Playlist -> "playlist ${p.id}"
    is Place.Song -> "song ${p.id}"
    // Never a page of its own.
    is Place.Picked -> "songs"
    Place.Loved -> "loved"
    Place.Month -> "month"
    Place.Songs -> "songs"
    Place.Here -> "here"
    is Place.Genre -> "genre ${p.id}"
    is Place.Composer -> "composer ${p.id}"
    is Place.Decade -> "decade ${p.from}"
    is Place.Label -> "label ${p.name}"
    is Place.Series -> "series ${p.id}"
    is Place.Edition -> "edition ${p.album} ${p.id}"
  }
}

internal fun screen(text: String): Screen {
  val id = text.substringAfter(' ', "")
  return when (text.substringBefore(' ')) {
    "home" -> Screen.Home
    "search" -> Screen.Search
    "settings" -> Screen.Settings
    "history" -> Screen.History
    "far-album" -> Screen.Far(true, id)
    "far-artist" -> Screen.Far(false, id)
    "discogs" -> Screen.Discogs(id)
    "album" -> Screen.Open(Place.Album(id))
    "artist" -> Screen.Open(Place.Artist(id))
    "playlist" -> Screen.Open(Place.Playlist(id))
    "song" -> Screen.Open(Place.Song(id))
    "loved" -> Screen.Open(Place.Loved)
    "month" -> Screen.Open(Place.Month)
    "here" -> Screen.Open(Place.Here)
    "songs" -> Screen.Open(Place.Songs)
    "genre" -> Screen.Open(Place.Genre(id))
    "composer" -> Screen.Open(Place.Composer(id))
    "edition" -> Screen.Open(Place.Edition(id.substringBefore(' '), id.substringAfter(' ')))
    "decade" -> Screen.Open(Place.Decade(id.toInt()))
    "label" -> Screen.Open(Place.Label(id))
    "series" -> Screen.Open(Place.Series(id))
    else -> Side.entries.find { it.name == text.substringBefore(' ') }?.let { Screen.Aside(it, id) } ?: Screen.Library
  }
}

/** A page's name for the state it keeps: where it stands counts, for one can be open twice. */
fun pageName(tab: Screen, depth: Int, page: Screen) = "$tab $depth $page"

/** One stack for each tab: coming back to a tab finds it as it was left. */
@Stable
class Nav(stacks: Map<Screen, List<Screen>>, tab: Screen) {
  var tab by mutableStateOf(tab)
    private set
  private var stacks by mutableStateOf(stacks)
  /** The part of the history that is shown; 1: the statistics. */
  var past by mutableIntStateOf(0)
  /** Words to look for in what was played, asked for from elsewhere. */
  var seek by mutableStateOf<String?>(null)

  /** The plays that have `words`. */
  fun plays(words: String) {
    seek = words
    past = 0
  }

  val stack: List<Screen> get() = stacks[tab] ?: listOf(tab)
  val here: Screen get() = stack.last()
  /** Every page that is open, on any tab, by the name its state is kept under. */
  val pages: Set<String> get() = TABS.flatMap { t -> (stacks[t] ?: listOf(t)).mapIndexed { i, page -> pageName(t, i + 1, page) } }.toSet()
  val deep: Boolean get() = stack.size > 1 || tab != TABS.first()

  /** On a television: the page notes where the remote is on it (Tv.kt). */
  var leaves: () -> Unit = {}
  /** The page came from another one, not from the parts at the side. */
  var walked = false
    private set
  /** What the page showed that one just went back from: the remote returns to it in the list. */
  var left: Place? = null
    private set

  fun go(to: Screen) {
    leaves()
    walked = true
    left = null
    if (to != here) stacks = stacks + (tab to stack + to)
  }

  fun open(place: Place) = go(Screen.Open(place))

  /** `page` turned out to be `to`: going back doesn't come by it again. */
  fun instead(page: Screen, to: Screen) {
    if (here == page) stacks = stacks + (tab to stack.dropLast(1) + to)
  }

  fun back() {
    walked = true
    left = (here as? Screen.Open)?.place
    if (stack.size > 1) stacks = stacks + (tab to stack.dropLast(1)) else tab = TABS.first()
  }

  /** Counts the presses on the tab one is on, at its first page already (`ToTop`). */
  var tops by mutableIntStateOf(0)
    private set

  /** The tab one is on already goes back to its first page, and there to the top. */
  fun tab(to: Screen) {
    leaves()
    walked = false
    left = null
    if (to != tab) tab = to else if (stack.size > 1) stacks = stacks + (to to listOf(to)) else tops++
  }

  /** The first page of a tab, whatever was open over it. */
  fun first(of: Screen) {
    stacks = stacks + (of to listOf(of))
    tab = of
  }

  companion object {
    val TABS = listOf(Screen.Home, Screen.Search, Screen.Library, Screen.History)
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

/** What a press on the tab one is on does at its first page: back up, usually. */
@Composable
fun ToTop(up: suspend () -> Unit) {
  val nav = LocalNav.current
  val before = remember { nav.tops }
  LaunchedEffect(nav.tops) { if (nav.tops != before) up() }
}
