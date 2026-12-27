package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import org.chorus.android.Heard
import org.chorus.android.Model
import uniffi.chorus.Beside
import uniffi.chorus.Button
import uniffi.chorus.Player
import uniffi.chorus.Song

/** Sideways over what plays: the next or the previous song, as the picture follows the finger. */
@Composable
fun Modifier.skips(shift: Animatable<Float, *>, next: () -> Unit, previous: () -> Unit): Modifier {
  val scope = rememberCoroutineScope()
  val haptics = LocalHapticFeedback.current
  val onNext by rememberUpdatedState(next)
  val onPrevious by rememberUpdatedState(previous)
  return pointerInput(Unit) {
    detectHorizontalDragGestures(
      onDragEnd = {
        val far = size.width * 0.22f
        if (abs(shift.value) > far) {
          haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
          if (shift.value < 0) onNext() else onPrevious()
        }
        scope.launch { shift.animateTo(0f, spring()) }
      },
      onDragCancel = { scope.launch { shift.animateTo(0f, spring()) } },
    ) { _, by -> scope.launch { shift.snapTo(shift.value + by) } }
  }
}

private fun under(p: Player, song: Song): String = when {
  p.movingTo != null -> "Moving to ${p.movingTo}…"
  p.on != null -> "${song.artist} · on ${p.on}"
  else -> song.artist
}

@Composable
fun MiniPlayer(heard: Heard, sheets: PlayerSheets) {
  val p = heard.player
  val song = p.song ?: return
  val model = LocalModel.current
  val core = model.core
  val colours = LocalColours.current
  val shift = remember { Animatable(0f) }
  val length = song.durationMs.toLong()
  val menus = LocalMenus.current
  val lines = LocalLooks.current.frame == Frame.LINES
  Column(
    Modifier
      .fillMaxWidth()
      .pulls(sheets.player)
      .clickable(remember { MutableInteractionSource() }, pressLook(null), onClickLabel = "Open the player") { sheets.player.go(true) },
  ) {
    if (lines) Gone(heard, length)
    Row(Modifier.padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 7.dp), verticalAlignment = Alignment.CenterVertically) {
      Row(
        Modifier.weight(1f).skips(shift, core::next, core::previous).graphicsLayer { translationX = shift.value * 0.6f; alpha = 1f - (abs(shift.value) / size.width).coerceIn(0f, 0.7f) },
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
      ) {
        Cover(song.cover, song.album, 46.dp)
        Column {
          Text(song.title, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
          Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
            FromMark(song, p.on != null, says = true)
            Text(under(p, song), style = Type.small, color = if (p.on != null) colours.accent else colours.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
          }
        }
      }
      Press(if (p.on != null || LocalTv.current) Glyph.DEVICE else Glyph.PHONE, "Choose a device", { menus.devices(p, song, model) }, size = 22.dp, tint = if (p.on != null) colours.accent else colours.ink)
      PlayButton(p, core::toggle, 24)
      Press(Glyph.NEXT, "Next", core::next, fill = true, size = 22.dp)
    }
    if (!lines) Gone(heard, length, Modifier.padding(horizontal = 12.dp).clip(CircleShape))
  }
}

/** How much of the song is over: it alone is drawn again as time passes, not the player around it. */
@Composable
private fun Gone(heard: Heard, length: Long, modifier: Modifier = Modifier) {
  val at = position(heard)
  val colours = LocalColours.current
  Box(modifier.fillMaxWidth().height(3.dp).background(colours.line)) {
    if (length > 0) Box(Modifier.fillMaxWidth(at.toFloat() / length).height(3.dp).background(colours.accent))
  }
}

fun MenuHost.devices(p: Player, song: Song, model: Model) = open(
  "Play on",
  if (p.devices.size < 2 && p.ready.isEmpty()) "Open chorus on another phone or computer to play there." else song.title,
  song.cover,
  p.devices.map { d -> Choice(if (d.chosen) Glyph.CHECK else Glyph.DEVICE, if (d.reconnecting) "${d.name} (reconnecting…)" else d.name, chosen = d.chosen) { model.core.playOn(d.id) } } +
    p.ready.map { a -> Choice(Glyph.DEVICE, a.name) { model.handApp(a.device) } } +
    // They play something already: a tap opens what.
    p.beside.map { a -> Choice(if (a.playing) Glyph.PLAY else Glyph.PAUSE, "${a.name}: ${a.title}") { app(a, model) } },
)

/** An app of another API that plays, with its buttons if it takes any. */
fun MenuHost.app(a: Beside, model: Model) = open(
  a.title,
  listOfNotNull(a.artist.ifEmpty { null }, a.name, if (a.playing) "playing" else "paused", a.positionMs?.let { clock(it.toLong()) }).joinToString(" · "),
  a.song?.cover,
  buildList {
    if (a.offers) add(Choice(Glyph.QUEUE, "Go on in chorus") { model.takeApp(a.device) })
    if (!a.steers) return@buildList
    add(if (a.playing) Choice(Glyph.PAUSE, "Pause", fill = true) { model.steer(a, Button.Pause) } else Choice(Glyph.PLAY, "Play", fill = true) { model.steer(a, Button.Play) })
    add(Choice(Glyph.NEXT, "Next", fill = true) { model.steer(a, Button.Next) })
    add(Choice(Glyph.PREVIOUS, "Previous", fill = true) { model.steer(a, Button.Previous) })
    add(Choice(Glyph.DEVICE, "Play my chorus queue there") { model.handApp(a.device) })
    a.positionMs?.let { add(Choice(Glyph.HISTORY, "From the start") { model.steer(a, Button.Seek(0u)) }) }
    a.volume?.toInt()?.let { now ->
      add(Choice(Glyph.VOLUME, "Volume", draws = { Loud(now) { model.steer(a, Button.Volume(it.toUByte())) } }) {})
    }
  },
)

/** The volume of another app. The menu stays open while it is found. */
@Composable
private fun Loud(now: Int, turn: (Int) -> Unit) {
  var at by remember { mutableFloatStateOf(now.toFloat()) }
  Row(Modifier.padding(horizontal = 20.dp), Arrangement.spacedBy(18.dp), Alignment.CenterVertically) {
    Drawn(Glyph.VOLUME, null, size = 22.dp)
    Slide(at, "Volume", "${at.roundToInt()}%", Modifier.weight(1f), { at = it }) { turn(at.roundToInt()) }
  }
}

@Composable
private fun PlayButton(p: Player, toggle: () -> Unit, size: Int) {
  Box(contentAlignment = Alignment.Center) {
    Press(if (p.playing || p.waiting) Glyph.PAUSE else Glyph.PLAY, if (p.playing || p.waiting) "Pause" else "Play", toggle, fill = true, size = size.dp, state = if (p.waiting) "Loading" else null)
    if (p.waiting) CircularProgressIndicator(Modifier.size(44.dp).clearAndSetSemantics { }, LocalColours.current.accent, 2.dp)
  }
}

@Composable
fun PlayerSheet(heard: Heard, sheets: PlayerSheets) {
  val sheet = sheets.player
  val song = heard.player.song
  LaunchedEffect(song == null) { if (song == null) { sheets.queue.go(false); sheets.words.go(false); sheet.go(false) } }
  Box(Modifier.fillMaxSize().onSizeChanged { size -> listOf(sheet, sheets.queue, sheets.words).forEach { it.fits(size) } }) {
    if (song != null && sheet.shown) {
      BackHandler(sheet.open) { sheet.go(false) }
      val alone = sheet.open && !sheets.queue.open && !sheets.words.open
      Box(Modifier.follows(sheet).unread(sheets.queue).unread(sheets.words).holds(alone, enters = false)) { Tinted(song.cover, Modifier.fillMaxSize()) { Full(heard, song, sheets) } }
      if (sheets.queue.shown) {
        BackHandler(sheets.queue.open) { sheets.queue.go(false) }
        Box(Modifier.follows(sheets.queue).holds(sheets.queue.open)) { Tinted(song.cover, Modifier.fillMaxSize()) { QueueScreen(heard.player, sheets.queue) } }
      }
      if (sheets.words.shown) {
        BackHandler(sheets.words.open) { sheets.words.go(false) }
        Box(Modifier.follows(sheets.words).holds(sheets.words.open)) { Tinted(song.cover, Modifier.fillMaxSize()) { WordsScreen(heard, song, sheets.words) } }
      }
    }
  }
}
