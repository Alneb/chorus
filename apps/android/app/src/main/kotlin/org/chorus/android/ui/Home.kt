package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.TextStyle
import java.util.Locale
import kotlin.random.Random
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.chorus.Album
import uniffi.chorus.Home
import uniffi.chorus.Place
import uniffi.chorus.Week

/** This phone's clock, ahead of UTC. */
fun utcOffset(): Int = ZoneId.systemDefault().rules.getOffset(java.time.Instant.now()).totalSeconds / 60

/** "Monday evening". */
fun greeting(now: LocalDateTime): String {
  val part = when (now.hour) {
    in 0..4 -> "night"
    in 5..11 -> "morning"
    in 12..17 -> "afternoon"
    else -> "evening"
  }
  return "${now.dayOfWeek.getDisplayName(TextStyle.FULL, Locale.ENGLISH)} $part"
}

/** "8 months ago". */
fun ago(ms: Long): String {
  val days = ms / 86_400_000
  val (n, unit) = when {
    days >= 365 -> days / 365 to "year"
    days >= 30 -> days / 30 to "month"
    else -> days to "day"
  }
  return if (n < 1) "today" else if (n == 1L) "1 $unit ago" else "$n ${unit}s ago"
}

/** The library lists the rest. */
private const val HERE_SHOWN = 20

private fun plays(n: UInt): String = if (n == 1u) "1 play" else "$n plays"

/** Music to put on, one tap away. There with the first frame: it is read from memory. */
@Composable
fun HomeScreen() {
  val model = LocalModel.current
  val turn by model.turn.collectAsStateWithLifecycle()
  val lists by model.lists.collectAsStateWithLifecycle()
  val heard by model.player.collectAsStateWithLifecycle()
  val owner = LocalLifecycleOwner.current
  val seed = rememberSaveable { Random.nextLong() }
  fun read() = model.core.home(seed.toULong(), utcOffset())
  var home by remember { mutableStateOf(read()) }
  LaunchedEffect(turn) { home = withContext(Dispatchers.Default) { read() } }
  // Another song, or the app looked at again: something more was played.
  LaunchedEffect(heard.player.song?.id) {
    owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
      model.readHeard()
      home = withContext(Dispatchers.Default) { read() }
    }
  }
  if (lists.empty) return Column(Modifier.fillMaxSize()) {
    Bar()
    Empty()
  }
  Shelves(if (LocalAway.current) home.here() else home, lists.albums)
}

/** Of what the home page shows, what plays without the server. */
private fun Home.here() = copy(
  recent = recent.filter { it.here > 0u },
  month = month.filter { it.album.here > 0u },
  missed = missed.filter { it.album.here > 0u },
  newest = emptyList(),
  random = emptyList(),
)

@Composable
private fun Shelves(home: Home, albums: List<Album>) {
  val away = LocalAway.current
  val here = remember(albums, away) { if (away) albums.filter { it.here > 0u }.take(HERE_SHOWN) else emptyList() }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (_, tile) = tiles(maxWidth)
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 20.dp)) {
      item("head") { Greeting() }
      if (away) item("here") {
        Section("On this phone")
        if (here.isEmpty()) Text("No album yet. With a connection, open one and tap the arrow: it then plays anywhere.", Modifier.padding(horizontal = GUTTER), color = LocalColours.current.soft)
        else Shelf(here, tile)
      }
      if (home.recent.isNotEmpty()) item("recent") {
        Section("Back to these")
        Again(home.recent)
      }
      home.week?.let { week -> item("week") { YourWeek(week) } }
      if (home.month.isNotEmpty()) item("month") {
        Section("Most played this month")
        if (!away) MonthActs(home)
        val plays = home.month.associate { it.album.id to plays(it.plays) }
        Shelf(home.month.map { it.album }, tile) { plays[it.id].orEmpty() }
      }
      if (home.missed.isNotEmpty()) item("missed") {
        Section("Not heard for a while")
        val now = System.currentTimeMillis()
        val last = home.missed.associate { it.album.id to "last ${ago(now - it.lastMs)}" }
        Shelf(home.missed.map { it.album }, tile) { last[it.id].orEmpty() }
      }
      if (home.newest.isNotEmpty()) item("newest") {
        Section("Newly added")
        Shelf(home.newest, tile)
      }
      if (home.random.isNotEmpty()) item("random") {
        Section("Picked at random")
        Shelf(home.random, tile)
      }
    }
  }
}

@Composable
private fun Bar() {
  val nav = LocalNav.current
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = 4.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(remember { greeting(LocalDateTime.now()) }, Modifier.weight(1f), color = LocalColours.current.soft)
    Press(Glyph.HISTORY, "What you played", { nav.go(Screen.History) })
    Press(Glyph.SETTINGS, "Settings", { nav.go(Screen.Settings) })
  }
}

/** What played last, to go on with, or everything, shuffled. */
@Composable
private fun Greeting() {
  val model = LocalModel.current
  val lists by model.lists.collectAsStateWithLifecycle()
  val heard by model.player.collectAsStateWithLifecycle()
  val song = heard.player.song
  Column {
    Bar()
    Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(4.dp)) {
      Text(song?.title ?: "What shall we play?", style = Type.title, maxLines = 3, overflow = TextOverflow.Ellipsis)
      if (song != null) Text(listOf(song.artist, song.album).filter { it != "" }.joinToString(" · "), color = LocalColours.current.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
      Row(Modifier.padding(top = 12.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        // Without the server: what can be heard.
        val away = LocalAway.current
        val says = if (away) "Shuffle what is here" else "Shuffle everything"
        val everything = { model.core.play(if (away) Place.Here else Place.Songs, null, true) }
        if (song == null) {
          Fill(says, glyph = Glyph.SHUFFLE, enabled = lists.songs.any { !away || it.here }, onClick = everything)
        } else {
          val playing = heard.player.playing
          Fill(if (playing) "Pause" else "Carry on", glyph = if (playing) Glyph.PAUSE else Glyph.PLAY) { model.core.toggle() }
          Quiet(says, onClick = everything)
        }
      }
    }
  }
}

@Composable
private fun Shelf(albums: List<Album>, tile: Dp, under: (Album) -> String = { it.artist }) {
  LazyRow(contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
    items(albums, { it.id }) { AlbumTile(it, tile, under = under(it)) }
  }
}

/** The last albums, small, two to a row. */
@Composable
private fun Again(albums: List<Album>) {
  val nav = LocalNav.current
  val colours = LocalColours.current
  Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(8.dp)) {
    for (pair in albums.chunked(2)) {
      Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (album in pair) {
          Row(
            Modifier
              .weight(1f)
              .clip(RoundedCornerShape(8.dp))
              .background(colours.hover)
              .clickable(role = Role.Button) { nav.open(Place.Album(album.id)) },
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
          ) {
            Cover(album.cover, album.title, 52.dp)
            Column(Modifier.padding(end = 8.dp)) {
              Text(album.title, style = Type.small.copy(fontWeight = Type.strong.fontWeight), maxLines = 1, overflow = TextOverflow.Ellipsis)
              Text(album.artist, style = Type.small, color = colours.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
          }
        }
        if (pair.size == 1) Spacer(Modifier.weight(1f))
      }
    }
  }
}

@Composable
private fun YourWeek(week: Week) {
  Section("Your week")
  Column(Modifier.padding(horizontal = GUTTER)) {
    val mostly = week.mostly?.let { ", mostly $it" }.orEmpty()
    Text("${if (week.more) "More than " else ""}${songs(week.songs.toInt())}$mostly.", Modifier.padding(bottom = 10.dp))
    Bars(week.days.map { Stave(it.name, it.name, it.songs.toInt()) }, 72.dp, "song")
  }
}

@Composable
private fun MonthActs(home: Home) {
  val model = LocalModel.current
  val nav = LocalNav.current
  if (home.month.isEmpty()) return
  Row(Modifier.padding(start = GUTTER, end = GUTTER, bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
    Quiet("Play these songs") { model.core.play(Place.Month, null, false) }
    Quiet("See them") { nav.open(Place.Month) }
  }
}
