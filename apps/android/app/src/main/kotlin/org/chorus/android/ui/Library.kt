package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.Lists
import org.chorus.android.Model
import uniffi.chorus.Album
import uniffi.chorus.Artist
import uniffi.chorus.At
import uniffi.chorus.Browsed
import uniffi.chorus.By
import uniffi.chorus.Copying
import uniffi.chorus.Folder
import uniffi.chorus.Place
import uniffi.chorus.Playlist
import uniffi.chorus.Song
import uniffi.chorus.SortWay
import uniffi.chorus.Sorting
import uniffi.chorus.Where

/** The first ones are read from this phone. */
private val KINDS = listOf("Albums", "Artists", "Playlists", "Songs", "Genres", "Composers", "Decades")
val PLAYLISTS = KINDS.indexOf("Playlists")
val GUTTER = 16.dp

/** Where the music of the lists is: its mark, and how it is said. */
private val WHERES = linkedMapOf(
  Where.ALL to (Glyph.STREAM to "Everything"),
  Where.SERVER to (Glyph.SERVER to "On the server"),
  Where.PHONE to (Glyph.DEVICE to "On this phone"),
)

@Composable
fun LibraryScreen() {
  if (LocalGuest.current) return GuestLists()
  val model = LocalModel.current
  val menus = LocalMenus.current
  val nav = LocalNav.current
  val part by model.part.collectAsStateWithLifecycle()
  val at by model.where.collectAsStateWithLifecycle()
  val whole by model.lists.collectAsStateWithLifecycle()
  var kind by rememberSaveable { mutableIntStateOf(0) }
  val places = rememberSaveableStateHolder()
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.padding(start = GUTTER, end = 4.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
      Column(Modifier.weight(1f)) {
        Text("Your library", style = Type.title)
        if (kind < 4 && at != Where.ALL) Text(WHERES.getValue(at).second, style = Type.small, color = LocalColours.current.soft)
      }
      // The other lists come from the server whole.
      if (kind < 4) Press(WHERES.getValue(at).first, "Which music", {
        menus.pick("Which music", WHERES.values.map { it.second }, WHERES.keys.indexOf(at), { model.show(WHERES.keys.elementAt(it)) }, "For albums, artists, playlists and songs.")
      }, state = WHERES.getValue(at).second)
      Press(Glyph.KEEP, "Downloads", { nav.go(Screen.Aside(Side.DOWNLOADS)) })
      Press(Glyph.SETTINGS, "Settings", { nav.go(Screen.Settings) })
    }
    val kinds = if (at == Where.PHONE) KINDS.take(4) else KINDS
    // What the server alone knows isn't listed then.
    LaunchedEffect(at) { if (kind >= kinds.size) kind = 0 }
    val chips = rememberLazyListState()
    // The chosen one is seen whole.
    LaunchedEffect(kind) {
      val seen = chips.layoutInfo.visibleItemsInfo.find { it.index == kind }
      if (seen == null || seen.offset < 0 || seen.offset + seen.size > chips.layoutInfo.viewportEndOffset) chips.animateScrollToItem(kind)
    }
    LazyRow(state = chips, contentPadding = PaddingValues(GUTTER, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      itemsIndexed(kinds) { i, says -> Quiet(says, on = i == kind) { kind = i } }
    }
    if (whole.empty) return@Column Empty()
    val loved by model.onlyLoved.collectAsStateWithLifecycle()
    val shown = remember(part, loved) { part.lists.run { if (loved) loved() else this } }
    if (part.at == Where.PHONE && !loved && shown.songs.isEmpty() && shown.albums.isEmpty()) return@Column Message("Nothing is on this phone yet", "Open an album, an artist or a playlist and tap the arrow: its songs then play without a connection.", null) {}
    if (part.at == Where.SERVER && !loved && shown.songs.isEmpty() && shown.albums.isEmpty()) return@Column Message("The server has no files yet", "Add a music folder there, or have it download what you play: an album’s or a song’s menu has Download to the server.", null) {}
    places.SaveableStateProvider("$kind ${part.at}") { Kind(kind, shown, part.at) }
  }
}

/** The playlists are left as they are: a heart is for music. */
fun Lists.loved() = copy(albums = albums.filter { it.loved }, artists = artists.filter { it.loved }, songs = songs.filter { it.loved })

/** What plays without the server, said of an album, an artist or a playlist; nothing where nothing does. */
fun hereOf(here: UInt, all: UInt): String = when (here) {
  0u -> ""
  all -> " · on this phone"
  else -> " · $here of $all here"
}

/** The same in a list of one part of the library: how much of it that part has. */
fun partOf(part: Where, files: UInt, here: UInt, all: UInt): String = when {
  part != Where.SERVER -> hereOf(here, all)
  files == all -> ""
  else -> " · $files of $all on the server"
}

/** Why there is no music yet. */
@Composable
fun Empty() {
  val model = LocalModel.current
  val status by model.status.collectAsStateWithLifecycle()
  when (status.copying) {
    Copying.DONE -> Message("Nothing here yet", "Albums appear once the server has some.", null) {}
    Copying.OFFLINE -> Message("The server can't be reached", "This phone has no copy of your library yet.", "Try again") { model.core.awake() }
    else -> Message("Getting your library", "It is copied once, and is here from then on, with or without a connection.", null) {}
  }
}

/** One of the library's lists. */
@Composable
fun Kind(kind: Int, lists: Lists, at: Where) {
  when (kind) {
    0 -> Albums(lists.albums, at)
    1 -> Artists(lists.artists)
    2 -> Lists(lists)
    3 -> Songs(lists.songs, at)
    4 -> Heaps(By.GENRE)
    5 -> Heaps(By.COMPOSER)
    else -> Heaps(By.DECADE)
  }
}

/** Over a list: its order, and what else changes how it is looked at. */
@Composable
private fun Tools(list: Browsed, modifier: Modifier = Modifier, hearts: Boolean = true, more: @Composable () -> Unit = {}) {
  val model = LocalModel.current
  val colours = LocalColours.current
  val sorting by model.sorting.collectAsStateWithLifecycle()
  Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
    Sorted(model.ways.getValue(list), sorting.getValue(list), Modifier.weight(1f, fill = false)) { model.sort(list, it) }
    Spacer(Modifier.weight(0.01f))
    if (hearts) {
      val loved by model.onlyLoved.collectAsStateWithLifecycle()
      Press(Glyph.HEART, "Only what you love", { model.onlyLoved.value = !loved }, fill = loved, size = 20.dp, tint = if (loved) colours.accent else colours.soft, state = if (loved) "On" else "Off")
    }
    more()
  }
}

/** The order a list is in; a tap offers the others. `more`: what else can be done with it. */
@Composable
fun Sorted(ways: List<SortWay>, now: Sorting, modifier: Modifier = Modifier, more: List<Choice> = emptyList(), pick: (String) -> Unit) {
  val menus = LocalMenus.current
  val colours = LocalColours.current
  val way = ways.find { it.by == now.by } ?: ways.first()
  fun said(w: SortWay, turned: Boolean) = listOf(w.says, if (turned) w.turned else w.usual).filter { it != "" }.joinToString(", ")
  Row(
    modifier
      .heightIn(min = 48.dp)
      .clip(RoundedCornerShape(8.dp))
      .clickable(onClickLabel = "Sort another way", role = Role.Button) {
        menus.open(
          "Sort by", "The one in use turns round.", null,
          ways.map { w -> Choice(if (w == way) Glyph.GOT else Glyph.RING, said(w, w == way && now.reversed)) { pick(w.by) } } + more,
        )
      },
    Arrangement.spacedBy(4.dp),
    Alignment.CenterVertically,
  ) {
    Text(said(way, now.reversed), style = Type.small, color = colours.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
    Drawn(Glyph.DOWN, null, size = 14.dp, tint = colours.soft)
  }
}

/** Said in a list with nothing in it: the heart's doing, mostly. */
@Composable
private fun NoHearts() {
  val model = LocalModel.current
  val loved by model.onlyLoved.collectAsStateWithLifecycle()
  Column(Modifier.padding(GUTTER), Arrangement.spacedBy(12.dp)) {
    Text(if (loved) "Only what you love is listed, and nothing here has a heart yet." else "There is nothing here yet.", style = Type.text, color = LocalColours.current.soft)
    if (loved) Quiet("Show everything") { model.onlyLoved.value = false }
  }
}

@Composable
private fun Artists(artists: List<Artist>) {
  val nav = LocalNav.current
  val at = rememberLazyListState()
  ToTop { at.animateScrollToItem(0) }
  val jumps = remember(artists) { jumps(artists.map { it.letter }) }
  Letters(jumps, { at.scrollToItem(it + 1) }) {
    LazyColumn(Modifier.fillMaxSize(), at, PaddingValues(end = if (jumps.isEmpty()) 0.dp else RAIL)) {
      item("tools") { Tools(Browsed.ARTISTS, Modifier.padding(start = GUTTER, end = 4.dp)) }
      if (artists.isEmpty()) item("none") { NoHearts() }
      items(artists, { it.id }) { a -> Picked(Place.Artist(a.id)) { mark, tap, hold -> ArtistLine(a, mark, hold, tap { nav.open(Place.Artist(a.id)) }) } }
    }
  }
}

/** From this many playlists on, they can be found by name. */
const val MANY_PLAYLISTS = 8

/** Playlists, those in folders behind them. */
@Composable
private fun Lists(lists: Lists) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  // Folders open one in another; back goes up, as the first line does.
  var inside by rememberSaveable { mutableStateOf<String?>(null) }
  val here = lists.folders.find { it.id == inside }
  BackHandler(here != null && !LocalPicking.current.on) { inside = here?.within }
  var words by rememberSaveable { mutableStateOf("") }
  val named = remember(lists, words) { if (words.isBlank()) null else lists.playlists.filter { hasWords(words, it.name) } }
  val at = rememberLazyListState()
  ToTop {
    inside = null
    at.animateScrollToItem(0)
  }
  val folders = lists.folders.filter { it.within == here?.id }
  val rows = remember(lists, here) { lists.playlists.filter { p -> p.folder.takeIf { f -> lists.folders.any { it.id == f } } == here?.id } }
  val jumps = remember(rows, named == null) { if (named == null || here != null) jumps(rows.map { it.letter }) else emptyList() }
  // The lines over the first playlist: at the top the field, the count, the order and the loved songs; in a folder the way up.
  val before = folders.size + if (here != null) 1 else 2 + listOf(lists.playlists.size >= MANY_PLAYLISTS, lists.playlists.size > 1).count { it }
  Letters(jumps, { at.scrollToItem(it + before) }) { LazyColumn(Modifier.fillMaxSize().keyboardAway(), at, PaddingValues(end = if (jumps.isEmpty()) 0.dp else RAIL)) {
    if (here == null && lists.playlists.size >= MANY_PLAYLISTS) item("find") { Find(words, "Find a playlist", Modifier.padding(vertical = 6.dp)) { words = it } }
    // By name they are found in every folder.
    if (named != null && here == null) {
      if (named.isEmpty()) item("no words") { Soft("No playlist is called that.") }
      items(named, { it.id }) { p -> Picked(Place.Playlist(p.id)) { mark, tap, hold -> PlaylistLine(p, mark, hold, tap { nav.open(Place.Playlist(p.id)) }) } }
      return@LazyColumn
    }
    if (here == null) {
      item("acts") {
        Row(Modifier.fillMaxWidth().padding(horizontal = GUTTER, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
          Text(if (lists.playlists.size == 1) "1 playlist" else "${lists.playlists.size} playlists", Modifier.weight(1f), style = Type.small, color = LocalColours.current.soft)
          Quiet("New", glyph = Glyph.PLUS) { menus.open("New", "", null, model.newPlaylists(nav, menus, null)) }
        }
      }
      if (lists.playlists.size > 1) item("tools") { Tools(Browsed.PLAYLISTS, Modifier.padding(start = GUTTER, end = 4.dp), hearts = false) }
      item("loved") {
        Line("Loved songs", "Every song with a heart", { nav.open(Place.Loved) }, lead = { Cover(null, "♥", 52.dp) })
      }
    } else item("up") { Line(here.name, "Back to where it is", { inside = here.within }, lead = { Cover(null, "‹", 52.dp) }) { Quiet("New", Modifier.padding(end = 12.dp), glyph = Glyph.PLUS) { menus.open("New", "In ${here.name}", null, model.newPlaylists(nav, menus, here)) } } }
    items(folders, { "folder ${it.id}" }) { f ->
      val n = lists.playlists.count { it.folder == f.id }
      val more = { menus.open(f.name, "", null, model.folderChoices(f, menus)) }
      Line(f.name, if (n == 1) "1 playlist" else "$n playlists", { inside = f.id }, onHold = more, lead = { Cover(null, "▤", 52.dp) }) {
        Press(Glyph.MORE, "More about ${f.name}", more, size = 20.dp, tint = LocalColours.current.soft)
      }
    }
    items(rows, { it.id }) { p -> Picked(Place.Playlist(p.id)) { mark, tap, hold -> PlaylistLine(p, mark, hold, tap { nav.open(Place.Playlist(p.id)) }) } }
    if (here == null) item("deleted") {
      Quiet("Deleted playlists", Modifier.padding(GUTTER)) { nav.go(Screen.Aside(Side.DELETED)) }
    }
  } }
}

private fun Model.newPlaylists(nav: Nav, menus: MenuHost, within: Folder?) = listOfNotNull(
  Choice(Glyph.PLUS, "New playlist") { menus.ask(naming { name -> makePlaylist(name, null, within) { nav.open(Place.Playlist(it)) } }) },
  Choice(Glyph.SETTINGS, "New smart playlist, filled by rules") {
    menus.ask(Question.Name("New smart playlist", "Make it", "") { name ->
      makeSmartPlaylist(name, within) {
        nav.open(Place.Playlist(it))
        nav.go(Screen.Aside(Side.RULES, it))
      }
    })
  }.takeUnless { guest.value },
  Choice(Glyph.ALBUMS, "New folder") { menus.ask(Question.Name("New folder", "Make it", "") { attempt { core.makeFolder(it, within?.id) } }) },
)

private fun Model.folderChoices(f: Folder, menus: MenuHost) = listOf(
  Choice(Glyph.EDIT, "Rename") { menus.ask(Question.Name("Rename the folder", "Rename", f.name) { attempt { core.renameFolder(f.id, it) } }) },
  Choice(Glyph.TRASH, "Delete the folder") {
    menus.ask(Question.Sure("Delete ${f.name}?", "The playlists in it are kept.", "Delete") { attempt { core.deleteFolder(f.id) } })
  },
)

/** Which folder a playlist goes into. */
fun MenuHost.folder(model: Model, playlist: String, name: String) {
  fun put(folder: String?) = model.attempt { model.core.putInFolder(playlist, folder) }
  open(
    "Put in a folder", name, null,
    listOf(
      Choice(Glyph.PLUS, "New folder") { ask(Question.Name("New folder", "Make it", "") { model.attempt { model.core.putInFolder(playlist, model.core.makeFolder(it, null)) } }) },
      Choice(Glyph.LIST, "In no folder") { put(null) },
    ) + model.core.folders().map { f -> Choice(Glyph.ALBUMS, f.name) { put(f.id) } },
  )
}

/** Away from the server, what can't be heard steps back. */
@Composable
fun Modifier.faint(here: UInt): Modifier = if (LocalAway.current && here == 0u) alpha(0.45f) else this

@Composable
fun ArtistLine(artist: Artist, modifier: Modifier = Modifier, onHold: (() -> Unit)? = null, onClick: () -> Unit) {
  Line(artist.name, (if (artist.albums == 1u) "1 album" else "${artist.albums} albums") + if (artist.here > 0u) " · ${artist.here} songs on this phone".replace(" 1 songs", " 1 song") else "", onClick, modifier.faint(artist.here), onHold = onHold, lead = { Cover(artist.cover, artist.name, 52.dp, round = true) }) { if (onHold != null) MoreOf(Place.Artist(artist.id), artist.name) }
}

@Composable
fun PlaylistLine(playlist: Playlist, modifier: Modifier = Modifier, onHold: (() -> Unit)? = null, onClick: () -> Unit) {
  Line(playlist.name, "${songs(playlist.songs.toInt())} · ${playlist.owner}${hereOf(playlist.here, playlist.songs)}", onClick, modifier.faint(playlist.here), onHold = onHold, lead = { Covers(playlist.covers, playlist.name, 52.dp) }) { if (onHold != null) MoreOf(Place.Playlist(playlist.id), playlist.name) }
}

/** The songs, a tap playing the list as it is shown from there on. */
@Composable
private fun Songs(songs: List<Song>, at: Where) {
  val playing = playingSong()
  val model = LocalModel.current
  val loved by model.onlyLoved.collectAsStateWithLifecycle()
  val sorting by model.sorting.collectAsStateWithLifecycle()
  val usual = sorting.getValue(Browsed.SONGS).let { !it.reversed && it.by == model.ways.getValue(Browsed.SONGS).first().by }
  val place = remember(songs, at, loved, usual) {
    when {
      loved || !usual -> Place.Picked(songs.map { it.id })
      at == Where.PHONE -> Place.Here
      at == Where.SERVER -> Place.Picked(songs.map { it.id })
      else -> Place.Songs
    }
  }
  val rows = rememberLazyListState()
  ToTop { rows.animateScrollToItem(0) }
  val jumps = remember(songs) { jumps(songs.map { it.letter }) }
  Letters(jumps, { rows.scrollToItem(it + 2) }) {
    LazyColumn(Modifier.fillMaxSize(), rows, PaddingValues(end = if (jumps.isEmpty()) 0.dp else RAIL)) {
      item("acts") { Acts(place, songs.isNotEmpty(), songs(songs.size)) }
      item("tools") { Tools(Browsed.SONGS, Modifier.padding(start = GUTTER, end = 4.dp)) }
      if (songs.isEmpty()) item("none") { NoHearts() }
      itemsIndexed(songs, { _, s -> s.id }) { i, song ->
        SongLine(song, song.id == playing, { model.play(place, At(i.toUInt(), song.id), false) })
      }
    }
  }
}

@Composable
fun playingSong(): String? {
  val heard by LocalModel.current.player.collectAsStateWithLifecycle()
  return heard.player.song?.id?.takeUnless { heard.player.remembered }
}

/** Play and shuffle, side by side with what is there. */
@Composable
fun Acts(place: Place, any: Boolean, facts: String) {
  // The list says itself that it is empty.
  if (!any) return
  val model = LocalModel.current
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, top = 4.dp, bottom = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
    Text(facts, Modifier.weight(1f), style = Type.small, color = LocalColours.current.soft)
    Press(Glyph.SHUFFLE, "Shuffle", { model.play(place, null, true) })
    Fill("Play", glyph = Glyph.PLAY) { model.play(place, null, false) }
  }
}

/** Albums as covers, two or more to a row whatever the screen, or as lines. */
@Composable
private fun Albums(albums: List<Album>, part: Where) {
  val model = LocalModel.current
  val lines by model.asLines.collectAsStateWithLifecycle()
  val jumps = remember(albums) { jumps(albums.map { it.letter }) }
  val end = if (jumps.isEmpty()) 0.dp else RAIL
  val tools: @Composable (Modifier) -> Unit = { modifier ->
    Tools(Browsed.ALBUMS, modifier) {
      Press(if (lines) Glyph.ALBUMS else Glyph.LIST, if (lines) "Show covers" else "Show lines", { model.asLines(!lines) }, size = 20.dp, tint = LocalColours.current.soft)
    }
  }
  if (lines) {
    val at = rememberLazyListState()
    ToTop { at.animateScrollToItem(0) }
    Letters(jumps, { at.scrollToItem(it + 1) }) {
      LazyColumn(Modifier.fillMaxSize(), at, PaddingValues(end = end)) {
        item("tools") { tools(Modifier.padding(start = GUTTER, end = 4.dp)) }
        if (albums.isEmpty()) item("none") { NoHearts() }
        items(albums, { it.id }) { AlbumLine(it, part) }
      }
    }
  } else BoxWithConstraints(Modifier.fillMaxSize()) {
    val (columns, size) = tiles(maxWidth - (end - GUTTER).coerceAtLeast(0.dp))
    val at = rememberLazyGridState()
    ToTop { at.animateScrollToItem(0) }
    Letters(jumps, { at.scrollToItem(it + 1) }) {
      LazyVerticalGrid(
        GridCells.Fixed(columns),
        Modifier.fillMaxSize(),
        at,
        contentPadding = PaddingValues(GUTTER, 0.dp, maxOf(GUTTER, end), GUTTER),
        horizontalArrangement = Arrangement.spacedBy(GAP),
        verticalArrangement = Arrangement.spacedBy(18.dp),
      ) {
        item("tools", { GridItemSpan(maxLineSpan) }) { tools(Modifier) }
        if (albums.isEmpty()) item("none", { GridItemSpan(maxLineSpan) }) { NoHearts() }
        items(albums, { it.id }) { AlbumTile(it, size, under = it.artist + partOf(part, it.files, it.here, it.songs)) }
      }
    }
  }
}

@Composable
private fun AlbumLine(album: Album, part: Where) {
  val nav = LocalNav.current
  val place = Place.Album(album.id)
  val under = listOfNotNull(album.artist, album.year?.toString()).joinToString(" · ") + partOf(part, album.files, album.here, album.songs)
  Picked(place) { mark, tap, hold ->
    Line(album.title, under, tap { nav.open(place) }, mark.faint(album.here), onHold = hold, lead = { Cover(album.cover, album.title, 52.dp) }) { MoreOf(place, album.title) }
  }
}

/** Something of a list that can be picked by holding it, as songs are: how it is marked when it is, what a tap does
 *  then instead, and what holding it does. */
@Composable
fun Picked(place: Place, row: @Composable (mark: Modifier, tap: (() -> Unit) -> () -> Unit, hold: () -> Unit) -> Unit) {
  val picking = LocalPicking.current
  val on = picking.has(place)
  val accent = LocalColours.current.accent
  val mark = if (!picking.on) Modifier else Modifier
    .semantics { selected = on }
    .then(if (on) Modifier.background(LocalColours.current.hover, RoundedCornerShape(8.dp)).border(2.dp, accent, RoundedCornerShape(8.dp)) else Modifier)
  row(mark, { act -> { if (picking.on) picking.toggle(place) else act() } }, { picking.toggle(place) })
}

/** The menu of an album, an artist or a playlist, at the end of its row. */
@Composable
fun MoreOf(place: Place, name: String) {
  val menus = LocalMenus.current
  val model = LocalModel.current
  val nav = LocalNav.current
  val picking = LocalPicking.current
  Press(Glyph.MORE, "More about $name", { menus.place(place, model, nav, picking) }, size = 20.dp, tint = LocalColours.current.soft)
}

private val GAP = 14.dp

/** How many tiles fit a row of `width`, and how wide each is. */
fun tiles(width: Dp): Pair<Int, Dp> {
  val room = width - GUTTER * 2
  val columns = ((room + GAP) / (150.dp + GAP)).toInt().coerceAtLeast(2)
  return columns to (room - GAP * (columns - 1)) / columns
}

@Composable
fun AlbumTile(album: Album, size: Dp, modifier: Modifier = Modifier, under: String = album.artist) {
  val nav = LocalNav.current
  val place = Place.Album(album.id)
  Picked(place) { mark, tap, hold -> Column(
    // As wide as its cover: in a row that scrolls, a long title would widen it.
    modifier.width(size).faint(album.here).then(mark).clip(RoundedCornerShape(8.dp)).combinedClickable(onLongClick = hold, onClick = tap { nav.open(place) }),
    Arrangement.spacedBy(2.dp),
  ) {
    Cover(album.cover, album.title, size)
    Text(withLatin(album.title), Modifier.padding(top = 6.dp), style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
      if (album.here > 0u && album.here == album.songs) Drawn(Glyph.KEPT, "On this phone", size = 13.dp, tint = LocalColours.current.soft)
      Text(withLatin(under), style = Type.small, color = LocalColours.current.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
  } }
}
