package org.chorus.android.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.chorus.android.note
import org.chorus.android.said
import uniffi.chorus.About
import uniffi.chorus.Card
import uniffi.chorus.Cards
import uniffi.chorus.Listed
import uniffi.chorus.To
import uniffi.chorus.Trouble

// What the library doesn't hold, drawn the same on every page that shows it.

/** Asked of the server once a page: until (or unless) it answers, `nothing`; or what it said the last time, kept under
 *  the name `keep`. */
@Composable
fun <T> asked(key: Any?, nothing: T, keep: String? = null, ask: suspend () -> T): T {
  val answers = LocalModel.current.answers
  val before = remember { keep?.let { answers.of<T>(it) } ?: nothing }
  val got by produceState(before, key) {
    try {
      val answer = ask()
      value = answer
      if (keep != null) answers.keep(keep, answer.takeIf { it != nothing })
    } catch (e: Trouble) {
      note("not told: ${e.said()}")
    }
  }
  return got
}

/** `gone`: what the person did away with; a tap takes that back. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun CardTile(card: Card, size: Dp, round: Boolean, gone: Boolean = false, onHold: (() -> Unit)? = null, onClick: () -> Unit) {
  Column(
    Modifier.width(size).clip(RoundedCornerShape(8.dp)).combinedClickable(role = Role.Button, onLongClick = onHold, onClick = onClick),
    Arrangement.spacedBy(2.dp),
    if (round) Alignment.CenterHorizontally else Alignment.Start,
  ) {
    Cover(card.cover, card.title, size, Modifier.alpha(if (gone) 0.35f else 1f), round)
    Text(withLatin(card.title), Modifier.padding(top = 6.dp), style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
    val note = if (gone) "Won’t be suggested. Tap to undo" else card.note
    if (note != "") Text(note, style = Type.small, color = LocalColours.current.soft, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = if (round) TextAlign.Center else null)
  }
}

@Composable
fun CardShelf(shelf: Cards, tile: Dp) {
  val nav = LocalNav.current
  Section(shelf.title)
  LazyRow(contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
    items(shelf.cards) { card -> CardTile(card, tile, shelf.round) { nav.follow(card.to) } }
  }
}

/** A song, here or not. One that isn't gets its place when its menu is opened. */
@Composable
fun ListedLine(listed: Listed, playing: String?, number: Boolean = false, under: String = listed.artist, onClick: () -> Unit) {
  val song = listed.song
  if (song != null) return SongLine(song, song.id == playing, onClick, number = number, under = under)
  val model = LocalModel.current
  val menus = LocalMenus.current
  val colours = LocalColours.current
  val menu = { model.place(listed) { menus.song(it) } }
  Line(
    listed.title, under, onClick,
    Modifier.alpha(if (LocalAway.current) 0.45f else 1f),
    onHold = menu,
    lead = {
      if (number) Box(Modifier.size(28.dp), Alignment.Center) { Text(listed.number?.toString() ?: "–", style = Type.number, color = colours.soft) }
      else Cover(listed.cover, listed.title, 46.dp)
    },
  ) {
    Drawn(Glyph.STREAM, "Not in your library", size = 15.dp, tint = colours.soft)
    if (listed.durationMs > 0u) Text(clock(listed.durationMs.toLong()), style = Type.number, color = colours.soft)
    Press(Glyph.MORE, "More about ${listed.title}", menu, size = 20.dp, tint = colours.soft)
  }
}

/** The songs an artist is known for: the first five, the rest when asked. */
fun LazyListScope.popular(songs: List<Listed>, all: Boolean, playing: String?, more: () -> Unit, play: (Int) -> Unit) {
  if (songs.isEmpty()) return
  item("popular") { Section("Popular") }
  itemsIndexed(if (all) songs else songs.take(FEW), { i, _ -> "popular $i" }) { i, s -> ListedLine(s, playing) { play(i) } }
  if (!all && songs.size > FEW) item("more popular") { Quiet("See more", Modifier.padding(GUTTER, 8.dp), onClick = more) }
}

private const val FEW = 5

/** What others wrote, and where else they are. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AboutIt(about: About) {
  val pages = LocalUriHandler.current
  val nav = LocalNav.current
  val colours = LocalColours.current
  var whole by remember { mutableStateOf(false) }
  // A phone may have no browser.
  fun open(url: String) = runCatching { pages.openUri(url) }.onFailure { note("no page opened: $it") }
  Section("About")
  Column(Modifier.fillMaxWidth().padding(horizontal = GUTTER), Arrangement.spacedBy(8.dp)) {
    if (about.text != "") {
      Text(about.text, Modifier.clickable(onClickLabel = if (whole) "Show less" else "Show all of it") { whole = !whole }, maxLines = if (whole) Int.MAX_VALUE else 5, overflow = TextOverflow.Ellipsis)
      val page = about.page
      Text("From ${about.from}", if (page == null) Modifier else Modifier.clickable(role = Role.Button) { open(page) }, style = Type.small, color = if (page == null) colours.soft else colours.accent)
    }
    for ((what, who) in listOf("Members" to about.members, "Member of" to about.bands)) if (who.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      Text(what, Modifier.padding(vertical = 8.dp), color = colours.soft)
      for (one in who) Text(withLatin(one.name), Modifier.clickable(role = Role.Button) { nav.follow(one.to) }.padding(vertical = 8.dp), style = Type.strong)
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
      for (link in about.links) Quiet(link.name) { open(link.url) }
    }
  }
}

fun Nav.follow(to: To) = when (to) {
  is To.Here -> open(to.place)
  is To.Album -> go(Screen.Far(true, to.at))
  is To.Artist -> go(Screen.Far(false, to.at))
}
