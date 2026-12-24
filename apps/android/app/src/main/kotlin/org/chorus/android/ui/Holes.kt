package org.chorus.android.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import uniffi.chorus.HoledAlbum
import uniffi.chorus.Trouble

/** The albums most of which the server has as files, what each lacks, and a button that brings it. */
@Composable
fun MissingSongsScreen() {
  val model = LocalModel.current
  // The server takes a while to fetch them: until then an album is still on its list.
  var asked by rememberSaveable { mutableStateOf(listOf<String>()) }
  fun bring(a: HoledAlbum) {
    asked = asked + a.id
    model.attempt {
      try {
        model.said.value = model.core.ownEdition(a.id)
      } catch (e: Trouble) {
        asked = asked - a.id
        throw e
      }
    }
  }
  Column(Modifier.fillMaxSize()) {
    Top("Missing songs")
    Answered({ model.core.holedAlbums() }, "Asking the server…", keep = "holes") { albums, _ ->
      if (albums.isEmpty()) return@Answered Message("No songs are missing", "An album is listed here when the server has most of it, but not all.", null) {}
      LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item("what") { Soft("Albums the server has most of as files.") }
        items(albums, { it.id }) { a -> Holed(a, a.id in asked) { bring(a) } }
      }
    }
  }
}

@Composable
private fun Holed(a: HoledAlbum, asked: Boolean, bring: () -> Unit) {
  val nav = LocalNav.current
  val soft = LocalColours.current.soft
  val line = @Composable { tap: (() -> Unit)?, hold: (() -> Unit)? ->
    Line(a.title, "${a.artist} · ${a.have} of ${songs(a.all.toInt())}", tap, onHold = hold, lead = { Cover(a.cover, a.title, 52.dp) }) {
      if (asked) Text("Asked for", Modifier.padding(end = 12.dp), style = Type.small, color = soft)
      else Press(Glyph.GET, "Download what ${a.title} lacks to the server", bring)
    }
  }
  Column {
    val place = a.place
    if (place == null) line(null, null)
    else Picked(place) { mark, tap, hold -> Box(mark) { line(tap { nav.open(place) }, hold) } }
    Text("Missing: ${a.lacks}", Modifier.padding(start = 80.dp, end = GUTTER, bottom = 8.dp), style = Type.small, color = soft)
  }
}
