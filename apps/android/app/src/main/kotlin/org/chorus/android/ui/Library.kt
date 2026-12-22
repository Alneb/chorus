package org.chorus.android.ui

import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.Lists
import org.chorus.android.Model
import uniffi.chorus.Album
import uniffi.chorus.AlbumOrder
import uniffi.chorus.Artist
import uniffi.chorus.At
import uniffi.chorus.By
import uniffi.chorus.Copying
import uniffi.chorus.Folder
import uniffi.chorus.Place
import uniffi.chorus.Playlist
import uniffi.chorus.Song

/** The first ones are read from this phone. */
private val KINDS = listOf("Albums", "Artists", "Playlists", "Songs", "Genres", "Composers", "Decades")
private val ORDERS = listOf(AlbumOrder.ADDED to "Newest here", AlbumOrder.TITLE to "Title", AlbumOrder.ARTIST to "Artist", AlbumOrder.YEAR to "Year")
val GUTTER = 16.dp

@Composable
fun LibraryScreen() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val lists by model.lists.collectAsStateWithLifecycle()
  var kind by rememberSaveable { mutableIntStateOf(0) }
  val places = rememberSaveableStateHolder()
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.padding(start = GUTTER, end = 4.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
      Text("Your library", Modifier.weight(1f), style = Type.title)
      Press(Glyph.KEEP, "Downloads", { nav.go(Screen.Aside(Side.DOWNLOADS)) })
      Press(Glyph.SETTINGS, "Settings", { nav.go(Screen.Settings) })
    }
    val only = onlyHere()
    val kinds = if (only) KINDS.take(4) else KINDS
    // What the server alone knows isn't listed then.
    LaunchedEffect(only) { if (kind >= kinds.size) kind = 0 }
    val chips = rememberLazyListState()
    // The chosen one is seen whole.
    LaunchedEffect(kind) {
      // After the filter's own.
      val at = kind + 1
      val seen = chips.layoutInfo.visibleItemsInfo.find { it.index == at }
      if (seen == null || seen.offset < 0 || seen.offset + seen.size > chips.layoutInfo.viewportEndOffset) chips.animateScrollToItem(at)
    }
    LazyRow(state = chips, contentPadding = PaddingValues(GUTTER, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      item("here") { OnlyHere(only) { model.onlyHere.value = it } }
      itemsIndexed(kinds) { i, says -> Quiet(says, on = i == kind) { kind = i } }
    }
    if (lists.empty) return@Column Empty()
    val shown = if (only) lists.here() else lists
    if (only && shown.songs.isEmpty() && shown.albums.isEmpty()) return@Column Message("Nothing is on this phone yet", "Open an album, an artist or a playlist and tap the arrow: its songs then play without a connection.", null) {}
    places.SaveableStateProvider("$kind $only") { Kind(kind, shown, if (only) Place.Here else Place.Songs) }
  }
}

/** Narrows whichever list is open, so it doesn't look like one of them. */
@Composable
private fun OnlyHere(on: Boolean, flip: (Boolean) -> Unit) {
  val colours = LocalColours.current
  val ink = if (on) colours.accent else colours.ink
  Row(
    Modifier
      .heightIn(min = 40.dp)
      .clip(RoundedCornerShape(20.dp))
      .border(if (on) 2.dp else 1.dp, if (on) colours.accent else colours.soft, RoundedCornerShape(20.dp))
      .toggleable(on, role = Role.Switch, onValueChange = flip)
      .padding(horizontal = 14.dp),
    Arrangement.spacedBy(6.dp),
    Alignment.CenterVertically,
  ) {
    Drawn(if (on) Glyph.CHECK else Glyph.KEEP, null, size = 16.dp, tint = ink)
    Text("On this phone", style = Type.strong, color = ink, maxLines = 1)
  }
}

/** Only what is on this phone is listed. */
@Composable
fun onlyHere(): Boolean {
  val chosen by LocalModel.current.onlyHere.collectAsStateWithLifecycle()
  return chosen ?: LocalAway.current
}

/** What of them plays without the server. */
private fun Lists.here() = copy(
  albums = albums.filter { it.here > 0u },
  artists = artists.filter { it.here > 0u },
  // One without songs was just made, perhaps right here.
  playlists = playlists.filter { it.here > 0u || it.songs == 0u },
  songs = songs.filter { it.here },
)

/** What plays without the server, said of an album, an artist or a playlist; nothing where nothing does. */
fun hereOf(here: UInt, all: UInt): String = when (here) {
  0u -> ""
  all -> " · on this phone"
  else -> " · $here on this phone"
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

@Composable
private fun Kind(kind: Int, lists: Lists, songs: Place) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  when (kind) {
    0 -> {
      val order by model.order.collectAsStateWithLifecycle()
      val now = ORDERS.indexOfFirst { it.first == order }
      Albums(lists.albums) {
        Text(
          "Sorted by: ${ORDERS[now].second}",
          Modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(onClickLabel = "Sort another way", role = Role.Button) { menus.pick("Sort albums by", ORDERS.map { it.second }, now, { model.order(ORDERS[it].first) }) }
            .padding(vertical = 8.dp),
          style = Type.small,
          color = LocalColours.current.soft,
        )
      }
    }
    1 -> LazyColumn(Modifier.fillMaxSize()) {
      items(lists.artists, { it.id }) { ArtistLine(it) { nav.open(Place.Artist(it.id)) } }
    }
    2 -> Lists(lists)
    3 -> Songs(songs, lists.songs)
    4 -> Heaps(By.GENRE)
    5 -> Heaps(By.COMPOSER)
    else -> Heaps(By.DECADE)
  }
}

/** Playlists, those in folders behind them. */
@Composable
private fun Lists(lists: Lists) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  // Folders open one in another; "back" here is the first line.
  var inside by rememberSaveable { mutableStateOf<String?>(null) }
  val here = lists.folders.find { it.id == inside }
  LazyColumn(Modifier.fillMaxSize()) {
    if (here == null) {
      item("acts") {
        Row(Modifier.fillMaxWidth().padding(horizontal = GUTTER, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
          Text(if (lists.playlists.size == 1) "1 playlist" else "${lists.playlists.size} playlists", Modifier.weight(1f), style = Type.small, color = LocalColours.current.soft)
          Quiet("New", glyph = Glyph.PLUS) { menus.open("New", "", null, model.newPlaylists(nav, menus)) }
        }
      }
      item("loved") {
        Line("Loved songs", "Every song with a heart", { nav.open(Place.Loved) }, lead = { Cover(null, "♥", 52.dp) })
      }
    } else item("up") { Line(here.name, "Back to where it is", { inside = here.within }, lead = { Cover(null, "‹", 52.dp) }) }
    items(lists.folders.filter { it.within == here?.id }, { "folder ${it.id}" }) { f ->
      val n = lists.playlists.count { it.folder == f.id }
      Line(f.name, if (n == 1) "1 playlist" else "$n playlists", { inside = f.id }, onHold = { menus.open(f.name, "", null, model.folderChoices(f, menus)) }, lead = { Cover(null, "▤", 52.dp) })
    }
    items(lists.playlists.filter { p -> p.folder.takeIf { f -> lists.folders.any { it.id == f } } == here?.id }, { it.id }) { PlaylistLine(it) { nav.open(Place.Playlist(it.id)) } }
    if (here == null) item("deleted") {
      Quiet("Deleted imports", Modifier.padding(GUTTER)) { nav.go(Screen.Aside(Side.DELETED)) }
    }
  }
}

private fun Model.newPlaylists(nav: Nav, menus: MenuHost) = listOf(
  Choice(Glyph.PLUS, "New playlist") { menus.ask(naming { name -> makePlaylist(name, null) { nav.open(Place.Playlist(it)) } }) },
  Choice(Glyph.SETTINGS, "New smart playlist, filled by rules") {
    menus.ask(Question.Name("New smart playlist", "Make it", "") { name ->
      makeSmartPlaylist(name) {
        nav.open(Place.Playlist(it))
        nav.go(Screen.Aside(Side.RULES, it))
      }
    })
  },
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
fun ArtistLine(artist: Artist, onClick: () -> Unit) {
  Line(artist.name, (if (artist.albums == 1u) "1 album" else "${artist.albums} albums") + if (artist.here > 0u) " · ${artist.here} songs on this phone".replace(" 1 songs", " 1 song") else "", onClick, Modifier.faint(artist.here), lead = { Cover(artist.cover, artist.name, 52.dp, round = true) })
}

@Composable
fun PlaylistLine(playlist: Playlist, onClick: () -> Unit) {
  Line(playlist.name, "${songs(playlist.songs.toInt())} · ${playlist.owner}${hereOf(playlist.here, playlist.songs)}", onClick, Modifier.faint(playlist.here), lead = { Covers(playlist.covers, playlist.name, 52.dp) })
}

/** The songs of `place`, a tap playing from there on. */
@Composable
private fun Songs(place: Place, songs: List<Song>) {
  val playing = playingSong()
  val model = LocalModel.current
  LazyColumn(Modifier.fillMaxSize()) {
    item("acts") { Acts(place, songs.isNotEmpty(), songs(songs.size)) }
    itemsIndexed(songs, { _, s -> s.id }) { i, song ->
      SongLine(song, song.id == playing, { model.core.play(place, At(i.toUInt(), song.id), false) })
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
  val model = LocalModel.current
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, top = 4.dp, bottom = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
    Text(facts, Modifier.weight(1f), style = Type.small, color = LocalColours.current.soft)
    Press(Glyph.SHUFFLE, "Shuffle", { model.core.play(place, null, true) }, enabled = any)
    Fill("Play", glyph = Glyph.PLAY, enabled = any) { model.core.play(place, null, false) }
  }
}

/** Albums two or more to a row, whatever the screen. */
@Composable
fun Albums(albums: List<Album>, header: @Composable () -> Unit) {
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (columns, size) = tiles(maxWidth)
    LazyVerticalGrid(
      GridCells.Fixed(columns),
      Modifier.fillMaxSize(),
      contentPadding = PaddingValues(GUTTER, 0.dp, GUTTER, GUTTER),
      horizontalArrangement = Arrangement.spacedBy(GAP),
      verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
      item("header", { androidx.compose.foundation.lazy.grid.GridItemSpan(maxLineSpan) }) { header() }
      items(albums, { it.id }) { AlbumTile(it, size) }
    }
  }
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
  val menus = LocalMenus.current
  val model = LocalModel.current
  val place = Place.Album(album.id)
  Column(
    modifier.faint(album.here).clip(RoundedCornerShape(8.dp)).combinedClickable(
      onLongClick = {
        menus.open(
          album.title, album.artist, album.cover,
          listOf(
            Choice(Glyph.PLAY, "Play", fill = true) { model.core.play(place, null, false) },
            Choice(Glyph.NEXT, "Play next") { model.core.enqueue(place, true) },
            Choice(Glyph.QUEUE, "Add to queue") { model.core.enqueue(place, false) },
            Choice(Glyph.PLUS, "Add to a playlist") { menus.ask(Question.Which(album.title, place)) },
          ),
        )
      },
    ) { nav.open(place) },
    Arrangement.spacedBy(2.dp),
  ) {
    Cover(album.cover, album.title, size)
    Text(withLatin(album.title), Modifier.padding(top = 6.dp), style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
      if (album.here > 0u && album.here == album.songs) Drawn(Glyph.KEEP, "On this phone", size = 13.dp, tint = LocalColours.current.soft)
      Text(withLatin(under), style = Type.small, color = LocalColours.current.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
  }
}
