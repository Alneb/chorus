package org.chorus.android.ui

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import sh.calvin.reorderable.ReorderableItem
import sh.calvin.reorderable.rememberReorderableLazyListState
import uniffi.chorus.Part
import uniffi.chorus.Player

/** What played, plays and comes next; what comes next is dragged by its handle, or taken out. */
@Composable
fun QueueScreen(player: Player, sheet: Sheet) {
  val model = LocalModel.current
  val core = model.core
  val menus = LocalMenus.current
  val colours = LocalColours.current
  val haptics = LocalHapticFeedback.current
  val turn by model.queueTurn.collectAsStateWithLifecycle()
  var lines by remember { mutableStateOf(queueLines(core.queue())) }
  // A row under the finger stays: news waits until it is let go.
  var dragged by remember { mutableStateOf<String?>(null) }
  var read by remember { mutableIntStateOf(-1) }
  LaunchedEffect(turn, dragged == null) {
    if (dragged != null) return@LaunchedEffect
    // Just dropped: the core's word on it comes in a moment. If none does, its queue is the one that counts.
    if (read == turn) delay(1_500)
    lines = withContext(Dispatchers.Default) { queueLines(core.queue()) }
    read = turn
  }
  val list = rememberLazyListState(lines.indexOfFirst { it is QueueLine.Head && it.part == Part.NOW }.coerceAtLeast(0))
  val order = rememberReorderableLazyListState(list) { from, to ->
    val place = to.index.coerceAtLeast(firstPlace(lines))
    if (place < lines.size) {
      lines = lines.toMutableList().apply { add(place, removeAt(from.index)) }
      haptics.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
    }
  }
  Column(Modifier.fillMaxSize().background(colours.panel).pointerInput(Unit) { detectTapGestures { } }.systemBarsPadding()) {
    Row(Modifier.pulls(sheet).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
      Press(Glyph.DOWN, "Close the queue", { sheet.go(false) })
      Text("Queue", Modifier.weight(1f), style = Type.heading)
      Press(Glyph.SHUFFLE, "Shuffle", core::shuffle, tint = if (player.shuffled) colours.accent else colours.ink, state = if (player.shuffled) "on" else "off")
      Press(if (player.playing) Glyph.PAUSE else Glyph.PLAY, if (player.playing) "Pause" else "Play", core::toggle, fill = true)
    }
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 24.dp)) {
      items(lines, { it.key }) { line ->
        when (line) {
          is QueueLine.Head -> ReorderableItem(order, line.key, enabled = false) {
            Text(
              when (line.part) {
                Part.PLAYED -> "Played"
                Part.NOW -> "Now playing"
                Part.NEXT -> "Next in the queue"
                Part.FROM -> "Next from ${player.from}"
              },
              Modifier.fillMaxWidth().padding(16.dp, 14.dp, 16.dp, 4.dp),
              style = Type.heading,
            )
          }
          is QueueLine.Row -> {
            val q = line.queued
            ReorderableItem(order, line.key, enabled = line.toCome()) { lifted ->
              val rise by animateDpAsState(if (lifted) 6.dp else 0.dp, label = "rise")
              Surface(color = colours.panel, contentColor = colours.ink, shadowElevation = rise) {
                Line(
                  q.song.title, q.song.artist, { core.jump(q.entry) },
                  Modifier.alpha(if (q.part == Part.PLAYED) 0.6f else 1f),
                  strong = if (q.part == Part.NOW) colours.accent else null,
                  onHold = {
                    menus.song(q.song, if (line.toCome()) listOf(Choice(Glyph.TRASH, "Take out of the queue") { core.unqueue(q.entry) }) else emptyList())
                  },
                  lead = { Cover(q.song.cover, q.song.album, 44.dp) },
                ) {
                  if (line.toCome()) {
                    Box(
                      Modifier.size(52.dp).draggableHandle(
                        onDragStarted = {
                          dragged = line.key
                          haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
                        },
                        onDragStopped = {
                          dropped(lines, lines.indexOfFirst { it.key == line.key })?.let { core.arrange(it.what, it.beside, it.after) }
                          dragged = null
                        },
                      ),
                      Alignment.Center,
                    ) { Drawn(Glyph.GRIP, "Drag to move ${q.song.title}", tint = colours.soft) }
                  } else {
                    Text(clock(q.song.durationMs.toLong()), Modifier.padding(end = 12.dp), style = Type.number, color = colours.soft)
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}
