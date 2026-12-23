package org.chorus.android.ui

import androidx.compose.animation.core.animateDpAsState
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
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import sh.calvin.reorderable.ReorderableItem
import sh.calvin.reorderable.rememberReorderableLazyListState
import uniffi.chorus.Part
import uniffi.chorus.Place
import uniffi.chorus.Player
import uniffi.chorus.RadioSong
import uniffi.chorus.Setting
import uniffi.chorus.Trouble

/** What plays and comes next, or in its place what played before; what comes next is dragged by its handle, or taken out. */
@Composable
fun QueueScreen(player: Player, sheet: Sheet) {
  val model = LocalModel.current
  val core = model.core
  val haptics = LocalHapticFeedback.current
  val turn by model.queueTurn.collectAsStateWithLifecycle()
  var back by remember { mutableStateOf(false) }
  // The last one played first, and one played again at once only once.
  fun now() = core.queue().partition { it.part == Part.PLAYED }.let { (played, rest) -> queueLines(if (back) played.asReversed().filterIndexed { i, q -> i == 0 || q.song.id != played.asReversed()[i - 1].song.id } else rest) }
  var lines by remember { mutableStateOf(now()) }
  // A row under the finger stays: news waits until it is let go.
  var dragged by remember { mutableStateOf<String?>(null) }
  var read by remember { mutableIntStateOf(-1) }
  var shown by remember { mutableStateOf(false) }
  LaunchedEffect(turn, dragged == null, back) {
    if (dragged != null) return@LaunchedEffect
    // Just dropped: the core's word on it comes in a moment. If none does, its queue is the one that counts.
    if (read == turn && shown == back) delay(1_500)
    lines = withContext(Dispatchers.Default) { now() }
    shown = back
    read = turn
  }
  val radio = rememberRadio()
  val list = rememberLazyListState()
  val order = rememberReorderableLazyListState(list) { from, to ->
    val place = to.index.coerceAtLeast(firstPlace(lines))
    if (place < lines.size) {
      lines = lines.toMutableList().apply { add(place, removeAt(from.index)) }
      haptics.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
    }
  }
  Column(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { } }.pulls(sheet).systemBarsPadding()) {
    QueueHead(player, lines, back, sheet) { back = !back }
    if (shown && lines.isEmpty()) Soft("Nothing played before this song.")
    val past = if (shown) asked(turn, emptyList()) { model.core.pastQueues() } else emptyList()
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 24.dp)) {
      items(lines, { it.key }) { line ->
        when (line) {
          is QueueLine.Head -> if (!shown) ReorderableItem(order, line.key, enabled = false) {
            val on = radio.now
            if (line.part == Part.FROM && on != null) RadioHead(radio, on)
            else Text(
              when (line.part) {
                Part.PLAYED -> ""
                Part.NOW -> "Now playing"
                Part.NEXT -> "Next in the queue"
                Part.FROM -> "Next from ${player.from}"
              },
              Modifier.fillMaxWidth().padding(16.dp, 14.dp, 16.dp, 4.dp).semantics { heading() },
              style = Type.heading,
            )
          }
          is QueueLine.Row -> {
            ReorderableItem(order, line.key, enabled = line.toCome()) { lifted ->
              fun step(by: Int): (() -> Unit)? = stepped(lines, lines.indexOf(line), by)?.let { { core.arrange(it.what, it.beside, it.after) } }
              QueueRow(
                line, radio.now?.songs?.find { it.entry == line.queued.entry }, lifted, dragged == null, step(-1), step(1),
                Modifier.size(48.dp).draggableHandle(
                  onDragStarted = {
                    dragged = line.key
                    haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
                  },
                  onDragStopped = {
                    dropped(lines, lines.indexOfFirst { it.key == line.key })?.let { core.arrange(it.what, it.beside, it.after) }
                    dragged = null
                  },
                ),
              )
            }
          }
        }
      }
      if (read >= 0 && !shown && !back && lines.none { it.toCome() }) item("last") {
        Soft("Nothing is queued after this song. “Play next” and “Add to queue” are in the menu of every song, album and playlist.")
      }
      if (!shown && !back) item("on") { GoOn() }
      if (shown && past.isNotEmpty()) item("past") { Section("Earlier queues") }
      if (shown) items(past, { "past ${it.id}" }) { p ->
        Line(p.name, listOfNotNull(songs(p.songs.toInt()), p.song?.let { "at ${it.title}" }, ago(System.currentTimeMillis() - p.leftMs)).joinToString(" · "), { back = false; model.slowly { model.core.goBackTo(p.id) } }, lead = { Cover(p.song?.cover, p.name, 44.dp) })
      }
    }
  }
}

/** The way out, how much is to come, and the buttons for all of it. `back`: what played before is shown. */
@Composable
private fun QueueHead(player: Player, lines: List<QueueLine>, back: Boolean, sheet: Sheet, turn: () -> Unit) {
  val model = LocalModel.current
  val core = model.core
  val menus = LocalMenus.current
  val colours = LocalColours.current
  Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
    Press(Glyph.DOWN, "Close the queue", { sheet.go(false) })
    val toCome = lines.filter { it.toCome() }.map { (it as QueueLine.Row).queued.song }
    Column(Modifier.weight(1f)) {
      Text(if (back) "Played before" else "Queue", style = Type.heading)
      if (!back && toCome.isNotEmpty()) Text("${songs(toCome.size)} · ${lasting(toCome.sumOf { it.durationMs.toLong() })}", style = Type.small, color = colours.soft, maxLines = 1)
    }
    Press(if (back) Glyph.QUEUE else Glyph.HISTORY, if (back) "Next songs" else "Played before", turn)
    Press(Glyph.SHUFFLE, "Shuffle", core::shuffle, tint = if (player.shuffled) colours.accent else colours.ink, state = if (player.shuffled) "on" else "off")
    Press(if (player.playing) Glyph.PAUSE else Glyph.PLAY, if (player.playing) "Pause" else "Play", core::toggle, fill = true)
    Press(Glyph.MORE, "More about the queue", {
      val now = core.queue().filter { it.part != Part.PLAYED }
      menus.open("Queue", songs(now.size), null, listOfNotNull(
        Choice(Glyph.PLUS, "Save as a playlist", on = now.isNotEmpty()) { menus.ask(naming { name -> model.makePlaylist(name, Place.Picked(now.map { it.song.id })) }) },
        Choice(Glyph.TRASH, "Clear what I queued") { model.clearQueued() }.takeIf { now.any { it.part == Part.NEXT } },
      ))
    })
  }
}

/** One song of the queue. `placed`: what the radio says of it, if it chose it. `still`: no row is being dragged. `up` and `down`: a step that way, for who can't drag;
 *  `modifier`: what makes the handle one. */
@Composable
private fun QueueRow(line: QueueLine.Row, placed: RadioSong?, lifted: Boolean, still: Boolean, up: (() -> Unit)?, down: (() -> Unit)?, modifier: Modifier) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val colours = LocalColours.current
  val q = line.queued
  val moves = line.toCome()
  fun out() = model.unqueue(q.entry, q.song.title)
  val rests by rememberUpdatedState(still)
  val aside = { if (rests) out() }
  val menu = { menus.song(q.song, if (moves) listOf(Choice(Glyph.TRASH, "Remove from the queue", group = Group.LAST) { out() }) else emptyList()) }
  val rise by animateDpAsState(if (lifted) 6.dp else 0.dp, label = "rise")
  Surface(color = colours.panel, contentColor = colours.ink, shadowElevation = rise) {
    // Not switched off while a row is dragged: taking a touch reader away from around the handle ends the drag, and
    // the finger scrolls the list instead.
    Swiped(moves, aside, aside, Glyph.TRASH to Glyph.TRASH) { Line(
      q.song.title, listOfNotNull(q.song.artist, "New to you".takeIf { placed?.new == true }, placed?.why).joinToString(" · "), { model.jump(q.entry) },
      if (moves) Modifier.moves(up, down, "Remove from the queue" to ::out) else Modifier,
      // The radio's songs that may still change are softer than those that stay.
      strong = if (q.part == Part.NOW) colours.accent else if (placed?.fixed == false) colours.soft else null,
      onHold = menu,
      lead = { Cover(q.song.cover, q.song.album, 44.dp) },
    ) {
      // Beside the menu and the handle a narrow phone has no room for more.
      if (!moves) {
        From(q.song)
        Text(clock(q.song.durationMs.toLong()), style = Type.number, color = colours.soft)
      }
      Press(Glyph.MORE, "More about ${q.song.title}", menu, size = 20.dp, tint = colours.soft)
      if (moves) Box(modifier, Alignment.Center) { Drawn(Glyph.GRIP, "Drag to move ${q.song.title}", tint = colours.soft) }
    } }
  }
}

/** The switch at the queue's foot; not there while the server can't be asked. */
@Composable
private fun GoOn() {
  val model = LocalModel.current
  var on by remember { mutableStateOf<Boolean?>(null) }
  LaunchedEffect(Unit) { on = try { model.core.settings().goOn } catch (_: Trouble) { null } }
  Column(Modifier.padding(horizontal = GUTTER, vertical = 8.dp)) {
    on?.let { Toggle("Go on as a radio when the queue ends", "Songs near the last ones follow, and what you hear and skip steers them.", it) { to -> model.slowly { on = model.core.changeSetting(Setting.GoOn(to)).goOn } } }
  }
}
