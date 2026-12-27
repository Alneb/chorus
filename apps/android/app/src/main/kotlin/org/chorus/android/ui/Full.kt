package org.chorus.android.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.basicMarquee
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import org.chorus.android.DEVICE
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import org.chorus.android.Heard
import uniffi.chorus.Again
import uniffi.chorus.Chorus
import uniffi.chorus.Place
import uniffi.chorus.Player
import uniffi.chorus.Song
import uniffi.chorus.Trouble

/** The player over the whole screen. */
@Composable
fun Full(heard: Heard, song: Song, sheets: PlayerSheets) {
  val model = LocalModel.current
  val core = model.core
  val nav = LocalNav.current
  val p = heard.player
  val shift = remember { Animatable(0f) }
  fun leave(to: Place) {
    nav.open(to)
    sheets.player.go(false)
  }
  // What is behind must not be pressed through it.
  val whole = Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { } }
  if (LocalTv.current) Row(whole.padding(horizontal = 48.dp, vertical = 28.dp), Arrangement.spacedBy(36.dp), Alignment.CenterVertically) {
    BoxWithConstraints(Modifier.weight(0.42f), Alignment.Center) { Cover(song.cover, song.album, min(maxWidth, maxHeight)) }
    val steer = remember { FocusRequester() }
    val alone = sheets.player.open && !sheets.queue.open && !sheets.words.open
    LaunchedEffect(alone) { if (alone) steer.enter() }
    Column(Modifier.weight(0.58f)) {
      FullHead(song, p.from, sheets, ::leave)
      Says(heard, song, ::leave, Modifier.focusRequester(steer).focusGroup())
      FullFoot(p, song, sheets)
    }
  } else Column(whole.pulls(sheets.player).systemBarsPadding().padding(horizontal = 24.dp)) {
    FullHead(song, p.from, sheets, ::leave)
    BoxWithConstraints(Modifier.fillMaxWidth().weight(1f), Alignment.Center) {
      val side = min(maxWidth, maxHeight)
      Cover(
        song.cover, song.album, side,
        Modifier.skips(shift, core::next, core::previous).graphicsLayer { translationX = shift.value; rotationZ = shift.value / size.width * 4f },
      )
    }
    Says(heard, song, ::leave)
    FullFoot(p, song, sheets)
  }
}

/** What plays, where it is, and the buttons that steer it: `modifier` is theirs. */
@Composable
private fun Says(heard: Heard, song: Song, leave: (Place) -> Unit, modifier: Modifier = Modifier) {
  val model = LocalModel.current
  val p = heard.player
  Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
      Names(song, leave)
      InLatin(song)
      PlaysFrom(song, p, waits(p.waiting, song.id))
    }
    ServerButton(song) { model.own(Place.Song(song.id)) }
    Press(Glyph.HEART, if (song.loved) "No longer loved" else "Love", { model.love(song) }, fill = song.loved, size = 26.dp, tint = if (song.loved) LocalColours.current.accent else LocalColours.current.ink)
  }
  Spacer(Modifier.height(6.dp))
  PositionBar(heard, song)
  Box(modifier) { Steering(p, model.core) }
}

/** The way out, what the queue came from, and the song's menu. */
@Composable
private fun FullHead(song: Song, came: String, sheets: PlayerSheets, leave: (Place) -> Unit) {
  val core = LocalModel.current.core
  val menus = LocalMenus.current
  Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
    Press(Glyph.DOWN, "Close the player", { sheets.player.go(false) })
    val from = remember(came) { core.queuePlace() }
    val radio = rememberRadio().now
    Text(if (radio == null) "Playing from $came" else "Radio · ${radio.name}", Modifier.weight(1f).then(if (from == null) Modifier else Modifier.clickable(remember { MutableInteractionSource() }, pressLook(null), onClickLabel = "Open $came") { leave(from) }).padding(vertical = 12.dp).basicMarquee(), style = Type.small, color = LocalColours.current.soft, textAlign = TextAlign.Center, maxLines = 1)
    Press(Glyph.MORE, "More about ${song.title}", { menus.song(song) })
  }
}

/** Its title and its artist, each the way to their page. */
@Composable
private fun Names(song: Song, leave: (Place) -> Unit) {
  val core = LocalModel.current.core
  val album = song.albumId
  Text(
    song.title,
    Modifier.goes(if (album == null) null else "Go to the album") { album?.let { leave(Place.Album(it)) } }.basicMarquee(),
    style = Type.title.copy(fontSize = 24.sp()),
    maxLines = 1,
  )
  val by = remember(song.id) { core.artistOf(song.id) }
  Text(song.artist, Modifier.goes(if (by == null) null else "Go to the artist") { by?.let { leave(Place.Artist(it)) } }.basicMarquee(), color = LocalColours.current.soft, maxLines = 1)
}

/** A line of the player that leads somewhere, if `says` says where: with room for a finger. */
private fun Modifier.goes(says: String?, act: () -> Unit): Modifier =
  (if (says == null) this else clip(RoundedCornerShape(6.dp)).clickable(onClickLabel = says, onClick = act)).heightIn(min = 40.dp).wrapContentHeight()

/** Both as they read in Latin letters, where they are of another script. The line is there before the server has
 *  said it, so nothing moves. */
@Composable
private fun InLatin(song: Song) {
  if (!foreign(song.title) && !foreign(song.artist)) return
  val core = LocalModel.current.core
  val latin = key(song.id) { asked<List<String?>>(song.id, emptyList()) { core.latin(listOf(song.title, song.artist)) } }
  Text(
    if (latin.none { it != null }) "" else listOf(latin[0] ?: song.title, latin[1] ?: song.artist).joinToString(" · "),
    Modifier.padding(bottom = 4.dp).basicMarquee(), style = Type.small, color = LocalColours.current.soft, maxLines = 1,
  )
}

/** Shuffle, back, play, next and repeat. */
@Composable
private fun Steering(p: Player, core: Chorus) =
  Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    Mode(Glyph.SHUFFLE, "Shuffle", p.shuffled, if (p.shuffled) "on" else "off", core::shuffle)
    Press(Glyph.PREVIOUS, "Previous", core::previous, fill = true, size = 30.dp)
    RoundPlay(72.dp, p.playing || p.waiting, core::toggle, waits = p.waiting)
    Press(Glyph.NEXT, "Next", core::next, fill = true, size = 30.dp)
    Mode(Glyph.REPEAT, "Repeat", p.again != Again.OFF, when (p.again) { Again.OFF -> "off"; Again.ALL -> "all"; Again.ONE -> "this song" }, core::again, if (p.again == Again.ONE) "1" else "")
  }

/** Where it plays, the sleep timer with what is left of it, and the ways to the words and the queue. */
@Composable
private fun FullFoot(p: Player, song: Song, sheets: PlayerSheets) {
  val model = LocalModel.current
  val core = model.core
  val menus = LocalMenus.current
  val colours = LocalColours.current
  Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
    Row(
      Modifier.weight(1f).clip(RoundedCornerShape(10.dp)).clickable(onClickLabel = "Choose a device", role = Role.Button) {
        menus.devices(p, song, model)
      }.heightIn(min = 48.dp),
      Arrangement.spacedBy(8.dp),
      Alignment.CenterVertically,
    ) {
      val tint = if (p.on != null) colours.accent else colours.soft
      Drawn(if (p.on != null || LocalTv.current) Glyph.DEVICE else Glyph.PHONE, null, size = 20.dp, tint = tint)
      Text(p.movingTo?.let { "Moving to $it…" } ?: p.on ?: "This $DEVICE", style = Type.small, color = tint, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    // The core doesn't tell of the timer: it is asked while the player is in sight.
    val rest by produceState(core.resting()) {
      while (true) {
        delay(1_000)
        value = core.resting()
      }
    }
    val left = rest
    if (left == null) Press(Glyph.MOON, "Sleep timer", { menus.sleepTimer(core) })
    else {
      Row(
        Modifier.clip(RoundedCornerShape(10.dp)).clickable(onClickLabel = "Change the sleep timer", role = Role.Button) { menus.sleepTimer(core) }.heightIn(min = 48.dp).padding(horizontal = 8.dp),
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
      ) {
        Drawn(Glyph.MOON, null, size = 18.dp, tint = colours.accent)
        Text(left, Modifier.clearAndSetSemantics { contentDescription = "Sleep timer: $left" }, style = Type.small, color = colours.accent, maxLines = 1)
      }
    }
    Press(Glyph.LYRICS, "Lyrics", { sheets.words.go(true) })
    Press(Glyph.QUEUE, "Queue", { sheets.queue.go(true) })
  }
}

private fun MenuHost.sleepTimer(core: Chorus) = open(
  "Sleep timer", "Pauses what this $DEVICE plays", null,
  core.restChoices().mapIndexed { i, c -> Choice(if (c.chosen) Glyph.CHECK else Glyph.MOON, c.name, chosen = c.chosen) { core.restAfter(i.toUInt()) } },
)

/** Your file, a service or a download, and how it sounds; or in its place `waits`, why it doesn't sound yet. The copy on
 *  this phone has a format of its own. */
@Composable
private fun PlaysFrom(song: Song, p: Player, waits: String?) {
  val core = LocalModel.current.core
  val colours = LocalColours.current
  val away = p.on != null
  val here = song.downloaded && !away
  // Asked again once it sounds: a stream's format is read as it first plays.
  val sounds = key(song.id) { asked<String?>(p.waiting, null) { core.sounds(song.id) } }
  if (waits != null) {
    Text(waits, Modifier.semantics { liveRegion = LiveRegionMode.Polite }.basicMarquee(), style = Type.small, color = colours.soft, maxLines = 1)
    return
  }
  Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
    FromMark(song, away, says = false)
    Text(
      listOfNotNull(fromWords(song, away), sounds.takeIf { !here }).joinToString(" · "),
      Modifier.semantics { contentDescription = "Plays from: ${fromWords(song, away)}" },
      style = Type.small,
      color = if (song.streams != null && !here) colours.accent else colours.soft,
      maxLines = 1,
      overflow = TextOverflow.Ellipsis,
    )
  }
}

/** A server that says nothing for this long isn't reached. */
private const val ANSWERS_MS = 5_000L

/** Why it doesn't sound yet, once that takes longer than a moment. */
@Composable
private fun waits(waiting: Boolean, song: String): String? {
  val core = LocalModel.current.core
  var says by remember(song) { mutableStateOf<String?>(null) }
  LaunchedEffect(waiting, song) {
    says = null
    while (waiting) {
      delay(1_000)
      // The server not answering is the reason itself: the song waits for the same connection.
      val doing = withTimeoutOrNull(ANSWERS_MS) { try { Result.success(core.loading(song)) } catch (e: Trouble) { Result.failure(e) } }
      says = if (doing?.isSuccess == true) doing.getOrNull() else "Waiting for a connection. It goes on by itself."
    }
  }
  return says
}

private fun Int.sp() = androidx.compose.ui.unit.TextUnit(this.toFloat(), androidx.compose.ui.unit.TextUnitType.Sp)

/** Shuffle and repeat: a dot too, not only the colour (STYLE.md §3). */
@Composable
private fun Mode(glyph: Glyph, says: String, on: Boolean, state: String, press: () -> Unit, mark: String = "") {
  val colours = LocalColours.current
  Box(contentAlignment = Alignment.BottomCenter) {
    Press(glyph, says, press, tint = if (on) colours.accent else colours.ink, state = state)
    if (on && mark == "") Box(Modifier.padding(bottom = 5.dp).size(4.dp).background(colours.accent, CircleShape))
    if (mark != "") Text(mark, style = Type.number.copy(fontSize = 10.sp(), lineHeight = 10.sp()), color = colours.accent)
  }
}
