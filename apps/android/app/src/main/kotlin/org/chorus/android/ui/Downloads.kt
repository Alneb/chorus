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
import androidx.compose.foundation.lazy.LazyListScope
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
import java.text.DateFormat
import java.time.LocalDate
import java.time.ZoneId
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.waits
import uniffi.chorus.At
import uniffi.chorus.Downloads
import uniffi.chorus.Fetch
import uniffi.chorus.FetchGroup
import uniffi.chorus.Fetches
import uniffi.chorus.KeepChoice
import uniffi.chorus.KeptHere
import uniffi.chorus.Place
import uniffi.chorus.Status

/** What was asked for here, and what the server downloads. The music itself is in the Library, which can show either part. */
private val PARTS = listOf("This phone", "The server")

/** The music on this phone, and what the server downloads into the library. */
@Composable
fun DownloadsScreen() {
  var part by rememberSaveable { mutableIntStateOf(0) }
  val places = rememberSaveableStateHolder()
  Column(Modifier.fillMaxSize()) {
    Top("Downloads")
    LazyRow(contentPadding = PaddingValues(GUTTER, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      itemsIndexed(PARTS) { i, says -> Quiet(says, on = i == part) { part = i } }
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
    fun each(rows: List<Fetch>, work: suspend (String) -> Unit) = then { rows.forEach { work(it.id) } }
    val playing = playingSong()
    val ids = remember(f.done) { f.done.map { it.id } }
    val waiting = f.waiting.sumOf { it.rows.size }
    val failed = f.failed.sumOf { it.rows.size }
    var open by rememberSaveable { mutableStateOf(listOf<String>()) }
    var files by rememberSaveable { mutableStateOf(false) }
    val turnOpen = { key: String -> open = if (key in open) open - key else open + key }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
      item("summary") { Text(summary(f, waiting, failed), Modifier.padding(horizontal = GUTTER), color = LocalColours.current.soft) }
      if (f.readOnly) item("read only") {
        Text("Nothing is downloaded now: the server can’t write to its music folders. An admin changes that on the web.", Modifier.padding(GUTTER), color = LocalColours.current.soft)
      }
      f.pause?.let { p -> item("pause") { Text("${p.says} They go on after ${time(p.until)}.", Modifier.padding(GUTTER)) } }
      f.now?.let { now ->
        item("now") {
          Section("Downloading now")
          Line(
            now.title, listOf(now.artist, now.says).filter { it != "" }.joinToString(" · "), {},
            lead = { Cover(now.cover, now.title, 52.dp) },
          ) { Press(Glyph.CLOSE, "Cancel ${now.title}", { then { model.core.forgetFetch(now.id) } }, size = 20.dp) }
          now.part?.let { p -> Progress { p.toInt() / 100f } }
        }
      }
      if (waiting > 0) {
        item("waiting") { Section(if (waiting == 1) "1 song waits" else "$waiting songs wait") }
        fetchGroups("waiting", f.waiting, open, turnOpen, f.mostTries.toInt()) { rows, name ->
          Press(Glyph.CLOSE, "Cancel $name", { each(rows) { model.core.forgetFetch(it) } }, size = 20.dp)
        }
      }
      if (failed > 0) {
        item("failed") { Headed(if (failed == 1) "1 song failed" else "$failed songs failed", "Clear") { then { model.core.clearFetches(true) } } }
        fetchGroups("failed", f.failed, open, turnOpen, f.mostTries.toInt()) { rows, name ->
          Quiet("Try again") { each(rows) { model.core.retryFetch(it) } }
          Press(Glyph.CLOSE, "Take $name off the list", { each(rows) { model.core.forgetFetch(it) } }, size = 20.dp)
        }
      }
      if (f.done.isNotEmpty()) {
        item("done") { Headed("In the library", "Clear the list") { then { model.core.clearFetches(false) } } }
        item("how") {
          Row(Modifier.padding(horizontal = GUTTER, vertical = 4.dp), Arrangement.spacedBy(8.dp)) {
            Quiet("Songs", on = !files) { files = false }
            Quiet("Their files", on = files) { files = true }
          }
        }
        if (files) {
          fetchGroups("came", f.came, open, turnOpen, f.mostTries.toInt()) { _, _ -> }
        } else {
          item("acts") { Acts(Place.Picked(ids), true, songs(f.done.size)) }
          itemsIndexed(f.done, { i, s -> "done $i ${s.id}" }) { i, song ->
            SongLine(song, song.id == playing, { model.core.play(Place.Picked(ids), At(i.toUInt(), song.id), false) })
          }
        }
      }
      if (f.now == null && waiting + failed == 0 && f.done.isEmpty()) item("none") {
        Text("The server downloaded nothing yet. A streamed song, album or playlist has “Download to the server” in its menu: it becomes files in the library.", Modifier.padding(GUTTER), color = LocalColours.current.soft)
      }
    }
  }
}

/** What goes on, what came today, how long the rest takes and what room there is, in a line. */
private fun summary(f: Fetches, waiting: Int, failed: Int): String {
  val midnight = LocalDate.now().atStartOfDay(ZoneId.systemDefault()).toInstant().toEpochMilli()
  val today = f.came.sumOf { g -> g.rows.count { (it.finishedAt ?: 0L) >= midnight } }
  return listOfNotNull(
    if (f.now != null) "1 on its way" else null,
    if (waiting > 0) "$waiting waiting" else null,
    if (failed > 0) "$failed failed" else null,
    if (today > 0) "$today came today" else null,
    f.left?.let { "$it left" },
    f.free?.let { "$it free on the music disk" },
  ).joinToString(" · ")
}

private fun time(at: Long): String = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(at))

private fun moment(at: Long): String = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(at))

/** An album's songs stand together and open into them; a song opens into what else is known of it. */
private fun LazyListScope.fetchGroups(
  kind: String, groups: List<FetchGroup>, open: List<String>, turn: (String) -> Unit, tries: Int, acts: @Composable RowScope.(List<Fetch>, String) -> Unit,
) {
  for (g in groups) {
    val first = g.rows.firstOrNull() ?: continue
    val key = "$kind ${g.key}"
    if (g.rows.size == 1) item(key) { FetchLine(first, false, key in open, { turn(key) }, tries) { acts(g.rows, first.title) } }
    else {
      item(key) {
        val share = if (g.came == g.asked) null else "${g.came} of ${g.asked} came"
        Line(
          first.album, listOfNotNull(first.artist, songs(g.rows.size), share).filter { it != "" }.joinToString(" · "), { turn(key) },
          lead = { Cover(first.cover, first.album, 52.dp) }, end = { acts(g.rows, first.album) },
        )
      }
      if (key in open) items(g.rows, { "$kind song ${it.id}" }) { f ->
        val song = "$kind ${f.id}"
        FetchLine(f, true, song in open, { turn(song) }, tries) { acts(listOf(f), f.title) }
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
private fun FetchLine(f: Fetch, inAlbum: Boolean, open: Boolean, turn: () -> Unit, tries: Int, end: @Composable RowScope.() -> Unit) {
  val nav = LocalNav.current
  val soft = LocalColours.current.soft
  val now = System.currentTimeMillis()
  val next = f.nextAt?.takeIf { it > now && f.tries > 0u && f.finishedAt != null && f.path == null }
  val under = listOfNotNull(if (inAlbum) null else f.artist, f.from, f.quality, next?.let { "next try ${time(it)}" }).filter { it != "" }
  Column {
    Line(f.title, under.joinToString(" · "), turn, lead = { if (!inAlbum) Cover(f.cover, f.title, 52.dp) }, end = end)
    val inset = Modifier.padding(start = if (inAlbum) 16.dp else 80.dp, end = GUTTER)
    if (f.says != "") Text("${f.says} ${f.help}".trim(), inset, style = Type.small, color = soft)
    if (open) Column(inset.padding(vertical = 6.dp), Arrangement.spacedBy(2.dp)) {
      Fact("Asked for", f.by?.let { "${moment(f.askedAt)} by $it" } ?: moment(f.askedAt))
      f.finishedAt?.let { Fact(if (f.path != null) "Came" else "Last try", moment(it)) }
      if (f.tries > 0u && f.path == null) Fact("Tries", "${f.tries} of $tries")
      Fact("Made as", f.madeAs)
      f.path?.let { Fact("File", it) }
      f.reason?.let { Fact("The service said", it) }
      f.song?.let { song -> Quiet("Song details") { nav.go(Screen.Aside(Side.DETAILS, song)) } }
    }
  }
}

@Composable
private fun Fact(name: String, value: String) = Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
  Text(name, Modifier.weight(1f), style = Type.small, color = LocalColours.current.soft)
  Text(value, Modifier.weight(2f), style = Type.small)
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
  Column(Modifier.padding(start = GUTTER, end = GUTTER, bottom = 12.dp), Arrangement.spacedBy(10.dp)) {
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
