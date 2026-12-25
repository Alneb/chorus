package org.chorus.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.chorus.android.said
import uniffi.chorus.Listed
import uniffi.chorus.Song
import uniffi.chorus.Trouble

/** How long the streaming services have to answer. */
private const val WAIT_MS = 5_000u

/** Say which song a line of a playlist is: one of the library, or one of the streaming services. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChooseSong(question: Question.Song, close: () -> Unit) {
  val model = LocalModel.current
  val away = LocalAway.current
  var words by remember { mutableStateOf(question.words) }
  // What was found stays until the next answer.
  var here by remember { mutableStateOf<List<Song>?>(null) }
  var far by remember { mutableStateOf<List<Listed>>(emptyList()) }
  var asking by remember { mutableStateOf(false) }
  var trouble by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(words, away) {
    trouble = null
    far = emptyList()
    asking = false
    if (words.isBlank()) {
      here = null
      return@LaunchedEffect
    }
    delay(80)
    try {
      here = model.core.search(words.trim()).songs
      if (away || words.trim().length < 2) return@LaunchedEffect
      asking = true
      delay(500)
      far = model.core.searchStreams(words.trim(), WAIT_MS, UInt.MAX_VALUE).songs
    } catch (e: Trouble) {
      trouble = e.said()
    }
    asking = false
  }
  fun take(title: String, pick: suspend () -> Unit) {
    close()
    model.then(pick) { model.said.value = "“$title” it is" }
  }
  ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = LocalColours.current.panel, contentColor = LocalColours.current.ink) {
    Column(Modifier.fillMaxHeight().navigationBarsPadding()) {
      Text("Which song is it?", Modifier.padding(horizontal = GUTTER), style = Type.heading)
      if (question.asked != "") Text("The playlist says ${question.asked}", Modifier.padding(GUTTER, 2.dp, GUTTER, 0.dp), style = Type.small, color = LocalColours.current.soft)
      Find(words, "Find a song", Modifier.padding(top = 12.dp, bottom = 6.dp)) { words = it }
      Asking(asking, "Asking the streaming services", Modifier.padding(horizontal = GUTTER))
      LazyColumn(Modifier.keyboardAway()) {
        items(here.orEmpty(), { it.id }) { s ->
          Line(s.title, listOf(s.artist, s.album).filter { it != "" }.joinToString(" · "), { take(s.title) { model.core.pickSong(question.playlist, question.entry, s.id) } }, lead = { Cover(s.cover, s.album, 46.dp) }) { From(s); Spacer(Modifier.width(4.dp)) }
        }
        itemsIndexed(far, { i, _ -> "far $i" }) { _, s ->
          Line(s.title, listOf(s.artist, clock(s.durationMs.toLong())).joinToString(" · "), { take(s.title) { model.core.pickEntry(question.playlist, question.entry, s.play) } }, lead = { Cover(s.cover, s.title, 46.dp) }) { Drawn(Glyph.STREAM, "Only streams", Modifier.padding(end = GUTTER), size = 15.dp, tint = LocalColours.current.accent) }
        }
        val word = trouble ?: if (here?.isEmpty() == true && far.isEmpty() && !asking) "Nothing found. Try other words." else null
        if (word != null) item("word") { Soft(word) }
      }
    }
  }
}
