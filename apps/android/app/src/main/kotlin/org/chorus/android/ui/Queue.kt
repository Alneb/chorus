package org.chorus.android.ui

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import sh.calvin.reorderable.ReorderableItem
import sh.calvin.reorderable.rememberReorderableLazyListState
import uniffi.chorus.Again
import uniffi.chorus.Part
import uniffi.chorus.PastQueue
import uniffi.chorus.Place
import uniffi.chorus.PlayedBefore
import uniffi.chorus.Player
import uniffi.chorus.RadioSong
import uniffi.chorus.Setting
import uniffi.chorus.Trouble

/** What plays and comes next, which is dragged by its handle, or taken out. What played before lies above it, once it is asked for. */
@Composable
fun QueueScreen(player: Player, sheet: Sheet) {
  val model = LocalModel.current
  val core = model.core
  val haptics = LocalHapticFeedback.current
  val turn by model.queueTurn.collectAsStateWithLifecycle()
  fun now() = queueLines(core.queue())
  var lines by remember { mutableStateOf(now()) }
  // There with the first frame: the list would keep what stood on top, and its button come in over that, unseen.
  var played by remember { mutableStateOf(core.queuePlayed().asReversed()) }
  var showing by rememberSaveable { mutableStateOf(false) }
  // A row under the finger stays: news waits until it is let go.
  var dragged by remember { mutableStateOf<String?>(null) }
  var read by remember { mutableIntStateOf(-1) }
  LaunchedEffect(turn, dragged == null) {
    if (dragged != null) return@LaunchedEffect
    // Just dropped: the core's word on it comes in a moment. If none does, its queue is the one that counts.
    if (read == turn) delay(1_500)
    val (next, before) = withContext(Dispatchers.Default) { now() to core.queuePlayed().asReversed() }
    lines = next
    played = before
    read = turn
  }
  val radio = rememberRadio()
  val list = rememberLazyListState()
  // The last ones are seen at once, the others by scrolling up.
  LaunchedEffect(showing) { list.scrollToItem(if (showing) (played.size - 3).coerceAtLeast(0) else 0) }
  // The first song has ended while the queue is looked at.
  LaunchedEffect(played.isEmpty()) { if (list.firstVisibleItemIndex <= 1) list.scrollToItem(0) }
  // The rows over the queue's own.
  val above = if (played.isEmpty()) 0 else 1 + if (showing) played.size else 0
  val order = rememberReorderableLazyListState(list) { from, to ->
    val place = (to.index - above).coerceAtLeast(firstPlace(lines))
    if (place < lines.size) {
      lines = lines.toMutableList().apply { add(place, removeAt(from.index - above)) }
      haptics.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
    }
  }
  Column(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { } }.pulls(sheet).systemBarsPadding()) {
    QueueHead(player, lines, sheet)
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 24.dp)) {
      if (showing) itemsIndexed(played, { i, _ -> "before $i" }) { _, p -> Before(p) }
      if (played.isNotEmpty()) item("show") {
        val soft = LocalColours.current.soft
        val says = if (showing) "Hide previous songs" else "Show ${played.size} previous ${if (played.size == 1) "song" else "songs"}"
        Row(
          Modifier.clickable(role = Role.Button) { showing = !showing }.semantics { contentDescription = says }.heightIn(min = 40.dp).padding(horizontal = GUTTER),
          Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
        ) {
          Drawn(if (showing) Glyph.DOWN else Glyph.UP, null, size = 12.dp, tint = soft)
          Text(if (showing) "Hide" else "${played.size} previous", style = Type.small, color = soft)
        }
      }
      items(lines, { it.key }) { line ->
        when (line) {
          is QueueLine.Head -> ReorderableItem(order, line.key, enabled = false) {
            val on = radio.now
            if (line.part == Part.FROM && on != null) RadioHead(radio, on)
            else Text(
              when (line.part) {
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
              fun step(by: Int): (() -> Unit)? = stepped(lines, lines.indexOf(line), by)?.let { { model.arrange(it, around(lines, lines.indexOf(line))) } }
              QueueRow(
                line, radio.now?.songs?.find { it.entry == line.queued.entry }, lifted, dragged == null, step(-1), step(1),
                Modifier.size(48.dp).draggableHandle(
                  onDragStarted = {
                    dragged = line.key
                    haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
                  },
                  onDragStopped = {
                    val at = lines.indexOfFirst { it.key == line.key }
                    dropped(lines, at)?.let {
                      // What was put here stays on the screen until the core tells of it: its queue of this moment doesn't have it yet.
                      read = turn
                      model.arrange(it, around(lines, at))
                    }
                    dragged = null
                  },
                ),
              )
            }
          }
        }
      }
      if (read >= 0 && lines.none { it.toCome() }) item("last") {
        Soft("Nothing is queued after this song.")
      }
      // A radio and a queue that repeats have no end.
      if (radio.now == null && player.again == Again.OFF) item("on") { GoOn() }
    }
  }
}

/** The way out, how much is to come, and the buttons for all of it. */
@Composable
private fun QueueHead(player: Player, lines: List<QueueLine>, sheet: Sheet) {
  val model = LocalModel.current
  val core = model.core
  val menus = LocalMenus.current
  val colours = LocalColours.current
  Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
    Press(Glyph.DOWN, "Close the queue", { sheet.go(false) })
    val toCome = remember(lines) { lines.filter { it.toCome() }.map { (it as QueueLine.Row).queued.song } }
    Column(Modifier.weight(1f)) {
      Text("Queue", style = Type.heading)
      if (toCome.isNotEmpty()) Text("${songs(toCome.size)} · ${lasting(toCome.sumOf { it.durationMs.toLong() })}", style = Type.small, color = colours.soft, maxLines = 1)
    }
    Press(Glyph.SHUFFLE, "Shuffle", core::shuffle, tint = if (player.shuffled) colours.accent else colours.ink, state = if (player.shuffled) "on" else "off")
    Press(if (player.playing) Glyph.PAUSE else Glyph.PLAY, if (player.playing) "Pause" else "Play", core::toggle, fill = true)
    Press(Glyph.MORE, "More about the queue", {
      val now = core.queue()
      menus.open("Queue", songs(now.size), null, listOfNotNull(
        Choice(Glyph.PLUS, "Save as a playlist", on = now.isNotEmpty()) { menus.ask(naming { name -> model.makePlaylist(name, Place.Picked(now.map { it.song.id })) }) },
        Choice(Glyph.TRASH, "Clear what I queued") { model.clearQueued() }.takeIf { now.any { it.part == Part.NEXT } },
        Choice(Glyph.HISTORY, "Earlier queues…") { model.slowly { menus.earlier(core.pastQueues(), model) } },
      ))
    })
  }
}

/** A song that played before this one: a tap goes back to it, and what followed it comes again. */
@Composable
private fun Before(p: PlayedBefore) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val menu = { menus.song(p.song, emptyList(), "") }
  Line(p.song.title, p.song.artist, { model.jump(p.entry) }, strong = LocalColours.current.soft, onHold = menu, lead = { Cover(p.song.cover, p.song.album, 44.dp) }) {
    Press(Glyph.MORE, "More about ${p.song.title}", menu, size = 20.dp, tint = LocalColours.current.soft)
  }
}

/** The queues left by starting something else: one goes on with the song it was at. */
private fun MenuHost.earlier(all: List<PastQueue>, model: Model) = open("Earlier queues", if (all.isEmpty()) "None yet" else "", null, all.map { q ->
  val under = listOf(songs(q.songs.toInt()), ago(System.currentTimeMillis() - q.leftMs)).joinToString(", ")
  Choice(Glyph.QUEUE, "${q.name} · $under") { model.slowly { model.core.goBackTo(q.id) } }
})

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
  // In its menu only: said on every row it crowded the list.
  val says = listOfNotNull("new to you".takeIf { placed?.new == true }, placed?.why).joinToString(", ")
  val menu = { menus.song(q.song, if (moves) listOf(Choice(Glyph.TRASH, "Remove from the queue", group = Group.LAST) { out() }) else emptyList(), says) }
  val rise by animateDpAsState(if (lifted) 6.dp else 0.dp, label = "rise")
  Surface(color = colours.panel, contentColor = colours.ink, shadowElevation = rise) {
    // Not switched off while a row is dragged: taking a touch reader away from around the handle ends the drag, and
    // the finger scrolls the list instead.
    Swiped(moves, aside, aside, Glyph.TRASH to Glyph.TRASH) { Line(
      q.song.title, q.song.artist, { model.jump(q.entry) },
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
    on?.let { Toggle("Go on as a radio when the queue ends", "With songs near the last ones", it) { to -> model.slowly { on = model.core.changeSetting(Setting.GoOn(to)).goOn } } }
  }
}
