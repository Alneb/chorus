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
import org.chorus.android.DEVICE
import uniffi.chorus.Arrival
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
@Composable
fun Modifier.presses(says: String? = null, act: () -> Unit): Modifier =
  clickable(null, wordsLook(), onClickLabel = says, role = Role.Button, onClick = act).heightIn(min = 48.dp).wrapContentHeight()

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
      .clickable(null, pillLook(), enabled, role = Role.Button, onClick = onClick)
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
      .clickable(null, pillLook(), role = Role.Button, onClick = onClick)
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

/** How far the downloads of `songs` to the server are; read again with everything the server says of them. */
@Composable
fun arrival(songs: List<Song>): Arrival? {
  val model = LocalModel.current
  val turn by model.fetchTurn.collectAsStateWithLifecycle()
  return remember(turn, songs) { if (songs.isEmpty()) null else model.core.arriving(songs.map { it.id }) }
}

/** "Download to the server" for the song that plays: one press, then what goes on and how far it is, then a still mark; one
 *  that failed says why. Its place is kept whatever the song is, so nothing beside it moves. Being on this phone is
 *  something else (its own arrow). */
@Composable
fun ServerButton(song: Song, own: () -> Unit) {
  val colours = LocalColours.current
  val menus = LocalMenus.current
  val on = arrival(if (song.own == Own.COMING || song.own == Own.FAILED) listOf(song) else emptyList())
  Box(Modifier.size(48.dp), Alignment.Center) {
    when {
      song.own == Own.CAN -> Press(Glyph.GET, "Download ${song.title} to the server", own)
      song.own == Own.COMING -> Arriving(on.far(), "Downloading ${song.title} to the server. ${on?.says.orEmpty()}")
      song.own == Own.FAILED -> Press(Glyph.CLOSE, "${song.title}: ${on?.says ?: "Couldn’t be downloaded."}", {
        menus.ask(Question.Sure("Download ${song.title} again?", on?.says ?: "Couldn’t be downloaded.", "Try again", own))
      }, tint = colours.accent)
      song.streams == null -> Drawn(Glyph.GOT, "${song.title} is on the server", size = 24.dp, tint = colours.soft)
    }
  }
}

fun Arrival?.far(): Float? = this?.part?.let { it.toInt() / 100f }

/** Of a list's songs on their way to the server: those that are files, and the share of the one that comes; `null` while
 *  there is nothing to tell. */
fun serverShare(files: Int, all: Int, part: Float?): Float? =
  if (all == 0 || files == 0 && (part ?: 0f) == 0f) null else ((files + (part ?: 0f)) / all).coerceAtMost(1f)

/** A ring that fills as songs come in; it turns while nobody can say how far they are. Its words belong to the button
 *  around it: an indicator of its own would leave that one without a name. */
@Composable
fun Arriving(far: Float?, says: String, size: Dp = 28.dp) {
  val colours = LocalColours.current
  val ring = Modifier.size(size).clearAndSetSemantics { contentDescription = says }
  if (far == null) CircularProgressIndicator(ring, colours.accent, 2.dp)
  // An empty ring looked as if nothing had happened.
  else CircularProgressIndicator({ maxOf(far, 0.08f) }, ring, colours.accent, 2.dp, colours.hover)
  // In a row it is too small to hold one.
  if (size >= 28.dp) Drawn(Glyph.DOWN, null, size = 14.dp, tint = colours.accent)
}

/** What a page's one download button says: where its `all` songs are, or are on their way to. `coming`: some are, to
 *  the server, and `step` is what goes on there. */
fun downloadSays(kept: Boolean, here: Int, all: Int, coming: Boolean, away: Boolean, step: String? = null): String = when {
  kept && here >= all -> "Kept on this $DEVICE"
  kept && away -> "Waiting for your server: $here of $all are on this $DEVICE"
  kept -> "Downloading to this $DEVICE: $here of $all"
  coming -> if (step == null) "Downloading to the server" else "Downloading to the server. $step"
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
fun DownloadButton(page: Page, all: Int = page.songs.size, choose: () -> Unit) {
  val colours = LocalColours.current
  val here = page.here.toInt()
  val under = page.songs.filter { it.own == Own.COMING }
  val coming = under.isNotEmpty()
  val on = arrival(if (page.kept) emptyList() else under)
  val says = downloadSays(page.kept, here, all, coming, LocalAway.current, on?.says)
  when {
    page.kept && here >= all -> Press(Glyph.KEPT, says, choose, tint = colours.accent)
    page.kept || coming -> Box(Modifier.size(48.dp).clip(CircleShape).clickable(role = Role.Button, onClick = choose), Alignment.Center) {
      // It turns until the first song is here: an empty ring looked as if nothing had happened.
      val far = when {
        !page.kept -> serverShare(page.songs.count { it.streams == null }, all, on.far())
        here > 0 || LocalAway.current -> here.toFloat() / all
        else -> null
      }
      Arriving(far, says)
    }
    else -> Press(Glyph.KEEP, says, choose, enabled = all > 0)
  }
}
