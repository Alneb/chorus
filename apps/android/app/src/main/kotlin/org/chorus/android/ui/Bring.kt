package org.chorus.android.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.chorus.Brought
import uniffi.chorus.Exported
import uniffi.chorus.Place
import uniffi.chorus.playlistSources

/** Playlists out of another service's export: its file is looked at, and one ticks those to bring in. */
@Composable
fun BringScreen() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val context = LocalContext.current.applicationContext
  val sources = remember { playlistSources() }
  var from by rememberSaveable { mutableIntStateOf(0) }
  var found by remember { mutableStateOf<Exported?>(null) }
  var ticked by remember { mutableStateOf(emptySet<Int>()) }
  // What was chosen last, for the history in it.
  var files by remember { mutableStateOf(emptyList<Uri>()) }
  var heard by remember { mutableStateOf(false) }
  // What is being done now; nothing can be pressed meanwhile.
  var busy by remember { mutableStateOf<String?>(null) }

  fun doing(says: String, work: suspend () -> Unit) {
    busy = says
    model.attempt {
      try {
        work()
      } finally {
        withContext(Dispatchers.Main) { busy = null }
      }
    }
  }

  suspend fun show(all: Exported) = withContext(Dispatchers.Main) {
    if (all.playlists.isEmpty() && all.history == null) {
      model.said.value = "There is no playlist in that. Is it the right file?"
    } else {
      found = all
      heard = all.history != null
      ticked = all.playlists.indices.filterNot { all.playlists[it].there }.toSet()
    }
  }

  val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { some ->
    if (some.isEmpty()) return@rememberLauncherForActivityResult
    files = some
    doing("Reading it…") {
      model.withFiles(context, some) { folder -> show(model.core.lookAtExport(folder)) }
    }
  }

  fun bring(all: Exported) = doing("Importing…") {
    val made = mutableListOf<Brought>()
    for (i in ticked.sorted()) {
      made += model.core.bringPlaylist(all.id, i.toUInt())
      withContext(Dispatchers.Main) {
        ticked = ticked - i
        busy = "Importing… ${made.size} done"
      }
    }
    // What became of the history is said too, also when its files couldn't be read.
    val listens = all.history?.takeIf { heard }?.let {
      model.importListens(context, it.toInt(), files)
      model.said.value
    }
    if (made.isNotEmpty()) model.said.value = listOfNotNull(broughtSays(made).trimEnd('.'), listens).joinToString(". ")
    withContext(Dispatchers.Main) {
      found = null
      made.singleOrNull()?.let { nav.open(Place.Playlist(it.id)) }
    }
  }

  Column(Modifier.fillMaxSize()) {
    Top("Import playlists")
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
      val all = found
      if (all == null) {
        item("new") {
          Column(Modifier.padding(horizontal = GUTTER), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Pick("From", sources.map { it.name }, from) { from = it }
            Steps(sources[from].steps)
            Fill(busy ?: "Choose the file", enabled = busy == null) { choose.launch(arrayOf("*/*")) }
            if (sources[from].linked) Quiet("Or paste a playlist’s link") {
              if (busy == null) menus.ask(Question.Name("One playlist of YouTube", "Look", "", "Link of a public or unlisted playlist") { link ->
                files = emptyList()
                doing("Asking YouTube…") { show(model.core.lookAtPlaylistLink(link)) }
              })
            }
          }
        }
      } else {
        item("bring") {
          Column(Modifier.padding(horizontal = GUTTER), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Tick the playlists you want. Songs the library lacks are looked for, and stream.", color = LocalColours.current.soft)
            if (all.history == null && sources[from].linked && files.isNotEmpty()) {
              Text(
                "There is no listening history in it. To bring that too, make the export again with history ticked and as JSON.",
                color = LocalColours.current.soft,
              )
            }
            if (all.history != null) Toggle("Your listening history in it too", "For your statistics and suggestions. Nothing is added twice.", heard) { heard = it }
            val some = if (ticked.size == 1) "1 playlist" else "${ticked.size} playlists"
            Fill(busy ?: if (ticked.isEmpty() && heard) "Import the history" else "Import $some", enabled = busy == null && (ticked.isNotEmpty() || heard)) { bring(all) }
            Quiet(if (ticked.size == all.playlists.size) "Tick none" else "Tick all") {
              if (busy == null) ticked = if (ticked.size == all.playlists.size) emptySet() else all.playlists.indices.toSet()
            }
          }
        }
        itemsIndexed(all.playlists) { i, p ->
          val on = i in ticked
          val size = songs(p.songs.toInt())
          Line(
            p.name, if (p.there) "You have one called so · $size" else size,
            { if (busy == null) ticked = if (on) ticked - i else ticked + i },
            Modifier.semantics { selected = on },
            lead = { Sign(if (on) Glyph.CHECK else Glyph.PLUS, 40.dp, tint = if (on) LocalColours.current.accent else LocalColours.current.soft) },
          )
        }
      }
    }
  }
}

private fun broughtSays(made: List<Brought>): String {
  val missing = made.sumOf { it.missing.toInt() }
  val here = made.singleOrNull()?.let { "${it.name} is here" } ?: "${made.size} playlists are here"
  return if (missing == 0) here else "$here. ${songs(missing)} not in the library will be looked for, and stream."
}
