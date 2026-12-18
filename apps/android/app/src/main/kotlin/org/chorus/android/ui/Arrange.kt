package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.dp
import sh.calvin.reorderable.ReorderableItem
import sh.calvin.reorderable.rememberReorderableLazyListState
import uniffi.chorus.Page
import uniffi.chorus.Song

/** A song of a playlist and its entry, which is what moves. */
data class Placed(val entry: String, val song: Song)

/** Where `entry` now stands, as the server is told it: just before the one after it, or at the end. */
fun before(order: List<String>, entry: String): String? = order.getOrNull(order.indexOf(entry) + 1)

/** A playlist's songs, dragged by their handles into another order; each drop is sent at once. */
@Composable
fun Arranging(playlist: String, page: Page, done: () -> Unit) {
  val model = LocalModel.current
  val colours = LocalColours.current
  val haptics = LocalHapticFeedback.current
  BackHandler(onBack = done)
  // The page's order when it was opened, then the person's: news doesn't move a row under the finger.
  var rows by remember { mutableStateOf(page.entries.zip(page.songs, ::Placed)) }
  val list = rememberLazyListState()
  val order = rememberReorderableLazyListState(list) { from, to ->
    rows = rows.toMutableList().apply { add(to.index, removeAt(from.index)) }
    haptics.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
  }
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.padding(start = 4.dp, end = GUTTER), verticalAlignment = Alignment.CenterVertically) {
      Press(Glyph.BACK, "Back", done)
      Column(Modifier.weight(1f)) {
        Text(page.title, style = Type.heading, maxLines = 1)
        Text("Drag a song by its handle", style = Type.small, color = colours.soft)
      }
      Fill("Done", onClick = done)
    }
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 24.dp)) {
      items(rows, { it.entry }) { row ->
        ReorderableItem(order, row.entry) { lifted ->
          val rise by animateDpAsState(if (lifted) 6.dp else 0.dp, label = "rise")
          Surface(color = colours.panel, contentColor = colours.ink, shadowElevation = rise) {
            Line(row.song.title, row.song.artist, {}, lead = { Cover(row.song.cover, row.song.album, 44.dp) }) {
              Box(
                Modifier.size(52.dp).draggableHandle(
                  onDragStarted = { haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate) },
                  onDragStopped = {
                    val now = rows.map { it.entry }
                    val was = page.entries
                    if (now != was) model.moveInPlaylist(playlist, row.entry, before(now, row.entry))
                  },
                ),
                Alignment.Center,
              ) { Drawn(Glyph.GRIP, "Drag to move ${row.song.title}", tint = colours.soft) }
            }
          }
        }
      }
    }
  }
}
