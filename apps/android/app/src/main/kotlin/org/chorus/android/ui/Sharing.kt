package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import uniffi.chorus.Listed
import uniffi.chorus.Member
import uniffi.chorus.Sought
import uniffi.chorus.Unknown

/** Who else has a playlist. */
@Composable
fun SharingScreen(playlist: String) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val nav = LocalNav.current
  Column(Modifier.fillMaxSize()) {
    Top("Shared with")
    Answered({ model.core.members(playlist) }, "Reading who has it…") { members, again ->
      fun share(name: String, changes: Boolean) = model.then({ model.core.share(playlist, name, changes) }, again)
      LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        if (members.isEmpty()) item("none") { Text("Nobody else has this playlist.", Modifier.padding(GUTTER), color = LocalColours.current.soft) }
        items(members, { it.name }) { m ->
          Line(m.name, if (m.changes) "Listens and changes its songs" else "Listens", { menus.open(m.name, "", null, choices(m, ::share) { model.then({ model.core.unshare(playlist, m.name) }, again) }) })
        }
        item("acts") {
          Row(Modifier.fillMaxWidth().padding(GUTTER), Arrangement.spacedBy(8.dp)) {
            Fill("Share it") { menus.ask(Question.Name("Share with", "Share", "", "Their user name") { share(it, false) }) }
            Quiet("Give it away") {
              menus.ask(
                Question.Name("Give this playlist to", "Give it", "", "Their user name") { who ->
                  model.then({ model.core.handOver(playlist, who); model.said.value = "$who has it now. You can still change its songs." }) { nav.back() }
                },
              )
            }
          }
        }
      }
    }
  }
}

private fun choices(m: Member, share: (String, Boolean) -> Unit, unshare: () -> Unit) = listOf(
  Choice(Glyph.EDIT, if (m.changes) "Only let them listen" else "Let them change its songs") { share(m.name, !m.changes) },
  Choice(Glyph.CLOSE, "Stop sharing with them", act = unshare),
)

/** What was done to a playlist's songs. */
@Composable
fun PlaylistChangesScreen(playlist: String) {
  val model = LocalModel.current
  Column(Modifier.fillMaxSize()) {
    Top("Changes")
    Answered({ model.core.playlistChanges(playlist) }, "Reading them…") { changes, again ->
      if (changes.isEmpty()) Message("No changes yet", "Songs added, moved and taken out are listed here.", null) {}
      else LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        items(changes, { it.id }) { c -> ChangeLine(c) { model.then({ model.core.undoPlaylistChange(playlist, c.id) }, again) } }
      }
    }
  }
}

/** The songs of a playlist that nothing plays yet. */
@Composable
fun UnknownScreen(playlist: String) {
  val model = LocalModel.current
  Column(Modifier.fillMaxSize()) {
    Top("Songs not found yet")
    Answered({ model.core.unknownEntries(playlist) }, "Reading them…") { entries, again ->
      if (entries.isEmpty()) Message("Every song is there", "Nothing in this playlist is missing.", null) {}
      else LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        items(entries, { it.entry }) { Missing(playlist, it, again) }
      }
    }
  }
}

@Composable
private fun Missing(playlist: String, entry: Unknown, again: () -> Unit) {
  val model = LocalModel.current
  var state by remember { mutableStateOf("") }
  var offers by remember { mutableStateOf<List<Listed>>(emptyList()) }
  Line(entry.title, listOf(entry.artist, state).filter { it != "" }.joinToString(" · "), {
    state = "looking…"
    model.attempt {
      when (val got = model.core.seekEntry(playlist, entry.entry)) {
        Sought.Found -> again()
        is Sought.Nothing -> state = got.why
        is Sought.Pick -> {
          state = if (got.songs.isEmpty()) "nothing found" else "which of these is it?"
          offers = got.songs
        }
      }
    }
  }) { Drawn(Glyph.SEARCH, "Look for it", Modifier.padding(end = 12.dp), size = 18.dp) }
  Column(Modifier.padding(start = 24.dp)) {
    for (o in offers) ListedLine(o, null) { model.then({ model.core.pickEntry(playlist, entry.entry, o.play) }, again) }
  }
}

/** Imported playlists that were deleted, which an import leaves out. */
@Composable
fun DeletedScreen() {
  val model = LocalModel.current
  Column(Modifier.fillMaxSize()) {
    Top("Deleted imports")
    Answered({ model.core.deletedPlaylists() }, "Reading them…") { deleted, again ->
      if (deleted.isEmpty()) Message("None", "An imported playlist you delete is listed here, and can be let back.", null) {}
      else LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        items(deleted, { it.source }) { d ->
          Line(d.name, "Deleted ${ago(System.currentTimeMillis() - d.atMs)}. Tap to let the next import bring it back.", { model.then({ model.core.restorePlaylist(d.source) }, again) })
        }
      }
    }
  }
}
