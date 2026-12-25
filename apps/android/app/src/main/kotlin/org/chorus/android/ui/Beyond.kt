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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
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
import uniffi.chorus.About
import uniffi.chorus.Card
import uniffi.chorus.Cards
import uniffi.chorus.Listed
import uniffi.chorus.Place
import uniffi.chorus.To

// What the library doesn't hold, drawn the same on every page that shows it.

/** `gone`: what the person did away with; a tap takes that back. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun CardTile(card: Card, size: Dp, round: Boolean, modifier: Modifier = Modifier, gone: Boolean = false, onHold: (() -> Unit)? = null, onClick: () -> Unit) {
  Column(
    modifier.width(size).clip(RoundedCornerShape(8.dp)).combinedClickable(role = Role.Button, onLongClick = onHold, onClick = onClick),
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
    items(shelf.cards) { card ->
      val here = (card.to as? To.Here)?.place?.takeIf { it.pickable() }
      if (here == null) CardTile(card, tile, shelf.round) { nav.follow(card.to) }
      else Picked(here) { mark, tap, hold -> CardTile(card, tile, shelf.round, mark, onHold = hold, onClick = tap { nav.follow(card.to) }) }
    }
  }
}

/** A song, here or not. One that isn't gets its place when its menu is opened, or when it is picked. */
@Composable
fun ListedLine(listed: Listed, playing: String?, number: Boolean = false, under: String = listed.artist, onClick: () -> Unit) {
  val picking = LocalPicking.current
  val song = listed.song ?: picking.placed[listed.play]?.copy(number = listed.number?.toString())
  if (song != null) return SongLine(song, song.id == playing, onClick, number = number, under = under)
  val model = LocalModel.current
  val menus = LocalMenus.current
  val colours = LocalColours.current
  val menu = { model.place(listed) { menus.song(it) } }
  val pick = {
    model.place(listed) {
      picking.placed[listed.play] = it
      if (!picking.has(Place.Song(it.id))) picking.toggle(it)
    }
  }
  Line(
    listed.title, under, { if (picking.on) pick() else onClick() },
    Modifier.alpha(if (LocalAway.current) 0.45f else 1f),
    onHold = pick,
    lead = {
      if (number) Box(Modifier.size(28.dp), Alignment.Center) { Text(listed.number?.toString() ?: "–", style = Type.number, color = colours.soft) }
      else Cover(listed.cover, listed.title, 46.dp)
    },
  ) {
    if (listed.explicit) Explicit()
    Drawn(Glyph.STREAM, "Not in your library", size = 15.dp, tint = colours.soft)
    if (listed.durationMs > 0u) Text(clock(listed.durationMs.toLong()), style = Type.number, color = colours.soft)
    Press(Glyph.MORE, "More about ${listed.title}", menu, size = 20.dp, tint = colours.soft)
  }
}

/** The songs an artist is known for: the first five, the rest when asked. */
fun LazyListScope.popular(songs: List<Listed>, all: Boolean, playing: String?, more: () -> Unit, play: (Int) -> Unit) {
  if (songs.isEmpty()) return
  item("popular") { Section("Popular") }
  itemsIndexed(if (all) songs else songs.take(FEW), { i, _ -> "popular $i" }, { _, _ -> "song" }) { i, s -> ListedLine(s, playing) { play(i) } }
  if (!all && songs.size > FEW) item("more popular") { Quiet("See more", Modifier.padding(GUTTER, 8.dp), onClick = more) }
}

private const val FEW = 5

/** The whole concerts of an artist on YouTube, to listen to. Looked for when somebody asks: every search counts
 *  against what YouTube lets the server ask. */
@Composable
fun Concerts(name: String) {
  val model = LocalModel.current
  var wanted by rememberSaveable(name) { mutableStateOf(false) }
  Column {
    Section("Concerts")
    if (!wanted) Quiet("Look for whole concerts on YouTube", Modifier.padding(GUTTER, 8.dp)) { wanted = true }
    else {
      var silent by remember(name) { mutableStateOf<String?>(null) }
      val found = asked<List<Listed>?>(name, null, "concerts $name", { silent = it }) { model.core.concerts(name) }
      val why = silent
      val playing = playingSong()
      when {
        found == null && why != null -> {
          Soft(why)
          Quiet("Try again", Modifier.padding(GUTTER, 8.dp)) { wanted = false }
        }
        found == null -> Asking(true, "Looking on YouTube", Modifier.padding(GUTTER, 8.dp))
        found.isEmpty() -> Soft("YouTube has no whole concert of theirs.")
        else -> found.forEachIndexed { i, s -> ListedLine(s, playing) { model.playListed(found, i, false) } }
      }
    }
  }
}

/** What others wrote, and where else they are. `name`: what to look for at Discogs when nobody says which page it is.
 *  `labels`: of an album of the library, known without the server too. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AboutIt(about: About?, name: String, labels: List<String> = emptyList(), title: String = "About") {
  val pages = LocalUriHandler.current
  val nav = LocalNav.current
  val colours = LocalColours.current
  var whole by remember { mutableStateOf(false) }
  // A phone may have no browser.
  fun open(url: String) = runCatching { pages.openUri(url) }.onFailure { note("no page opened: $it") }
  Section(title)
  Column(Modifier.fillMaxWidth().padding(horizontal = GUTTER), Arrangement.spacedBy(8.dp)) {
    if (about != null && about.text != "") {
      Text(about.text, Modifier.clickable(onClickLabel = if (whole) "Show less" else "Show all of it") { whole = !whole }, maxLines = if (whole) Int.MAX_VALUE else 5, overflow = TextOverflow.Ellipsis)
      val page = about.page
      Text("From ${about.from}", if (page == null) Modifier else Modifier.presses { open(page) }, style = Type.small, color = if (page == null) colours.soft else colours.accent)
    }
    if (labels.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      Text("Label", Modifier.heightIn(min = 48.dp).wrapContentHeight(), color = colours.soft)
      for (label in labels) Text(withLatin(label), Modifier.presses { nav.open(Place.Label(label)) }, style = Type.strong)
    }
    if (about == null) return@Column
    if (about.series.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      Text("Series", Modifier.heightIn(min = 48.dp).wrapContentHeight(), color = colours.soft)
      for (one in about.series) Text(withLatin(one.name), Modifier.presses { nav.open(Place.Series(one.id)) }, style = Type.strong)
    }
    for ((what, who) in listOf("Members" to about.members, "Member of" to about.bands)) if (who.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      Text(what, Modifier.heightIn(min = 48.dp).wrapContentHeight(), color = colours.soft)
      for (one in who) Text(withLatin(one.name), Modifier.presses { nav.follow(one.to) }, style = Type.strong)
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
      about.discogs?.let { at -> if (at == "search") Quiet("Look on Discogs") { nav.go(Screen.Discogs("search/$name")) } else Quiet("Discogs") { nav.go(Screen.Discogs(at)) } }
      for (link in about.links) Quiet(link.name) { open(link.url) }
    }
  }
}

fun Nav.follow(to: To) = when (to) {
  is To.Here -> open(to.place)
  is To.Album -> go(Screen.Far(true, to.at))
  is To.Artist -> go(Screen.Far(false, to.at))
}
