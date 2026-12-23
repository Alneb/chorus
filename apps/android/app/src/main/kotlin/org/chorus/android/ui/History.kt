package org.chorus.android.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.launch
import org.chorus.android.Past
import org.chorus.android.note
import org.chorus.android.said
import uniffi.chorus.Listen
import uniffi.chorus.Beside
import uniffi.chorus.Sounding
import uniffi.chorus.Trouble

private val VIEWS = listOf("Played", "Statistics", "Your year", "Loved and rated")
/** Older listens are asked for when this many rows are left. */
private const val AHEAD = 25

/** "Today", "Yesterday", "Monday 14 December". */
fun dayName(day: LocalDate, today: LocalDate): String = when {
  day == today -> "Today"
  day == today.minusDays(1) -> "Yesterday"
  day.year == today.year -> day.format(DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.ENGLISH))
  else -> day.format(DateTimeFormatter.ofPattern("d MMMM yyyy", Locale.ENGLISH))
}

/** What was played, and what it adds up to. */
@Composable
fun HistoryScreen() {
  val nav = LocalNav.current
  val view = nav.past
  Column(Modifier.fillMaxSize()) {
    Text("History", Modifier.padding(GUTTER, 14.dp, GUTTER, 4.dp), style = Type.title)
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = GUTTER, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
      VIEWS.forEachIndexed { i, says -> Quiet(says, on = i == view) { nav.past = i } }
    }
    when (view) {
      0 -> Played()
      1 -> StatisticsView()
      2 -> RecapView()
      else -> MyChanges()
    }
  }
}

@Composable
private fun Played() {
  val model = LocalModel.current
  val scope = rememberCoroutineScope()
  val past by model.past.collectAsStateWithLifecycle()
  val heard by model.player.collectAsStateWithLifecycle()
  val owner = LocalLifecycleOwner.current
  var now by remember { mutableStateOf<Sounding?>(null) }
  LaunchedEffect(heard.player.song?.id) {
    owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
      launch { model.readPast() }
      now = try {
        model.core.sounding()
      } catch (e: Trouble) {
        note("what plays now: ${e.said()}")
        null
      }
    }
  }
  val problem = past.problem
  when {
    !past.read -> Box(Modifier.fillMaxSize(), Alignment.Center) { Text("Reading your history…", color = LocalColours.current.soft) }
    past.listens.isEmpty() && problem != null -> Message("Your history isn't here", problem, "Try again") { scope.launch { model.readPast() } }
    past.listens.isEmpty() -> Message("Nothing played yet", "Songs you play show up here.", null) {}
    else -> Rows(past, now, heard.player.beside)
  }
}

@Composable
private fun Rows(past: Past, now: Sounding?, beside: List<Beside>) {
  val model = LocalModel.current
  val scope = rememberCoroutineScope()
  val state = rememberLazyListState()
  ToTop { state.animateScrollToItem(0) }
  val menus = LocalMenus.current
  val zone = remember { ZoneId.systemDefault() }
  val days = remember(past.listens) { past.listens.groupBy { Instant.ofEpochMilli(it.atMs).atZone(zone).toLocalDate() }.toList() }
  val near by remember { derivedStateOf { state.layoutInfo.run { (visibleItemsInfo.lastOrNull()?.index ?: 0) >= totalItemsCount - AHEAD } } }
  LaunchedEffect(near, past.listens.size) { if (near && !past.end && past.problem == null) model.readOlder() }
  LazyColumn(Modifier.fillMaxSize(), state, PaddingValues(bottom = 20.dp)) {
    // An app of another API says itself what it plays, live; `now` is what was last reported.
    items(beside, { "app ${it.device}" }) { a ->
      Section(if (a.playing) "Playing now on ${a.name}" else "Paused on ${a.name}")
      Line(a.title, a.artist, { menus.app(a, model) }, lead = { Cover(a.song?.cover, a.song?.album ?: a.title, 46.dp) }) { a.song?.let { From(it) } }
    }
    if (now != null && beside.isEmpty()) item("now") {
      Section(now.on?.let { "Playing now on $it" } ?: "Playing now")
      val song = now.song
      Line(now.title, now.artist, { if (song != null) menus.song(song) }, lead = { Cover(song?.cover, song?.album ?: now.title, 46.dp) }) { if (song != null) From(song) }
    }
    for ((day, listens) in days) {
      item(day.toString()) { Section(dayName(day, LocalDate.now(zone))) }
      items(listens, { it.id }) { Listened(it) }
    }
    if (past.problem != null) item("problem") {
      Column(Modifier.padding(GUTTER), Arrangement.spacedBy(8.dp)) {
        Text(past.problem, color = LocalColours.current.soft)
        Quiet("Try again") { scope.launch { model.readOlder() } }
      }
    }
  }
}

@Composable
private fun Listened(listen: Listen) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val colours = LocalColours.current
  val context = LocalContext.current
  val song = listen.song
  val time = remember(listen.atMs) { android.text.format.DateFormat.getTimeFormat(context).format(Date(listen.atMs)) }
  val menu = {
    val forget = Choice(Glyph.TRASH, "Take out of the history") {
      menus.ask(Question.Sure("Take this out of your history?", "The services it was sent to are asked to delete it too.", "Take out") { model.forget(listen) })
    }
    if (song != null) menus.song(song, listOf(forget))
    else menus.open(listen.title, listen.artist, null, listOf(Choice(Glyph.SEARCH, "Find and play this song") { model.play(listen) }, forget))
  }
  Line(
    listen.title,
    listOfNotNull(listen.artist, listen.album.ifEmpty { null }, "best guess".takeIf { listen.guess }, listen.how, listen.late).joinToString(" · "),
    { model.play(listen) },
    onHold = menu,
    lead = { Cover(song?.cover, listen.album.ifEmpty { listen.title }, 46.dp) },
  ) {
    Text(time, style = Type.number, color = colours.soft)
    Press(Glyph.MORE, "More about ${listen.title}", menu, size = 20.dp, tint = colours.soft)
  }
}
