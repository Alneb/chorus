package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.basicMarquee
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.chorus.android.Heard
import org.chorus.android.Model
import uniffi.chorus.Again
import uniffi.chorus.Beside
import uniffi.chorus.Button
import uniffi.chorus.Chorus
import uniffi.chorus.Place
import uniffi.chorus.Player
import uniffi.chorus.Song
import uniffi.chorus.Trouble

/** Pixels a second past which a drag is a flick, whatever its length. */
private const val FLICK = 900f

/** A sheet over the whole screen that follows the finger: 0 below the edge, 1 open. */
@Stable
class Sheet(private val scope: CoroutineScope) {
  val at = Animatable(0f)
  var height by mutableFloatStateOf(1f)
  val shown: Boolean get() = at.value > 0f
  val open: Boolean get() = at.targetValue == 1f

  fun drag(pixels: Float) {
    scope.launch { at.snapTo((at.value - pixels / height).coerceIn(0f, 1f)) }
  }

  fun settle(velocity: Float) = go(if (abs(velocity) > FLICK) velocity < 0 else at.value > 0.5f)

  fun go(open: Boolean) {
    scope.launch { at.animateTo(if (open) 1f else 0f, spring(stiffness = Spring.StiffnessMediumLow)) }
  }
}

@Stable
class PlayerSheets(val player: Sheet, val queue: Sheet, val words: Sheet)

@Composable
fun rememberPlayerSheet(): PlayerSheets {
  val scope = rememberCoroutineScope()
  return remember { PlayerSheets(Sheet(scope), Sheet(scope), Sheet(scope)) }
}

/** Under an open sheet nothing is there for a screen reader either. */
fun Modifier.unread(below: Sheet): Modifier = if (below.open) clearAndSetSemantics {} else this

@Composable
fun Modifier.pulls(sheet: Sheet): Modifier =
  draggable(rememberDraggableState(sheet::drag), Orientation.Vertical, onDragStopped = { sheet.settle(it) })

/** Sideways over what plays: the next or the previous song, as the picture follows the finger. */
@Composable
private fun Modifier.skips(shift: Animatable<Float, *>, next: () -> Unit, previous: () -> Unit): Modifier {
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
  val at = position(heard)
  val menus = LocalMenus.current
  val lines = LocalLooks.current.frame == Frame.LINES
  Column(
    Modifier
      .fillMaxWidth()
      .pulls(sheets.player)
      .clickable(remember { MutableInteractionSource() }, null, onClickLabel = "Open the player") { sheets.player.go(true) },
  ) {
    if (lines) Gone(at, length)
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
      Press(Glyph.DEVICE, "Choose a device", { menus.devices(p, song, model) }, size = 22.dp, tint = if (p.on != null) colours.accent else colours.ink)
      PlayButton(p, core::toggle, 24)
      Press(Glyph.NEXT, "Next", core::next, fill = true, size = 22.dp)
    }
    if (!lines) Gone(at, length, Modifier.padding(horizontal = 12.dp).clip(CircleShape))
  }
}

/** How much of the song is over. */
@Composable
private fun Gone(at: Long, length: Long, modifier: Modifier = Modifier) {
  val colours = LocalColours.current
  Box(modifier.fillMaxWidth().height(3.dp).background(colours.line)) {
    if (length > 0) Box(Modifier.fillMaxWidth(at.toFloat() / length).height(3.dp).background(colours.accent))
  }
}

private fun MenuHost.devices(p: Player, song: Song, model: Model) = open(
  "Play on", song.title, song.cover,
  p.devices.map { d -> Choice(if (d.chosen) Glyph.CHECK else Glyph.DEVICE, if (d.reconnecting) "${d.name} (reconnecting…)" else d.name) { model.core.playOn(d.id) } } +
    // They play their own queue: nowhere to send the music to, so a tap opens what they play.
    p.beside.map { a -> Choice(if (a.playing) Glyph.PLAY else Glyph.PAUSE, "${a.name}: ${a.title}") { app(a, model) } },
)

/** An app of another API that plays, with its buttons if it takes any. */
fun MenuHost.app(a: Beside, model: Model) = open(
  a.title,
  listOfNotNull(a.artist.ifEmpty { null }, a.name, if (a.playing) "playing" else "paused", a.positionMs?.let { clock(it.toLong()) }).joinToString(" · "),
  a.song?.cover,
  buildList {
    if (!a.steers) return@buildList
    add(if (a.playing) Choice(Glyph.PAUSE, "Pause", fill = true) { model.steer(a, Button.Pause) } else Choice(Glyph.PLAY, "Play", fill = true) { model.steer(a, Button.Play) })
    add(Choice(Glyph.NEXT, "Next", fill = true) { model.steer(a, Button.Next) })
    add(Choice(Glyph.PREVIOUS, "Previous", fill = true) { model.steer(a, Button.Previous) })
    a.positionMs?.let { add(Choice(Glyph.HISTORY, "From the start") { model.steer(a, Button.Seek(0u)) }) }
    a.volume?.toInt()?.let { now ->
      add(Choice(Glyph.DEVICE, "Louder ($now%)") { model.steer(a, Button.Volume((now + 10).coerceAtMost(100).toUByte())) })
      add(Choice(Glyph.DEVICE, "Quieter ($now%)") { model.steer(a, Button.Volume((now - 10).coerceAtLeast(0).toUByte())) })
    }
  },
)

@Composable
private fun PlayButton(p: Player, toggle: () -> Unit, size: Int) {
  Box(contentAlignment = Alignment.Center) {
    Press(if (p.playing || p.waiting) Glyph.PAUSE else Glyph.PLAY, if (p.playing || p.waiting) "Pause" else "Play", toggle, fill = true, size = size.dp)
    if (p.waiting) CircularProgressIndicator(Modifier.size(44.dp), LocalColours.current.accent, 2.dp)
  }
}

@Composable
fun PlayerSheet(heard: Heard, sheets: PlayerSheets) {
  val sheet = sheets.player
  val song = heard.player.song
  LaunchedEffect(song == null) { if (song == null) { sheets.queue.go(false); sheets.words.go(false); sheet.go(false) } }
  Box(Modifier.fillMaxSize().onSizeChanged { sheet.height = it.height.toFloat().coerceAtLeast(1f); sheets.queue.height = sheet.height; sheets.words.height = sheet.height }) {
    if (song != null && sheet.shown) {
      BackHandler(sheet.open) { sheet.go(false) }
      Box(Modifier.offset { IntOffset(0, ((1f - sheet.at.value) * sheet.height).roundToInt()) }.unread(sheets.queue).unread(sheets.words)) { Tinted(song.cover, Modifier.fillMaxSize()) { Full(heard, song, sheets) } }
      if (sheets.queue.shown) {
        BackHandler(sheets.queue.open) { sheets.queue.go(false) }
        Box(Modifier.offset { IntOffset(0, ((1f - sheets.queue.at.value) * sheet.height).roundToInt()) }) { Tinted(song.cover, Modifier.fillMaxSize()) { QueueScreen(heard.player, sheets.queue) } }
      }
      if (sheets.words.shown) {
        BackHandler(sheets.words.open) { sheets.words.go(false) }
        Box(Modifier.offset { IntOffset(0, ((1f - sheets.words.at.value) * sheet.height).roundToInt()) }) { Tinted(song.cover, Modifier.fillMaxSize()) { WordsScreen(heard, song, sheets.words) } }
      }
    }
  }
}

@Composable
private fun Full(heard: Heard, song: Song, sheets: PlayerSheets) {
  val model = LocalModel.current
  val core = model.core
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val colours = LocalColours.current
  val p = heard.player
  val shift = remember { Animatable(0f) }
  fun leave(to: Place) {
    nav.open(to)
    sheets.player.go(false)
  }
  Column(
    Modifier
      .fillMaxSize()
      // What is behind must not be pressed through it.
      .pointerInput(Unit) { detectTapGestures { } }
      .pulls(sheets.player)
      .systemBarsPadding()
      .padding(horizontal = 24.dp),
  ) {
    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
      Press(Glyph.DOWN, "Close the player", { sheets.player.go(false) })
      val from = remember(p.from) { core.queuePlace() }
      Text("Queue: ${p.from}", Modifier.weight(1f).then(if (from == null) Modifier else Modifier.clickable(remember { MutableInteractionSource() }, null, onClickLabel = "Open ${p.from}") { leave(from) }).padding(vertical = 12.dp).basicMarquee(), style = Type.small, color = colours.soft, textAlign = TextAlign.Center, maxLines = 1)
      Press(Glyph.MORE, "More about ${song.title}", {
        val rest = core.resting()
        menus.song(song, listOf(Choice(Glyph.HISTORY, if (rest == null) "Sleep timer" else "Sleep timer: $rest", group = Group.PLAY) { menus.sleepTimer(core) }))
      })
    }
    BoxWithConstraints(Modifier.fillMaxWidth().weight(1f), Alignment.Center) {
      val side = min(maxWidth, maxHeight)
      Cover(
        song.cover, song.album, side,
        Modifier.skips(shift, core::next, core::previous).graphicsLayer { translationX = shift.value; rotationZ = shift.value / size.width * 4f },
      )
    }
    Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
      Column(Modifier.weight(1f)) {
        val album = song.albumId
        Text(
          song.title,
          Modifier.basicMarquee().then(if (album == null) Modifier else Modifier.clickable(remember { MutableInteractionSource() }, null, onClickLabel = "Go to the album") { leave(Place.Album(album)) }),
          style = Type.title.copy(fontSize = 24.sp()),
          maxLines = 1,
        )
        val by = remember(song.id) { core.artistOf(song.id) }
        Text(song.artist, Modifier.basicMarquee().then(if (by == null) Modifier else Modifier.clickable(remember { MutableInteractionSource() }, null, onClickLabel = "Go to the artist") { leave(Place.Artist(by)) }), color = colours.soft, maxLines = 1)
        PlaysFrom(song, p)
        val latin = key(song.id) { asked<List<String?>>(song.id, emptyList()) { core.latin(listOf(song.title, song.artist)) } }
        if (latin.any { it != null }) Text(
          listOf(latin[0] ?: song.title, latin[1] ?: song.artist).joinToString(" · "),
          Modifier.basicMarquee(), style = Type.small, color = colours.soft, maxLines = 1,
        )
        Waiting(p.waiting, song.id)
      }
      ServerButton(listOf(song), song.title) { model.own(Place.Song(song.id)) }
      Press(Glyph.HEART, if (song.loved) "No longer loved" else "Love", { model.love(song) }, fill = song.loved, size = 26.dp, tint = if (song.loved) colours.accent else colours.ink)
    }
    Where(heard, song)
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
      Mode(Glyph.SHUFFLE, "Shuffle", p.shuffled, if (p.shuffled) "on" else "off", core::shuffle)
      Press(Glyph.PREVIOUS, "Previous", core::previous, fill = true, size = 30.dp)
      RoundPlay(72.dp, p.playing || p.waiting, core::toggle, waits = p.waiting)
      Press(Glyph.NEXT, "Next", core::next, fill = true, size = 30.dp)
      Mode(Glyph.REPEAT, "Repeat", p.again != Again.OFF, when (p.again) { Again.OFF -> "off"; Again.ALL -> "all"; Again.ONE -> "this song" }, core::again, if (p.again == Again.ONE) "1" else "")
    }
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
      Row(
        Modifier.weight(1f).clip(RoundedCornerShape(10.dp)).clickable(onClickLabel = "Choose a device", role = Role.Button) {
          menus.devices(p, song, model)
        }.padding(vertical = 10.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
      ) {
        val tint = if (p.on != null) colours.accent else colours.soft
        Drawn(Glyph.DEVICE, null, size = 20.dp, tint = tint)
        Text(p.movingTo?.let { "Moving to $it…" } ?: p.on ?: "This phone", style = Type.small, color = tint, maxLines = 1, overflow = TextOverflow.Ellipsis)
      }
      // The core doesn't tell of the timer: it is asked while the player is in sight.
      val rest by produceState(core.resting()) {
        while (true) {
          delay(1_000)
          value = core.resting()
        }
      }
      rest?.let { left ->
        Row(
          Modifier.clip(RoundedCornerShape(10.dp)).clickable(onClickLabel = "Change the sleep timer", role = Role.Button) { menus.sleepTimer(core) }.heightIn(min = 48.dp).padding(horizontal = 8.dp),
          Arrangement.spacedBy(6.dp),
          Alignment.CenterVertically,
        ) {
          Drawn(Glyph.HISTORY, "Sleep timer", size = 18.dp, tint = colours.accent)
          Text(left, style = Type.small, color = colours.accent, maxLines = 1)
        }
      }
      Press(Glyph.LYRICS, "Lyrics", { sheets.words.go(true) })
      Press(Glyph.QUEUE, "Queue", { sheets.queue.go(true) })
    }
  }
}

private fun MenuHost.sleepTimer(core: Chorus) = open(
  "Sleep timer", "Pauses what this phone plays", null,
  core.restChoices().mapIndexed { i, c -> Choice(if (c.chosen) Glyph.CHECK else Glyph.HISTORY, c.name) { core.restAfter(i.toUInt()) } },
)

/** Your file, a service or this phone, and how it sounds. The copy on this phone has a format of its own. */
@Composable
private fun PlaysFrom(song: Song, p: Player) {
  val core = LocalModel.current.core
  val colours = LocalColours.current
  val away = p.on != null
  val here = song.here && !away
  // Asked again once it sounds: a stream's format is read as it first plays.
  val sounds = key(song.id) { asked<String?>(p.waiting, null) { core.sounds(song.id) } }
  Row(Modifier.padding(top = 2.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
    FromMark(song, away, says = false)
    Text(
      listOfNotNull(fromWords(song, away), sounds.takeIf { !here }).joinToString(" · "),
      Modifier.semantics { contentDescription = "Plays from: ${fromWords(song, away)}" },
      style = Type.small,
      color = if (song.streams != null && !here) colours.accent else colours.soft,
      maxLines = 1,
      overflow = TextOverflow.Ellipsis,
    )
  }
}

/** Why it doesn't sound yet, once that takes longer than a moment. */
@Composable
private fun Waiting(waiting: Boolean, song: String) {
  val core = LocalModel.current.core
  var says by remember(song) { mutableStateOf<String?>(null) }
  LaunchedEffect(waiting, song) {
    says = null
    while (waiting) {
      delay(1_000)
      says = try { core.loading(song) } catch (_: Trouble) { null }
    }
  }
  says?.let { Text(it, style = Type.small, color = LocalColours.current.soft, maxLines = 2) }
}

private fun Int.sp() = androidx.compose.ui.unit.TextUnit(this.toFloat(), androidx.compose.ui.unit.TextUnitType.Sp)

/** Shuffle and repeat: a dot too, not only the colour (STYLE.md §3). */
@Composable
private fun Mode(glyph: Glyph, says: String, on: Boolean, state: String, press: () -> Unit, mark: String = "") {
  val colours = LocalColours.current
  Box(contentAlignment = Alignment.BottomCenter) {
    Press(glyph, says, press, tint = if (on) colours.accent else colours.ink, state = state)
    if (on && mark == "") Box(Modifier.padding(bottom = 5.dp).size(4.dp).background(colours.accent, CircleShape))
    if (mark != "") Text(mark, style = Type.number.copy(fontSize = 10.sp(), lineHeight = 10.sp()), color = colours.accent)
  }
}

/** The position, to drag: where it is dropped is where it plays on. */
@Composable
private fun Where(heard: Heard, song: Song) {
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
