package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import org.chorus.android.said
import uniffi.chorus.Place
import uniffi.chorus.Ranked
import uniffi.chorus.Statistics
import uniffi.chorus.Trouble

private val TIMES = listOf(7u to "Week", 30u to "Month", 365u to "Year", null to "All time")

/** One bar: the word under it (if any), what it stands for, and how much. */
data class Stave(val label: String, val tip: String, val n: Int)

/** The bars of a time, with a word under some of them. */
fun staves(s: Statistics): List<Stave> = s.overTime.map { p ->
  val day = LocalDate.parse(p.start)
  fun say(pattern: String) = day.format(DateTimeFormatter.ofPattern(pattern, Locale.ENGLISH))
  val label = when {
    s.monthly -> if (day.monthValue == 1) "${day.year}" else ""
    s.overTime.size <= 7 -> say("EEE")
    day.dayOfWeek == DayOfWeek.MONDAY -> say("d MMM")
    else -> ""
  }
  Stave(label, if (s.monthly) say("MMMM yyyy") else say("EEEE d MMMM"), p.listens.toInt())
}

private fun counted(n: Int, what: String) = if (n == 1) "1 $what" else "$n ${what}s"

/** This many words fit side by side under a chart, on a narrow phone. */
private const val LABELS = 9

/** The bars whose word is shown: each has room for it, up to the next one or the edge. */
fun marked(bars: List<Stave>): List<Int> {
  val room = bars.size.toFloat() / LABELS
  val marks = mutableListOf<Int>()
  for ((i, bar) in bars.withIndex()) if (bar.label != "" && bars.size - i >= room && (marks.isEmpty() || i - marks.last() >= room)) marks += i
  return marks
}

/** A bar chart. A tap on a bar says what it is; so does a screen reader. */
@Composable
fun Bars(bars: List<Stave>, height: Dp, what: String) {
  val colours = LocalColours.current
  val top = maxOf(1, bars.maxOfOrNull { it.n } ?: 0)
  var chosen by remember(bars) { mutableStateOf<Int?>(null) }
  Column {
    Row(Modifier.fillMaxWidth().height(height), Arrangement.spacedBy(2.dp)) {
      bars.forEachIndexed { i, bar ->
        Box(
          Modifier
            .weight(1f)
            .fillMaxHeight()
            .clickable(remember { MutableInteractionSource() }, null) { chosen = if (chosen == i) null else i }
            .semantics { contentDescription = "${bar.tip}: ${counted(bar.n, what)}" },
          Alignment.BottomCenter,
        ) {
          if (bar.n > 0) Box(
            Modifier
              .fillMaxWidth()
              .fillMaxHeight((bar.n.toFloat() / top).coerceAtLeast(0.02f))
              .background(if (chosen == null || chosen == i) colours.accent else colours.rest, RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp)),
          )
        }
      }
    }
    Box(Modifier.fillMaxWidth().height(1.dp).background(colours.line))
    val told = chosen?.let { bars.getOrNull(it) }
    if (told != null) {
      Text("${told.tip}: ${counted(told.n, what)}", Modifier.padding(top = 4.dp), style = Type.number)
    } else if (bars.all { it.label != "" }) {
      Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.spacedBy(2.dp)) {
        for (bar in bars) Box(Modifier.weight(1f), Alignment.Center) { Text(bar.label, style = Type.number, color = colours.soft, maxLines = 1) }
      }
    } else {
      // Few of many bars have a word: each gets the room up to the next one.
      Row(Modifier.fillMaxWidth().padding(top = 4.dp)) {
        val marks = marked(bars)
        if (marks.isEmpty()) Text("", style = Type.number)
        marks.firstOrNull()?.takeIf { it > 0 }?.let { Box(Modifier.weight(it.toFloat())) }
        marks.forEachIndexed { k, at ->
          val room = (marks.getOrNull(k + 1) ?: bars.size) - at
          Text(bars[at].label, Modifier.weight(room.toFloat()), style = Type.number, color = colours.soft, maxLines = 1, overflow = TextOverflow.Clip)
        }
      }
    }
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun StatisticsView() {
  val model = LocalModel.current
  var time by rememberSaveable { mutableIntStateOf(1) }
  var again by remember { mutableIntStateOf(0) }
  var families by rememberSaveable { mutableStateOf(false) }
  // Another time starts from what was said of it last, or empty: never from another time's numbers.
  var sum by remember(time) { mutableStateOf(model.answers.of<Statistics>("statistics $time $families")) }
  var problem by remember(time) { mutableStateOf<String?>(null) }
  LaunchedEffect(time, families, again) {
    try {
      problem = null
      val got = model.core.statistics(TIMES[time].first, utcOffset(), families)
      sum = got
      model.answers.keep("statistics $time $families", got)
    } catch (e: Trouble) {
      sum = model.answers.of("statistics $time $families")
      problem = e.said()
      // The switch is among the numbers: without any it couldn't be put back.
      if (sum == null && model.answers.of<Statistics>("statistics $time ${!families}") != null) families = !families
    }
  }
  Column(Modifier.fillMaxSize()) {
    Chips(TIMES.map { it.second }, time) { time = it }
    val why = problem
    val s = sum ?: return@Column if (why == null) Soft("Adding it up…") else Message("The statistics aren’t here", why, "Try again") { again++ }
    if (why != null) Earlier(why) { again++ }
    if (s.listens.toLong() == 0L) return@Column Message("Nothing was played then", "Choose a longer time, or play something.", null) {}
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 20.dp)) {
      FlowRow(Modifier.padding(GUTTER), Arrangement.spacedBy(24.dp), Arrangement.spacedBy(12.dp)) {
        for ((what, n) in listOf("Listens" to "${s.listens}", "Time" to s.heard, "Different songs" to "${s.songs}", "Different artists" to "${s.artists}", "Skipped early" to "${s.skipped}")) {
          Column(Modifier.semantics(mergeDescendants = true) {}) {
            Text(what, style = Type.small, color = LocalColours.current.soft)
            Text(n, style = Type.heading.copy(fontFeatureSettings = "tnum"))
          }
        }
      }
      Section(if (s.monthly) "Month by month" else "Day by day")
      Box(Modifier.padding(horizontal = GUTTER)) { Bars(remember(s) { staves(s) }, 130.dp, "listen") }
      Section("Time of day")
      Box(Modifier.padding(horizontal = GUTTER)) {
        Bars(remember(s) { s.byHour.mapIndexed { h, n -> Stave(if (h % 6 == 0) "$h:00" else "", "$h:00 to ${h + 1}:00", n.toInt()) } }, 130.dp, "listen")
      }
      Top("Artists", s.topArtists, round = true) {
        Box(Modifier.padding(horizontal = GUTTER)) { Toggle("Bands with the same members together", "", families) { families = it } }
      }
      Top("Albums", s.topAlbums)
      Top("Songs", s.topSongs)
      if (s.mostSkipped.isNotEmpty()) Top("Skipped the most", s.mostSkipped, times = "skip")
    }
  }
}

@Composable
internal fun Top(title: String, rows: List<Ranked>, round: Boolean = false, times: String = "play", over: @Composable () -> Unit = {}) {
  Section(title)
  over()
  if (rows.isEmpty()) Text("Nothing yet.", Modifier.padding(horizontal = GUTTER), color = LocalColours.current.soft)
  Ranks(rows, round, times)
}

/** What was played most, a line each, as long as its share of the first. */
@Composable
internal fun Ranks(rows: List<Ranked>, round: Boolean = false, times: String = "play") {
  val model = LocalModel.current
  val nav = LocalNav.current
  val colours = LocalColours.current
  val most = rows.firstOrNull()?.plays?.toFloat() ?: 1f
  for (row in rows) {
    val open = {
      when (val place = row.place) {
        null -> model.said.value = "${row.name} isn’t in your library."
        is Place.Song -> model.play(place, null, false)
        else -> nav.open(place)
      }
    }
    val place = row.place?.takeIf { it.pickable() }
    val line = @Composable { tap: (() -> Unit), hold: (() -> Unit)? ->
      Line(row.name, row.by, tap, onHold = hold, lead = { Cover(row.cover, row.name, 46.dp, round = round) }) {
        Text("${row.plays} $times${if (row.plays.toLong() == 1L) "" else "s"}", Modifier.padding(end = if (place == null) 12.dp else 0.dp), style = Type.number, color = colours.soft)
        if (place != null) MoreOf(place, row.name)
      }
    }
    Column {
      if (place == null) line(open, null)
      else Picked(place) { mark, tap, hold -> Box(mark) { line(tap(open), hold) } }
      Box(Modifier.padding(horizontal = GUTTER).fillMaxWidth(row.plays.toFloat() / most).height(2.dp).clip(RoundedCornerShape(1.dp)).background(colours.accent))
    }
  }
}
