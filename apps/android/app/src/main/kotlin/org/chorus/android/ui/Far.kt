package org.chorus.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.said
import uniffi.chorus.About
import uniffi.chorus.Far
import uniffi.chorus.Trouble

/** An album or an artist in full that the library doesn't have. */
@Composable
fun FarScreen(screen: Screen.Far) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val turn by model.turn.collectAsStateWithLifecycle()
  val keep = screen.text()
  var far by remember { mutableStateOf<Far?>(model.answers.of<Far>(keep)) }
  var problem by remember { mutableStateOf<String?>(null) }
  var again by remember { mutableIntStateOf(0) }
  LaunchedEffect(turn, again) {
    try {
      problem = null
      val got = if (screen.album) model.core.farAlbum(screen.at) else model.core.farArtist(screen.at)
      val here = got.here
      // The library has it (by now): its own page knows more.
      if (here != null) nav.instead(screen, Screen.Open(here)) else {
        far = got
        model.answers.keep(keep, got)
      }
    } catch (e: Trouble) {
      problem = e.said()
    }
  }
  val list = rememberLazyListState()
  val atTop by remember { derivedStateOf { list.firstVisibleItemIndex == 0 } }
  PageColours(if (atTop) far?.cover else null)
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.fillMaxWidth().ground(LocalTop.current).padding(start = 4.dp)) { Press(Glyph.BACK, "Back", nav::back) }
    val shown = far
    val why = problem
    when {
      shown != null -> Opened(screen, shown, list) { again++ }
      why != null -> Message(if (screen.album) "This album can’t be shown" else "This artist can’t be shown", why, "Try again") { again++ }
      else -> Text(if (screen.album) "Looking up its songs…" else "Looking up their albums…", Modifier.padding(GUTTER), color = LocalColours.current.soft)
    }
  }
}

@Composable
private fun Opened(screen: Screen.Far, far: Far, list: LazyListState, changed: () -> Unit) {
  val model = LocalModel.current
  val playing = playingSong()
  var all by rememberSaveable { mutableStateOf(false) }
  // Asked once the page is answered: by its albums the server tells an artist from a namesake.
  val about = asked<About?>(screen, null, "about ${screen.text()}") { model.core.aboutFar(far.at, screen.album) }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (_, tile) = tiles(maxWidth)
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 20.dp)) {
      item("head") { Head(screen, far, changed) }
      if (screen.album) {
        val by = far.by.joinToString(", ") { it.name }
        itemsIndexed(far.songs, { i, _ -> "song $i" }) { i, s ->
          ListedLine(s, playing, number = true, under = if (s.artist == by) "" else s.artist) { model.playListed(far.songs, i, false) }
        }
      } else {
        popular(far.songs, all, playing, { all = true }) { model.playListed(far.songs, it, false) }
      }
      items(far.shelves, { "shelf ${it.title}" }) { CardShelf(it, tile) }
      about?.let { item("about") { AboutIt(it) } }
      if (far.foot != "") item("foot") { Text(far.foot, Modifier.padding(GUTTER), style = Type.small, color = LocalColours.current.soft) }
    }
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Head(screen: Screen.Far, far: Far, changed: () -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  fun more() = menus.open(
    if (screen.album) far.title else "Popular songs of ${far.title}", far.by.joinToString(", ") { it.name }, far.cover,
    listOf(
      Choice(Glyph.NEXT, "Play next", group = Group.QUICK) { model.placeAll(far.songs) { model.enqueue(it, true, far.title) } },
      Choice(Glyph.QUEUE, "Add to queue", group = Group.QUICK) { model.placeAll(far.songs) { model.enqueue(it, false, far.title) } },
      Choice(Glyph.PLUS, "Add to a playlist", group = Group.QUICK) { model.placeAll(far.songs) { menus.ask(Question.Which(far.title, it)) } },
    ),
  )
  Tinted(far.cover, Modifier.fillMaxWidth()) {
    val colours = LocalColours.current
    Column(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, bottom = 10.dp), Arrangement.spacedBy(6.dp)) {
      BoxWithConstraints { Cover(far.cover, far.title, if (screen.album) min(maxWidth, 400.dp) else 170.dp, round = !screen.album) }
      Text(far.title, Modifier.padding(top = 10.dp), style = Type.title)
      FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        for (who in far.by) Text(who.name, Modifier.clickable(role = Role.Button) { nav.follow(who.to) }.padding(vertical = 6.dp), style = Type.strong)
      }
      Text(far.facts, color = colours.soft)
      far.saved?.let { Text(it, style = Type.small, color = colours.soft) }
      if (far.songs.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        if (screen.album && far.saved == null) Press(Glyph.HEART, "Save to your library", { model.save(far, changed) }, Modifier.offset(x = (-12).dp))
        Press(Glyph.MORE, "More about ${far.title}", ::more)
        Spacer(Modifier.weight(1f))
        Press(Glyph.SHUFFLE, "Shuffle", { model.playListed(far.songs, null, true) })
        RoundPlay(54.dp, false, { model.playListed(far.songs, null, false) })
      }
    }
  }
}
