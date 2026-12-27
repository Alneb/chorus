package org.chorus.android.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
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
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.sign
import org.chorus.android.DEVICE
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

/** How long songs last together, as one says it: "1 h 20 min". */
fun lasting(ms: Long): String {
  val minutes = (ms + 30_000) / 60_000
  return when {
    minutes < 1 -> "under a minute"
    minutes < 60 -> "$minutes min"
    minutes % 60 == 0L -> "${minutes / 60} h"
    else -> "${minutes / 60} h ${minutes % 60} min"
  }
}

/** A row of any list: a picture, two lines, and what is at its end. `whole`: what it says is no name but a sentence,
 *  and is never cut. Without `onClick` it only says something. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Line(title: String, under: String, onClick: (() -> Unit)?, modifier: Modifier = Modifier, strong: Color? = null, onHold: (() -> Unit)? = null, whole: Boolean = false, lead: @Composable () -> Unit = {}, end: @Composable RowScope.() -> Unit = {}) {
  val colours = LocalColours.current
  val haptics = LocalHapticFeedback.current
  Row(
    modifier
      .fillMaxWidth()
      .combinedClickable(
        remember { MutableInteractionSource() }, pressLook(ripple()),
        enabled = onClick != null || onHold != null,
        onLongClick = onHold?.let { hold -> { haptics.performHapticFeedback(HapticFeedbackType.LongPress); hold() } },
        onClick = onClick ?: {},
      )
      .padding(start = 16.dp, end = 4.dp, top = 6.dp, bottom = 6.dp)
      .heightIn(min = 48.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
  ) {
    lead()
    Column(Modifier.weight(1f)) {
      Text(withLatin(title), style = Type.strong, color = strong ?: colours.ink, maxLines = if (whole) Int.MAX_VALUE else 1, overflow = TextOverflow.Ellipsis)
      if (under != "") Text(withLatin(under), style = Type.small, color = colours.soft, maxLines = if (whole) Int.MAX_VALUE else 1, overflow = TextOverflow.Ellipsis)
    }
    end()
  }
}

/** A name, or several between dots, and beside those of another script how they read in Latin letters. */
@Composable
fun withLatin(name: String): AnnotatedString {
  val latin = LocalModel.current.latin(foreignParts(name)) ?: return AnnotatedString(name)
  val soft = LocalColours.current.soft
  return buildAnnotatedString {
    append(name)
    withStyle(SpanStyle(color = soft, fontSize = 0.82.em, fontWeight = FontWeight.Normal)) { append("  $latin") }
  }
}

/** What there is to read in Latin letters of a line of several things: "東京カーブ" of "東京カーブ · 2015". */
fun foreignParts(line: String): String = line.split(" · ").filter(::foreign).joinToString(" · ")

/** It has letters of another script: how it reads in Latin ones may come under it. */
fun foreign(text: String): Boolean = text.codePoints().anyMatch {
  Character.isLetter(it) && Character.UnicodeScript.of(it) !in setOf(Character.UnicodeScript.LATIN, Character.UnicodeScript.COMMON, Character.UnicodeScript.INHERITED)
}

/** A song in a list. `number`: with its number on the album instead of its cover; `said`: what stands at its end;
 *  `doubt`: it is only the best guess, and what its “?” does. */
@Composable
fun SongLine(song: Song, playing: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, number: Boolean = false, under: String = song.artist, said: String = clock(song.durationMs.toLong()), more: List<Choice> = emptyList(), doubt: (() -> Unit)? = null) {
  val colours = LocalColours.current
  val menus = LocalMenus.current
  val away = LocalAway.current
  val picking = LocalPicking.current
  val picked = picking.has(Place.Song(song.id))
  val tv = LocalTv.current
  val model = LocalModel.current
  fun put(next: Boolean) = model.enqueue(Place.Song(song.id), next, song.title)
  Swiped(!picking.on, { put(true) }, { put(false) }) { Line(
    song.title, under, { if (picking.on) picking.toggle(song) else onClick() },
    modifier
      .background(if (picked) colours.hover else Color.Transparent)
      .semantics { if (picking.on) selected = picked }
      .alpha(if (away && !song.here) 0.45f else 1f),
    strong = if (playing) colours.accent else null,
    onHold = { if (tv) menus.song(song, more) else picking.toggle(song) },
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
    if (song.explicit) Explicit()
    From(song)
    if (doubt == null) Text(said, style = Type.number, color = colours.soft)
    else Box(
      Modifier.size(48.dp).clip(CircleShape).clickable(onClickLabel = "Is this the song?", role = Role.Button, onClick = doubt),
      Alignment.Center,
    ) { Text("?", Modifier.clearAndSetSemantics { contentDescription = "${song.title} is the best guess" }, style = Type.strong, color = colours.accent) }
    Press(Glyph.MORE, "More about ${song.title}", { menus.song(song, more) }, size = 20.dp, tint = colours.soft)
  } }
}

/** The mark of a song its service, or its file, calls explicit. */
@Composable
fun Explicit() {
  val colours = LocalColours.current
  Box(
    Modifier.size(15.dp).background(colours.soft.copy(alpha = 0.22f), RoundedCornerShape(3.dp)).clearAndSetSemantics { contentDescription = "Explicit" },
    Alignment.Center,
  ) { Text("E", style = Type.strong.copy(fontSize = 10.sp, lineHeight = 10.sp), color = colours.soft) }
}

/** Somebody downloaded it to this phone. What is only cached names where it is from: it may go again by itself. */
val Song.downloaded: Boolean get() = here && (pinned || keptWith != null)

/** Where a song plays from: kept on this phone, and a file on the server or a streaming service. */
@Composable
fun From(song: Song) {
  val soft = LocalColours.current.soft
  if (song.downloaded) Drawn(Glyph.KEPT, "Downloaded to this $DEVICE", size = 15.dp, tint = soft)
  else if (song.missed) Drawn(Glyph.CLOSE, "Couldn’t be downloaded to this $DEVICE", size = 15.dp, tint = soft)
  else if (song.pinned || song.keptWith != null) {
    val away = LocalAway.current
    Drawn(Glyph.KEEP, if (away) "Comes to this $DEVICE later" else "Downloading to this $DEVICE", size = 15.dp, tint = if (away) soft else LocalColours.current.accent)
  }
  if (song.streams == null) {
    val also = song.alsoStreams
    Drawn(Glyph.DISC, if (also == null) "A file on your server" else "A file on your server, and $also has it too", size = 15.dp, tint = soft)
    if (also != null) Drawn(Glyph.STREAM, null, size = 12.dp, tint = soft)
  }
  else if (song.own == Own.COMING) {
    val on = arrival(listOf(song))
    Arriving(on.far(), "Downloading to the server. ${on?.says.orEmpty()}", 15.dp)
  }
  else if (song.own == Own.FAILED) Drawn(Glyph.CLOSE, arrival(listOf(song))?.says ?: "Couldn’t be downloaded to the server", size = 15.dp, tint = LocalColours.current.accent)
  else Drawn(Glyph.STREAM, "Streams from ${song.streams}", size = 15.dp, tint = LocalColours.current.accent)
}

/** Where what plays comes from, in words as the web says it; `away`: on another device, whose own copies nobody
 *  here knows of. */
fun fromWords(song: Song, away: Boolean): String = when {
  song.downloaded && !away -> "Downloaded"
  song.streams == null -> "Your file"
  else -> song.streams?.ifEmpty { null } ?: "Streams"
}

/** The mark that goes with [fromWords]; `says`: when the words don't stand beside it. */
@Composable
fun FromMark(song: Song, away: Boolean, says: Boolean) {
  val streams = song.streams != null
  val here = song.downloaded && !away
  Drawn(
    if (here) Glyph.KEPT else if (streams) Glyph.STREAM else Glyph.DISC,
    if (says) "Plays from: ${fromWords(song, away)}" else null,
    size = 15.dp,
    tint = if (streams && !here) LocalColours.current.accent else LocalColours.current.soft,
  )
}

/** Pulled aside, a row does what its menu says too: by default to the right it plays next, to the left it goes to the
 *  end of the queue. */
@Composable
fun Swiped(on: Boolean, next: () -> Unit, last: () -> Unit, signs: Pair<Glyph, Glyph> = Glyph.QUEUE to Glyph.LIST, row: @Composable () -> Unit) {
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
        Drawn(if (right) signs.first else signs.second, null, tint = LocalColours.current.accent)
      }
    }
    Box(Modifier.graphicsLayer { translationX = shift.value }) { row() }
  }
}
