package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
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
import org.chorus.android.DEVICE
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.chorus.Album
import uniffi.chorus.Alert
import uniffi.chorus.At
import uniffi.chorus.Home
import uniffi.chorus.Often
import uniffi.chorus.Place
import uniffi.chorus.Week
import uniffi.chorus.Where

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

/** The greeting as the day goes on, also when the app was left open overnight. */
@Composable
fun greetingNow(): String {
  val owner = LocalLifecycleOwner.current
  var says by remember { mutableStateOf(greeting(LocalDateTime.now())) }
  LaunchedEffect(owner) {
    owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
      while (true) {
        says = greeting(LocalDateTime.now())
        delay(60_000)
      }
    }
  }
  return says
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
private const val AGAIN = 6

private fun plays(n: UInt): String = if (n == 1u) "1 play" else "$n plays"

/** Music to put on, one tap away. There with the first frame: it is read from memory. */
@Composable
fun HomeScreen() {
  val model = LocalModel.current
  val turn by model.turn.collectAsStateWithLifecycle()
  val lists by model.lists.collectAsStateWithLifecycle()
  val heard by model.player.collectAsStateWithLifecycle()
  val owner = LocalLifecycleOwner.current
  var seed by rememberSaveable { mutableStateOf(Random.nextLong()) }
  fun read() = model.core.home(seed.toULong(), utcOffset())
  var home by remember { mutableStateOf(read()) }
  LaunchedEffect(turn, seed) { home = withContext(Dispatchers.Default) { read() } }
  var alerts by remember { mutableStateOf(model.answers.of<List<Alert>>("alerts").orEmpty()) }
  // Another song, or the app looked at again: something more was played.
  LaunchedEffect(heard.player.song?.id) {
    owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
      model.readHeard()
      home = withContext(Dispatchers.Default) { read() }
      alerts = model.core.alerts().also { model.answers.keep("alerts", it) }
    }
  }
  // Songs only played are in no list.
  if (lists.empty && Shelf.entries.none { home.has(it) }) return Column(Modifier.fillMaxSize()) {
    Bar()
    Empty()
  }
  Page(if (LocalAway.current) home.here() else home, lists.albums, alerts, lists.read) { seed = Random.nextLong() }
}

/** The home page has something for this shelf. */
private fun Home.has(shelf: Shelf): Boolean = when (shelf) {
  Shelf.RECENT -> recent.isNotEmpty()
  Shelf.OFTEN -> songs.isNotEmpty()
  Shelf.WEEK -> week != null
  Shelf.MONTH -> month.isNotEmpty()
  Shelf.MISSED -> missed.isNotEmpty()
  Shelf.NEWEST -> newest.isNotEmpty()
  Shelf.RANDOM -> random.isNotEmpty()
}

/** Of what the home page shows, what plays without the server. */
private fun Home.here() = copy(
  recent = recent.filter { it.here > 0u },
  songs = songs.filter { it.song.here },
  month = month.filter { it.album.here > 0u },
  missed = missed.filter { it.album.here > 0u },
  newest = emptyList(),
  random = emptyList(),
)

@Composable
private fun Page(home: Home, albums: List<Album>, alerts: List<Alert>, read: Boolean, others: () -> Unit) {
  val away = LocalAway.current
  val nav = LocalNav.current
  val shelves by Shelves.chosen.collectAsStateWithLifecycle()
  val here = remember(albums, away) { if (away) albums.filter { it.here > 0u }.take(HERE_SHOWN) else emptyList() }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (_, tile) = tiles(maxWidth)
    val list = rememberPlace()
    ToTop { list.animateScrollToItem(0) }
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 20.dp)) {
      item("head") {
        Bar()
        Newer()
        Alerts(alerts)
      }
      if (away) item("here") {
        Section("On this $DEVICE")
        if (here.isEmpty()) Text("No album yet. Open one while you are connected and tap its arrow.", Modifier.padding(horizontal = GUTTER), color = LocalColours.current.soft)
        else Covers(here, tile)
      }
      for (shelf in shelves.shown()) shelf(shelf, home, tile, others)
      if (read && !away && shelves.shown().none { home.has(it) }) item("none") {
        Soft("What you play and love turns up here.")
        if (albums.isEmpty()) Quiet("Search for music", Modifier.padding(horizontal = GUTTER)) { nav.tab(Screen.Search) }
        else Quiet("Open your library", Modifier.padding(horizontal = GUTTER)) { nav.tab(Screen.Library) }
      }
    }
  }
}

private fun LazyListScope.shelf(which: Shelf, home: Home, tile: Dp, others: () -> Unit) {
  when (which) {
    Shelf.RECENT -> if (home.recent.isNotEmpty()) item("recent") {
      // Alone under the day it needs no name; after another shelf it does.
      if (LocalAway.current) Section("Played lately")
      Again(home.recent.take(AGAIN))
    }
    Shelf.OFTEN -> if (home.songs.isNotEmpty()) {
      item("often") { MonthHead() }
      itemsIndexed(home.songs, { _, s -> "often ${s.song.id}" }) { i, s -> OftenLine(s, i) }
    }
    Shelf.WEEK -> home.week?.let { week -> item("week") { YourWeek(week) } }
    Shelf.MONTH -> if (home.month.isNotEmpty()) item("month") {
      Section("This month’s albums")
      val plays = home.month.associate { it.album.id to plays(it.plays) }
      Covers(home.month.map { it.album }, tile) { plays[it.id].orEmpty() }
    }
    Shelf.MISSED -> if (home.missed.isNotEmpty()) item("missed") {
      Section("Not heard for a while")
      val now = System.currentTimeMillis()
      val last = home.missed.associate { it.album.id to "last ${ago(now - it.lastMs)}" }
      Covers(home.missed.map { it.album }, tile) { last[it.id].orEmpty() }
    }
    Shelf.NEWEST -> if (home.newest.isNotEmpty()) item("newest") {
      Section("Newly added")
      Covers(home.newest, tile)
    }
    Shelf.RANDOM -> if (home.random.isNotEmpty()) item("random") {
      Headed("Picked at random") { Link("Others", others) }
      key(home.random.first().id) { Covers(home.random, tile) }
    }
  }
}

/** The day, and everything shuffled one tap away. */
@Composable
private fun Bar() {
  val nav = LocalNav.current
  val model = LocalModel.current
  val lists by model.lists.collectAsStateWithLifecycle()
  // Without the server: what can be heard. Else the part of the library that is listed.
  val away = LocalAway.current
  val where by model.where.collectAsStateWithLifecycle()
  val at = if (away) Where.PHONE else where
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = 4.dp, top = 10.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(greetingNow(), Modifier.weight(1f).semantics { heading() }, style = Type.title)
    if (!away) Press(Glyph.MIX, "Play something new", { model.somethingNew() })
    Press(
      Glyph.SHUFFLE,
      when (at) {
        Where.ALL -> "Shuffle everything"
        Where.SERVER -> "Shuffle what is on the server"
        Where.PHONE -> "Shuffle what is here"
      },
      { model.play(model.everything(), null, true) },
      enabled = when (at) {
        Where.ALL -> lists.songs.isNotEmpty()
        Where.SERVER -> lists.songs.any { it.streams == null }
        Where.PHONE -> lists.songs.any { it.here }
      },
    )
    Press(Glyph.SETTINGS, "Settings", { nav.go(Screen.Settings) })
  }
}

/** A section's name, and what can be done with it. */
@Composable
private fun Headed(says: String, acts: @Composable RowScope.() -> Unit) =
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = 6.dp, top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(says, Modifier.weight(1f).semantics { heading() }, style = Type.heading)
    acts()
  }

@Composable
private fun Link(says: String, onClick: () -> Unit) =
  Box(Modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 10.dp), Alignment.Center) {
    Text(says, style = Type.small.copy(fontWeight = Type.strong.fontWeight), color = LocalColours.current.accent)
  }

@Composable
fun MonthHead() {
  val model = LocalModel.current
  val nav = LocalNav.current
  Headed("Most played this month") {
    Link("All") { nav.open(Place.Month) }
    Link("Play these") { model.play(Place.Month, null, false) }
  }
}

/** It plays by itself and goes on as a radio around it. Without the server there is none: then the others follow. */
@Composable
fun OftenLine(often: Often, at: Int) {
  val model = LocalModel.current
  val away = LocalAway.current
  val song = often.song
  SongLine(song, playingSong() == song.id, {
    if (away) model.play(Place.Month, At(at.toUInt(), song.id)) else model.play(Place.Song(song.id))
  }, said = plays(often.plays))
}

@Composable
private fun Covers(albums: List<Album>, tile: Dp, under: (Album) -> String = { it.artist }) {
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
        for (album in pair) Picked(Place.Album(album.id)) { mark, tap, hold ->
          Row(
            Modifier
              .weight(1f)
              .faint(album.here)
              .clip(RoundedCornerShape(8.dp))
              .background(colours.hover)
              .then(mark)
              .combinedClickable(role = Role.Button, onLongClick = hold, onClick = tap { nav.open(Place.Album(album.id)) }),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
          ) {
            Cover(album.cover, album.title, 56.dp)
            Text(album.title, Modifier.padding(end = 8.dp), style = Type.small.copy(fontWeight = Type.strong.fontWeight), maxLines = 2, overflow = TextOverflow.Ellipsis)
          }
        }
        if (pair.size == 1) Spacer(Modifier.weight(1f))
      }
    }
  }
}

@Composable
fun YourWeek(week: Week) {
  val nav = LocalNav.current
  Headed("Your week") {
    Link("Statistics") {
      nav.past = 1
      nav.tab(Screen.History)
    }
  }
  Column(Modifier.padding(horizontal = GUTTER)) {
    val mostly = week.mostly?.let { if (week.songs == 1u) ", by $it" else ", mostly $it" }.orEmpty()
    Text("${if (week.more) "More than " else ""}${songs(week.songs.toInt())}$mostly.", Modifier.padding(bottom = 10.dp))
    Bars(week.days.map { Stave(it.name, it.name, it.songs.toInt()) }, 72.dp, "song")
  }
}
