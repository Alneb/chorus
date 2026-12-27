package org.chorus.android.ui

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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.About
import uniffi.chorus.Cards
import uniffi.chorus.Far
import uniffi.chorus.To
import uniffi.chorus.Trouble

/** An album or an artist in full that the library doesn't have. */
@Composable
fun FarScreen(screen: Screen.Far) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val turn by model.turn.collectAsStateWithLifecycle()
  val keep = screen.text()
  var far by remember { mutableStateOf<Far?>(model.answers.of<Far>(keep)) }
  var problem by remember { mutableStateOf<Trouble?>(null) }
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
      problem = e
    }
  }
  val list = rememberPlace()
  val atTop by remember { derivedStateOf { list.firstVisibleItemIndex == 0 } }
  PageColours(if (atTop) far?.cover else null)
  Column(Modifier.fillMaxSize()) {
    BackRow(nav::back)
    val shown = far
    val why = problem
    when {
      shown != null -> Opened(screen, shown, list) { again++ }
      why != null -> Unopened(if (screen.album) "This album can’t be shown" else "This artist can’t be shown", why) { again++ }
      else -> Coming(screen)
    }
  }
}

/** What is known before the server has answered: an artist's name, and that something comes. */
@Composable
private fun Coming(screen: Screen.Far) {
  val name = screen.at.removePrefix("name:").takeIf { !screen.album && it != screen.at }
  Column(Modifier.fillMaxWidth().padding(horizontal = GUTTER), Arrangement.spacedBy(10.dp)) {
    if (name != null) {
      Cover(null, name, 170.dp, round = true)
      Text(name, style = Type.title)
    }
    Asking(true, if (screen.album) "Looking up its songs" else "Looking up their albums")
  }
}

@Composable
private fun Opened(screen: Screen.Far, page: Far, list: LazyListState, changed: () -> Unit) {
  val model = LocalModel.current
  val playing = playingSong()
  // Asked once the page is answered: by its albums the server tells an artist from a namesake.
  val about = asked<About?>(screen, null, "about ${screen.text()}") { model.core.aboutFar(page.at, screen.album) }
  val notes = asked<About?>(screen, null, "notes ${screen.text()}") { if (screen.album) model.core.bandcampNotesFar(page.at) else null }
  // An artist's songs take longer than the albums.
  val known = if (screen.album) null else rememberPopular(screen.at) { model.core.farSongs(screen.at) }
  val far = if (known == null) page else page.copy(songs = known.songs.orEmpty())
  val songs = known?.let { rememberArtistSongs(screen, it, emptyList(), 0) }
  val records = rememberDiscography(null, null, page.albums)
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (columns, tile) = tiles(maxWidth)
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 20.dp)) {
      item("head") { Head(screen, far, changed) }
      if (screen.album) {
        val by = far.by.joinToString(", ") { it.name }
        itemsIndexed(far.songs, { i, _ -> "song $i" }, { _, _ -> "song" }) { i, s ->
          ListedLine(s, playing, number = true, under = if (s.artist == by) "" else s.artist) { model.playListed(far.songs, i, false) }
        }
      } else {
        if (songs != null) artistSongs(far.title, songs, playing, model) { }
        discography(records, far.title, columns, tile)
      }
      if (far.foot != "") item("foot") { Text(far.foot, Modifier.padding(GUTTER), style = Type.small, color = LocalColours.current.soft) }
      if (far.near.isNotEmpty()) item("near") { CardShelf(Cards("Near artists you have", far.near, true), tile) }
      about?.ties?.takeIf { it.isNotEmpty() }?.let { item("ties") { Ties(it) } }
      notes?.let { item("notes") { AboutIt(it, far.title, title = "From the artist") } }
      about?.let { item("about") { AboutIt(it, (far.by.map { w -> w.name } + far.title).joinToString(" ")) } }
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
    far.title, if (screen.album) far.by.joinToString(", ") { it.name } else "Their popular songs", far.cover,
    farChoices(if (screen.album) To.Album(far.at) else To.Artist(far.at), far.title, model, menus, far.songs.takeIf { it.isNotEmpty() }),
  )
  Tinted(far.cover, Modifier.fillMaxWidth()) {
    val colours = LocalColours.current
    val tv = LocalTv.current
    val cover: @Composable () -> Unit = {
      BoxWithConstraints { Cover(far.cover, far.title, if (!screen.album) 170.dp else if (tv) 190.dp else headCover(maxWidth), round = !screen.album) }
    }
    val words: @Composable () -> Unit = {
      Text(far.title, Modifier.padding(top = 10.dp), style = Type.title)
      FlowRow(horizontalArrangement = Arrangement.spacedBy(if (tv) 24.dp else 12.dp)) {
        for (who in far.by) Text(who.name, Modifier.presses { nav.follow(who.to) }, style = Type.strong)
      }
      Text(far.facts, color = colours.soft)
      far.saved?.let { Text(it, style = Type.small, color = colours.soft) }
    }
    val aside = if (tv) Modifier else Modifier.offset(x = (-12).dp)
    val buttons: @Composable () -> Unit = {
      if (screen.album && far.saved == null) Press(Glyph.HEART, "Save to your library", { model.save(far, changed) }, aside)
      Press(Glyph.MORE, "More about ${far.title}", ::more, aside)
    }
    val shuffle: @Composable () -> Unit = { Press(Glyph.SHUFFLE, "Shuffle", { model.playListed(far.songs, null, true) }, enabled = far.songs.isNotEmpty()) }
    val start: @Composable () -> Unit = { RoundPlay(54.dp, false, { model.playListed(far.songs, null, false) }, enabled = far.songs.isNotEmpty()) }
    if (tv) TvHead(cover, words, start) {
      shuffle()
      buttons()
    } else Column(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, bottom = 10.dp), Arrangement.spacedBy(6.dp)) {
      cover()
      words()
      if (far.songs.isNotEmpty() || !screen.album) Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        buttons()
        Spacer(Modifier.weight(1f))
        shuffle()
        start()
      }
    }
  }
}
