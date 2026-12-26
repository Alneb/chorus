package org.chorus.android.ui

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
import uniffi.chorus.playlistSources

/** Playlists out of another service's export: its file is looked at, and one ticks those to bring in. */
@Composable
fun BringScreen() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val context = LocalContext.current.applicationContext
  val sources = remember { playlistSources() }
  var from by rememberSaveable { mutableIntStateOf(0) }
  var found by remember { mutableStateOf<Exported?>(null) }
  var ticked by remember { mutableStateOf(emptySet<Int>()) }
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

  val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { files ->
    if (files.isEmpty()) return@rememberLauncherForActivityResult
    doing("Reading it…") {
      model.withFiles(context, files) { folder ->
        val all = model.core.lookAtExport(folder)
        withContext(Dispatchers.Main) {
          if (all.playlists.isEmpty()) {
            model.said.value = "There is no playlist in that. Is it the right file?"
          } else {
            found = all
            ticked = all.playlists.indices.filterNot { all.playlists[it].there }.toSet()
          }
        }
      }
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
    model.said.value = broughtSays(made)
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
          }
        }
      } else {
        item("bring") {
          Column(Modifier.padding(horizontal = GUTTER), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Tick the playlists you want. Songs the library lacks are looked for, and stream.", color = LocalColours.current.soft)
            val some = if (ticked.size == 1) "1 playlist" else "${ticked.size} playlists"
            Fill(busy ?: "Import $some", enabled = busy == null && ticked.isNotEmpty()) { bring(all) }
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
