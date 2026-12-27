package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.DEVICE
import org.chorus.android.Lists
import uniffi.chorus.Artist
import uniffi.chorus.At
import uniffi.chorus.Browsed
import uniffi.chorus.By
import uniffi.chorus.Copying
import uniffi.chorus.Place
import uniffi.chorus.Reached
import uniffi.chorus.Song
import uniffi.chorus.SortWay
import uniffi.chorus.Sorting
import uniffi.chorus.Where

/** The first ones are read from this phone. */
private val KINDS = listOf("Albums", "Artists", "Playlists", "Songs", "Genres", "Composers", "Decades")
val PLAYLISTS = KINDS.indexOf("Playlists")
/** The first kinds are the music itself; the others are ways to look at it. */
private const val MUSIC = 4
val GUTTER = 16.dp

/** Where the music of the lists is: its mark, and how it is said. */
private val WHERES = linkedMapOf(
  Where.ALL to (Glyph.SONGS to "Everything"),
  Where.SERVER to (Glyph.SERVER to "On the server"),
  Where.PHONE to (Glyph.PHONE to "On this $DEVICE"),
)

/** The way to the downloads; while songs come to this phone it is a ring that fills. */
@Composable
private fun ToDownloads(go: () -> Unit) {
  val status by LocalModel.current.status.collectAsStateWithLifecycle()
  val got = (status.wanted - status.left).toInt()
  if (status.left == 0u) return Press(Glyph.KEEP, "Downloads", go)
  Box(Modifier.size(48.dp).clip(CircleShape).clickable(role = Role.Button, onClick = go).semantics { stateDescription = "$got of ${status.wanted} songs are on this $DEVICE" }, Alignment.Center) {
    Arriving(if (got > 0) got.toFloat() / status.wanted.toInt() else null, "Downloads")
  }
}

@Composable
fun LibraryScreen() {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val nav = LocalNav.current
  val part by model.part.collectAsStateWithLifecycle()
  val at by model.where.collectAsStateWithLifecycle()
  val whole by model.lists.collectAsStateWithLifecycle()
  var kind by rememberSaveable { mutableIntStateOf(0) }
  val places = rememberSaveableStateHolder()
  // Playlists are all listed, wherever their songs are.
  val parted = kind < MUSIC && kind != PLAYLISTS
  // A guest has no files on the server: that part would always be empty.
  val wheres = if (model.core.adds() || at == Where.SERVER) WHERES else WHERES - Where.SERVER
  Column(Modifier.fillMaxSize()) {
    // As high with the line under the title as without: choosing a part doesn't move the page.
    Row(Modifier.padding(start = GUTTER, end = 4.dp, top = 8.dp).heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
      Column(Modifier.weight(1f)) {
        Text("Your library", Modifier.semantics { heading() }, style = Type.title)
        if (parted && at != Where.ALL) Text(WHERES.getValue(at).second, style = Type.small, color = LocalColours.current.soft)
      }
      // The other lists come from the server whole.
      if (parted) Press(WHERES.getValue(at).first, "Which music", {
        menus.pick("Which music", wheres.values.map { it.second }, wheres.keys.indexOf(at), { model.show(wheres.keys.elementAt(it)) }, "For albums, artists and songs.")
      }, state = WHERES.getValue(at).second)
      ToDownloads { nav.go(Screen.Aside(Side.DOWNLOADS)) }
      Press(Glyph.SETTINGS, "Settings", { nav.go(Screen.Settings) })
    }
    val kinds = if (at == Where.PHONE) KINDS.take(MUSIC) else KINDS
    // What the server alone knows isn't listed then.
    LaunchedEffect(at) { if (kind >= kinds.size) kind = 0 }
    val chips = rememberLazyListState()
    // Wanted stands after the music itself: at the end of the row nobody found it.
    val shop by model.atBandcamp.collectAsStateWithLifecycle()
    val chip = kind + if (at == Where.PHONE || kind < MUSIC) 0 else if (shop) 2 else 1
    // The chosen one is seen whole.
    LaunchedEffect(chip) {
      val seen = chips.layoutInfo.visibleItemsInfo.find { it.index == chip }
      if (seen == null || seen.offset < 0 || seen.offset + seen.size > chips.layoutInfo.viewportEndOffset) chips.animateScrollToItem(chip)
    }
    LazyRow(state = chips, contentPadding = PaddingValues(GUTTER, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      itemsIndexed(kinds.take(MUSIC)) { i, says -> Quiet(says, on = i == kind) { kind = i } }
      // A page of its own, as the server keeps it.
      if (at != Where.PHONE) item("wanted") { Quiet("Wanted", glyph = Glyph.WANTED) { nav.go(Screen.Aside(Side.WANTED)) } }
      if (at != Where.PHONE && shop) item("bandcamp") { Quiet("Bandcamp") { nav.go(Screen.Aside(Side.WISHES)) } }
      itemsIndexed(kinds.drop(MUSIC)) { i, says -> Quiet(says, on = i + MUSIC == kind) { kind = i + MUSIC } }
    }
    // The first playlist is made there.
    if (whole.empty && kind != PLAYLISTS) return@Column Empty()
    val loved by model.onlyLoved.collectAsStateWithLifecycle()
    val shown = remember(part, loved) { part.lists.run { if (loved) loved() else this } }
    if (parted && part.at == Where.PHONE && !loved && shown.songs.isEmpty() && shown.albums.isEmpty()) return@Column Message("Nothing is on this $DEVICE yet", "Tap the arrow of an album, an artist or a playlist.", null) {}
    if (parted && part.at == Where.SERVER && !loved && shown.songs.isEmpty() && shown.albums.isEmpty()) return@Column Message("The server has no files yet", "Add a music folder there, or choose “Download to the server” in a menu.", null) {}
    places.SaveableStateProvider("$kind ${part.at}") { Kind(kind, shown, part.at) }
  }
}

/** The playlists are left as they are: a heart is for music. */
fun Lists.loved() = copy(albums = albums.filter { it.loved }, artists = artists.filter { it.loved }, songs = songs.filter { it.loved })

/** What plays without the server, said of an album, an artist or a playlist; nothing where nothing does. */
fun hereOf(here: UInt, all: UInt): String = when (here) {
  0u -> ""
  all -> " · on this $DEVICE"
  else -> " · $here of $all here"
}

/** The same in a list of one part of the library: how much of it that part has. */
fun partOf(part: Where, files: UInt, here: UInt, all: UInt): String = when {
  part != Where.SERVER -> hereOf(here, all)
  files == all -> ""
  else -> " · $files of $all on the server"
}

/** Why there is no music yet, and the button that helps; `does`: `null` where only waiting does. `adds`: the person may have files on the server. */
data class NoMusic(val title: String, val text: String, val does: String?)

fun noMusic(copying: Copying, reached: Reached, adds: Boolean = true): NoMusic = when {
  copying == Copying.REFUSED -> NoMusic("The server no longer knows this $DEVICE", "Sign out, then sign in again to get your music.", "Sign out")
  copying == Copying.DONE && reached == Reached.HERE -> NoMusic("Your library is empty", "Look for any song, album or artist: a heart keeps it here." + if (adds) " Your own files go up under Downloads." else "", "Search for music")
  reached == Reached.CHOSEN -> NoMusic("Offline mode is on", "Your library comes to this $DEVICE once you turn it off.", "Go online")
  reached == Reached.NO_NETWORK -> NoMusic("No network", "Your library comes to this $DEVICE once there is a connection.", "Try again")
  reached == Reached.LOGIN_PAGE -> NoMusic("A login page is in the way", "Your server or this Wi-Fi wants you to sign in first.", "Sign in")
  copying == Copying.OFFLINE || reached == Reached.NO_ANSWER -> NoMusic("Your server doesn’t answer", "Is it on? You may need your home Wi-Fi or VPN.", "Try again")
  else -> NoMusic("Getting your library", "Only this once. Then it opens without a connection too.", null)
}

@Composable
fun Empty() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val status by model.status.collectAsStateWithLifecycle()
  val why = noMusic(status.copying, status.reached, model.core.adds())
  if (why.does == null) {
    val (done, all) = status.done.toInt() to status.total.toInt()
    val far = if (all > 0) "${"%,d".format(done)} of ${"%,d".format(all)}\n" else ""
    return Opening(why.title, far + why.text, if (all > 0) done.toFloat() / all else null)
  }
  Message(why.title, why.text, why.does) {
    when {
      status.copying == Copying.REFUSED -> model.signOut()
      status.copying == Copying.DONE && status.reached == Reached.HERE -> nav.tab(Screen.Search)
      status.reached == Reached.CHOSEN -> model.offlineMode(false)
      status.reached == Reached.LOGIN_PAGE -> nav.go(Screen.Aside(Side.GATE))
      else -> model.core.awake()
    }
  }
}

/** One of the library's lists. */
@Composable
fun Kind(kind: Int, lists: Lists, at: Where) {
  when (kind) {
    0 -> Albums(lists.albums, at)
    1 -> Artists(lists.artists)
    2 -> Playlists(lists)
    3 -> Songs(lists.songs, at)
    4 -> Heaps(By.GENRE)
    5 -> Heaps(By.COMPOSER)
    else -> Heaps(By.DECADE)
  }
}

/** Over a list: its order, and what else changes how it is looked at. */
@Composable
fun Tools(list: Browsed, modifier: Modifier = Modifier, hearts: Boolean = true, more: @Composable () -> Unit = {}) {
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
          "Sort by", "Tap the one in use again to turn it round.", null,
          ways.map { w -> Choice(if (w == way) Glyph.GOT else Glyph.RING, said(w, w == way && now.reversed), chosen = w == way) { pick(w.by) } } + more,
        )
      }
      .padding(horizontal = around()),
    Arrangement.spacedBy(4.dp),
    Alignment.CenterVertically,
  ) {
    Text(said(way, now.reversed), style = Type.small, color = colours.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
    Drawn(Glyph.DOWN, null, size = 14.dp, tint = colours.soft)
  }
}

/** Said in a list with nothing in it: the heart's doing, mostly. */
@Composable
fun NoHearts() {
  val model = LocalModel.current
  val loved by model.onlyLoved.collectAsStateWithLifecycle()
  Column(Modifier.padding(GUTTER), Arrangement.spacedBy(12.dp)) {
    Text(if (loved) "Nothing here has a heart yet." else "There is nothing here yet.", style = Type.text, color = LocalColours.current.soft)
    if (loved) Quiet("Show everything") { model.onlyLoved.value = false }
  }
}

@Composable
private fun Artists(artists: List<Artist>) {
  val nav = LocalNav.current
  val at = rememberLazyListState()
  ToTop { at.animateScrollToItem(0) }
  val jumps = remember(artists) { jumps(artists.map { it.letter }) }
  Letters(jumps, { at.firstVisibleItemIndex - 1 }, { at.scrollToItem(it + 1) }) {
    LazyColumn(Modifier.fillMaxSize(), at, PaddingValues(end = if (jumps.isEmpty()) 0.dp else RAIL)) {
      item("tools") { Tools(Browsed.ARTISTS, Modifier.padding(start = GUTTER, end = 4.dp)) }
      if (artists.isEmpty()) item("none") { NoHearts() }
      items(artists, { it.id }) { a -> Picked(Place.Artist(a.id)) { mark, tap, hold -> ArtistLine(a, mark, hold, tap { nav.open(Place.Artist(a.id)) }) } }
    }
  }
}

/** From this many playlists on, they can be found by name. */
const val MANY_PLAYLISTS = 8

/** Away from the server, what can't be heard steps back. */
@Composable
fun Modifier.faint(here: UInt): Modifier = if (LocalAway.current && here == 0u) alpha(0.45f) else this

@Composable
fun ArtistLine(artist: Artist, modifier: Modifier = Modifier, onHold: (() -> Unit)? = null, onClick: () -> Unit) {
  Line(artist.name, (if (artist.albums == 1u) "1 album" else "${artist.albums} albums") + if (artist.here > 0u) " · ${songs(artist.here.toInt())} on this $DEVICE" else "", onClick, modifier.faint(artist.here), onHold = onHold, lead = { Cover(artist.cover, artist.name, 52.dp, round = true) }) { if (onHold != null) MoreOf(Place.Artist(artist.id), artist.name) }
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
  // One of all songs is from no list: the server goes on from it as a radio. Without the server the others follow.
  val alone = !loved && at != Where.PHONE && !LocalAway.current
  val rows = rememberLazyListState()
  ToTop { rows.animateScrollToItem(0) }
  val jumps = remember(songs) { jumps(songs.map { it.letter }) }
  Letters(jumps, { rows.firstVisibleItemIndex - 2 }, { rows.scrollToItem(it + 2) }) {
    LazyColumn(Modifier.fillMaxSize(), rows, PaddingValues(end = if (jumps.isEmpty()) 0.dp else RAIL)) {
      item("acts") { Acts(place, songs.isNotEmpty(), songs(songs.size)) }
      item("tools") { Tools(Browsed.SONGS, Modifier.padding(start = GUTTER, end = 4.dp)) }
      if (songs.isEmpty()) item("none") { NoHearts() }
      itemsIndexed(songs, { _, s -> s.id }) { i, song ->
        SongLine(song, song.id == playing, { if (alone) model.play(Place.Song(song.id)) else model.play(place, At(i.toUInt(), song.id), false) })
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

/** Something of a list that can be picked by holding it, as songs are: how it is marked when it is, what a tap does
 *  then instead, and what holding it does. */
@Composable
fun Picked(place: Place, row: @Composable (mark: Modifier, tap: (() -> Unit) -> () -> Unit, hold: () -> Unit) -> Unit) {
  val picking = LocalPicking.current
  val on = picking.has(place)
  val accent = LocalColours.current.accent
  val mark = if (!picking.on) Modifier.returns(place) else Modifier
    .semantics { selected = on }
    .then(if (on) Modifier.background(LocalColours.current.hover, RoundedCornerShape(8.dp)).border(2.dp, accent, RoundedCornerShape(8.dp)) else Modifier)
  // With a remote, what is held shows its menu; picking several is one of its choices.
  val hold = if (LocalTv.current) {
    val menus = LocalMenus.current
    val model = LocalModel.current
    val nav = LocalNav.current
    ({ menus.place(place, model, nav, picking) })
  } else ({ picking.toggle(place) })
  row(mark, { act -> { if (picking.on) picking.toggle(place) else act() } }, hold)
}

/** The menu of a song, an album, an artist or a playlist, at the end of its row. */
@Composable
fun MoreOf(place: Place, name: String) {
  val menus = LocalMenus.current
  val model = LocalModel.current
  val nav = LocalNav.current
  val picking = LocalPicking.current
  Press(Glyph.MORE, "More about $name", { menus.place(place, model, nav, picking) }, size = 20.dp, tint = LocalColours.current.soft)
}
