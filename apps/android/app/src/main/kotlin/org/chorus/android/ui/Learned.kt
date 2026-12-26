package org.chorus.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.min
import kotlinx.coroutines.launch
import org.chorus.android.said
import uniffi.chorus.Learned
import uniffi.chorus.Place
import uniffi.chorus.Taste
import uniffi.chorus.Trouble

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
    suspend fun set(to: Byte) = if (id == null) model.core.sayGenre(l.name, to) else model.core.sayArtist(id, to)
    set(say.toByte())
    model.backTaking(if (say > 0) "More of ${l.name} from now on." else if (say < 0) "Less of ${l.name} from now on." else "${l.name}: as your plays say.") { change { set(l.say) } }
  }
  /** Pressed: more or less of it, one of three, and what else can be done with an artist. */
  fun open(l: Learned) {
    val id = l.id
    fun way(says: String, say: Int) = Choice(if (l.say.toInt() == say) Glyph.GOT else Glyph.RING, says, chosen = l.say.toInt() == say) { if (l.say.toInt() != say) say(l, say) }
    menus.open(l.name, learnedFrom(l), l.cover, listOfNotNull(
      way("More of it", 1),
      way("As my plays say", 0),
      way("Less of it", -1),
      id?.let { Choice(Glyph.ARTISTS, "Go to the artist", group = Group.MAIN) { nav.open(Place.Artist(it)) } },
      if (id == null || l.heard == 0u) null else Choice(Glyph.HISTORY, "See these plays", group = Group.MAIN) { nav.plays("\"${l.name.replace("\"", "")}\"") },
      id?.let {
        Choice(Glyph.CLOSE, "Forget what was learned", group = Group.LAST) {
          change {
            model.core.forgetArtist(it)
            model.backTaking("Starting again with ${l.name}. The plays stay in your history.") { change { model.core.recallArtist(it, l.say) } }
          }
        }
      },
    ))
  }

  var words by rememberSaveable { mutableStateOf("") }
  val typed = words.trim()
  val now = taste
  val problem = why
  when {
    now == null && problem != null -> Message("The server didn’t answer", problem, "Try again") { scope.launch { read() } }
    now == null -> Soft("Reading it…")
    else -> LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
      if (now.hidden.isNotEmpty()) item("hidden") {
        Column {
          Section("Never played again")
          Soft("Songs and artists you turned away. They still play when you pick them.")
        }
      }
      items(now.hidden, { "hidden ${it.id}" }) { h ->
        Line(h.title, h.under, { if (h.artist) nav.open(Place.Artist(h.id)) }) {
          Quiet("Play again", Modifier.padding(end = 12.dp)) { change { model.core.bringBack(h) } }
        }
      }
      if (now.artists.size + now.genres.size > 0) item("find") { Find(words, "Find an artist or a genre", Modifier.padding(vertical = 8.dp)) { words = it } }
      if (typed != "") {
        val found = (now.artists + now.genres).filter { plain(typed) in plain(it.name) }
        items(found, { "found ${it.id ?: it.name}" }) { l ->
          Line(l.name, if (l.id == null) "Genre" else learnedFrom(l), { open(l) }, lead = { if (l.id != null) Cover(l.cover, l.name, 44.dp, round = true) })
        }
        if (found.isEmpty()) item("not found") { Soft("Nothing learned about “$typed” yet.") }
      }
      if (now.artists.isNotEmpty()) item("field") {
        Column {
          Soft("What you finish moves an artist up, what you skip moves them down, and the large ones you played most. Press one to change it.")
          Field(now.artists, ::open)
        }
      }
      if (now.genres.isNotEmpty()) item("genres") {
        Column {
          Section("Genres")
          FlowRow(Modifier.padding(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (g in now.genres.sortedByDescending { it.lean }) Leans(g) { open(g) }
          }
        }
      }
      if (now.artists.size + now.genres.size > 0) item("over") {
        Column {
          Soft("What it learns only nudges: an artist comes at most twice as often, or half as often.")
          Quiet("Start again with everything…", Modifier.padding(GUTTER, 6.dp)) {
            menus.ask(Question.Sure("Start again with everything?", "What was heard so far no longer counts, nor what you set here. Your history stays.", "Start again") {
              change { model.core.forgetTaste(); model.said.value = "Starting again with everything. The plays stay in your history." }
            })
          }
        }
      }
      if (now.artists.isEmpty() && now.hidden.isEmpty() && now.genres.isEmpty()) item("none") { Soft("Nothing yet. Listen for a while and it shows up here.") }
    }
  }
}

private val COLD = Color(0xFF3C6A9A)

/** Everybody the plays say something of: more at the top, less at the bottom, the often played larger. */
@Composable
private fun Field(all: List<Learned>, open: (Learned) -> Unit) {
  val colours = LocalColours.current
  val density = LocalDensity.current
  val letters = rememberTextMeasurer(200)
  val style = Type.small.copy(color = colours.ink)
  BoxWithConstraints(Modifier.padding(horizontal = 10.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp))) {
    val wide = maxWidth.value
    val (spots, high) = remember(all, wide) { leaningField(all.map { Leaning(it.lean, (it.heard + it.skipped).toInt()) }, wide, 380f) }
    val back = Brush.verticalGradient(listOf(colours.accent.copy(alpha = 0.32f).compositeOver(colours.panel), colours.hover, COLD.copy(alpha = 0.32f).compositeOver(colours.panel)))
    Box(Modifier.fillMaxWidth().height(high.dp).background(back)) {
      Text("More", Modifier.align(Alignment.TopStart).padding(12.dp, 8.dp), style = Type.strong, color = colours.soft)
      Text("Less", Modifier.align(Alignment.BottomStart).padding(12.dp, 8.dp), style = Type.strong, color = colours.soft)
      spots.forEachIndexed { i, s ->
        val l = all[i]
        key(l.id) {
          Box(
            Modifier.offset((s.x - s.r).dp, (s.y - s.r).dp).size((2 * s.r).dp).clip(CircleShape)
              .then(if (l.say.toInt() == 0) Modifier else Modifier.border(2.dp, colours.accent, CircleShape))
              .clickable(role = Role.Button) { open(l) }.semantics { contentDescription = l.name; stateDescription = learnedFrom(l) },
          ) { Cover(l.cover, l.name, (2 * s.r).dp, round = true) }
        }
      }
      Canvas(Modifier.matchParentSize()) {
        with(density) {
          val order = spots.indices.sortedByDescending { spots[it].r }
          val texts = order.map { letters.measure(all[it].name, style, maxLines = 1) }
          val rooms = order.mapIndexed { nth, i ->
            val (w, h) = texts[nth].size.width.toFloat() to texts[nth].size.height.toFloat()
            val middle = moveIn(spots[i].x.dp.toPx(), w / 2 + 4, size.width)
            listOf((spots[i].y + spots[i].r + 1).dp.toPx(), (spots[i].y - spots[i].r - 1).dp.toPx() - h).filter { it >= 0 && it + h <= size.height }
              .map { Room(middle - w / 2 - 4, it, middle + w / 2 + 4, it + h) }
          }
          val faces = spots.map { s -> (s.r * 0.86f).let { r -> Room((s.x - r).dp.toPx(), (s.y - r).dp.toPx(), (s.x + r).dp.toPx(), (s.y + r).dp.toPx()) } }
          val halo = Shadow(colours.panel, blurRadius = 3.dp.toPx())
          for ((nth, at) in readable(rooms, faces)) drawText(texts[nth], topLeft = Offset(at.left + 4, at.top), shadow = halo)
        }
      }
    }
  }
}

/** A genre, the warmer the more of it is played and the colder the less. */
@Composable
private fun Leans(l: Learned, open: () -> Unit) {
  val colours = LocalColours.current
  val much = min(1f, abs(l.lean)) * 0.6f
  Box(
    Modifier.clip(CircleShape).background((if (l.lean < 0) COLD else colours.accent).copy(alpha = much).compositeOver(colours.hover))
      .then(if (l.say.toInt() == 0) Modifier else Modifier.border(2.dp, colours.accent, CircleShape))
      .clickable(role = Role.Button, onClick = open).heightIn(min = 44.dp).padding(horizontal = 16.dp),
    Alignment.Center,
  ) { Text(l.name) }
}
