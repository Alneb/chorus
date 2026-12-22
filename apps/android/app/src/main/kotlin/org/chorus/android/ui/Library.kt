package org.chorus.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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
      Press(Glyph.SETTINGS, "Settings", { nav.go(Screen.Settings) })
    }
    val chips = rememberLazyListState()
    // The chosen one is seen whole.
    LaunchedEffect(kind) {
      val seen = chips.layoutInfo.visibleItemsInfo.find { it.index == kind }
      if (seen == null || seen.offset < 0 || seen.offset + seen.size > chips.layoutInfo.viewportEndOffset) chips.animateScrollToItem(kind)
    }
    LazyRow(state = chips, contentPadding = PaddingValues(GUTTER, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      itemsIndexed(KINDS) { i, says -> Quiet(says, on = i == kind) { kind = i } }
    }
    if (lists.empty) return@Column Empty()
    places.SaveableStateProvider(kind) { Kind(kind, lists) }
  }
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
private fun Kind(kind: Int, lists: Lists) {
  val model = LocalModel.current
  val nav = LocalNav.current
  when (kind) {
    0 -> {
      val order by model.order.collectAsStateWithLifecycle()
      Albums(lists.albums) {
        Text(
          "Sorted by: ${ORDERS.first { it.first == order }.second}",
          Modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(onClickLabel = "Sort another way", role = Role.Button) { model.order(ORDERS[(ORDERS.indexOfFirst { it.first == order } + 1) % ORDERS.size].first) }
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
    3 -> Songs(Place.Songs, lists.songs)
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
      item("loved") {
        Line("Loved songs", "Every song with a heart", { nav.open(Place.Loved) }, lead = { Cover(null, "♥", 52.dp) })
      }
      item("new") {
        NewPlaylistLine { menus.ask(naming { name -> model.makePlaylist(name, null) { nav.open(Place.Playlist(it)) } }) }
      }
      item("smart") {
        Line("New smart playlist", "Rules fill it", {
          menus.ask(Question.Name("New smart playlist", "Make it", "") { name ->
            model.makeSmartPlaylist(name) {
              nav.open(Place.Playlist(it))
              nav.go(Screen.Aside(Side.RULES, it))
            }
          })
        }, lead = { Cover(null, "+", 52.dp) })
      }
    } else item("up") { Line(here.name, "Back to where it is", { inside = here.within }, lead = { Cover(null, "‹", 52.dp) }) }
    items(lists.folders.filter { it.within == here?.id }, { "folder ${it.id}" }) { f ->
      val n = lists.playlists.count { it.folder == f.id }
      Line(f.name, if (n == 1) "1 playlist" else "$n playlists", { inside = f.id }, onHold = { menus.open(f.name, "", null, model.folderChoices(f, menus)) }, lead = { Cover(null, "▤", 52.dp) })
    }
    items(lists.playlists.filter { p -> p.folder.takeIf { f -> lists.folders.any { it.id == f } } == here?.id }, { it.id }) { PlaylistLine(it) { nav.open(Place.Playlist(it.id)) } }
    if (here == null) item("deleted") { Line("Deleted imports", "Playlists an import leaves out", { nav.go(Screen.Aside(Side.DELETED)) }, lead = { Cover(null, "×", 52.dp) }) }
  }
}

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

@Composable
fun ArtistLine(artist: Artist, onClick: () -> Unit) {
  Line(artist.name, if (artist.albums == 1u) "1 album" else "${artist.albums} albums", onClick, lead = { Cover(artist.cover, artist.name, 52.dp, round = true) })
}

@Composable
fun PlaylistLine(playlist: Playlist, onClick: () -> Unit) {
  Line(playlist.name, "${songs(playlist.songs.toInt())} · ${playlist.owner}", onClick, lead = { Covers(playlist.covers, playlist.name, 52.dp) })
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
    modifier.clip(RoundedCornerShape(8.dp)).combinedClickable(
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
    Text(withLatin(under), style = Type.small, color = LocalColours.current.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
  }
}
