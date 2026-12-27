package org.chorus.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.focusable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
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
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key as keyOf
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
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

/** The place in a song as a screen reader is told it: in steps, or it would never stop talking. A twentieth of the
 *  song, which is how far such a reader moves it at once, and at most ten seconds. */
fun toldPlace(at: Long, length: Long): Long {
  if (length <= 0) return 0
  val step = (length / 20).coerceIn(1, 10_000)
  return ((at + step / 2) / step * step).coerceIn(0, length)
}

/** "1 minute 20 seconds": a clock's figures are read out as anything but a time. */
fun spokenTime(ms: Long): String {
  val s = (ms / 1000).coerceAtLeast(0)
  fun of(n: Long, unit: String) = if (n == 0L) null else if (n == 1L) "1 $unit" else "$n ${unit}s"
  return listOfNotNull(of(s / 3600, "hour"), of(s / 60 % 60, "minute"), of(s % 60, "second")).joinToString(" ").ifEmpty { "0 seconds" }
}

private const val STEP_MS = 10_000f

/** The position, to drag: where it is dropped is where it plays on. */
@Composable
fun PositionBar(heard: Heard, song: Song) {
  val core = LocalModel.current.core
  val colours = LocalColours.current
  val length = song.durationMs.toLong()
  val now = position(heard)
  // Never the song's before it, while the server is asked or can't be: a plain bar then.
  val measured = key(song.id) { asked<ByteArray?>(song.id, null) { core.waveform(song.id) } }?.takeIf { it.isNotEmpty() }
  // A stream this phone reads by itself is drawn as it comes.
  val levels = measured ?: if (heard.player.on == null) remember(now) { core.drawn() } else null
  // How much of a stream is here already. What another device plays isn't held here.
  val here = if (heard.player.on == null && levels == null) remember(now) { core.held() } else null
  // While a finger is on it, and until the core says it is there.
  var held by remember(song.id) { mutableStateOf<Float?>(null) }
  // The song may end under the finger: the next one's bar starts untouched, and is not moved by that finger.
  var touched by remember(song.id) { mutableStateOf(false) }
  LaunchedEffect(heard) { if (!touched) held = null }
  // Let go where the song is anyway, the core has nothing to say.
  LaunchedEffect(held, touched) {
    if (held != null && !touched) {
      delay(1_000)
      held = null
    }
  }
  val part = held ?: if (length > 0) (now.toFloat() / length).coerceIn(0f, 1f) else 0f
  fun seek(to: Float) {
    held = to
    core.seek((to * length).toLong().toULong())
  }
  val focus = remember { MutableInteractionSource() }
  val told = toldPlace((part * length).toLong(), length)
  Canvas(
    Modifier
      .fillMaxWidth()
      .height(48.dp)
      // With a remote or a keyboard: ten seconds each time.
      .onKeyEvent { e ->
        val by = when (e.keyOf) { Key.DirectionLeft -> -STEP_MS; Key.DirectionRight -> STEP_MS; else -> return@onKeyEvent false }
        if (length > 0 && e.type == KeyEventType.KeyDown) seek(((part * length + by) / length).coerceIn(0f, 1f))
        true
      }
      .focusable(interactionSource = focus)
      .indication(focus, LocalIndication.current)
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
        stateDescription = "${spokenTime(told)} of ${spokenTime(length)}"
        progressBarRangeInfo = ProgressBarRangeInfo(if (length > 0) told.toFloat() / length else 0f, 0f..1f)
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
    if (here != null && here > part) drawRoundRect(colours.rest, Offset(0f, top), Size(size.width * here, thick), CornerRadius(thick))
    drawRoundRect(colours.accent, Offset(0f, top), Size(size.width * part, thick), CornerRadius(thick))
    drawCircle(colours.accent, if (touched) 10.dp.toPx() else 6.dp.toPx(), Offset(size.width * part, size.height / 2))
  }
  // The bar has said it.
  Row(Modifier.fillMaxWidth().padding(bottom = 8.dp).clearAndSetSemantics { }) {
    Text(clock((part * length).toLong()), style = Type.number, color = colours.soft)
    Spacer(Modifier.weight(1f))
    Text(clock(length), style = Type.number, color = colours.soft)
  }
}
