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
import androidx.compose.foundation.layout.RowScope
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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.waits
import uniffi.chorus.At
import uniffi.chorus.Downloads
import uniffi.chorus.Fetch
import uniffi.chorus.KeepChoice
import uniffi.chorus.KeptHere
import uniffi.chorus.Place
import uniffi.chorus.Status

/** What was asked for, then what came of it, looked through as the library is, then what the server downloads. */
private val PARTS = listOf("What you keep", "Albums", "Artists", "Songs", "On the server")

/** Those of [PARTS] that are the library's lists, by their place there. */
private val LISTS = mapOf(1 to 0, 2 to 1, 3 to 3)

/** The music on this phone, and what the server downloads into the library. */
@Composable
fun DownloadsScreen() {
  val model = LocalModel.current
  val lists by model.lists.collectAsStateWithLifecycle()
  val loved by model.onlyLoved.collectAsStateWithLifecycle()
  var part by rememberSaveable { mutableIntStateOf(0) }
  val places = rememberSaveableStateHolder()
  Column(Modifier.fillMaxSize()) {
    Top("Downloads")
    LazyRow(contentPadding = PaddingValues(GUTTER, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      itemsIndexed(PARTS) { i, says -> Quiet(says, on = i == part) { part = i } }
    }
    places.SaveableStateProvider(part) {
      val list = LISTS[part]
      val here = remember(lists, loved) { lists.here().run { if (loved) loved() else this } }
      when {
        part == 0 -> Keeping()
        list == null -> OnServer()
        !loved && here.songs.isEmpty() -> Message("Nothing is on this phone yet", "Open an album, an artist or a playlist and tap the arrow: its songs then play without a connection.", null) {}
        else -> Kind(list, here, true)
      }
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
  val d = read ?: return
  LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
    item("room") { Room(d, status) }
    if (d.failed.isNotEmpty()) item("failed") { FailedSongs(d) { model.core.retryDownloads() } }
    items(d.kept, { it.place.toString() }) { KeptLine(it) { nav.open(it.place) } }
    if (d.kept.isEmpty()) item("none") {
      Text(
        "Nothing you chose yet. Open an album, an artist or a playlist and tap the arrow: it is kept on any network, and stays until you say otherwise.",
        Modifier.padding(GUTTER), color = LocalColours.current.soft,
      )
    }
    item("choices") { KeepChoices(d) { model.changeKeeping(it) } }
  }
}

/** The songs the server downloads into the library, for everyone who uses it. */
@Composable
private fun OnServer() {
  val model = LocalModel.current
  val turn by model.fetchTurn.collectAsStateWithLifecycle()
  Answered({ model.core.fetches() }, "Asking the server…") { f, again ->
    LaunchedEffect(turn) { if (turn > 0) again() }
    fun then(work: suspend () -> Unit) = model.then(work, again)
    val playing = playingSong()
    val ids = remember(f.done) { f.done.map { it.id } }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
      if (f.readOnly) item("read only") {
        Text("Nothing is downloaded now: the server can’t write to its music folders. An admin changes that on the web.", Modifier.padding(GUTTER), color = LocalColours.current.soft)
      }
      f.now?.let { now ->
        item("now") {
          Section("Downloading now")
          FetchLine(now) { Press(Glyph.CLOSE, "Cancel ${now.title}", { then { model.core.forgetFetch(now.id) } }, size = 20.dp) }
          now.part?.let { p -> Progress { p.toInt() / 100f } }
        }
      }
      if (f.waiting.isNotEmpty()) {
        item("waiting") { Section(if (f.waiting.size == 1) "1 song waits" else "${f.waiting.size} songs wait") }
        items(f.waiting, { "waiting ${it.id}" }) { w ->
          FetchLine(w) { Press(Glyph.CLOSE, "Cancel ${w.title}", { then { model.core.forgetFetch(w.id) } }, size = 20.dp) }
        }
      }
      if (f.failed.isNotEmpty()) {
        item("failed") { Headed(if (f.failed.size == 1) "1 song failed" else "${f.failed.size} songs failed", "Clear") { then { model.core.clearFetches(true) } } }
        items(f.failed, { "failed ${it.id}" }) { x ->
          FetchLine(x) {
            Quiet("Try again") { then { model.core.retryFetch(x.id) } }
            Press(Glyph.CLOSE, "Take ${x.title} off the list", { then { model.core.forgetFetch(x.id) } }, size = 20.dp)
          }
        }
      }
      if (f.done.isNotEmpty()) {
        item("done") { Headed("In the library", "Clear the list") { then { model.core.clearFetches(false) } } }
        item("acts") { Acts(Place.Picked(ids), true, songs(f.done.size)) }
        itemsIndexed(f.done, { i, s -> "done $i ${s.id}" }) { i, song ->
          SongLine(song, song.id == playing, { model.core.play(Place.Picked(ids), At(i.toUInt(), song.id), false) })
        }
      }
      if (f.now == null && f.waiting.isEmpty() && f.failed.isEmpty() && f.done.isEmpty()) item("none") {
        Text("The server downloaded nothing yet. A streamed song, album or playlist has “Download to the server” in its menu: it becomes files in the library.", Modifier.padding(GUTTER), color = LocalColours.current.soft)
      }
    }
  }
}

@Composable
private fun Headed(says: String, act: String, onClick: () -> Unit) = Row(Modifier.fillMaxWidth().padding(end = GUTTER), verticalAlignment = Alignment.CenterVertically) {
  Column(Modifier.weight(1f)) { Section(says) }
  Quiet(act, onClick = onClick)
}

@Composable
private fun FetchLine(f: Fetch, end: @Composable RowScope.() -> Unit) {
  val nav = LocalNav.current
  Line(
    f.title, listOf(f.artist, f.says).filter { it != "" }.joinToString(" · "), { f.song?.let { nav.go(Screen.Aside(Side.DETAILS, it)) } },
    lead = { Cover(f.cover, f.title, 52.dp) }, end = end,
  )
}

@Composable
private fun Progress(how: () -> Float) = LinearProgressIndicator(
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
  Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(10.dp)) {
    Text("${d.line.replaceFirstChar { it.uppercase() }}. $free free.", color = colours.soft)
    if (status.left > 0u) {
      val (got, all) = (status.wanted - status.left).toInt() to status.wanted.toInt()
      Text(status.waits()?.let { "$it: $got of $all songs are here" } ?: "Downloading: $got of $all songs", style = Type.strong)
      LinearProgressIndicator({ got.toFloat() / all }, Modifier.fillMaxWidth(), color = colours.accent, trackColor = colours.hover)
    }
    if (d.songs > 0u) Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
      Fill("Shuffle what is here", glyph = Glyph.SHUFFLE) { model.core.play(Place.Here, null, true) }
    }
  }
}

@Composable
private fun FailedSongs(d: Downloads, again: () -> Unit) {
  Section(if (d.failed.size == 1) "1 song couldn’t be downloaded" else "${d.failed.size} songs couldn’t be downloaded")
  Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(8.dp)) {
    for (f in d.failed.take(FAILED_SHOWN)) Column {
      Text(f.title, style = Type.strong)
      Text(f.why, style = Type.small, color = LocalColours.current.soft)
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
  Column {
    Line(
      k.title, if (done) "${songs(k.songs.toInt())} · ${k.size}" else "${k.here} of ${songs(k.songs.toInt())} · ${k.size}", open,
      lead = { Covers(k.covers, k.title, 52.dp) },
    ) {
      Press(
        Glyph.TRASH, "Stop keeping ${k.title}",
        { menus.ask(Question.Sure("Stop keeping ${k.title}?", "It stays in your library, and streams from the server.", "Stop keeping") { model.keep(k.place, false) }) },
        size = 20.dp, tint = soft,
      )
    }
    if (!done) Progress { k.here.toFloat() / k.songs.toFloat() }
  }
}

@Composable
private fun KeepChoices(d: Downloads, choose: (KeepChoice) -> Unit) {
  val model = LocalModel.current
  val loved = d.kept.any { it.place == Place.Loved }
  Column(Modifier.padding(horizontal = GUTTER)) {
    Text("How music is kept", Modifier.padding(top = 18.dp), style = Type.heading)
    Toggle("Keep every loved song", "New hearts too", loved) { model.keep(Place.Loved, it) }
    Toggle("Keep what plays", "Songs played lately and the next ones: ${d.loose} now. The oldest make room.", d.smart) { choose(KeepChoice.Smart(it)) }
    if (d.smart) Choose("They take at most", d.limits, d.limit.toInt()) { choose(KeepChoice.Limit(it.toUInt())) }
    Choose("New downloads", d.qualities, d.quality.toInt()) { choose(KeepChoice.Quality(it.toUInt())) }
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
