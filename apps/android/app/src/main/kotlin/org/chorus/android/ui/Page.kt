package org.chorus.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import org.chorus.android.said
import uniffi.chorus.About
import uniffi.chorus.At
import uniffi.chorus.Card
import uniffi.chorus.Cards
import uniffi.chorus.Edition
import uniffi.chorus.Heap
import uniffi.chorus.Listed
import uniffi.chorus.Page
import uniffi.chorus.Place
import uniffi.chorus.Sorting
import uniffi.chorus.Trouble
import uniffi.chorus.WholeAlbum

/** An album, an artist, a playlist, the loved songs. There with the first frame: it is read from memory. */
@Composable
fun PageScreen(place: Place) {
  val model = LocalModel.current
  val turn by model.turn.collectAsStateWithLifecycle()
  var first by remember(place) { mutableStateOf(true) }
  var page by remember(place) { mutableStateOf(model.core.page(place)) }
  var arranging by remember(place) { mutableStateOf(false) }
  var why by remember(place) { mutableStateOf<String?>(null) }
  val asks = place is Place.Genre || place is Place.Composer || place is Place.Edition
  LaunchedEffect(place) {
    if (asks) try {
      model.core.gather(place)
      page = withContext(Dispatchers.Default) { model.core.page(place) }
    } catch (e: Trouble) {
      why = e.said()
    }
  }
  LaunchedEffect(place, turn) {
    if (first) first = false else page = withContext(Dispatchers.Default) { model.core.page(place) }
  }
  val list = rememberLazyListState()
  val atTop by remember { derivedStateOf { list.firstVisibleItemIndex == 0 } }
  // A playlist's four covers have no colour in common.
  val cover = page?.covers?.singleOrNull()
  PageColours(if (atTop) cover else null)
  Column(Modifier.fillMaxSize()) {
    if (!arranging) Row(Modifier.fillMaxWidth().ground(LocalTop.current).padding(start = 4.dp)) { Press(Glyph.BACK, "Back", LocalNav.current::back) }
    when (val p = page) {
      null -> if (asks && why == null) Text("Opening it…", Modifier.padding(GUTTER), color = LocalColours.current.soft) else Message(why ?: "No longer in the library", if (why == null) "It may have been moved or removed." else "Go back and try again.", null) {}
      else -> if (arranging && place is Place.Playlist) Arranging(place.id, p) { arranging = false } else Opened(place, p, list) { arranging = true }
    }
  }
}

@Composable
private fun Opened(place: Place, page: Page, list: LazyListState, arrange: () -> Unit) {
  val model = LocalModel.current
  val playing = playingSong()
  val album = place is Place.Album || place is Place.Edition
  val nav = LocalNav.current
  val menus = LocalMenus.current
  var all by remember { mutableStateOf(false) }
  val core = model.core
  val artist = (place as? Place.Artist)?.id
  val known = asked<List<Listed>>(place, emptyList()) { artist?.let { core.popular(it) }.orEmpty() }
  val elsewhere = asked<List<Cards>>(place, emptyList()) { artist?.let { core.elsewhere(it) }.orEmpty() }
  val near = asked<List<Card>>(place, emptyList()) { artist?.let { core.related(it) }.orEmpty() }
  val full = asked<WholeAlbum?>(page, null) { (place as? Place.Album)?.let { core.wholeAlbum(it.id) } }
  val whole = full?.songs.orEmpty()
  val about = asked<About?>(place, null) { if (place is Place.Album || artist != null) core.about(place) else null }
  val editions = asked<List<Edition>>(place, emptyList()) { (place as? Place.Album)?.let { core.editions(it.id) }.orEmpty() }
  val wrote = asked<Heap?>(place, null) { artist?.let { core.wrote(it) } }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (_, tile) = tiles(maxWidth)
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 20.dp)) {
      item("head") { Head(place, page, full, arrange) { shuffle -> if (whole.isEmpty()) core.play(place, null, shuffle) else model.playListed(whole, null, shuffle, place) } }
      if (editions.isNotEmpty()) item("editions") {
        LazyRow(contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
          items(editions, { it.place.toString() }) { e -> Quiet(e.name, on = e.shown) { if (!e.shown) nav.open(e.place) } }
        }
      }
      popular(known, all, playing, { all = true }) { model.playListed(known, it, false) }
      if (page.albums.isNotEmpty()) {
        item("albums") {
          Section("Albums")
          LazyRow(contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            items(page.albums, { it.id }) { AlbumTile(it, tile, under = it.year?.toString() ?: songs(it.songs.toInt())) }
          }
        }
      }
      items(elsewhere, { "elsewhere ${it.title}" }) { CardShelf(it.copy(title = "${it.title} you don’t have"), tile) }
      if (near.isNotEmpty()) item("near") { CardShelf(Cards("Related artists", near, true), tile) }
      if (place is Place.Artist) {
        about?.let { item("about") { AboutIt(it) } }
        wrote?.let { w -> item("wrote") { Line("Songs they wrote", w.note, { nav.open(w.place) }) } }
        if (page.songs.isNotEmpty()) item("songs") { Section("Songs") }
      }
      // Some of the album isn't here: all of it, in its order.
      itemsIndexed(whole, { i, _ -> "whole $i" }) { i, s ->
        ListedLine(s, playing, number = true, under = if (s.artist == page.by) "" else s.artist) { model.playListed(whole, i, false, place) }
      }
      if (place is Place.Playlist && page.songs.size > 1) page.order?.let { now ->
        item("order") {
          val save = Choice(Glyph.CHECK, "Save this order") {
            menus.ask(Question.Sure("Save this order?", "The songs of ${page.title} are put in the order you see, for everybody it is shared with.", "Save") { model.saveOrder(place.id) })
          }
          Sorted(model.playlistWays, now, Modifier.padding(start = GUTTER, end = GUTTER), listOfNotNull(save.takeIf { page.entries.isNotEmpty() && !own(now) })) { model.sortPlaylist(place.id, it) }
        }
      }
      // A playlist may hold a song twice: the place is part of the key.
      if (whole.isEmpty()) itemsIndexed(page.songs, { i, s -> "$i ${s.id}" }) { i, song ->
        if (album) song.disc?.takeIf { it != page.songs.getOrNull(i - 1)?.disc }?.let { disc ->
          DiscHead(disc) { core.play(Place.Picked(page.songs.filter { it.disc == disc }.map { it.id }), null, false) }
        }
        SongLine(
          song, song.id == playing, { model.core.play(place, At(i.toUInt(), song.id), false) },
          number = album,
          under = when {
            album && song.artist == page.by -> ""
            place is Place.Artist -> song.album
            else -> song.artist
          },
          more = if (place is Place.Playlist) listOfNotNull(
            page.entries.getOrNull(i)?.let { entry -> Choice(Glyph.CLOSE, "Remove from this playlist") { model.takeOut(place.id, entry) } },
          ) else emptyList(),
        )
      }
      if (page.songs.isEmpty()) {
        item("none") { Text(if (page.smart) "No song meets its rules now." else "There are no songs here yet.", Modifier.padding(GUTTER), color = LocalColours.current.soft) }
      }
      full?.let { item("whole") { WholeLine(place, it) } }
      if (album) about?.let { item("about") { AboutIt(it) } }
    }
  }
}

/** Below an album's songs: whether these are all, and a way to get the rest. */
@Composable
private fun WholeLine(place: Place, full: WholeAlbum) {
  val model = LocalModel.current
  val missing = (full.all - full.here).toInt()
  Column(Modifier.fillMaxWidth().padding(GUTTER, 10.dp), Arrangement.spacedBy(8.dp)) {
    if (!full.known) Text("Nobody could say for sure which songs this album has: these are the ones the server knows.", style = Type.text, color = LocalColours.current.soft)
    if (missing > 0 && place is Place.Album && full.canOwn) Quiet("Download the ${if (missing == 1) "missing song" else "$missing missing songs"} to the server") { model.ownAlbum(place.id) }
  }
}

/** Where another disc of an album begins. */
@Composable
private fun DiscHead(disc: String, play: () -> Unit) =
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = 4.dp, top = 10.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(disc, Modifier.weight(1f), style = Type.heading)
    Press(Glyph.PLAY, "Play $disc", play, fill = true, size = 20.dp)
  }

@Composable
fun Section(says: String) = Text(says, Modifier.padding(GUTTER, 18.dp, GUTTER, 10.dp), style = Type.heading)

/** The playlist's own order, not turned round. */
private fun own(now: Sorting) = now.by == "own" && !now.reversed

/** What can be done with all of it, and with a playlist of one's own. */
private fun acts(place: Place, page: Page, model: Model, nav: Nav, menus: MenuHost, arrange: () -> Unit): List<Choice> = buildList {
  if (page.entries.size > 1) add(
    Choice(Glyph.GRIP, "Change the order") {
      if (page.order?.let(::own) != false) arrange() else model.said.value = "Songs are moved in the playlist’s own order. Sort by it first, or save this one."
    },
  )
  if (page.songs.isNotEmpty()) {
    add(Choice(Glyph.NEXT, "Play next") { model.core.enqueue(place, true) })
    add(Choice(Glyph.QUEUE, "Add to queue") { model.core.enqueue(place, false) })
    add(Choice(Glyph.PLUS, "Add to a playlist") { menus.ask(Question.Which(page.title, place)) })
  }
  if (place is Place.Album || place is Place.Artist) {
    add(Choice(Glyph.MIX, "Start a mix") { model.mix(place) })
    add(Choice(Glyph.STAR, if (page.starred) "Starred" else "Star", fill = page.starred) { model.star(place, !page.starred) })
    add(Choice(Glyph.STAR, rated(page.stars.toInt()), fill = page.stars > 0u) { menus.ask(Question.Rate(page.title, place, page.stars.toInt())) })
    add(Choice(Glyph.MINUS, if (page.hidden) "Back into shuffle" else "Keep out of shuffle", fill = page.hidden) { model.hide(place, !page.hidden) })
  }
  ownChoice(page.songs) { model.own(place) }?.let(::add)
  if (place is Place.Album || place is Place.Artist || place is Place.Edition) add(Choice(Glyph.ALBUMS, "Which files play") { menus.files(model, place, page.title) })
  if (place is Place.Playlist) {
    add(Choice(Glyph.HEART, "Love every song") { model.lovePlaylist(place.id) })
    add(Choice(Glyph.LIST, "Copy it") { menus.ask(Question.Name("Copy the playlist", "Copy", "", "Name") { name -> model.copyPlaylist(place.id, name) { nav.open(Place.Playlist(it)) } }) })
    if (!page.smart) {
      add(Choice(Glyph.SEARCH, "Songs not found yet") { nav.go(Screen.Aside(Side.UNKNOWN, place.id)) })
      add(Choice(Glyph.HISTORY, "Changes") { nav.go(Screen.Aside(Side.CHANGES, place.id)) })
    }
  }
  if (place is Place.Playlist && page.mine) {
    if (page.smart) add(Choice(Glyph.SETTINGS, "Change its rules") { nav.go(Screen.Aside(Side.RULES, place.id)) })
    add(Choice(Glyph.ALBUMS, "Put in a folder") { menus.folder(model, place.id, page.title) })
    add(Choice(Glyph.ARTISTS, "Share") { nav.go(Screen.Aside(Side.SHARING, place.id)) })
    add(Choice(Glyph.EDIT, "Rename") { menus.ask(Question.Name("Rename the playlist", "Rename", page.title) { model.renamePlaylist(place.id, it) }) })
    add(
      Choice(Glyph.TRASH, "Delete the playlist") {
        menus.ask(Question.Sure("Delete ${page.title}?", "The songs stay in your library.", "Delete") { model.deletePlaylist(place.id) { nav.back() } })
      },
    )
  }
}

@Composable
private fun Head(place: Place, page: Page, full: WholeAlbum?, arrange: () -> Unit, play: (shuffle: Boolean) -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  Tinted(page.covers.singleOrNull(), Modifier.fillMaxWidth()) {
    val colours = LocalColours.current
    Column(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, bottom = 10.dp), Arrangement.spacedBy(6.dp)) {
      if (place is Place.Artist) Cover(page.covers.firstOrNull(), page.title, 170.dp, round = true)
      else BoxWithConstraints { Covers(page.covers, page.title, if (place is Place.Album || place is Place.Edition) min(maxWidth, 400.dp) else 210.dp) }
      Text(withLatin(page.title), Modifier.padding(top = 10.dp), style = Type.title)
      Row(verticalAlignment = Alignment.CenterVertically) {
        val to = page.byId
        if (page.by != "") Text(
          withLatin(page.by),
          Modifier.weight(1f, fill = false).then(if (to == null) Modifier else Modifier.clickable(role = Role.Button) { nav.open(Place.Artist(to)) }).padding(vertical = 8.dp),
          style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        Text(if (page.by == "") page.facts else " · ${page.facts}", style = Type.text, color = colours.soft)
      }
      full?.takeIf { it.here < it.all }?.let { Text("${it.here} of ${songs(it.all.toInt())} on the server", style = Type.number, color = colours.soft) }
      val all = page.songs.size
      if (page.kept && page.here.toInt() < all) Text(if (LocalAway.current) "${page.here} of $all are here; the rest wait for your server" else "Downloading: ${page.here} of $all", style = Type.number, color = colours.soft)
      Row(Modifier.fillMaxWidth().padding(vertical = 4.dp).offset(x = (-12).dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        if (place is Place.Album || place is Place.Artist || place is Place.Playlist || place == Place.Loved) Press(
          if (page.kept) Glyph.GOT else Glyph.KEEP,
          if (page.kept) "On this phone; tap to remove" else "Keep on this phone",
          { model.keep(place, !page.kept) },
          tint = if (page.kept) colours.accent else colours.ink,
          enabled = page.songs.isNotEmpty() || page.kept,
        )
        Press(Glyph.MORE, "More about ${page.title}", { menus.open(page.title, page.by, page.covers.firstOrNull(), acts(place, page, model, nav, menus, arrange)) })
      }
    }
    Row(Modifier.align(Alignment.BottomEnd).padding(end = GUTTER, bottom = 14.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
      Press(Glyph.SHUFFLE, "Shuffle", { play(true) }, enabled = page.songs.isNotEmpty())
      RoundPlay(54.dp, false, { play(false) }, enabled = page.songs.isNotEmpty())
    }
  }
}
