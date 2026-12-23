package org.chorus.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.chorus.android.Heard
import uniffi.chorus.Song

/** The position now, moved on by time while it plays. */
@Composable
fun position(heard: Heard): Long {
  val length = heard.player.song?.durationMs?.toLong() ?: 0
  var now by remember { mutableLongStateOf(heard.position()) }
  LaunchedEffect(heard) {
    while (true) {
      now = heard.position()
      if (!heard.player.playing) break
      delay(250)
    }
  }
  return if (length > 0) now.coerceIn(0, length) else now
}

/** The position, to drag: where it is dropped is where it plays on. */
@Composable
fun PositionBar(heard: Heard, song: Song) {
  val core = LocalModel.current.core
  val colours = LocalColours.current
  val length = song.durationMs.toLong()
  val now = position(heard)
  // None for a stream: a plain bar then. Never the song's before it, while the server is asked or can't be.
  val levels = key(song.id) { asked<ByteArray?>(song.id, null) { core.waveform(song.id) } }?.takeIf { it.isNotEmpty() }
  // While a finger is on it, and until the core says it is there.
  var held by remember(song.id) { mutableStateOf<Float?>(null) }
  // The song may end under the finger: the next one's bar starts untouched, and is not moved by that finger.
  var touched by remember(song.id) { mutableStateOf(false) }
  LaunchedEffect(heard) { if (!touched) held = null }
  val part = held ?: if (length > 0) (now.toFloat() / length).coerceIn(0f, 1f) else 0f
  fun seek(to: Float) {
    held = to
    core.seek((to * length).toLong().toULong())
  }
  Canvas(
    Modifier
      .fillMaxWidth()
      .height(44.dp)
      .pointerInput(song.id, length) { if (length > 0) detectTapGestures { seek((it.x / size.width).coerceIn(0f, 1f)) } }
      .pointerInput(song.id, length) {
        if (length > 0) detectHorizontalDragGestures(
          onDragStart = { touched = true; held = (it.x / size.width).coerceIn(0f, 1f) },
          onDragEnd = { touched = false; held?.let(::seek) },
          onDragCancel = { touched = false; held = null },
        ) { change, _ ->
          change.consume()
          held = (change.position.x / size.width).coerceIn(0f, 1f)
        }
      }
      .semantics {
        contentDescription = "Position"
        stateDescription = "${clock((part * length).toLong())} of ${clock(length)}"
        progressBarRangeInfo = ProgressBarRangeInfo(part, 0f..1f)
        setProgress { seek(it.coerceIn(0f, 1f)); true }
      },
  ) {
    if (levels != null) {
      val step = size.width / levels.size
      levels.forEachIndexed { i, level ->
        val tall = (size.height * 0.8f * level / 100f).coerceAtLeast(2.dp.toPx())
        val from = Offset(step * i, (size.height - tall) / 2)
        drawRoundRect(if ((i + 0.5f) / levels.size <= part) colours.accent else colours.rest, from, Size(step * 0.6f, tall), CornerRadius(step))
      }
      if (touched) drawCircle(colours.accent, 6.dp.toPx(), Offset(size.width * part, size.height / 2))
      return@Canvas
    }
    val thick = if (touched) 7.dp.toPx() else 4.dp.toPx()
    val top = (size.height - thick) / 2
    drawRoundRect(colours.line, Offset(0f, top), Size(size.width, thick), CornerRadius(thick))
    drawRoundRect(colours.accent, Offset(0f, top), Size(size.width * part, thick), CornerRadius(thick))
    drawCircle(colours.accent, if (touched) 10.dp.toPx() else 6.dp.toPx(), Offset(size.width * part, size.height / 2))
  }
  Row(Modifier.fillMaxWidth().padding(bottom = 8.dp)) {
    Text(clock((part * length).toLong()), style = Type.number, color = colours.soft)
    Spacer(Modifier.weight(1f))
    Text(clock(length), style = Type.number, color = colours.soft)
  }
}
