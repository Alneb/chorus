package org.chorus.android.ui

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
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

/** The orders of genres and composers; decades have their own, by time. */
private val WAYS = listOf(SortWay(BY_NAME, "Name", "A–Z", "Z–A"), SortWay(BY_SONGS, "Number of songs", "most first", "fewest first"))

/** The library's genres, composers or decades. */
@Composable
fun Heaps(by: By) {
  val core = LocalModel.current.core
  val nav = LocalNav.current
  var way by rememberSaveable { mutableStateOf(BY_NAME) }
  var turned by rememberSaveable { mutableStateOf(false) }
  Answered({ core.heaps(by) }, "Reading them…", "heaps $by") { heaps, _ ->
    val rows = remember(heaps, way, turned) {
      val sorted = if (way == BY_SONGS) heaps.sortedByDescending { it.size } else heaps
      if (turned) sorted.reversed() else sorted
    }
    if (heaps.isEmpty()) Message("None yet", "They come from your files and the sources chorus reads.", null) {}
    else LazyColumn(Modifier.fillMaxSize()) {
      if (by != By.DECADE && heaps.size > 1) item("tools") {
        Sorted(WAYS, Sorting(way, turned), Modifier.padding(horizontal = GUTTER)) { turned = it == way && !turned; way = it }
      }
      items(rows, { it.place.toString() }) { h ->
        Line(h.name, h.note, { nav.open(h.place) }, lead = { if (by == By.COMPOSER) Cover(h.covers.firstOrNull(), h.name, 52.dp, round = true) else Covers(h.covers, h.name, 52.dp) })
      }
    }
  }
}
