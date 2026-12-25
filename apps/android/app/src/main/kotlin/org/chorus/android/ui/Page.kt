package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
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
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import java.text.Normalizer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import uniffi.chorus.About
import uniffi.chorus.Album
import uniffi.chorus.At
import uniffi.chorus.Card
import uniffi.chorus.Cards
import uniffi.chorus.Edition
import uniffi.chorus.Gap
import uniffi.chorus.Heap
import uniffi.chorus.Listed
import uniffi.chorus.Own
import uniffi.chorus.Page
import uniffi.chorus.Place
import uniffi.chorus.Ranked
import uniffi.chorus.Song
import uniffi.chorus.Sorting
import uniffi.chorus.To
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
  var why by remember(place) { mutableStateOf<Trouble?>(null) }
  val asks = place is Place.Genre || place is Place.Composer || place is Place.Edition || place is Place.Series
  var tries by remember(place) { mutableIntStateOf(0) }
  LaunchedEffect(place, tries) {
    if (asks) try {
      why = null
      model.core.gather(place)
      page = withContext(Dispatchers.Default) { model.core.page(place) }
    } catch (e: Trouble) {
      why = e
    }
  }
  LaunchedEffect(place, turn) {
    if (first) first = false else page = withContext(Dispatchers.Default) { model.core.page(place) }
  }
  val list = rememberPlace()
  val atTop by remember { derivedStateOf { list.firstVisibleItemIndex == 0 } }
  // A playlist's four covers have no colour in common.
  val cover = page?.covers?.singleOrNull()
  PageColours(if (atTop) cover else null)
  Column(Modifier.fillMaxSize()) {
    if (!arranging) Row(Modifier.fillMaxWidth().ground(LocalTop.current).padding(start = 4.dp)) { Press(Glyph.BACK, "Back", LocalNav.current::back) }
    when (val p = page) {
      null -> {
        val nav = LocalNav.current
        val problem = why
        when {
          problem != null -> Unopened("This page can’t be opened now", problem) { tries++ }
          asks -> Soft("Opening it…")
          else -> Message("No longer in the library", "It may have been moved or removed.", "Go back") { nav.back() }
        }
      }
      else -> if (arranging && place is Place.Playlist) Arranging(place.id, p) { arranging = false } else Opened(place, p, list) { arranging = true }
    }
  }
}

/** A row of a page: a song with its place among all of the page's, or one of a playlist nobody could tell. */
private sealed interface Entry {
  val key: String
  data class Is(val i: Int, val song: Song) : Entry { override val key get() = "$i ${song.id}" }
  data class Lost(val n: Int, val gap: Gap) : Entry { override val key get() = "lost ${gap.entry ?: n}" }
}

/** Those with `words`, each in its place. */
private fun rows(page: Page, words: String): List<Entry> = buildList {
  val lost = page.gaps.groupBy({ it.at.toInt() }, { it })
  var n = 0
  for (i in 0..page.songs.size) {
    for (gap in lost[i].orEmpty()) if (hasWords(words, "${gap.title} ${gap.artist}")) add(Entry.Lost(n++, gap))
    page.songs.getOrNull(i)?.takeIf { hasWords(words, it) }?.let { add(Entry.Is(i, it)) }
  }
}

@Composable
private fun Opened(place: Place, page: Page, list: LazyListState, arrange: () -> Unit) {
  val model = LocalModel.current
  val playing = playingSong()
  val album = place is Place.Album || place is Place.Edition
  val nav = LocalNav.current
  var all by rememberSaveable { mutableStateOf(false) }
  var words by rememberSaveable { mutableStateOf("") }
  val shown = remember(page, words) { rows(page, words) }
  val core = model.core
  val away = LocalAway.current
  val artist = (place as? Place.Artist)?.id
  // Under this name what the server says of it is kept until one comes back.
  val id = Screen.Open(place).text()
  // Why their songs or albums elsewhere aren't told, said once for both.
  var silent by remember(place) { mutableStateOf<String?>(null) }
  val known = asked<List<Listed>>(place, emptyList(), "popular $id", { silent = it ?: silent }) { artist?.let { core.popular(it) }.orEmpty() }
  val most = asked<List<Ranked>>(place, emptyList(), "most $id") { artist?.let { core.mostOf(it) }.orEmpty() }
  val elsewhere = asked<List<Cards>>(place, emptyList(), "elsewhere $id", { silent = it ?: silent }) { artist?.let { core.elsewhere(it) }.orEmpty() }
  val also = asked<List<Song>>(place, emptyList(), "also $id") { artist?.let { core.alsoOn(it) }.orEmpty() }
  val near = asked<List<Card>>(place, emptyList(), "near $id") { artist?.let { core.related(it) }.orEmpty() }
  val full = asked<WholeAlbum?>(page, null, "whole $id") { (place as? Place.Album)?.let { core.wholeAlbum(it.id) } }
  val whole = full?.songs.orEmpty()
  val about = asked<About?>(place, null, "about $id") { if (place is Place.Album || artist != null) core.about(place) else null }
  val editions = asked<List<Edition>>(place, emptyList(), "editions $id") { (place as? Place.Album)?.let { core.editions(it.id) }.orEmpty() }
  val wrote = asked<Heap?>(place, null, "wrote $id") { artist?.let { core.wrote(it) } }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (_, tile) = tiles(maxWidth)
    LazyColumn(Modifier.fillMaxSize().keyboardAway(), list, PaddingValues(bottom = 20.dp)) {
      item("head") { Head(place, page, full, arrange) { shuffle -> if (whole.isEmpty()) model.play(place, null, shuffle) else model.playListed(whole, null, shuffle, place) } }
      page.follows?.let { item("follows") { FollowedFrom(it) } }
      if (editions.isNotEmpty()) item("editions") { Editions(editions) }
      popular(known, all, playing, { all = true }) { model.playListed(known, it, false) }
      if (most.isNotEmpty()) item("most") { Column { Top("You play most", most) } }
      if (page.albums.isNotEmpty()) item("albums") { AlbumShelf(page.albums, tile) }
      items(elsewhere, { "elsewhere ${it.title}" }) { CardShelf(it.copy(title = "${it.title} you don’t have"), tile) }
      if (also.isNotEmpty()) item("also") { Section("Also on") }
      itemsIndexed(also, { _, s -> "also ${s.id}" }, { _, _ -> "song" }) { i, s ->
        SongLine(s, s.id == playing, { model.play(Place.Picked(also.map { it.id }), At(i.toUInt(), s.id), false) }, under = s.album)
      }
      // Without the server every page is what this phone has, and the app says so.
      silent?.takeIf { !away && (known.isEmpty() || elsewhere.isEmpty()) }?.let { why -> item("silent") { Soft("They may have more songs and albums. $why") } }
      if (near.isNotEmpty()) item("near") { CardShelf(Cards("Related artists", near, true), tile) }
      if (place is Place.Artist) {
        about?.let { item("about") { AboutIt(it, page.title) } }
        wrote?.let { w -> item("wrote") { Line("Songs they wrote", w.note, { nav.open(w.place) }) } }
      }
      if (page.songs.isNotEmpty() && (place is Place.Artist || page.albums.isNotEmpty())) item("songs") { Section("Songs") }
      // Some of the album isn't here: all of it, in its order.
      itemsIndexed(whole, { i, _ -> "whole $i" }, { _, _ -> "song" }) { i, s ->
        ListedLine(s, playing, number = true, under = if (s.artist == page.by) "" else s.artist) { model.playListed(whole, i, false, place) }
      }
      if (place is Place.Playlist && page.songs.size > 1) page.order?.let { now ->
        item("order") { Ordered(place, page, now) }
      }
      // A playlist may hold a song twice: the place is part of the key.
      if (!album && whole.isEmpty() && page.songs.size >= LONG) item("find") { Find(words, "Find in ${page.title}") { words = it } }
      if (whole.isEmpty()) items(shown, { it.key }, { if (it is Entry.Is) "song" else "lost" }) { row ->
        val (i, song) = when (row) {
          is Entry.Lost -> { (place as? Place.Playlist)?.let { GapLine(it, row.gap) }; return@items }
          is Entry.Is -> row
        }
        if (album) song.disc?.takeIf { it != page.songs.getOrNull(i - 1)?.disc }?.let { disc ->
          DiscHead(disc) { model.play(Place.Picked(page.songs.filter { it.disc == disc }.map { it.id }), null, false) }
        }
        PageSong(place, page, i, song, song.id == playing)
      }
      if (shown.isEmpty() && words != "") item("no words") { Soft("No song here has those words.") }
      if (page.songs.isEmpty() && page.gaps.isEmpty()) {
        item("none") { NoSongs(place, page) }
      }
      if (full?.known == false) item("whole") {
        Text("There may be more songs on this album.", Modifier.padding(GUTTER, 10.dp), color = LocalColours.current.soft)
      }
      if (album && (about != null || page.labels.isNotEmpty())) item("about") { AboutIt(about, "${page.by} ${page.title}", page.labels) }
    }
  }
}

/** The editions of an album: the one shown, and the way to the others. */
@Composable
private fun Editions(all: List<Edition>) {
  val nav = LocalNav.current
  LazyRow(contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
    items(all, { it.place.toString() }) { e -> Quiet(e.name, on = e.shown) { if (!e.shown) nav.open(e.place) } }
  }
}

@Composable
private fun AlbumShelf(albums: List<Album>, tile: Dp) {
  Section("Albums")
  LazyRow(contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
    items(albums, { it.id }) { AlbumTile(it, tile, under = it.year?.toString() ?: songs(it.songs.toInt())) }
  }
}

/** How a playlist is sorted, and a way to keep that order for good. */
@Composable
private fun Ordered(list: Place.Playlist, page: Page, now: Sorting) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val save = Choice(Glyph.CHECK, "Save this order") {
    menus.ask(Question.Sure("Save this order?", "The songs of ${page.title} are put in the order you see, for everybody it is shared with.", "Save") { model.saveOrder(list.id) })
  }
  Sorted(model.playlistWays, now, Modifier.padding(start = GUTTER, end = GUTTER), listOfNotNull(save.takeIf { page.entries.isNotEmpty() && !own(now) })) { model.sortPlaylist(list.id, it) }
}

/** The song that stands at `i` on this page. */
@Composable
fun PageSong(place: Place, page: Page, i: Int, song: Song, playing: Boolean) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val album = place is Place.Album || place is Place.Edition
  val guess = place is Place.Playlist && i.toUInt() in page.guesses
  // Which song it is, is for who may change the list to say.
  val doubt = page.entries.getOrNull(i)?.takeIf { guess }?.let { entry -> { which(model, menus, (place as Place.Playlist).id, entry) } }
  SongLine(
    song, playing, { model.play(place, At(i.toUInt(), song.id), false) },
    number = album,
    under = when {
      album && song.artist == page.by -> ""
      place is Place.Artist -> song.album
      guess -> "Best guess · ${song.artist}"
      else -> song.artist
    },
    doubt = doubt,
    more = if (place is Place.Playlist) listOfNotNull(
      doubt?.let { Choice(Glyph.SEARCH, "Is this the song?", act = it) },
      page.entries.getOrNull(i)?.let { entry -> Choice(Glyph.CLOSE, "Remove from this playlist", group = Group.LAST) { model.takeOut(place.id, entry, song.title) } },
    ) else emptyList(),
  )
}

/** Say which song a best guess is: the guess itself, or another it was chosen from. */
private fun which(model: Model, menus: MenuHost, list: String, entry: String) = model.attempt {
  val doubt = model.core.guessOffers(list, entry)
  val offers = doubt.songs
  fun take(o: Listed) = model.then({ model.core.pickEntry(list, entry, o.play) }) { model.said.value = "“${o.title}” it is" }
  if (offers.isEmpty()) model.said.value = "This song was found meanwhile."
  else menus.open(
    "Is this the song?", "The playlist says ${doubt.asked}", offers[0].cover,
    offers.mapIndexed { i, o ->
      if (i == 0) Choice(Glyph.CHECK, "Yes, it’s ${offers[0].title} · ${offers[0].artist}") { take(o) }
      else Choice(Glyph.RING, listOf(o.title, o.artist, clock(o.durationMs.toLong())).filter { it != "" }.joinToString(" · ")) { take(o) }
    } + Choice(Glyph.SEARCH, "Another song…") { menus.ask(Question.Song(doubt.asked, doubt.words, list, entry)) },
  )
}

/** A list without songs: how they come into it, and the way to them. */
@Composable
private fun NoSongs(place: Place, page: Page) {
  val nav = LocalNav.current
  // Nobody here adds to one that follows another.
  val list = place is Place.Playlist && page.follows == null
  Column(Modifier.padding(GUTTER), Arrangement.spacedBy(12.dp)) {
    Text(
      when {
        page.smart -> "No song meets its rules now."
        list && page.mine -> "No songs yet. “Add to a playlist” is in every menu."
        place == Place.Loved -> "No songs yet. Tap the heart of a song you love."
        else -> "No songs yet."
      },
      color = LocalColours.current.soft,
    )
    if (list && page.mine) {
      if (page.smart) Quiet("Change its rules", glyph = Glyph.SETTINGS) { nav.go(Screen.Aside(Side.RULES, (place as Place.Playlist).id)) }
      else Quiet("Search for songs", glyph = Glyph.SEARCH) { nav.tab(Screen.Search) }
    }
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
fun Section(says: String) = Text(says, Modifier.padding(GUTTER, 18.dp, GUTTER, 10.dp).semantics { heading() }, style = Type.heading)

/** The playlist's own order, not turned round. */
private fun own(now: Sorting) = now.by == "own" && !now.reversed

/** What can be done with an album, an artist or a playlist. `arrange`: only on its own page. */
fun acts(place: Place, page: Page, model: Model, nav: Nav, menus: MenuHost, picking: Picking, arrange: (() -> Unit)?): List<Choice> = buildList {
  val record = place is Place.Album || place is Place.Artist
  val list = place as? Place.Playlist
  if (page.songs.isNotEmpty()) {
    add(Choice(Glyph.PLAY, "Play", fill = true, group = Group.QUICK) { model.play(place, null, false) })
    add(Choice(Glyph.QUEUE, "Play next", group = Group.QUICK) { model.enqueue(place, true, page.title) })
    add(Choice(Glyph.LIST, "Add to queue", group = Group.QUICK) { model.enqueue(place, false, page.title) })
    add(Choice(Glyph.PLUS, "Add to a playlist", group = Group.QUICK) { menus.ask(Question.Which(page.title, place)) })
    add(Choice(Glyph.SHUFFLE, "Shuffle", group = Group.PLAY) { model.play(place, null, true) })
  }
  if (page.songs.isNotEmpty() && (record || list != null || place is Place.Genre)) add(Choice(Glyph.MIX, "Start radio", group = Group.PLAY) { model.radio(place) })
  if (record) {
    add(Choice(Glyph.MINUS, if (page.hidden) "Back into shuffle" else "Keep out of shuffle", fill = page.hidden, group = Group.PLAY) { model.hide(place, !page.hidden, page.title) })
  }
  if (record || place is Place.Edition) add(Choice(Glyph.DISC, "Which files play", group = Group.PLAY) { menus.files(model, place, page.title) })
  // Keeping songs on the phone, loving a whole list and sharing one are not a guest's.
  val member = !model.guest.value
  // On its own page there is a button for both.
  if (arrange == null) ownChoice(page.songs) { model.own(place) }?.let(::add)
  if (arrange == null && keepable(place) && member) add(Choice(Glyph.KEEP, if (page.kept) "Remove from this phone" else "Download to this phone", fill = page.kept, group = Group.LIBRARY) { menus.keeping(place, page, model) })
  if (record) {
    add(Choice(Glyph.HEART, if (page.starred) "Loved" else "Love", fill = page.starred, group = Group.LIBRARY) { model.star(place, !page.starred) })
    if (place is Place.Artist) add(Choice(if (page.refused) Glyph.ARTISTS else Glyph.NO_ARTIST, if (page.refused) "Play this artist again" else "No more of this artist", group = Group.LIBRARY) { model.refuse(place.id, page.title, !page.refused) })
    add(starsChoice(page.stars.toInt()) { model.rate(place, it) })
  }
  if (place is Place.Artist && member) add(Choice(Glyph.EDIT, "Change genres", group = Group.LIBRARY) { model.changeGenres(place.id, page.title, menus) })
  if (record && member) add(wantChoice(To.Here(place), page.title, place is Place.Artist, model))
  if (list != null && member) add(Choice(Glyph.HEART, "Love every song", group = Group.LIBRARY) { model.lovePlaylist(list.id) })
  page.byId?.takeIf { place is Place.Album || place is Place.Composer }?.let { id -> add(Choice(Glyph.ARTISTS, "Go to the artist", group = Group.GO) { nav.open(Place.Artist(id)) }) }
  if (list != null) {
    val check = page.gaps.size + page.guesses.size
    if (check > 0) add(Choice(Glyph.SEARCH, "Songs to check ($check)", group = Group.GO) { nav.go(Screen.Aside(Side.UNKNOWN, list.id)) })
    if (!page.smart) {
      add(Choice(Glyph.HISTORY, "Changes", group = Group.GO) { nav.go(Screen.Aside(Side.CHANGES, list.id)) })
    }
    if (arrange != null && page.entries.size > 1) add(
      Choice(Glyph.GRIP, "Change the order", group = Group.MORE) {
        if (page.order?.let(::own) != false) arrange() else model.said.value = "Sort by the playlist’s own order first, or save this one."
      },
    )
    if (page.mine) {
      if (page.smart) add(Choice(Glyph.SETTINGS, "Change its rules", group = Group.MORE) { nav.go(Screen.Aside(Side.RULES, list.id)) })
      add(Choice(Glyph.EDIT, "Rename", group = Group.MORE) { menus.ask(Question.Name("Rename the playlist", "Rename", page.title) { model.renamePlaylist(list.id, it) }) })
      if (member) add(Choice(Glyph.ARTISTS, "Share", group = Group.MORE) { nav.go(Screen.Aside(Side.SHARING, list.id)) })
      if (member && page.follows == null) add(Choice(Glyph.GLOBE, "Keep on ListenBrainz", group = Group.MORE) { nav.go(Screen.Aside(Side.LISTENBRAINZ, list.id)) })
      add(Choice(Glyph.FOLDER, "Put in a folder", group = Group.MORE) { menus.folder(model, list.id, page.title) })
    }
    add(Choice(Glyph.PLUS, "Save a copy", group = Group.MORE) { menus.ask(Question.Name("Copy the playlist", "Copy", "", "Name") { name -> model.copyPlaylist(list.id, name) { nav.open(Place.Playlist(it)) } }) })
  }
  if (record || list != null) add(Choice(Glyph.GOT, "Pick several", group = Group.MORE) { if (!picking.has(place)) picking.toggle(place) })
  if (list != null && page.mine) add(
    Choice(Glyph.TRASH, "Delete the playlist", group = Group.LAST) {
      menus.ask(Question.Sure("Delete ${page.title}?", if (member) "The songs stay in your library." else "You can bring it back for 30 days.", "Delete") { model.deletePlaylist(list.id) { if ((nav.stack.last() as? Screen.Open)?.place == place) nav.back() } })
    },
  )
}

/** Keep it on this phone, or no longer: what is here already goes only when that is meant, for getting it back takes the server and time. */
private fun MenuHost.keeping(place: Place, page: Page, model: Model) {
  if (!page.kept || page.here == 0u) model.keep(place, !page.kept, page.title, here = page.here.toInt() >= page.songs.size)
  else ask(Question.Sure("Remove ${page.title} from this phone?", "It stays in your library, and streams from the server.", "Remove") { model.keep(place, false, page.title) })
}

/** This phone or the server: two different things, so each says what it is for. */
private fun MenuHost.downloads(place: Place, page: Page, full: WholeAlbum?, model: Model) {
  val album = place as? Place.Album
  // Of an album the server can also get what nobody has played yet.
  val missing = maxOf(page.songs.count { it.own == Own.CAN }, if (album != null && full?.canOwn == true) (full.all - full.here).toInt() else 0)
  fun own() {
    val go = { if (album != null) model.ownAlbum(album.id) else model.own(place) }
    if (missing < MANY) go()
    else ask(Question.Sure("Download ${songs(missing)} to the server?", "It downloads one after another, so this can take a while.", "Download", go))
  }
  open(
    page.title, "The phone plays it offline, the server gives it to all your devices.", page.covers.singleOrNull(),
    listOfNotNull(
      when {
        !keepable(place) -> null
        page.kept -> Choice(Glyph.CLOSE, "Remove from this phone") { keeping(place, page, model) }
        else -> Choice(Glyph.PHONE, "To this phone: ${songs(page.songs.size)}") { keeping(place, page, model) }
      },
      when {
        missing > 0 -> Choice(Glyph.GET, "To the server: ${songs(missing)}", act = ::own)
        page.songs.any { it.own == Own.COMING } -> Choice(Glyph.GET, "On their way to the server", on = false) {}
        page.songs.isNotEmpty() && page.songs.all { it.streams == null } -> Choice(Glyph.CHECK, "All of it is on the server", on = false) {}
        else -> null
      },
    ),
  )
}

/** It can be kept on this phone as a whole. */
private fun keepable(place: Place) = place is Place.Album || place is Place.Artist || place is Place.Playlist || place == Place.Loved

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Head(place: Place, page: Page, full: WholeAlbum?, arrange: () -> Unit, play: (shuffle: Boolean) -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val picking = LocalPicking.current
  Tinted(page.covers.singleOrNull(), Modifier.fillMaxWidth()) {
    val colours = LocalColours.current
    Column(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, bottom = 10.dp), Arrangement.spacedBy(6.dp)) {
      if (place is Place.Artist) Cover(page.covers.firstOrNull(), page.title, 170.dp, round = true)
      else BoxWithConstraints { Covers(page.covers, page.title, headCover(maxWidth)) }
      Text(withLatin(page.title), Modifier.padding(top = 10.dp), style = Type.title)
      // A long name has a line of its own, the facts then come under it.
      FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        val to = page.byId
        if (page.by != "") Text(
          withLatin(page.by),
          Modifier.align(Alignment.CenterVertically).then(if (to == null) Modifier else Modifier.presses { nav.open(Place.Artist(to)) }),
          style = Type.strong, maxLines = 3, overflow = TextOverflow.Ellipsis,
        )
        Text(page.facts, Modifier.align(Alignment.CenterVertically), style = Type.text, color = colours.soft)
      }
      if (place is Place.Artist) PlayedOften(place)
      full?.takeIf { it.here < it.all }?.let { Text("${it.here} of ${songs(it.all.toInt())} on the server", style = Type.number, color = colours.soft) }
      val all = page.songs.size
      if (page.kept && page.here.toInt() < all) {
        val missed = page.songs.count { it.missed }
        Text(arrivingSays(page.here.toInt(), all, missed, LocalAway.current), style = Type.number, color = colours.soft)
        if (missed > 0 && !LocalAway.current) Quiet("Try again", onClick = model::retryDownloads)
      }
      // Close together: all of them fit beside the play button, on a narrow phone too.
      Row(Modifier.fillMaxWidth().padding(vertical = 4.dp).offset(x = (-12).dp), verticalAlignment = Alignment.CenterVertically) {
        if (place is Place.Album || place is Place.Artist) Press(
          Glyph.HEART,
          if (place is Place.Album) "Love this album" else "Love this artist",
          { model.star(place, !page.starred) },
          fill = page.starred,
          tint = if (page.starred) colours.accent else colours.ink,
          state = if (page.starred) "On" else "Off",
        )
        if (!LocalGuest.current && (keepable(place) || page.songs.any { it.own != Own.NO })) DownloadButton(page) { menus.downloads(place, page, full, model) }
        Press(Glyph.MORE, "More about ${page.title}", { menus.open(page.title, page.by, page.covers.firstOrNull(), acts(place, page, model, nav, menus, picking, arrange)) })
      }
    }
    Row(Modifier.align(Alignment.BottomEnd).padding(end = GUTTER, bottom = 14.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
      Press(Glyph.SHUFFLE, "Shuffle", { play(true) }, enabled = page.songs.isNotEmpty())
      RoundPlay(54.dp, false, { play(false) }, enabled = page.songs.isNotEmpty())
    }
  }
}

/** From this many songs on, a list is worth looking through by words. */
private const val LONG = 20

private fun plain(text: String) = Normalizer.normalize(text, Normalizer.Form.NFKD).filter { it.isLetterOrDigit() || it.isWhitespace() }.lowercase()

/** Every word is somewhere in it, for a song its title, artist or album; accents don't count. */
fun hasWords(words: String, song: Song) = hasWords(words, "${song.title} ${song.artist} ${song.album}")

fun hasWords(words: String, inside: String): Boolean {
  val asked = plain(words).split(' ').filter { it != "" }
  val name = plain(inside)
  return asked.all { it in name }
}
