package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.systemGestures
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.chorus.android.Heard
import org.chorus.android.said
import uniffi.chorus.Song
import uniffi.chorus.Sung
import uniffi.chorus.Trouble
import uniffi.chorus.Words

/** After a finger moved them, the words stay where it left them this long. */
private const val LEFT_ALONE = 4_000L

private sealed interface Read {
  data object Asking : Read
  data class Failed(val why: String) : Read
  data class Here(val words: Words?) : Read
}

/** Which line is sung at `position`: the last that began; -1 before the first, or without times. */
fun sung(lines: List<Sung>, position: Long): Int =
  lines.indexOfLast { line -> line.fromMs.let { it != null && it.toLong() <= position } }

/** The words with their lines `by` ms sooner, as the server will answer. */
fun sooner(words: Words, by: Long): Words {
  fun at(ms: ULong?): ULong? = ms?.let { (it.toLong() - by).coerceAtLeast(0).toULong() }
  return words.copy(
    lines = words.lines.map { it.copy(fromMs = at(it.fromMs), seekMs = at(it.seekMs)) },
    versions = words.versions.mapIndexed { i, v -> if (i == 0) v.copy(movedMs = v.movedMs + by) else v },
  )
}

/** What the listener says of the words is seen at once and sent in its order; what the server has comes back when it
 *  refuses. */
private class Said(var sure: Words?) {
  val turn = Mutex()
  val last = AtomicInteger()
}

/** The song's words: the line being sung stays in sight, and a tap on a line goes there. */
@Composable
fun WordsScreen(heard: Heard, song: Song, sheet: Sheet) {
  val model = LocalModel.current
  val core = model.core
  val colours = LocalColours.current
  val menus = LocalMenus.current
  var read by remember(song.id) { mutableStateOf<Read>(Read.Asking) }
  var tries by remember(song.id) { mutableIntStateOf(0) }
  val told = remember(song.id) { Said(null) }
  // Moving the lines is rarely needed: out of sight until it is asked for.
  var timing by remember(song.id) { mutableStateOf(false) }
  fun say(words: Words, version: String, moved: Long, first: Boolean) {
    val shown = words.versions.firstOrNull()
    if (shown?.id == version) read = Read.Here(sooner(words, moved - shown.movedMs))
    val mine = told.last.incrementAndGet()
    model.attempt {
      try {
        told.turn.withLock { core.sayWords(song.id, version, moved, first)?.let { told.sure = it } }
      } finally {
        // A press meanwhile has said something newer.
        if (told.last.get() == mine) read = Read.Here(told.sure)
      }
    }
  }
  LaunchedEffect(song.id, tries) {
    read = Read.Asking
    read = try {
      Read.Here(core.words(song.id).also { told.sure = it })
    } catch (e: Trouble) {
      Read.Failed(e.said())
    }
  }
  Column(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { } }.pullsAtSides(sheet).pulls(sheet).pushes(sheet).systemBarsPadding()) {
    // Tall enough to take hold of: the words under it are seldom at their top.
    Row(Modifier.heightIn(min = 64.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
      Press(Glyph.DOWN, "Close the lyrics", { sheet.go(false) })
      Column(Modifier.weight(1f)) {
        Text(song.title, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(song.artist, style = Type.small, color = colours.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
      }
      Press(if (heard.player.playing) Glyph.PAUSE else Glyph.PLAY, if (heard.player.playing) "Pause" else "Play", core::toggle, fill = true)
      val words = (read as? Read.Here)?.words?.takeIf { !it.instrumental }
      val more = words?.let { wordChoices(it, menus, { timing = true }) { version, moved, first -> say(it, version, moved, first) } }.orEmpty()
      if (more.isNotEmpty()) Press(Glyph.MORE, "More about the lyrics", { menus.open("Lyrics", song.title, song.cover, more) })
    }
    BackHandler(timing && sheet.open) { timing = false }
    when (val r = read) {
      Read.Asking -> Instead("Looking for the words…")
      is Read.Failed -> Message("No lyrics now", r.why, "Try again") { tries++ }
      is Read.Here -> when {
        r.words == null -> Instead("No lyrics found for this song.")
        r.words.instrumental -> Instead("Instrumental.")
        else -> {
          if (timing) Timing(r.words, { timing = false }) { version, moved, first -> say(r.words, version, moved, first) }
          Lines(heard, r.words)
        }
      }
    }
  }
}

@Composable
private fun Instead(text: String) {
  Box(Modifier.fillMaxSize().padding(32.dp), Alignment.Center) { Text(text, color = LocalColours.current.soft) }
}

/** A finger on the words so far. `edge`: it came down where the system's back gesture begins; `flung`: it stopped words
 *  that a finger had set going; `taken`: something else has the touch, as the system does when it turns out to go back. */
data class Touch(val moved: Float, val lasted: Long, val fingers: Int = 1, val edge: Boolean = false, val flung: Boolean = false, val taken: Boolean = false)

/** Whether that is still a tap: only a tap goes to a line, a swipe never does. */
fun Touch.taps(slop: Float, long: Long): Boolean = !edge && !flung && !taken && fingers == 1 && moved <= slop && lasted <= long

/**
 * A tap on a row of `list`, also while it glides to the line being sung: the list takes such a touch for
 * "stop" and its rows never hear of it. `flung`: a finger set it going, and touching it only stops it.
 */
@Composable
private fun Modifier.taps(list: LazyListState, flung: () -> Boolean, tap: (Int) -> Unit): Modifier {
  val edges = WindowInsets.systemGestures
  val towards = LocalLayoutDirection.current
  val onTap by rememberUpdatedState(tap)
  val wasFlung by rememberUpdatedState(flung)
  return pointerInput(list, edges, towards) {
    awaitEachGesture {
      val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
      val x = down.position.x
      val edge = x < edges.getLeft(this, towards) || x > size.width - edges.getRight(this, towards)
      val stopped = wasFlung()
      while (true) {
        val event = awaitPointerEvent(PointerEventPass.Initial)
        val change = event.changes.firstOrNull { it.id == down.id } ?: break
        // A touch the system takes back ends like one that is lifted, but consumed.
        val touch = Touch((change.position - down.position).getDistance(), change.uptimeMillis - down.uptimeMillis, event.changes.size, edge, stopped, change.isConsumed)
        if (!touch.taps(viewConfiguration.touchSlop, viewConfiguration.longPressTimeoutMillis)) break
        if (change.pressed) continue
        val y = change.position.y + list.layoutInfo.viewportStartOffset
        list.layoutInfo.visibleItemsInfo.firstOrNull { y >= it.offset && y < it.offset + it.size }?.let { onTap(it.index) }
        break
      }
    }
  }
}

/** How strongly the lines show that aren't being sung: readable, those behind a little less. */
private const val TO_COME = 0.62f
private const val SUNG = 0.48f

/** The line being sung. The words are drawn again only when it is another one, not as time passes. */
@Composable
private fun sungNow(heard: Heard, lines: List<Sung>): Int {
  var on by remember(lines) { mutableIntStateOf(sung(lines, heard.position())) }
  LaunchedEffect(heard, lines) {
    while (true) {
      on = sung(lines, heard.position())
      if (!heard.player.playing) break
      delay(100)
    }
  }
  return on
}

@Composable
private fun Lines(heard: Heard, words: Words) {
  val lines = words.lines
  val core = LocalModel.current.core
  val colours = LocalColours.current
  val timed = lines.any { it.fromMs != null }
  val on = if (timed) sungNow(heard, lines) else -1
  // The song's own romanised version goes before a reading.
  val latin =
    if (words.latin.isNotEmpty()) words.latin
    else key(lines) { asked<List<String?>>(lines, emptyList()) { core.latin(lines.map { it.text }) } }
  val list = rememberLazyListState((on - 2).coerceAtLeast(0))
  // Somebody reads along: the screen stays on.
  val view = LocalView.current
  DisposableEffect(timed && heard.player.playing) {
    view.keepScreenOn = timed && heard.player.playing
    onDispose { view.keepScreenOn = false }
  }
  var held by remember { mutableStateOf(false) }
  LaunchedEffect(list) {
    list.interactionSource.interactions.collect { if (it is DragInteraction.Start) held = true }
  }
  LaunchedEffect(held, list.isScrollInProgress) {
    if (held && !list.isScrollInProgress) {
      delay(LEFT_ALONE)
      held = false
    }
  }
  LaunchedEffect(on, held) {
    if (on >= 0 && !held) list.animateScrollToItem(on, -list.layoutInfo.viewportSize.height / 3)
  }
  Column(Modifier.fillMaxSize()) {
    LazyColumn(Modifier.weight(1f).fillMaxWidth().taps(list, { held && list.isScrollInProgress }) { i -> lines.getOrNull(i)?.seekMs?.let(core::seek) }, list, PaddingValues(top = 16.dp, bottom = 160.dp)) {
      itemsIndexed(lines) { i, line ->
        val to = line.seekMs
        Text(
          line.text.ifEmpty { if (timed) "♪" else "" } + (latin.getOrNull(i)?.let { "\n$it" } ?: ""),
          Modifier
            .fillMaxWidth()
            .semantics {
              if (timed) selected = i == on
              if (to != null) onClick("Play from here") { core.seek(to); true }
            }
            .padding(horizontal = 24.dp, vertical = 9.dp),
          style = Type.heading.copy(fontSize = 24.sp, lineHeight = 30.sp),
          color = if (!timed || i == on) colours.ink else colours.ink.copy(alpha = if (i < on) SUNG else TO_COME),
        )
      }
    }
  }
}

/** The steps the lines are moved by. */
private const val STEP = 250L

/** "0.5 s sooner"; the lines of a positive offset come sooner. */
fun moved(ms: Long): String {
  if (ms == 0L) return "Timing"
  val seconds = java.math.BigDecimal.valueOf(kotlin.math.abs(ms), 3).stripTrailingZeros().toPlainString()
  return "$seconds s ${if (ms > 0) "sooner" else "later"}"
}

/** What can be done with the words: another version of them, and moving their lines. */
private fun wordChoices(words: Words, menus: MenuHost, timing: () -> Unit, say: (version: String, moved: Long, first: Boolean) -> Unit): List<Choice> = listOfNotNull(
  Choice(Glyph.LYRICS, "Other words…") {
    menus.pick("Which words", words.versions.map { it.name }, 0, { i -> words.versions[i].let { say(it.id, it.movedMs, true) } })
  }.takeIf { words.versions.size > 1 },
  Choice(Glyph.HISTORY, "Timing…", act = timing).takeIf { words.versions.isNotEmpty() && words.lines.any { it.fromMs != null } },
)

/** The lines a little sooner or later. */
@Composable
private fun Timing(words: Words, close: () -> Unit, say: (version: String, moved: Long, first: Boolean) -> Unit) {
  val shown = words.versions.firstOrNull() ?: return
  Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
    Press(Glyph.MINUS, "The lines come later", { say(shown.id, shown.movedMs - STEP, shown.chosen) })
    Quiet(moved(shown.movedMs)) { say(shown.id, 0, shown.chosen) }
    Press(Glyph.PLUS, "The lines come sooner", { say(shown.id, shown.movedMs + STEP, shown.chosen) })
    Spacer(Modifier.weight(1f))
    Press(Glyph.CLOSE, "Close the timing", close)
  }
}
