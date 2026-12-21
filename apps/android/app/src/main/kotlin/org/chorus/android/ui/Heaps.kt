package org.chorus.android.ui

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import uniffi.chorus.By

/** The library's genres, composers or decades. */
@Composable
fun Heaps(by: By) {
  val core = LocalModel.current.core
  val nav = LocalNav.current
  Answered({ core.heaps(by) }, "Reading them…") { heaps, _ ->
    if (heaps.isEmpty()) Message("None yet", "They come from your files and the sources chorus reads.", null) {}
    else LazyColumn(Modifier.fillMaxSize()) {
      items(heaps, { it.place.toString() }) { Line(it.name, it.note, { nav.open(it.place) }) }
    }
  }
}
