package org.chorus.android.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.material3.CircularProgressIndicator
import kotlin.math.abs
import kotlin.math.sign
import kotlinx.coroutines.launch
import uniffi.chorus.Own
import uniffi.chorus.Place
import uniffi.chorus.Song

fun clock(ms: Long): String {
  val s = (ms / 1000).coerceAtLeast(0)
  val (h, m) = s / 3600 to s / 60 % 60
  return if (h > 0) "%d:%02d:%02d".format(h, m, s % 60) else "%d:%02d".format(m, s % 60)
}

fun songs(n: Int): String = if (n == 1) "1 song" else "$n songs"

/** A round button of at least a finger's width. */
@Composable
fun Press(glyph: Glyph, says: String, onClick: () -> Unit, modifier: Modifier = Modifier, fill: Boolean = false, size: Dp = 24.dp, tint: Color = LocalColours.current.ink, enabled: Boolean = true, state: String? = null) {
  Box(
    modifier
      .size(maxOf(48.dp, size + 16.dp))
      .clip(CircleShape)
      .clickable(enabled, role = Role.Button, onClick = onClick)
      .semantics { if (state != null) stateDescription = state },
    Alignment.Center,
  ) { Drawn(glyph, says, fill = fill, size = size, tint = if (enabled) tint else LocalColours.current.rest) }
}

/** Play, wherever it is what a screen is for. */
@Composable
fun RoundPlay(size: Dp, plays: Boolean, onClick: () -> Unit, waits: Boolean = false, enabled: Boolean = true) {
  val colours = LocalColours.current
  Box(Modifier.size(size).clip(CircleShape).background(if (enabled) colours.fill else colours.hover).clickable(enabled, role = Role.Button, onClick = onClick), Alignment.Center) {
    Drawn(if (plays) Glyph.PAUSE else Glyph.PLAY, if (plays) "Pause" else "Play", fill = true, size = size * 0.42f, tint = if (enabled) colours.onFill else colours.soft)
    if (waits) CircularProgressIndicator(Modifier.size(size - 6.dp), colours.onFill, 2.dp)
  }
}

/** A theme, small: its wall, its page and its accent. */
@Composable
private fun Swatch(of: Colours) {
  Box(Modifier.size(38.dp).clip(CircleShape).background(of.wall), Alignment.Center) {
    Box(Modifier.size(22.dp).clip(CircleShape).background(of.panel), Alignment.Center) {
      Box(Modifier.size(11.dp).clip(CircleShape).background(of.fill))
    }
  }
}

/** The main button of a screen. */
@Composable
fun Fill(says: String, modifier: Modifier = Modifier, glyph: Glyph? = null, enabled: Boolean = true, onClick: () -> Unit) {
  val colours = LocalColours.current
  Row(
    modifier
      .heightIn(min = 48.dp)
      .clip(RoundedCornerShape(24.dp))
      .background(if (enabled) colours.fill else colours.hover)
      .clickable(enabled, role = Role.Button, onClick = onClick)
      .padding(horizontal = 22.dp),
    Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
    Alignment.CenterVertically,
  ) {
    val ink = if (enabled) colours.onFill else colours.soft
    if (glyph != null) Drawn(glyph, null, fill = true, size = 18.dp, tint = ink)
    Text(says, style = Type.strong, color = ink)
  }
}

@Composable
fun Quiet(says: String, modifier: Modifier = Modifier, on: Boolean = false, glyph: Glyph? = null, onClick: () -> Unit) {
  val colours = LocalColours.current
  Row(
    modifier
      .heightIn(min = 40.dp)
      .clip(RoundedCornerShape(20.dp))
      .background(if (on) colours.chosen else colours.hover)
      .clickable(role = Role.Button, onClick = onClick)
      .semantics { if (on) selected = true }
      .padding(horizontal = 16.dp),
    Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
    Alignment.CenterVertically,
  ) {
    val ink = if (on) colours.ink else colours.soft
    if (glyph != null) Drawn(glyph, null, size = 16.dp, tint = ink)
    Text(says, style = Type.strong, color = ink, maxLines = 1)
  }
}

/** A row of any list: a picture, two lines, and what is at its end. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Line(title: String, under: String, onClick: () -> Unit, modifier: Modifier = Modifier, strong: Color? = null, onHold: (() -> Unit)? = null, lead: @Composable () -> Unit = {}, end: @Composable RowScope.() -> Unit = {}) {
  val colours = LocalColours.current
  val haptics = LocalHapticFeedback.current
  Row(
    modifier
      .fillMaxWidth()
      .combinedClickable(
        remember { MutableInteractionSource() }, ripple(),
        onLongClick = onHold?.let { hold -> { haptics.performHapticFeedback(HapticFeedbackType.LongPress); hold() } },
        onClick = onClick,
      )
      .padding(start = 16.dp, end = 4.dp, top = 6.dp, bottom = 6.dp)
      .heightIn(min = 48.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
  ) {
    lead()
    Column(Modifier.weight(1f)) {
      Text(withLatin(title), style = Type.strong, color = strong ?: colours.ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
      if (under != "") Text(withLatin(under), style = Type.small, color = colours.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    end()
  }
}

/** A name, and beside one of another script how it reads in Latin letters. */
@Composable
fun withLatin(name: String): AnnotatedString {
  val latin = LocalModel.current.latin(name) ?: return AnnotatedString(name)
  val soft = LocalColours.current.soft
  return buildAnnotatedString {
    append(name)
    withStyle(SpanStyle(color = soft, fontSize = 0.82.em, fontWeight = FontWeight.Normal)) { append("  $latin") }
  }
}

/** A song in a list. `lead`: its cover, or on an album its number. */
@Composable
fun SongLine(song: Song, playing: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, number: Boolean = false, under: String = song.artist, more: List<Choice> = emptyList()) {
  val colours = LocalColours.current
  val menus = LocalMenus.current
  val away = LocalAway.current
  val picking = LocalPicking.current
  val picked = picking.has(song)
  val model = LocalModel.current
  fun put(next: Boolean) {
    model.core.enqueue(Place.Song(song.id), next)
    model.said.value = if (next) "Plays next: ${song.title}" else "In the queue: ${song.title}"
  }
  Swiped(!picking.on, { put(true) }, { put(false) }) { Line(
    song.title, under, { if (picking.on) picking.toggle(song) else onClick() },
    modifier
      .background(if (picked) colours.hover else Color.Transparent)
      .semantics { if (picking.on) selected = picked }
      .alpha(if (away && !song.here) 0.45f else 1f),
    strong = if (playing) colours.accent else null,
    onHold = { picking.toggle(song) },
    lead = {
      if (picked) Box(Modifier.size(if (number) 28.dp else 46.dp), Alignment.Center) { Drawn(Glyph.GOT, "Picked", size = 26.dp, tint = colours.accent) }
      else if (number) Box(Modifier.size(28.dp), Alignment.Center) {
        // The playing song by a sign too, not by colour alone.
        if (playing) Drawn(Glyph.PLAY, "Playing", fill = true, size = 16.dp, tint = colours.accent)
        else Text(song.number ?: "–", style = Type.number, color = colours.soft)
      } else Box(contentAlignment = Alignment.Center) {
        Cover(song.cover, song.album, 46.dp)
        if (playing) Box(Modifier.size(46.dp).background(Color.Black.copy(alpha = 0.45f), RoundedCornerShape(6.dp)), Alignment.Center) {
          Drawn(Glyph.PLAY, "Playing", fill = true, size = 18.dp, tint = Color.White)
        }
      }
    },
  ) {
    if (song.loved) Drawn(Glyph.HEART, "Loved", fill = true, size = 15.dp, tint = colours.accent)
    From(song)
    Text(clock(song.durationMs.toLong()), style = Type.number, color = colours.soft)
    Press(Glyph.MORE, "More about ${song.title}", { menus.song(song, more) }, size = 20.dp, tint = colours.soft)
  } }
}

/** Where a song plays from: kept on this phone, and a file on the server or a streaming service. */
@Composable
fun From(song: Song) {
  val soft = LocalColours.current.soft
  if (song.here) Drawn(Glyph.KEEP, "On this phone", size = 15.dp, tint = soft)
  if (song.streams == null) Drawn(Glyph.DISC, "A file on your server", size = 15.dp, tint = soft)
  else Drawn(Glyph.STREAM, "Streams from ${song.streams}", size = 15.dp, tint = LocalColours.current.accent)
}

/** Where what plays comes from, in words as the web says it; `away`: on another device, whose own copies nobody
 *  here knows of. */
fun fromWords(song: Song, away: Boolean): String = when {
  song.here && !away -> "On this phone"
  song.streams == null -> "Your file"
  else -> song.streams?.ifEmpty { null } ?: "Streams"
}

/** The mark that goes with [fromWords]; `says`: when the words don't stand beside it. */
@Composable
fun FromMark(song: Song, away: Boolean, says: Boolean) {
  val streams = song.streams != null
  val here = song.here && !away
  Drawn(
    if (here) Glyph.KEEP else if (streams) Glyph.STREAM else Glyph.DISC,
    if (says) "Plays from: ${fromWords(song, away)}" else null,
    size = 15.dp,
    tint = if (streams && !here) LocalColours.current.accent else LocalColours.current.soft,
  )
}

/** Pulled to the right, a row plays next; to the left, it goes to the end of the queue. Its menu says so too. */
@Composable
private fun Swiped(on: Boolean, next: () -> Unit, last: () -> Unit, row: @Composable () -> Unit) {
  val scope = rememberCoroutineScope()
  val haptics = LocalHapticFeedback.current
  val shift = remember { Animatable(0f) }
  val side by remember { derivedStateOf { sign(shift.value) } }
  val toNext by rememberUpdatedState(next)
  val toLast by rememberUpdatedState(last)
  Box(
    if (!on) Modifier else Modifier.pointerInput(Unit) {
      val far = size.width * 0.2f
      detectHorizontalDragGestures(
        onDragEnd = {
          if (abs(shift.value) >= far) {
            haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
            if (shift.value > 0) toNext() else toLast()
          }
          scope.launch { shift.animateTo(0f) }
        },
        onDragCancel = { scope.launch { shift.animateTo(0f) } },
      ) { _, by -> scope.launch { shift.snapTo((shift.value + by).coerceIn(-far * 1.3f, far * 1.3f)) } }
    },
  ) {
    if (side != 0f) {
      val right = side > 0
      Row(Modifier.align(if (right) Alignment.CenterStart else Alignment.CenterEnd).padding(horizontal = 20.dp)) {
        Drawn(if (right) Glyph.NEXT else Glyph.QUEUE, null, tint = LocalColours.current.accent)
      }
    }
    Box(Modifier.graphicsLayer { translationX = shift.value }) { row() }
  }
}

/** "Download to the server" for those of `songs` that only stream, how many when others are files already; that they
 *  are on their way, when all of them are; nothing when there is nothing to ask for. */
fun ownChoice(songs: List<Song>, own: () -> Unit): Choice? {
  val missing = songs.filter { it.own == Own.CAN }.distinctBy { it.id }.size
  val coming = songs.any { it.own == Own.COMING }
  return when {
    missing > 0 -> Choice(
      Glyph.DISC,
      if (missing == songs.size) "Download to the server" else "Download ${if (missing == 1) "1 missing song" else "$missing missing songs"} to the server",
      act = own,
    )
    coming -> Choice(Glyph.DISC, "Downloading to the server", on = false) {}
    else -> null
  }
}

// ---- menus from the bottom ----

data class Choice(val glyph: Glyph, val says: String, val fill: Boolean = false, val swatch: Colours? = null, /** Only says something. */ val on: Boolean = true, val act: () -> Unit)

private data class Menu(val title: String, val under: String, val cover: String?, val choices: List<Choice>)

class MenuHost(val ask: (Question) -> Unit, private val show: (title: String, under: String, cover: String?, choices: List<Choice>) -> Unit, private val choicesOf: (Song) -> List<Choice>) {
  fun open(title: String, under: String, cover: String?, choices: List<Choice>) = show(title, under, cover, choices)
  /** One of several: the chosen one is marked. */
  fun pick(title: String, all: List<String>, now: Int, choose: (Int) -> Unit, under: String = "") =
    show(title, under, null, all.mapIndexed { i, says -> Choice(if (i == now) Glyph.GOT else Glyph.RING, says) { if (i != now) choose(i) } })
  fun themes(now: Theme, dark: Boolean, choose: (Theme) -> Unit) =
    show("Theme", "", null, Theme.entries.map { t -> Choice(Glyph.CHECK, t.says, fill = t == now, swatch = if (dark) t.night else t.day) { choose(t) } })
  fun song(song: Song, before: List<Choice> = emptyList()) = show(song.title, song.artist, song.cover, before + choicesOf(song))
}

val LocalMenus = staticCompositionLocalOf<MenuHost> { error("no Menus") }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Menus(content: @Composable () -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val picking = LocalPicking.current
  var menu by remember { mutableStateOf<Menu?>(null) }
  var question by remember { mutableStateOf<Question?>(null) }
  val host = remember(model, nav, picking) {
    MenuHost({ question = it }, { title, under, cover, choices -> menu = Menu(title, under, cover, choices) }) { song ->
      val place = Place.Song(song.id)
      listOfNotNull(
        Choice(Glyph.HEART, if (song.loved) "No longer loved" else "Love", fill = song.loved) { model.love(song) },
        Choice(Glyph.MIX, "Start a mix") { model.mix(place) },
        Choice(Glyph.NEXT, "Play next") { model.core.enqueue(place, true) },
        Choice(Glyph.QUEUE, "Add to queue") { model.core.enqueue(place, false) },
        Choice(Glyph.PLUS, "Add to a playlist") { question = Question.Which(song.title, place) },
        Choice(Glyph.CLOSE, if (song.hated) "No longer hated" else "Hate this song", fill = song.hated) { model.hate(song) },
        Choice(Glyph.STAR, rated(song.stars.toInt()), fill = song.stars > 0u) { question = Question.Rate(song.title, place, song.stars.toInt()) },
        Choice(Glyph.MINUS, if (song.hidden) "Back into shuffle" else "Keep out of shuffle", fill = song.hidden) { model.hide(place, !song.hidden) },
        ownChoice(listOf(song)) { model.own(place) },
        if (song.pinned || !song.here) Choice(Glyph.KEEP, if (song.pinned) "Remove from this phone" else "Keep on this phone", fill = song.pinned) { model.keep(place, !song.pinned) } else null,
        Choice(Glyph.GOT, "Pick several", fill = false) { if (!picking.has(song)) picking.toggle(song) },
        Choice(Glyph.LIST, "About this song") { nav.go(Screen.Aside(Side.DETAILS, song.id)) },
        song.albumId?.let { id -> Choice(Glyph.DISC, "Go to the album") { nav.open(Place.Album(id)) } },
      )
    }
  }
  CompositionLocalProvider(LocalMenus provides host, content = content)
  question?.let { q -> Asked(q, { question = it }) { question = null } }
  val now = menu ?: return
  // A choice may open another menu: that one is a sheet of its own, and this one's end leaves it alone.
  key(now) {
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    ModalBottomSheet({ menu = null }, sheetState = state, containerColor = LocalColours.current.panel, contentColor = LocalColours.current.ink) {
      Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding().padding(bottom = 12.dp)) {
        Row(Modifier.padding(16.dp, 0.dp, 16.dp, 12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
          if (now.cover != null) Cover(now.cover, now.title, 52.dp)
          Column {
            Text(now.title, style = Type.strong, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (now.under != "") Text(now.under, style = Type.small, color = LocalColours.current.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
          }
        }
        for (choice in now.choices) {
          Row(
            Modifier
              .fillMaxWidth()
              .clickable(enabled = choice.on, role = Role.Button) {
                choice.act()
                scope.launch { state.hide() }.invokeOnCompletion { if (menu === now) menu = null }
              }
              .padding(horizontal = 20.dp, vertical = 14.dp),
            Arrangement.spacedBy(18.dp),
            Alignment.CenterVertically,
          ) {
            if (choice.swatch == null) {
              val tint = if (choice.on) LocalColours.current.ink else LocalColours.current.soft
              Drawn(choice.glyph, null, fill = choice.fill, size = 22.dp, tint = tint)
              Text(choice.says, color = tint)
            } else {
              Swatch(choice.swatch)
              Text(choice.says, Modifier.weight(1f))
              if (choice.fill) Drawn(choice.glyph, "In use", size = 20.dp)
            }
          }
        }
      }
    }
  }
}
