package org.chorus.android.ui

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.StatFs
import android.text.format.Formatter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.DEVICE
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.waits
import uniffi.chorus.At
import uniffi.chorus.Downloads
import uniffi.chorus.KeepChoice
import uniffi.chorus.KeptHere
import uniffi.chorus.Place
import uniffi.chorus.Status

/** What was asked for here, and what the server downloads. The music itself is in the Library, which can show either part. */
private val PARTS = listOf("This $DEVICE", "The server")

/** The music on this phone, and what the server downloads into the library. */
@Composable
fun DownloadsScreen() {
  val model = LocalModel.current
  val turn by model.turn.collectAsStateWithLifecycle()
  // A guest has nothing downloaded to the server.
  val adds = remember(turn) { model.core.adds() }
  var chosen by rememberSaveable { mutableIntStateOf(0) }
  val part = if (adds) chosen else 0
  val places = rememberSaveableStateHolder()
  Column(Modifier.fillMaxSize()) {
    Top("Downloads")
    if (adds) LazyRow(contentPadding = PaddingValues(GUTTER, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      itemsIndexed(PARTS) { i, says -> Quiet(says, on = i == part) { chosen = i } }
    }
    places.SaveableStateProvider(part) {
      if (part == 0) Keeping() else OnServer()
    }
  }
}

/** What the person asked to keep, how much of it is here, and how music is kept. */
@Composable
private fun Keeping() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val status by model.status.collectAsStateWithLifecycle()
  val turn by model.turn.collectAsStateWithLifecycle()
  var read by remember { mutableStateOf(model.core.downloads()) }
  LaunchedEffect(status, turn) { read = withContext(Dispatchers.Default) { model.core.downloads() } }
  val playing = playingSong()
  val d = read ?: return Soft("Looking at what is on this $DEVICE…")
  LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
    item("room") { Room(d, status) }
    if (d.failed.isNotEmpty()) item("failed") { FailedSongs(d, model::retryDownloads) }
    item("chosen") { Section("Downloaded · ${d.chosen}") }
    items(d.kept, { it.place.toString() }) { KeptLine(it) { nav.open(it.place) } }
    if (d.kept.isEmpty()) item("none") {
      Text(
        "Nothing you chose yet. Tap the arrow of an album, an artist or a playlist.",
        Modifier.padding(GUTTER), color = LocalColours.current.soft,
      )
    }
    downloadsFolder()?.let { folder ->
      item("where") {
        Text(
          "What you download are plain files in ${shortOf(folder)}. Other apps can play them too.",
          Modifier.padding(GUTTER, 8.dp), style = Type.small, color = LocalColours.current.soft,
        )
      }
    }
    item("choices") { KeepChoices(d, model::emptyCache) { model.changeKeeping(it) } }
    if (d.cached.isNotEmpty()) {
      item("cached") { Section("In the cache · ${songs(d.cached.size)}") }
      items(d.cached, { "cached ${it.id}" }, { "song" }) { song ->
        SongLine(song, song.id == playing, { model.play(Place.Picked(d.cached.map { it.id }), At(d.cached.indexOf(song).toUInt(), song.id), false) })
      }
    }
  }
}

@Composable
fun Progress(how: () -> Float) = LinearProgressIndicator(
  how,
  Modifier.fillMaxWidth().padding(start = 80.dp, end = GUTTER, bottom = 4.dp),
  color = LocalColours.current.accent, trackColor = LocalColours.current.hover,
)

@Composable
private fun Room(d: Downloads, status: Status) {
  val model = LocalModel.current
  val context = LocalContext.current
  val colours = LocalColours.current
  val free = remember(d.line) { room(context) }
  Column(Modifier.padding(start = GUTTER, end = GUTTER, bottom = 12.dp), Arrangement.spacedBy(10.dp)) {
    // With nothing kept the line below says so, and what to do.
    val none = d.kept.isEmpty() && d.songs == 0u && d.problem == null
    Text(if (none) "$free free on this $DEVICE." else "${d.line.replaceFirstChar { it.uppercase() }}. $free free.", color = colours.soft)
    if (status.left > 0u) {
      val (got, all) = (status.wanted - status.left).toInt() to status.wanted.toInt()
      Text(status.waits()?.let { "$it: $got of $all songs are here" } ?: "Downloading: $got of $all songs", style = Type.strong)
      LinearProgressIndicator({ got.toFloat() / all }, Modifier.fillMaxWidth(), color = colours.accent, trackColor = colours.hover)
      // The phone is full, or a song stopped halfway: what is wrong stands in the first line.
      if (d.problem != null && (status.waits() == null || status.full)) Quiet("Try again", onClick = model::retryDownloads)
    }
    if (d.songs > 0u) Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
      Fill("Shuffle what is here", glyph = Glyph.SHUFFLE) { model.play(Place.Here, null, true) }
    }
  }
}

@Composable
private fun FailedSongs(d: Downloads, again: () -> Unit) {
  Section(if (d.failed.size == 1) "1 song couldn’t be downloaded" else "${d.failed.size} songs couldn’t be downloaded")
  Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(8.dp)) {
    for (f in d.failed.take(FAILED_SHOWN)) Column {
      Text(f.title, style = Type.strong)
      Text(f.why.replaceFirstChar { it.uppercase() }, style = Type.small, color = LocalColours.current.soft)
    }
    if (d.failed.size > FAILED_SHOWN) Text("and ${d.failed.size - FAILED_SHOWN} more", style = Type.small, color = LocalColours.current.soft)
    Quiet("Try again", onClick = again)
  }
}

@Composable
private fun KeptLine(k: KeptHere, open: () -> Unit) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val soft = LocalColours.current.soft
  val done = k.here >= k.songs
  Picked(k.place) { mark, tap, hold -> Column(mark) {
    val picks = k.place.pickable()
    Line(
      k.title, if (done) "${songs(k.songs.toInt())} · ${k.size}" else "${k.here} of ${songs(k.songs.toInt())} · ${k.size}", if (picks) tap(open) else open,
      onHold = hold.takeIf { picks },
      lead = { Covers(k.covers, k.title, 52.dp) },
    ) {
      Press(
        Glyph.TRASH, "Stop keeping ${k.title}",
        { menus.ask(Question.Sure("Stop keeping ${k.title}?", "It stays in your library, and streams from the server.", "Stop keeping") { model.keep(k.place, false, k.title) }) },
        size = 20.dp, tint = soft,
      )
    }
    if (!done) Progress { k.here.toFloat() / k.songs.toFloat() }
  } }
}

@Composable
private fun KeepChoices(d: Downloads, empty: () -> Unit, choose: (KeepChoice) -> Unit) {
  val model = LocalModel.current
  Column(Modifier.padding(horizontal = GUTTER)) {
    Toggle("Keep every loved song", "New hearts too. What you download has no limit", d.loved) { model.keep(Place.Loved, it, "Loved songs") }
    Text("Cache · ${d.loose}", Modifier.padding(top = 18.dp), style = Type.heading)
    Toggle("Keep what plays", "Lately played and next songs; the oldest make room", d.smart) { choose(KeepChoice.Smart(it)) }
    if (d.smart) {
      Choose("Room for them", d.limits, d.limit.toInt()) { choose(KeepChoice.Limit(it.toUInt())) }
      Quiet("Empty the cache", onClick = empty)
    }
    Text("All of it", Modifier.padding(top = 18.dp), style = Type.heading)
    Choose("Quality of new downloads", d.qualities, d.quality.toInt()) { choose(KeepChoice.Quality(it.toUInt())) }
  }
}

private const val FAILED_SHOWN = 5

private fun room(context: Context): String = Formatter.formatShortFileSize(context, StatFs(context.filesDir.path).availableBytes)

/** Once songs arrive Android is asked to let the app say so; music is kept whatever the answer. */
@Composable
fun AskToNotify(arriving: Boolean) {
  if (Build.VERSION.SDK_INT < 33) return
  val context = LocalContext.current
  val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
  LaunchedEffect(arriving) {
    val has = ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
    if (arriving && !has) ask.launch(Manifest.permission.POST_NOTIFICATIONS)
  }
}
