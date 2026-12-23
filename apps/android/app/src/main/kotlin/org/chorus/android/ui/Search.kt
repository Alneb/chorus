package org.chorus.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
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
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import org.chorus.android.said
import uniffi.chorus.Found
import uniffi.chorus.Listed
import uniffi.chorus.Place
import uniffi.chorus.Streams
import uniffi.chorus.To
import uniffi.chorus.Trouble

/** What a search may be kept to: one sort of thing has the whole list then. */
private enum class Among(val says: String) { ALL("All"), SONGS("Songs"), ALBUMS("Albums"), ARTISTS("Artists"), PLAYLISTS("Playlists") }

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
    delay(180)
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
  var tries by remember { mutableIntStateOf(0) }
  LaunchedEffect(words, away, tries) {
    val had = model.sought.of(words).streams
    streams = had
    unheard = null
    val wanted = words.trim().length > 1 && had?.slow != false
    asking = wanted && !away
    if (wanted && away) unheard = "The streaming services are asked once your server can be reached."
    if (!asking) return@LaunchedEffect
    delay(700)
    try {
      for (rest in listOf(2_000L, 3_000, 5_000, 0)) {
        val got = model.core.searchStreams(words.trim())
        streams = got
        model.sought = model.sought.of(words).copy(streams = got)
        if (!got.slow) break
        delay(rest)
      }
    } catch (e: Trouble) {
      unheard = e.said()
    }
    asking = false
  }
  Column(Modifier.fillMaxSize()) {
    Text("Search", Modifier.padding(GUTTER, 14.dp, GUTTER, 0.dp), style = Type.title)
    val box = remember { FocusRequester() }
    ToTop { box.requestFocus() }
    Find(words, "Songs, albums, artists", Modifier.padding(vertical = 12.dp).focusRequester(box)) { words = it }
    problem?.let { Soft(it) }
    if (words.isBlank()) {
      SearchedLately { words = it }
      return if (LocalGuest.current) GuestStart() else Suggestions()
    }
    val f = found ?: return
    Chips(Among.entries.map { it.says }, kind.ordinal, Modifier.padding(bottom = 8.dp)) { kind = Among.entries[it] }
    Results(words, kind, f, streams, asking, unheard, if (away) null else ({ tries++ })) { kind = Among.ALL }
  }
}

/** What was found, the library's own first. `asking`, `unheard` and `again`: as for [elsewhere]; `all`: looks for every kind. */
@Composable
private fun Results(words: String, kind: Among, found: Found, streams: Streams?, asking: Boolean, unheard: String?, again: (() -> Unit)?, all: () -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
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
  val none = artists.isEmpty() && albums.isEmpty() && playlists.isEmpty() && songs.isEmpty()
  val far = streams?.let { it.copy(artists = it.artists.only(Among.ARTISTS), albums = it.albums.only(Among.ALBUMS), songs = it.songs.only(Among.SONGS)) }
  // Other words or another kind: from the top.
  val list = key(words.trim(), kind) { rememberPlace() }
  LazyColumn(Modifier.fillMaxSize().keyboardAway(), list, contentPadding = PaddingValues(bottom = 20.dp)) {
    if (none) item("none") { Soft(if (kind == Among.ALL) "Nothing in your library has those words." else "No ${kind.says.lowercase()} in your library have those words.") }
    if (none && kind != Among.ALL) item("all") { Quiet("Search everything", Modifier.padding(horizontal = GUTTER), onClick = all) }
    items(artists, { "a ${it.id}" }, { "artist" }) { a -> Picked(Place.Artist(a.id)) { mark, tap, hold -> ArtistLine(a, mark, hold, tap { led { nav.open(Place.Artist(a.id)) } }) } }
    items(albums, { "g ${it.id}" }, { "album" }) { a ->
      val place = Place.Album(a.id)
      Picked(place) { mark, tap, hold ->
        Line(a.title, "Album · ${a.artist}${hereOf(a.here, a.songs)}", tap { led { nav.open(place) } }, mark.faint(a.here), onHold = hold, lead = { Cover(a.cover, a.title, 52.dp) }) { MoreOf(place, a.title) }
      }
    }
    items(playlists, { "p ${it.id}" }, { "playlist" }) { p -> Picked(Place.Playlist(p.id)) { mark, tap, hold -> PlaylistLine(p, mark, hold, tap { led { nav.open(Place.Playlist(p.id)) } }) } }
    items(songs, { "s ${it.id}" }, { "song" }) { SongLine(it, it.id == playing, { led { model.play(Place.Song(it.id), null, false) } }) }
    if (kind != Among.PLAYLISTS) elsewhere(far, none, asking, unheard, again, playing, { led { nav.follow(it) } }) { led { model.playListed(listOf(it), 0, false) } }
  }
}

/** What the streaming services have: their songs right under the library's own, then artists and albums. `none`: the library has nothing;
 *  `unheard`: why they said nothing. */
private fun LazyListScope.elsewhere(streams: Streams?, none: Boolean, asking: Boolean, unheard: String?, again: (() -> Unit)?, playing: String?, follow: (To) -> Unit, play: (Listed) -> Unit) {
  // One list of songs: a row says itself that it only streams.
  if (streams != null) itemsIndexed(streams.songs, { i, _ -> "far song $i" }, { _, _ -> "far song" }) { _, s -> ListedLine(s, playing) { play(s) } }
  val word = when {
    asking -> "Asking the streaming services…"
    unheard != null -> unheard
    streams == null -> null
    streams.silent != "" -> streams.silent
    streams.slow -> "Not every streaming service has answered yet."
    !streams.asked -> null
    streams.songs.isEmpty() && streams.albums.isEmpty() && streams.artists.isEmpty() -> if (none) "The streaming services have nothing either. Try fewer words, or another spelling." else "The streaming services have nothing more."
    else -> null
  }
  if (word != null) item("word") { Text(word, Modifier.padding(GUTTER, 8.dp), style = Type.small, color = LocalColours.current.soft) }
  if ((unheard != null || streams?.slow == true) && !asking && again != null) item("again") { Quiet("Try again", Modifier.padding(horizontal = GUTTER), onClick = again) }
  if (streams == null || streams.artists.isEmpty() && streams.albums.isEmpty()) return
  item("elsewhere") { Section("More on the streaming services") }
  itemsIndexed(streams.artists.take(3), { i, _ -> "far artist $i" }) { _, a ->
    Line(a.title, "Artist", { follow(a.to) }, lead = { Cover(a.cover, a.title, 52.dp, round = true) })
  }
  itemsIndexed(streams.albums, { i, _ -> "far album $i" }) { _, a ->
    Line(a.title, if (a.note == "") "Album" else "Album · ${a.note}", { follow(a.to) }, lead = { Cover(a.cover, a.title, 52.dp) })
  }
}

/** On a list under a [Find]: the keyboard goes once the list is moved by hand, and what was found has the screen. */
@Composable
fun Modifier.keyboardAway(): Modifier {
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
fun Find(words: String, what: String, modifier: Modifier = Modifier, type: (String) -> Unit) {
  val colours = LocalColours.current
  val focus = LocalFocusManager.current
  OutlinedTextField(
    words, type,
    modifier.fillMaxWidth().padding(horizontal = GUTTER),
    placeholder = { Text(what, maxLines = 1, overflow = TextOverflow.Ellipsis) },
    leadingIcon = { Drawn(Glyph.SEARCH, null, size = 20.dp) },
    trailingIcon = if (words == "") null else ({ Press(Glyph.CLOSE, "Clear", { type("") }, size = 18.dp) }),
    singleLine = true,
    colors = OutlinedTextFieldDefaults.colors(focusedContainerColor = colours.hover, unfocusedContainerColor = colours.hover, unfocusedBorderColor = Color.Transparent),
    shape = RoundedCornerShape(10.dp),
    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
    keyboardActions = KeyboardActions { focus.clearFocus() },
  )
}
