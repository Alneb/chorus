package org.chorus.android.ui

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.chorus.android.said
import uniffi.chorus.Learned
import uniffi.chorus.Place
import uniffi.chorus.Taste
import uniffi.chorus.Trouble

private val SAYS = listOf("Less", "By my plays", "More")
/** Rows shown before "Show all". */
private const val FEW = 12

/** "12 heard, 3 skipped". */
fun learnedFrom(l: Learned): String = listOfNotNull(
  "${l.heard} heard".takeIf { l.heard > 0u },
  "${l.skipped} skipped".takeIf { l.skipped > 0u },
).joinToString(", ").ifEmpty { "Set by you" }

/** What the radio has learned from the plays, and the ways to change it: a part of the history. */
@Composable
fun LearnedView() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val scope = rememberCoroutineScope()
  var taste by remember { mutableStateOf(model.answers.of<Taste>("taste")) }
  var why by remember { mutableStateOf<String?>(null) }
  var every by remember { mutableStateOf(false) }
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

  fun choose(l: Learned) = menus.open(l.name, learnedFrom(l), null, SAYS.mapIndexed { i, says ->
    val say = (i - 1).toByte()
    Choice(listOf(Glyph.DOWN, Glyph.HISTORY, Glyph.UP)[i], says, fill = l.say == say, group = Group.PLAY) {
      val id = l.id
      change { if (id == null) model.core.sayGenre(l.name, say) else model.core.sayArtist(id, say) }
    }
  } + listOfNotNull(l.id?.takeIf { l.heard > 0u }?.let {
    Choice(Glyph.HISTORY, "See these plays", group = Group.GO) { nav.plays("\"${l.name.replace("\"", "")}\"") }
  }, l.id?.let { id ->
    Choice(Glyph.CLOSE, "Forget what was learned", group = Group.LAST) {
      change {
        model.core.forgetArtist(id)
        model.said.value = "Starting again with ${l.name}. The plays stay in your history."
      }
    }
  }))

  fun LazyListScope.part(title: String, all: List<Learned>) {
    if (all.isEmpty()) return
    item(title) { Section(title) }
    items(if (every) all else all.take(FEW), { "$title ${it.id ?: it.name}" }) { l ->
      Line(
        l.name, learnedFrom(l), { l.id?.let { nav.open(Place.Artist(it)) } ?: choose(l) }, onHold = { choose(l) },
        lead = { if (l.id != null) Cover(l.cover, l.name, 44.dp, round = true) },
      ) { Quiet(SAYS[l.say + 1], Modifier.padding(end = 12.dp)) { choose(l) } }
    }
    if (!every && all.size > FEW) item("all $title") { Quiet("Show all ${all.size}", Modifier.padding(GUTTER, 8.dp)) { every = true } }
  }

  val now = taste
  val problem = why
  when {
    now == null && problem != null -> Message("The server didn’t answer", problem, "Try again") { scope.launch { read() } }
    now == null -> Soft("Reading it…")
    else -> LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
      item("about") { Soft("What you hear to the end brings more of the same. Only you hide music.") }
      if (now.hidden.isNotEmpty()) item("hidden") { Section("Never played unasked") }
      items(now.hidden, { "hidden ${it.id}" }) { h ->
        Line(h.title, h.under, { if (h.artist) nav.open(Place.Artist(h.id)) }) {
          Quiet("Bring back", Modifier.padding(end = 12.dp)) { change { model.core.bringBack(h) } }
        }
      }
      part("More of these", now.artists.filter { it.more })
      part("Less of these", now.artists.filter { !it.more }.asReversed())
      part("Genres in this radio", now.genres)
      if (now.artists.isEmpty() && now.hidden.isEmpty() && now.genres.isEmpty()) item("none") { Soft("Nothing yet. Listen for a while and it shows up here.") }
    }
  }
}
