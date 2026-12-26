package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.chorus.android.Model
import org.chorus.android.Past
import org.chorus.android.note
import org.chorus.android.said
import uniffi.chorus.Beside
import uniffi.chorus.Listen
import uniffi.chorus.Place
import uniffi.chorus.PlayedTimes
import uniffi.chorus.Song
import uniffi.chorus.Sounding
import uniffi.chorus.Trouble

private val VIEWS = listOf("Played", "Statistics", "Your year", "Loved and rated", "What it learned", "Your map")
/** What was learned from the plays, and who was turned away. */
internal const val LEARNED = 4
private const val MAP = 5
/** As they stand on the page. */
private val ORDER = listOf(0, 1, MAP, 2, 3, LEARNED)
/** Older listens are asked for when this many rows are left. */
private const val AHEAD = 25
/** The history is asked once the typing rests. */
private const val TYPING_MS = 300L

/** "Today", "Yesterday", "Monday 14 December". */
fun dayName(day: LocalDate, today: LocalDate): String = when {
  day == today -> "Today"
  day == today.minusDays(1) -> "Yesterday"
  day.year == today.year -> day.format(DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.ENGLISH))
  else -> day.format(DateTimeFormatter.ofPattern("d MMMM yyyy", Locale.ENGLISH))
}

/** "Played 23 times, first on 4 May 2019, last yesterday". */
fun playedLine(times: PlayedTimes, today: LocalDate, zone: ZoneId): String {
  val on = { ms: Long ->
    val day = Instant.ofEpochMilli(ms).atZone(zone).toLocalDate()
    when {
      day == today -> "today"
      day == today.minusDays(1) -> "yesterday"
      else -> "on " + day.format(DateTimeFormatter.ofPattern(if (day.year == today.year) "d MMMM" else "d MMMM yyyy", Locale.ENGLISH))
    }
  }
  if (times.plays == 0u) return "Not played yet"
  val (first, last) = on(times.firstMs) to on(times.lastMs)
  return when {
    times.plays == 1u -> "Played once, $first"
    first == last -> "Played ${thousands(times.plays)} times, all $first"
    else -> "Played ${thousands(times.plays)} times, first $first, last $last"
  }
}

private fun thousands(n: UInt): String = String.format(Locale.ENGLISH, "%,d", n.toLong())

/** How often this song or artist was played. Its line is there from the start, so nothing moves when the server has said it. */
@Composable
fun PlayedOften(place: Place) {
  val model = LocalModel.current
  val times = asked<PlayedTimes?>(place, null, "played ${Screen.Open(place).text()}") { model.core.played(place) }
  Text(times?.let { playedLine(it, LocalDate.now(), ZoneId.systemDefault()) }.orEmpty(), style = Type.small, color = LocalColours.current.soft)
}

/** What was played, and what it adds up to. */
@Composable
fun HistoryScreen() {
  val nav = LocalNav.current
  val view = nav.past
  Column(Modifier.fillMaxSize()) {
    Text("History", Modifier.padding(GUTTER, 14.dp, GUTTER, 4.dp).semantics { heading() }, style = Type.title)
    Chips(ORDER.map { VIEWS[it] }, ORDER.indexOf(view), Modifier.padding(vertical = 8.dp)) { nav.past = ORDER[it] }
    when (view) {
      0 -> Played()
      1 -> StatisticsView()
      2 -> RecapView()
      LEARNED -> LearnedView()
      MAP -> MapView()
      else -> MyChanges()
    }
  }
}

@Composable
private fun Played() {
  val model = LocalModel.current
  val nav = LocalNav.current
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
  var words by rememberSaveable { mutableStateOf("") }
  LaunchedEffect(nav.seek) {
    nav.seek?.let { words = it }
    nav.seek = null
  }
  val seeking = words.isNotBlank()
  // Found before: there at once, and asked for again.
  val keep = "history ${words.trim()}"
  var found by remember(words) { mutableStateOf(model.answers.of<Past>(keep) ?: Past()) }
  LaunchedEffect(words) {
    if (!seeking) return@LaunchedEffect
    delay(TYPING_MS)
    found = found.under(model.seekPast(words, Past())).also { model.answers.keep(keep, it) }
  }
  LaunchedEffect(words) {
    model.saidOf.collect { now -> found = found.copy(listens = found.listens.map(now)).also { if (seeking) model.answers.keep(keep, it) } }
  }
  val forgotten by model.forgotten.collectAsStateWithLifecycle()
  val shown = if (seeking) found.copy(listens = found.listens.filter { it.id !in forgotten }) else past
  val problem = past.problem
  when {
    seeking -> Unit
    !past.read -> Box(Modifier.fillMaxSize(), Alignment.Center) { Text("Reading your history…", color = LocalColours.current.soft) }
    past.listens.isEmpty() && problem != null -> Message("Your history isn’t here", problem, "Try again") { scope.launch { model.readPast() } }
    past.listens.isEmpty() -> Message("Nothing played yet", "Songs you play show up here.", "Search for a song") { nav.tab(Screen.Search) }
  }
  // One place for both lists: the field one types in stays.
  if (seeking || past.listens.isNotEmpty()) {
    Rows(shown, if (seeking) null else now, if (seeking) emptyList() else heard.player.beside, words, { words = it }) {
      if (seeking) found = model.seekPast(words, found).also { model.answers.keep(keep, it) } else model.readOlder()
    }
  }
}

@Composable
private fun Rows(past: Past, now: Sounding?, beside: List<Beside>, words: String, type: (String) -> Unit, older: suspend () -> Unit) {
  val model = LocalModel.current
  val scope = rememberCoroutineScope()
  val state = rememberPlace()
  ToTop { state.animateScrollToItem(0) }
  val menus = LocalMenus.current
  val zone = remember { ZoneId.systemDefault() }
  val days = remember(past.listens) { past.listens.groupBy { Instant.ofEpochMilli(it.atMs).atZone(zone).toLocalDate() }.toList() }
  val near by remember { derivedStateOf { state.layoutInfo.run { (visibleItemsInfo.lastOrNull()?.index ?: 0) >= totalItemsCount - AHEAD } } }
  LaunchedEffect(near, past.listens.size, words) { if (near && past.read && !past.end && past.problem == null) older() }
  LazyColumn(Modifier.fillMaxSize().keyboardAway(), state, PaddingValues(bottom = 20.dp)) {
    item("find") { Find(words, "Find in your history", type = type) }
    if (words.isNotBlank() && past.listens.isEmpty() && past.problem == null) item("none") {
      Soft(if (past.read) "Nothing you played has those words." else "Looking…")
    }
    // An app of another API says itself what it plays, live; `now` is what was last reported.
    items(beside, { "app ${it.device}" }) { a ->
      Section(if (a.playing) "Playing now on ${a.name}" else "Paused on ${a.name}")
      Line(a.title, a.artist, { menus.app(a, model) }, lead = { Cover(a.song?.cover, a.song?.album ?: a.title, 46.dp) }) { a.song?.let { From(it) }; Spacer(Modifier.width(4.dp)) }
    }
    if (now != null && beside.isEmpty()) item("now") {
      Section(now.on?.let { "Playing now on $it" } ?: "Playing now")
      val song = now.song
      Line(now.title, now.artist, song?.let { { menus.song(it) } }, lead = { Cover(song?.cover, song?.album ?: now.title, 46.dp) }) {
        if (song != null) {
          From(song)
          Press(Glyph.MORE, "More about ${song.title}", { menus.song(song) }, size = 20.dp, tint = LocalColours.current.soft)
        }
      }
    }
    for ((day, listens) in days) {
      item(day.toString()) { Section(dayName(day, LocalDate.now(zone))) }
      items(listens, { it.id }, { "listen" }) { Listened(it) }
    }
    if (past.problem != null) item("problem") {
      Column(Modifier.padding(GUTTER), Arrangement.spacedBy(8.dp)) {
        Text(past.problem, color = LocalColours.current.soft)
        Quiet("Try again") { scope.launch { older() } }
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
    val forget = Choice(Glyph.TRASH, "Delete this listen") {
      menus.ask(Question.Sure("Delete this listen?", "The services it was sent to are asked to delete it too.", "Delete") { model.forget(listen) })
    }
    if (song != null) menus.song(song, whichChoices(listen, song, model, menus) + forget)
    else menus.open(listen.title, listen.artist, null, listOf(Choice(Glyph.SEARCH, "Find and play this song") { model.play(listen) }) + whichChoices(listen, null, model, menus) + forget)
  }
  val row: @Composable (Modifier, () -> Unit, () -> Unit) -> Unit = { mark, tap, hold ->
    Line(
      listen.title,
      // What says something of this listen stands before the album, which is cut first.
      listOfNotNull(listen.artist, "best guess".takeIf { listen.guess }, listen.how, listen.late, listen.album.ifEmpty { null }).joinToString(" · "),
      tap,
      mark,
      onHold = hold,
      lead = { Cover(song?.cover, listen.album.ifEmpty { listen.title }, 46.dp) },
    ) {
      Text(time, style = Type.number, color = colours.soft)
      Press(Glyph.MORE, "More about ${listen.title}", menu, size = 20.dp, tint = colours.soft)
    }
  }
  // One without a place here can't be picked: held, it opens its menu.
  if (song == null) row(Modifier, { model.play(listen) }, menu)
  else Picked(Place.Song(song.id)) { mark, tap, hold -> row(mark, tap { model.play(listen) }, hold) }
}

/** Which song a listen was, for a person to say. */
private fun whichChoices(listen: Listen, song: Song?, model: Model, menus: MenuHost): List<Choice> {
  val named = listOf(listen.title, listen.artist).filter { it != "" }
  return listOfNotNull(
    song?.takeIf { listen.guess }?.let { Choice(Glyph.CHECK, "This is the right song", note = "It is only the best guess until you say so.") { model.slowly { model.listenIs(listen, it.title, model.core.choosable(it.id)) } } },
    Choice(Glyph.SONGS, if (song == null) "Choose the song…" else "It was another song…") {
      menus.ask(Question.Song("You played ${named.joinToString(" by ")}", named.joinToString(" ")) { title, play -> model.listenIs(listen, title, play) })
    },
    song?.let { Choice(Glyph.CLOSE, "Not this song", note = "It stays in your history, without a song.") { model.slowly { model.listenIsNot(listen) } } },
  )
}
