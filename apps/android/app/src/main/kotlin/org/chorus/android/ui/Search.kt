package org.chorus.android.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import org.chorus.android.said
import uniffi.chorus.Card
import uniffi.chorus.Found
import uniffi.chorus.FoundAlbum
import uniffi.chorus.FoundArtist
import uniffi.chorus.Listed
import uniffi.chorus.Place
import uniffi.chorus.Streams
import uniffi.chorus.To
import uniffi.chorus.Trouble

/** What a search may be kept to: one sort of thing has the whole list then. */
private enum class Among(val says: String) { ALL("All"), SONGS("Songs"), ALBUMS("Albums"), ARTISTS("Artists"), PLAYLISTS("Playlists") }

/** A service that said nothing for this long isn't waited for. */
private const val SLOW_NS = 18_000_000_000L

@Composable
fun SearchScreen() {
  val model = LocalModel.current
  val turn by model.turn.collectAsStateWithLifecycle()
  var words by rememberSaveable { mutableStateOf("") }
  var kind by rememberSaveable { mutableStateOf(Among.ALL) }
  val away = LocalAway.current
  // What was found stays until the next answer: no blank between two letters.
  var found by remember { mutableStateOf(model.sought.of(words).found) }
  var problem by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(words, turn) {
    if (words.isBlank()) {
      found = null
      problem = null
      kind = Among.ALL
      return@LaunchedEffect
    }
    delay(80)
    try {
      val got = model.core.search(words.trim())
      found = got
      model.sought = model.sought.of(words).copy(found = got)
      problem = null
    } catch (e: Trouble) {
      problem = e.said()
    }
  }
  // The streaming services are asked once the typing rests, and again while one of them is slow; not again for
  // words they have answered.
  var streams by remember { mutableStateOf(model.sought.of(words).streams) }
  var asking by remember { mutableStateOf(false) }
  var unheard by remember { mutableStateOf<String?>(null) }
  // These words will be refused again: no use in trying.
  var refused by remember { mutableStateOf(false) }
  var tries by remember { mutableIntStateOf(0) }
  // The words Search was pressed for: those don't wait for the typing to rest.
  var pressed by remember { mutableStateOf("") }
  val shared by model.shared.collectAsStateWithLifecycle()
  val box = remember { FocusRequester() }
  LaunchedEffect(shared) {
    shared?.let {
      words = it
      pressed = it
      kind = Among.ALL
      model.shared.value = null
      if (it == "") box.requestFocus()
    }
  }
  LaunchedEffect(words, away, tries, words == pressed) {
    val had = model.sought.of(words).streams
    streams = had
    unheard = null
    refused = false
    val wanted = words.trim().length > 1 && had?.slow != false
    asking = wanted && !away
    if (wanted && away) unheard = "Offline: only your library was searched."
    if (!asking) return@LaunchedEffect
    if (words != pressed) delay(500)
    try {
      // The quick ones are shown while the slow ones are waited for.
      val since = System.nanoTime()
      while (System.nanoTime() - since < SLOW_NS) {
        val got = grown(streams, model.core.searchStreams(words.trim(), 6_000u, streams?.answered ?: 0u))
        streams = got
        model.sought = model.sought.of(words).copy(streams = got)
        if (!got.slow) break
      }
    } catch (e: Trouble) {
      unheard = e.said()
      refused = e is Trouble.Refused
    }
    asking = false
  }
  Column(Modifier.fillMaxSize()) {
    Text("Search", Modifier.padding(GUTTER, 14.dp, GUTTER, 0.dp).semantics { heading() }, style = Type.title)
    ToTop { box.requestFocus() }
    Find(words, "Songs, albums, artists, or a link", Modifier.padding(top = 12.dp, bottom = 6.dp).focusRequester(box), { pressed = words }) { words = it }
    Asking(asking, "Asking the streaming services", Modifier.padding(horizontal = GUTTER).padding(bottom = 6.dp))
    problem?.let { Soft(it) }
    if (words.isBlank()) {
      SearchedLately { words = it }
      return Suggestions()
    }
    val f = found ?: return
    if (!isLink(words)) Chips(Among.entries.map { it.says }, kind.ordinal, Modifier.padding(bottom = 8.dp)) { kind = Among.entries[it] }
    Results(words, kind, f, streams, asking, unheard, if (away || refused) null else ({ tries++ })) { kind = Among.ALL }
  }
}

/** What was found: all the server has, best first, then the streaming services'. `asking`, `unheard` and `again`: as for [elsewhere]; `all`: looks for every kind. */
@Composable
private fun Results(words: String, kind: Among, found: Found, streams: Streams?, asking: Boolean, unheard: String?, again: (() -> Unit)?, all: () -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val context = LocalContext.current
  val playing = playingSong()
  // Something found was opened or played: this search is worth offering again.
  fun led(then: () -> Unit) {
    Searched.keep(context, words)
    then()
  }
  fun <T> List<T>.only(of: Among) = if (kind == Among.ALL || kind == of) this else emptyList()
  val (artists, albums) = found.artists.only(Among.ARTISTS) to found.albums.only(Among.ALBUMS)
  val (playlists, songs) = found.playlists.only(Among.PLAYLISTS) to found.songs.only(Among.SONGS)
  val sung = found.sung.only(Among.SONGS)
  val none = artists.isEmpty() && albums.isEmpty() && playlists.isEmpty() && songs.isEmpty() && sung.isEmpty()
  // A song the server has isn't told twice.
  fun named(title: String, artist: String) = title.lowercase() to artist.lowercase()
  val there = remember(found) { found.songs.mapTo(HashSet()) { named(it.title, it.artist) } }
  val far = streams?.let { it.copy(artists = it.artists.only(Among.ARTISTS), albums = it.albums.only(Among.ALBUMS), songs = it.songs.only(Among.SONGS).filter { s -> named(s.title, s.artist) !in there }) }
  // Other words or another kind: from the top.
  val list = key(words.trim(), kind) { rememberPlace() }
  LazyColumn(Modifier.fillMaxSize().keyboardAway(), list, contentPadding = PaddingValues(bottom = 20.dp)) {
    if (none && !isLink(words)) item("none") { Soft(if (kind == Among.ALL) "Nothing here by that name." else "No ${kind.says.lowercase()} here by that name.") }
    if (found.close && !none) item("close") { Soft("Nothing here is written “${words.trim()}”. This comes close.") }
    if (none && kind != Among.ALL) item("all") { Quiet("Search everything", Modifier.padding(horizontal = GUTTER), onClick = all) }
    itemsIndexed(artists, { i, it -> if (it is FoundArtist.Here) "a ${it.artist.id}" else "other artist $i" }, { _, _ -> "artist" }) { _, it ->
      when (it) {
        is FoundArtist.Here -> it.artist.let { a -> Picked(Place.Artist(a.id)) { mark, tap, hold -> ArtistLine(a, mark, hold, tap { led { nav.open(Place.Artist(a.id)) } }) } }
        is FoundArtist.Far -> FarArtistLine(it.card, { led { nav.follow(it.card.to) } }) { menus.far(it.card, model) }
      }
    }
    itemsIndexed(albums, { i, it -> if (it is FoundAlbum.Here) "g ${it.album.id}" else "other album $i" }, { _, _ -> "album" }) { _, it ->
      when (it) {
        is FoundAlbum.Here -> {
          val a = it.album
          val place = Place.Album(a.id)
          Picked(place) { mark, tap, hold ->
            Line(a.title, "Album · ${a.artist}${hereOf(a.here, a.songs)}", tap { led { nav.open(place) } }, mark.faint(a.here), onHold = hold, lead = { Cover(a.cover, a.title, 52.dp) }) { MoreOf(place, a.title) }
          }
        }
        is FoundAlbum.Far -> FarAlbumLine(it.card, { led { nav.follow(it.card.to) } }) { menus.far(it.card, model) }
      }
    }
    items(playlists, { "p ${it.id}" }, { "playlist" }) { p -> Picked(Place.Playlist(p.id)) { mark, tap, hold -> PlaylistLine(p, mark, hold, tap { led { nav.open(Place.Playlist(p.id)) } }) } }
    items(songs, { "s ${it.id}" }, { "song" }) { SongLine(it, it.id == playing, { led { model.play(Place.Song(it.id), null, false) } }) }
    if (sung.isNotEmpty()) {
      item("sung") { Section("In the lyrics") }
      items(sung, { "sung ${it.song.id}" }, { "song" }) { SongLine(it.song, it.song.id == playing, { led { model.play(Place.Song(it.song.id), null, false) } }, under = "${it.song.artist} · “${it.line}”") }
      if (far?.songs?.isNotEmpty() == true) item("more songs") { Section("More songs") }
    }
    if (kind != Among.PLAYLISTS) elsewhere(far, none, isLink(words), asking, unheard, again, playing, { led { nav.follow(it) } }, { menus.far(it, model) }) { led { model.playListed(listOf(it), 0, false) } }
  }
}

/** What the streaming services have: their songs right under the library's own, then artists and albums. `none`: the library has nothing; `link`: a link was searched for;
 *  `unheard`: why they said nothing. */
private fun LazyListScope.elsewhere(streams: Streams?, none: Boolean, link: Boolean, asking: Boolean, unheard: String?, again: (() -> Unit)?, playing: String?, follow: (To) -> Unit, more: (Card) -> Unit, play: (Listed) -> Unit) {
  // One list of songs: a row says itself that it only streams.
  if (streams != null) itemsIndexed(streams.songs, { i, _ -> "far song $i" }, { _, _ -> "far song" }) { _, s -> ListedLine(s, playing) { play(s) } }
  val word = when {
    asking -> null
    unheard != null -> unheard
    streams == null -> null
    streams.silent != "" -> streams.silent
    streams.slow -> "Some services haven’t answered."
    !streams.asked -> if (link) "Nothing found at this link." else null
    streams.songs.isEmpty() && streams.albums.isEmpty() && streams.artists.isEmpty() -> if (link) "Nothing found at this link." else if (none) "Nothing on the streaming services either." else null
    else -> null
  }
  if (word != null) item("word") { Text(word, Modifier.padding(GUTTER, 8.dp), style = Type.small, color = LocalColours.current.soft) }
  if ((unheard != null || streams?.slow == true) && !asking && again != null) item("again") { Quiet("Try again", Modifier.padding(horizontal = GUTTER), onClick = again) }
  if (streams == null || streams.artists.isEmpty() && streams.albums.isEmpty()) return
  item("elsewhere") { Section("More on the streaming services") }
  itemsIndexed(streams.artists.take(3), { i, _ -> "far artist $i" }) { _, a ->
    FarArtistLine(a, { follow(a.to) }) { more(a) }
  }
  itemsIndexed(streams.albums, { i, _ -> "far album $i" }) { _, a ->
    FarAlbumLine(a, { follow(a.to) }) { more(a) }
  }
}

@Composable
private fun FarArtistLine(a: Card, open: () -> Unit, more: () -> Unit) =
  Line(a.title, "Artist", open, onHold = more, lead = { Cover(a.cover, a.title, 52.dp, round = true) })

@Composable
private fun FarAlbumLine(a: Card, open: () -> Unit, more: () -> Unit) =
  Line(a.title, if (a.note == "") "Album" else "Album · ${a.note}", open, onHold = more, lead = { Cover(a.cover, a.title, 52.dp) })

/** What came now after what stood there: a row doesn't move from under the finger when a slower service answers. */
internal fun grown(had: Streams?, got: Streams): Streams {
  fun <T, K> List<T>.after(before: List<T>?, key: (T) -> K): List<T> {
    val at = before.orEmpty().withIndex().associate { key(it.value) to it.index }
    return sortedBy { at[key(it)] ?: Int.MAX_VALUE }
  }
  return got.copy(
    songs = got.songs.after(had?.songs) { it.title to it.artist },
    albums = got.albums.after(had?.albums) { it.title to it.note },
    artists = got.artists.after(had?.artists) { it.title },
  )
}

/** A thin line that moves while something is asked; its place is kept, so nothing jumps. */
@Composable
fun Asking(on: Boolean, what: String, modifier: Modifier = Modifier) {
  Box(modifier.fillMaxWidth().height(2.dp)) {
    if (on) LinearProgressIndicator(Modifier.fillMaxWidth().height(2.dp).semantics { contentDescription = what }, LocalColours.current.accent, LocalColours.current.hover)
  }
}

/** On a list under a [Find]: the keyboard goes once the list is moved by hand, and what was found has the screen. */
@Composable
fun Modifier.keyboardAway(): Modifier {
  // A remote moves the list by moving on in it, and would lose its place.
  if (LocalTv.current) return this
  val focus = LocalFocusManager.current
  val watch = remember(focus) {
    object : NestedScrollConnection {
      override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (source == NestedScrollSource.UserInput && available.y != 0f) focus.clearFocus()
        return Offset.Zero
      }
    }
  }
  return nestedScroll(watch)
}

/** Where words are typed to find something. */
@Composable
fun Find(words: String, what: String, modifier: Modifier = Modifier, go: () -> Unit = {}, type: (String) -> Unit) {
  val colours = LocalColours.current
  val focus = LocalFocusManager.current
  OutlinedTextField(
    words, type,
    modifier.fillMaxWidth().padding(horizontal = GUTTER).leaves(),
    placeholder = { Text(what, maxLines = 1, overflow = TextOverflow.Ellipsis) },
    leadingIcon = { Drawn(Glyph.SEARCH, null, size = 20.dp) },
    trailingIcon = if (words == "") null else ({ Press(Glyph.CLOSE, "Clear", { type("") }, size = 18.dp) }),
    singleLine = true,
    colors = OutlinedTextFieldDefaults.colors(focusedContainerColor = colours.hover, unfocusedContainerColor = colours.hover, unfocusedBorderColor = Color.Transparent),
    shape = RoundedCornerShape(10.dp),
    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
    keyboardActions = KeyboardActions {
      focus.clearFocus()
      go()
    },
  )
}
