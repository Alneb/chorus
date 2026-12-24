package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import org.chorus.android.note
import org.chorus.android.said
import uniffi.chorus.Known
import uniffi.chorus.Named
import uniffi.chorus.Printed
import uniffi.chorus.Record
import uniffi.chorus.RecordRow
import uniffi.chorus.Trouble

private const val FINDS = "search/"

/** Discogs to walk through: an album, its editions, who made them, their other records. Never kept: its terms. */
@Composable
fun DiscogsScreen(at: String) {
  val model = LocalModel.current
  if (at.startsWith(FINDS)) Finding(at) else Column(Modifier.fillMaxSize()) {
    Top("Discogs")
    Answered({ model.core.discogs(at) }, "Asking Discogs…") { record, _ -> Whole(at, record) }
  }
}

@Composable
private fun Finding(at: String) {
  val nav = LocalNav.current
  var words by remember { mutableStateOf(at.removePrefix(FINDS)) }
  val list = if (at == FINDS) null else rows(at)
  Column(Modifier.fillMaxSize()) {
    Top("Discogs")
    Find(words, "An album, an artist, a label", go = { if (words.isNotBlank()) nav.instead(Screen.Discogs(at), Screen.Discogs(FINDS + words.trim())) }) { words = it }
    LazyColumn(Modifier.fillMaxSize().keyboardAway(), contentPadding = PaddingValues(top = 8.dp, bottom = 20.dp)) {
      if (list != null) listed(list)
      item("from") { Owned("https://www.discogs.com/") }
    }
  }
}

@Composable
private fun Whole(at: String, record: Record) {
  val nav = LocalNav.current
  val colours = LocalColours.current
  val list = if (record.list == null) null else rows(at)
  LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 20.dp)) {
    item("head") {
      Column(Modifier.padding(horizontal = GUTTER)) {
        Text(withLatin(record.title), style = Type.title)
        Names(record.by)
        Text(record.kind, color = colours.soft)
      }
    }
    items(record.facts) { Fact(it) }
    if (record.text != "") {
      item("notes") { Section("Notes") }
      item("text") { Text(record.text, Modifier.padding(horizontal = GUTTER)) }
    }
    if (record.tracks.isNotEmpty()) item("songs") { Section("Songs") }
    items(record.tracks) { Track(it) }
    if (record.credits.isNotEmpty()) item("credits") { Section("Credits") }
    items(record.credits) { Fact(it) }
    if (list != null) {
      item("list") { Section(record.list.orEmpty()) }
      listed(list)
    }
    item("from") { Owned(record.url) }
    item("look") { Quiet("Search Discogs", Modifier.padding(GUTTER, 8.dp)) { nav.go(Screen.Discogs(FINDS)) } }
  }
}

@Composable
private fun Fact(fact: Known) = Column(Modifier.fillMaxWidth().padding(GUTTER, 6.dp)) {
  Text(fact.what, style = Type.small, color = LocalColours.current.soft)
  Names(fact.values)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Names(names: List<Named>) {
  val nav = LocalNav.current
  FlowRow(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
    for (one in names) {
      val at = one.at
      val says = if (one.note == "") one.name else "${one.name} (${one.note})"
      if (at == null) Text(says) else Text(says, Modifier.presses { nav.go(Screen.Discogs(at)) }, style = Type.strong)
    }
  }
}

@Composable
private fun Track(track: Printed) = Row(Modifier.fillMaxWidth().padding(GUTTER, 6.dp), Arrangement.spacedBy(12.dp)) {
  val soft = LocalColours.current.soft
  if (!track.heading) Text(track.position, Modifier.widthIn(min = 32.dp), color = soft)
  Column(Modifier.weight(1f)) {
    Text(withLatin(track.title), style = if (track.heading) Type.strong else Type.body)
    if (track.credits != "") Text(track.credits, style = Type.small, color = soft)
  }
  Text(track.length, color = soft)
}

/** A list that comes in pages. */
private class Rows(val rows: List<RecordRow>, val more: Boolean, val busy: Boolean, val why: String?, val go: () -> Unit)

@Composable
private fun rows(at: String): Rows {
  val model = LocalModel.current
  var got by remember(at) { mutableStateOf(emptyList<RecordRow>()) }
  var next by remember(at) { mutableStateOf<UInt?>(1u) }
  var busy by remember(at) { mutableStateOf(true) }
  var why by remember(at) { mutableStateOf<String?>(null) }
  var turn by remember(at) { mutableIntStateOf(0) }
  LaunchedEffect(at, turn) {
    val page = next ?: return@LaunchedEffect
    busy = true
    why = null
    try {
      val answer = model.core.discogsList(at, page)
      got = got + answer.rows
      next = answer.next
    } catch (e: Trouble) {
      why = e.said()
    }
    busy = false
  }
  return Rows(got, next != null, busy, why) { turn++ }
}

private fun LazyListScope.listed(list: Rows) {
  items(list.rows) { row ->
    val nav = LocalNav.current
    Line(withLatin(row.title), row.note, { nav.go(Screen.Discogs(row.at)) }, whole = true)
  }
  item("more") {
    when {
      list.busy -> Soft("Asking Discogs…")
      list.why != null -> Column {
        Soft(list.why)
        Quiet("Try again", Modifier.padding(horizontal = GUTTER), onClick = list.go)
      }
      list.more -> Quiet("Show more", Modifier.padding(GUTTER, 8.dp), onClick = list.go)
      list.rows.isEmpty() -> Soft("Discogs has nothing by these words.")
    }
  }
}

/** Whose words these are: Discogs asks for exactly this beside them. */
@Composable
private fun Owned(url: String) {
  val pages = LocalUriHandler.current
  Column(Modifier.padding(GUTTER, 12.dp)) {
    Text("Data provided by Discogs", Modifier.presses { runCatching { pages.openUri(url) }.onFailure { note("no page opened: $it") } }, style = Type.small, color = LocalColours.current.accent)
    Text("This application uses Discogs’ API but is not affiliated with, sponsored or endorsed by Discogs. “Discogs” is a trademark of Zink Media, LLC.", style = Type.small, color = LocalColours.current.soft)
  }
}
