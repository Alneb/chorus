package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.Place

/** What a menu's choice still has to know. */
sealed interface Question {
  /** The playlist the songs of `place` go into. */
  data class Which(val what: String, val place: Place) : Question
  data class Name(val title: String, val does: String, val now: String, val label: String = "Name", val empty: Boolean = false, val act: (String) -> Unit) : Question
  /** Stars for `place`; `now` are those given, 0 for none. */
  data class Rate(val what: String, val place: Place, val now: Int) : Question
  /** Which song the line `entry` of a playlist is; `asked`: what the playlist says it is, `words`: the same, to search with. */
  data class Song(val asked: String, val words: String, val playlist: String, val entry: String) : Question
  data class Sure(val title: String, val text: String, val does: String, val act: () -> Unit) : Question
}

@Composable
fun Asked(question: Question, next: (Question) -> Unit, close: () -> Unit) {
  when (question) {
    is Question.Which -> Which(question, next, close)
    is Question.Name -> Name(question, close)
    is Question.Rate -> Rating(question, close)
    is Question.Song -> ChooseSong(question, close)
    is Question.Sure -> AlertDialog(
      close,
      confirmButton = { TextButton({ close(); question.act() }) { Text(question.does) } },
      dismissButton = { TextButton(close) { Text("Cancel") } },
      title = { Text(question.title, style = Type.heading) },
      text = { Text(question.text) },
    )
  }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Which(question: Question.Which, next: (Question) -> Unit, close: () -> Unit) {
  val model = LocalModel.current
  val lists by model.lists.collectAsStateWithLifecycle()
  val open = remember(lists) { model.core.takers(question.place) }
  var words by remember { mutableStateOf("") }
  val shown = remember(open, words) { open.filter { words.isBlank() || hasWords(words, it.playlist.name) } }
  // One pull closes it, as every other sheet: never half open first.
  ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = LocalColours.current.panel, contentColor = LocalColours.current.ink) {
    Column(Modifier.navigationBarsPadding()) {
      Text("Add ${question.what} to", Modifier.padding(GUTTER, 0.dp, GUTTER, 8.dp), style = Type.heading)
      if (open.size >= MANY_PLAYLISTS) Find(words, "Find a playlist", Modifier.padding(bottom = 8.dp)) { words = it }
      LazyColumn(Modifier.keyboardAway()) {
        item("new") { NewPlaylistLine { next(naming { name -> model.makePlaylist(name, question.place) }) } }
        items(shown, { it.playlist.id }) { (playlist, has) ->
          Line(playlist.name, if (has) "Has it already" else songs(playlist.songs.toInt()), {
            close()
            if (has) model.hasAlready(playlist, question.what, question.place) else model.addTo(playlist, question.place)
          }, lead = { Covers(playlist.covers, playlist.name, 52.dp) }) { if (has) Drawn(Glyph.CHECK, null, Modifier.padding(end = GUTTER), size = 20.dp, tint = LocalColours.current.soft) }
        }
      }
    }
  }
}

/** "Rate…", or how many stars are given. */
fun rated(stars: Int): String = when (stars) {
  0 -> "Rate…"
  1 -> "Rated 1 star"
  else -> "Rated $stars stars"
}

@Composable
private fun Rating(question: Question.Rate, close: () -> Unit) {
  val model = LocalModel.current
  val colours = LocalColours.current
  fun give(n: Int) {
    close()
    if (n != question.now) model.rate(question.place, n)
  }
  AlertDialog(
    close,
    confirmButton = { TextButton(close) { Text("Cancel") } },
    dismissButton = { if (question.now > 0) TextButton({ give(0) }) { Text("No stars") } },
    title = { Text(question.what, style = Type.heading, maxLines = 2) },
    text = {
      Row(horizontalArrangement = Arrangement.Center, modifier = Modifier.fillMaxWidth()) {
        for (n in 1..5) {
          Press(Glyph.STAR, if (n == 1) "1 star" else "$n stars", { give(n) }, fill = n <= question.now, size = 32.dp, tint = if (n <= question.now) colours.accent else colours.soft, state = if (n == question.now) "Given now" else null)
        }
      }
    },
  )
}

fun naming(act: (String) -> Unit) = Question.Name("New playlist", "Make it", "", act = act)

@Composable
fun NewPlaylistLine(onClick: () -> Unit) = Line("New playlist", "", onClick, lead = { Cover(null, "+", 52.dp) })

@Composable
private fun Name(question: Question.Name, close: () -> Unit) {
  // The name there is stands selected, so typing replaces it.
  var text by remember { mutableStateOf(TextFieldValue(question.now, TextRange(0, question.now.length))) }
  val focus = remember { FocusRequester() }
  val name = text.text.trim()
  fun done() {
    if (name == "" && !question.empty) return
    close()
    if (name != question.now) question.act(name)
  }
  AlertDialog(
    close,
    confirmButton = { TextButton(::done, enabled = name != "" || question.empty) { Text(question.does) } },
    dismissButton = { TextButton(close) { Text("Cancel") } },
    title = { Text(question.title, style = Type.heading) },
    text = {
      OutlinedTextField(
        text, { text = it },
        Modifier.focusRequester(focus),
        label = { Text(question.label) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(capitalization = if (question.label == "Name") KeyboardCapitalization.Sentences else KeyboardCapitalization.None, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { done() }),
      )
      LaunchedEffect(Unit) { focus.requestFocus() }
    },
  )
}
