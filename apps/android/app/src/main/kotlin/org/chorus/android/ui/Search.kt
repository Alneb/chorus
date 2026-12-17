package org.chorus.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import org.chorus.android.said
import uniffi.chorus.Found
import uniffi.chorus.Place
import uniffi.chorus.Trouble

@Composable
fun SearchScreen() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val focus = LocalFocusManager.current
  val playing = playingSong()
  val turn by model.turn.collectAsStateWithLifecycle()
  var words by rememberSaveable { mutableStateOf("") }
  // What was found stays until the next answer: no blank between two letters.
  var found by remember { mutableStateOf<Found?>(null) }
  var problem by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(words, turn) {
    if (words.isBlank()) {
      found = null
      return@LaunchedEffect
    }
    delay(180)
    try {
      found = model.core.search(words.trim())
      problem = null
    } catch (e: Trouble) {
      problem = e.said()
    }
  }
  Column(Modifier.fillMaxSize()) {
    OutlinedTextField(
      words, { words = it },
      Modifier.fillMaxWidth().padding(GUTTER, 12.dp),
      placeholder = { Text("Songs, albums, artists") },
      leadingIcon = { Drawn(Glyph.SEARCH, null, size = 20.dp) },
      trailingIcon = if (words == "") null else ({ Press(Glyph.CLOSE, "Clear", { words = "" }, size = 18.dp) }),
      singleLine = true,
      shape = RoundedCornerShape(10.dp),
      keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
      keyboardActions = KeyboardActions { focus.clearFocus() },
    )
    problem?.let { Text(it, Modifier.padding(GUTTER), color = LocalColours.current.soft) }
    val f = found ?: return
    if (f.artists.isEmpty() && f.albums.isEmpty() && f.playlists.isEmpty() && f.songs.isEmpty()) {
      Text("Nothing in your library has those words.", Modifier.padding(GUTTER), color = LocalColours.current.soft)
      return
    }
    LazyColumn(Modifier.fillMaxSize()) {
      items(f.artists, { "a ${it.id}" }) { ArtistLine(it) { nav.open(Place.Artist(it.id)) } }
      items(f.albums, { "g ${it.id}" }) { a ->
        Line(a.title, "Album · ${a.artist}", { nav.open(Place.Album(a.id)) }, lead = { Cover(a.cover, a.title, 52.dp) })
      }
      items(f.playlists, { "p ${it.id}" }) { PlaylistLine(it) { nav.open(Place.Playlist(it.id)) } }
      items(f.songs, { "s ${it.id}" }) { SongLine(it, it.id == playing, { model.core.play(Place.Song(it.id), null, false) }) }
    }
  }
}
