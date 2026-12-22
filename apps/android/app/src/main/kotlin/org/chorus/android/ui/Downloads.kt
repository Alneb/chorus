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
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
import uniffi.chorus.Downloads
import uniffi.chorus.KeepChoice
import uniffi.chorus.KeptHere
import uniffi.chorus.Place
import uniffi.chorus.Status

/** What is on this phone, what still arrives and what couldn't, and how much room it may take. */
@Composable
fun DownloadsScreen() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val status by model.status.collectAsStateWithLifecycle()
  val turn by model.turn.collectAsStateWithLifecycle()
  var read by remember { mutableStateOf(model.core.downloads()) }
  LaunchedEffect(status, turn) { read = withContext(Dispatchers.Default) { model.core.downloads() } }
  Column(Modifier.fillMaxSize()) {
    Top("Downloads")
    val d = read ?: return
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
      item("room") { Room(d, status) }
      if (d.failed.isNotEmpty()) item("failed") { FailedSongs(d) { model.core.retryDownloads() } }
      if (d.kept.isNotEmpty()) item("asked") { Section("What you keep") }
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
}

@Composable
private fun Room(d: Downloads, status: Status) {
  val model = LocalModel.current
  val nav = LocalNav.current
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
      Quiet("See the songs", Modifier.height(48.dp)) { nav.open(Place.Here) }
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
    if (!done) LinearProgressIndicator(
      { k.here.toFloat() / k.songs.toFloat() },
      Modifier.fillMaxWidth().padding(start = 80.dp, end = GUTTER, bottom = 4.dp),
      color = LocalColours.current.accent, trackColor = LocalColours.current.hover,
    )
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
