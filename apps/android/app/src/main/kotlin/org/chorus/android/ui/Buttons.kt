package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.Own
import uniffi.chorus.Page
import uniffi.chorus.Song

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

/** Words that are pressed: as tall as a finger needs, whatever they say. */
fun Modifier.presses(says: String? = null, act: () -> Unit): Modifier =
  clickable(onClickLabel = says, role = Role.Button, onClick = act).heightIn(min = 48.dp).wrapContentHeight()

/** Play, wherever it is what a screen is for. */
@Composable
fun RoundPlay(size: Dp, plays: Boolean, onClick: () -> Unit, waits: Boolean = false, enabled: Boolean = true) {
  val colours = LocalColours.current
  Box(Modifier.size(size).clip(CircleShape).background(if (enabled) colours.fill else colours.hover).clickable(enabled, role = Role.Button, onClick = onClick).semantics { if (waits) stateDescription = "Loading" }, Alignment.Center) {
    Drawn(if (plays) Glyph.PAUSE else Glyph.PLAY, if (plays) "Pause" else "Play", fill = true, size = size * 0.42f, tint = if (enabled) colours.onFill else colours.soft)
    if (waits) CircularProgressIndicator(Modifier.size(size - 6.dp).clearAndSetSemantics { }, colours.onFill, 2.dp)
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
      // Drawn smaller than what a finger gets.
      .minimumInteractiveComponentSize()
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
    Text(says, style = Type.strong, color = ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
  }
}

/** One of a few, in a row that scrolls sideways: the chosen one is brought to where it can be read whole. */
@Composable
fun Chips(says: List<String>, on: Int, modifier: Modifier = Modifier, choose: (Int) -> Unit) {
  val scroll = rememberScrollState()
  var middle by remember { mutableIntStateOf(0) }
  LaunchedEffect(on, middle) { if (middle > 0) scroll.animateScrollTo(middle - scroll.viewportSize / 2) }
  Row(Modifier.horizontalScroll(scroll).padding(horizontal = GUTTER).then(modifier), Arrangement.spacedBy(8.dp)) {
    says.forEachIndexed { i, it ->
      val place = if (i == on) Modifier.onPlaced { at -> middle = at.positionInParent().x.toInt() + at.size.width / 2 } else Modifier
      Quiet(it, place, on = i == on) { choose(i) }
    }
  }
}

/** "Download to the server" in one press: waiting, how far it is, then a still mark. Its place is kept whatever the
 *  songs are, so nothing beside it moves. Being on this phone is something else (its own arrow). */
@Composable
fun ServerButton(songs: List<Song>, name: String, own: () -> Unit) {
  val model = LocalModel.current
  val colours = LocalColours.current
  val coming = songs.filter { it.own == Own.COMING }
  val missing = songs.count { it.own == Own.CAN }
  Box(Modifier.size(48.dp), Alignment.Center) {
    when {
      missing > 0 && (songs.size == 1 || coming.isEmpty()) -> Press(Glyph.GET, "Download $name to the server", own)
      coming.isNotEmpty() -> {
        val turn by model.fetchTurn.collectAsStateWithLifecycle()
        val part = remember(turn, coming) { coming.firstNotNullOfOrNull { model.core.arriving(it.id) } }
        val far = part?.let { it.toInt() / 100f }
        Arriving(far, "Downloading $name to the server" + if (part == null) "" else ", $part percent")
      }
      songs.isNotEmpty() && songs.all { it.streams == null } -> Drawn(Glyph.GOT, "$name is on the server", size = 24.dp, tint = colours.soft)
    }
  }
}

/** A ring that fills as songs come in; it turns while nobody can say how far they are. Its words belong to the button
 *  around it: an indicator of its own would leave that one without a name. */
@Composable
fun Arriving(far: Float?, says: String) {
  val colours = LocalColours.current
  val ring = Modifier.size(28.dp).clearAndSetSemantics { contentDescription = says }
  if (far == null) CircularProgressIndicator(ring, colours.accent, 2.dp)
  else CircularProgressIndicator({ far }, ring, colours.accent, 2.dp, colours.hover)
  Drawn(Glyph.DOWN, null, size = 14.dp, tint = colours.accent)
}

/** What a page's one download button says: where its `all` songs are, or are on their way to. `coming`: some are, to
 *  the server. */
fun downloadSays(kept: Boolean, here: Int, all: Int, coming: Boolean, away: Boolean): String = when {
  kept && here >= all -> "Kept on this phone"
  kept && away -> "Waiting for your server: $here of $all are on this phone"
  kept -> "Downloading to this phone: $here of $all"
  coming -> "Downloading to the server"
  else -> "Download"
}

/** Under the title of what is kept, until all of it is here. `missed`: those that couldn't be downloaded. */
fun arrivingSays(here: Int, all: Int, missed: Int, away: Boolean): String = when {
  away -> "$here of $all are here; the rest wait for your server"
  missed > 0 && here + missed >= all -> "$here of $all are here; ${songs(missed)} couldn’t be downloaded"
  else -> "Downloading: $here of $all"
}

/** The one download button of a page. It shows how things stand; a tap offers this phone and the server. */
@Composable
fun DownloadButton(page: Page, choose: () -> Unit) {
  val colours = LocalColours.current
  val (here, all) = page.here.toInt() to page.songs.size
  val coming = page.songs.any { it.own == Own.COMING }
  val says = downloadSays(page.kept, here, all, coming, LocalAway.current)
  when {
    page.kept && here >= all -> Press(Glyph.KEPT, says, choose, tint = colours.accent)
    page.kept || coming -> Box(Modifier.size(48.dp).clip(CircleShape).clickable(role = Role.Button, onClick = choose), Alignment.Center) {
      // It turns until the first song is here: an empty ring looked as if nothing had happened.
      Arriving(if (page.kept && (here > 0 || LocalAway.current)) here.toFloat() / all else null, says)
    }
    else -> Press(Glyph.KEEP, says, choose, enabled = all > 0)
  }
}
