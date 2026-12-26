package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.chorus.android.said
import uniffi.chorus.Learned
import uniffi.chorus.Place
import uniffi.chorus.Taste
import uniffi.chorus.Trouble

/** Rows shown before "Show all". */
private const val FEW = 12

/** "12 heard · 3 skipped". */
fun learnedFrom(l: Learned): String = listOfNotNull(
  "${l.heard} heard".takeIf { l.heard > 0u },
  "${l.skipped} skipped".takeIf { l.skipped > 0u },
).joinToString(" · ").ifEmpty { if (l.say < 0) "You asked for less" else "You asked for more" }

/** What the radio has learned from the plays, and the ways to change it: a part of the history. */
@Composable
fun LearnedView() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val scope = rememberCoroutineScope()
  var taste by remember { mutableStateOf(model.answers.of<Taste>("taste")) }
  var why by remember { mutableStateOf<String?>(null) }
  var every by rememberSaveable { mutableStateOf("") }
  suspend fun read() {
    try {
      why = null
      taste = model.core.taste().also { model.answers.keep("taste", it) }
    } catch (e: Trouble) {
      why = e.said()
    }
  }
  LaunchedEffect(Unit) { read() }
  fun change(act: suspend () -> Unit) = model.attempt { act(); read() }

  fun say(l: Learned, say: Int) = change {
    val id = l.id
    if (id == null) model.core.sayGenre(l.name, say.toByte()) else model.core.sayArtist(id, say.toByte())
  }
  fun more(l: Learned, id: String) = menus.open(l.name, learnedFrom(l), null, listOfNotNull(
    Choice(Glyph.ARTISTS, "Go to the artist", group = Group.GO) { nav.open(Place.Artist(id)) },
    if (l.heard == 0u) null else Choice(Glyph.HISTORY, "See these plays", group = Group.GO) { nav.plays("\"${l.name.replace("\"", "")}\"") },
    Choice(Glyph.CLOSE, "Forget what was learned", group = Group.LAST) {
      change {
        model.core.forgetArtist(id)
        model.said.value = "Starting again with ${l.name}. The plays stay in your history."
      }
    },
  ))

  fun LazyListScope.part(title: String, about: String, all: List<Learned>) {
    if (all.isEmpty()) return
    item(title) { Headline(title, about, all.size) }
    items(if (title in every) all else all.take(FEW), { "$title ${it.id ?: it.name}" }) { l ->
      Card(l, l.id?.let { id -> { more(l, id) } }) { say(l, it) }
    }
    if (title !in every && all.size > FEW) item("all $title") { Quiet("Show all ${all.size}", Modifier.padding(GUTTER, 8.dp)) { every += "$title\n" } }
  }

  val now = taste
  val problem = why
  when {
    now == null && problem != null -> Message("The server didn’t answer", problem, "Try again") { scope.launch { read() } }
    now == null -> Soft("Reading it…")
    else -> LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
      item("about") { Soft("What you hear to the end brings more of the same, what you skip brings less. Press + or − to decide it yourself.") }
      part("More of these", "Suggestions and radios lean towards them.", now.artists.filter { it.more })
      part("Less of these", "They still come up, only less often.", now.artists.filter { !it.more }.asReversed())
      part("Genres", "In the radio that plays now, and those you set.", now.genres)
      if (now.hidden.isNotEmpty()) item("hidden") { Headline("Never played unasked", "You hid these. They play only when you pick them.", now.hidden.size) }
      items(now.hidden, { "hidden ${it.id}" }) { h ->
        Line(h.title, h.under, { if (h.artist) nav.open(Place.Artist(h.id)) }) {
          Quiet("Bring back", Modifier.padding(end = 12.dp)) { change { model.core.bringBack(h) } }
        }
      }
      if (now.artists.isEmpty() && now.hidden.isEmpty() && now.genres.isEmpty()) item("none") { Soft("Nothing yet. Listen for a while and it shows up here.") }
    }
  }
}

@Composable
private fun Headline(says: String, about: String, count: Int) = Column(Modifier.padding(GUTTER, 22.dp, GUTTER, 8.dp)) {
  Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(says, Modifier.semantics { heading() }, style = Type.heading)
    Text("$count", style = Type.small, color = LocalColours.current.soft)
  }
  Text(about, style = Type.small, color = LocalColours.current.soft)
}

/** One artist or genre: how much of it was heard, and more or less of it by a press; pressed again, the plays say. */
@Composable
private fun Card(l: Learned, more: (() -> Unit)?, say: (Int) -> Unit) {
  val colours = LocalColours.current
  Row(
    Modifier.padding(GUTTER, 4.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colours.hover)
      .clickable(more != null, "More about ${l.name}", Role.Button) { more?.invoke() }.padding(12.dp, 8.dp, 6.dp, 8.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
  ) {
    if (l.id != null) Cover(l.cover, l.name, 52.dp, round = true)
    Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
      Text(l.name, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
      val all = (l.heard + l.skipped).toFloat()
      if (all > 0) Box(Modifier.fillMaxWidth().height(4.dp).clip(CircleShape).background(colours.rest)) {
        Box(Modifier.fillMaxWidth(l.heard.toFloat() / all).fillMaxHeight().background(colours.accent))
      }
      Text(learnedFrom(l), style = Type.small, color = colours.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    Row {
      Turn(Glyph.LESS, "Less of ${l.name}", l.say < 0) { say(if (l.say < 0) 0 else -1) }
      Turn(Glyph.PLUS, "More of ${l.name}", l.say > 0) { say(if (l.say > 0) 0 else 1) }
    }
  }
}

@Composable
private fun Turn(glyph: Glyph, says: String, on: Boolean, act: () -> Unit) {
  val colours = LocalColours.current
  Box(Modifier.size(48.dp).clip(CircleShape).toggleable(on, role = Role.Button) { act() }, Alignment.Center) {
    Box(Modifier.size(38.dp).clip(CircleShape).background(if (on) colours.fill else colours.panel), Alignment.Center) {
      Drawn(glyph, says, size = 20.dp, tint = if (on) colours.onFill else colours.ink)
    }
  }
}
