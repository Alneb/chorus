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
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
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
  var sent by remember { mutableStateOf(page.entries) }
  fun moved(entry: String) {
    val now = rows.map { it.entry }
    if (now == sent) return
    sent = now
    model.moveInPlaylist(playlist, entry, before(now, entry))
  }
  fun step(entry: String, by: Int): (() -> Unit)? = rows.stepped(rows.indexOfFirst { it.entry == entry }, by)?.let { new ->
    {
      rows = new
      moved(entry)
    }
  }
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.padding(start = 4.dp, end = GUTTER, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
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
            Line(row.song.title, row.song.artist, {}, Modifier.moves(step(row.entry, -1), step(row.entry, 1)), lead = { Cover(row.song.cover, row.song.album, 44.dp) }) {
              Box(
                Modifier.size(52.dp).draggableHandle(
                  onDragStarted = { haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate) },
                  onDragStopped = { moved(row.entry) },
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

/** A row that is dragged by its handle, for who hears the screen instead: a screen reader offers these in the row's
 *  own menu. What can't be done now is `null`. */
fun Modifier.moves(up: (() -> Unit)?, down: (() -> Unit)?, out: Pair<String, () -> Unit>? = null): Modifier = semantics {
  customActions = listOfNotNull(up?.let { "Move up" to it }, down?.let { "Move down" to it }, out).map { (says, act) ->
    CustomAccessibilityAction(says) {
      act()
      true
    }
  }
}

/** The list with what stands at `at` one place up (`by` -1) or down (1); `null` at its ends. */
fun <T> List<T>.stepped(at: Int, by: Int): List<T>? = if (at !in indices || at + by !in indices) null else toMutableList().apply { add(at + by, removeAt(at)) }
