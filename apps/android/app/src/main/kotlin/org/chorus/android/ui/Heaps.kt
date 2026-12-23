package org.chorus.android.ui

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import uniffi.chorus.By
import uniffi.chorus.SortWay
import uniffi.chorus.Sorting

private const val BY_NAME = "name"
private const val BY_SONGS = "songs"

/** From this many on, they can be found by name: the search doesn't look among them. */
private const val MANY_HEAPS = 20

/** The orders of genres and composers; decades have their own, by time. */
private val WAYS = listOf(SortWay(BY_NAME, "Name", "A–Z", "Z–A"), SortWay(BY_SONGS, "Number of songs", "most first", "fewest first"))

/** The library's genres, composers or decades. */
@Composable
fun Heaps(by: By) {
  val core = LocalModel.current.core
  val nav = LocalNav.current
  var way by rememberSaveable { mutableStateOf(BY_NAME) }
  var turned by rememberSaveable { mutableStateOf(false) }
  var words by rememberSaveable { mutableStateOf("") }
  val at = rememberLazyListState()
  ToTop { at.animateScrollToItem(0) }
  Answered({ core.heaps(by) }, "Reading them…", "heaps $by") { heaps, _ ->
    val rows = remember(heaps, way, turned, words) {
      val named = if (words.isBlank()) heaps else heaps.filter { hasWords(words, it.name) }
      val sorted = if (way == BY_SONGS) named.sortedByDescending { it.size } else named
      if (turned) sorted.reversed() else sorted
    }
    val jumps = remember(rows, way) { if (way == BY_NAME) jumps(rows.map { it.letter }) else emptyList() }
    // The lines over the first of them.
    val before = listOf(heaps.size >= MANY_HEAPS, by != By.DECADE && heaps.size > 1).count { it }
    if (heaps.isEmpty()) Message("None yet", "They come from your files and the sources chorus reads.", null) {}
    else Letters(jumps, { at.scrollToItem(it + before) }) { LazyColumn(Modifier.fillMaxSize().keyboardAway(), at, PaddingValues(end = if (jumps.isEmpty()) 0.dp else RAIL)) {
      if (heaps.size >= MANY_HEAPS) item("find") { Find(words, if (by == By.COMPOSER) "Find a composer" else "Find a genre", Modifier.padding(vertical = 6.dp)) { words = it } }
      if (by != By.DECADE && heaps.size > 1) item("tools") {
        Sorted(WAYS, Sorting(way, turned), Modifier.padding(horizontal = GUTTER)) { turned = it == way && !turned; way = it }
      }
      if (rows.isEmpty()) item("no words") { Text(if (by == By.COMPOSER) "No composer has that name." else "No genre has that name.", Modifier.padding(GUTTER), color = LocalColours.current.soft) }
      items(rows, { it.place.toString() }) { h ->
        Line(h.name, h.note, { nav.open(h.place) }, lead = { if (by == By.COMPOSER) Cover(h.covers.firstOrNull(), h.name, 52.dp, round = true) else Covers(h.covers, h.name, 52.dp) })
      }
    } }
  }
}
