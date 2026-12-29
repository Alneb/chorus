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
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.At
import uniffi.chorus.Gap
import uniffi.chorus.Listed
import uniffi.chorus.Member
import uniffi.chorus.Place
import uniffi.chorus.Sought
import uniffi.chorus.Trouble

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
        if (members.isEmpty()) item("none") { Soft("Nobody else has this playlist.") }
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

/** The songs of a playlist nobody is sure of or nothing plays, by why: in a long one they are hard to find. One nobody
 * looked for yet isn't among them: it is looked for when it plays. */
@Composable
fun UnknownScreen(playlist: String) {
  val model = LocalModel.current
  val turn by model.turn.collectAsStateWithLifecycle()
  val place = remember(playlist) { Place.Playlist(playlist) }
  val page = remember(playlist, turn) { model.core.page(place) }
  val gaps = page?.gaps.orEmpty().filter { it.why != "" }
  val guesses = page?.guesses.orEmpty().map { it.toInt() }
  val playing = playingSong()
  val causes = remember(gaps) { gaps.groupBy { it.why }.toList().sortedByDescending { it.second.size } }
  Column(Modifier.fillMaxSize()) {
    Top("Songs to check")
    if (page == null || gaps.isEmpty() && guesses.isEmpty()) Message("Nothing to check", "No song in this playlist is a guess, and none was looked for in vain.", null) {}
    else LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
      if (guesses.isNotEmpty()) item("guesses") { Section("Best guesses (${guesses.size})") }
      items(guesses, { page.entries.getOrNull(it) ?: "guess $it" }) { i -> page.songs.getOrNull(i)?.let { PageSong(place, page, i, it, it.id == playing) } }
      for ((why, songs) in causes) {
        item("why $why") { Section("$why (${songs.size})") }
        items(songs, { it.entry ?: "${it.at} ${it.title} ${it.artist}" }) { GapLine(place, it) }
      }
    }
  }
}

/** A song nobody could tell. A tap looks for it and plays it; when nobody is sure, a person picks. */
@Composable
fun GapLine(place: Place.Playlist, gap: Gap) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val colours = LocalColours.current
  var state by remember(gap.entry, gap.why) { mutableStateOf(gap.why) }
  var offers by remember(gap.entry) { mutableStateOf<List<Listed>>(emptyList()) }
  val entry = gap.entry
  // It has its place among the songs by now.
  fun play() {
    val page = model.core.page(place) ?: return
    val i = page.entries.indexOf(entry)
    page.songs.getOrNull(i)?.let { model.play(place, At(i.toUInt(), it.id), false) }
  }
  fun seek(entry: String) {
    state = "Looking for it…"
    offers = emptyList()
    model.attempt {
      try {
        when (val got = model.core.seekEntry(place.id, entry)) {
          Sought.Found -> play()
          is Sought.Nothing -> state = got.why
          is Sought.Pick -> {
            state = if (got.songs.isEmpty()) gap.why else "Which of these is it?"
            offers = got.songs
          }
        }
      } catch (e: Trouble) {
        state = gap.why
        throw e
      }
    }
  }
  val menu = {
    if (entry != null) menus.open(
      gap.title, gap.artist, null,
      listOf(
        Choice(Glyph.SEARCH, "Find it and play") { seek(entry) },
        Choice(Glyph.SONGS, "Choose the song…") {
          val named = listOf(gap.title, gap.artist).filter { it != "" }
          menus.ask(model.whichLine(named.joinToString(" by "), named.joinToString(" "), place.id, entry))
        },
        Choice(Glyph.CLOSE, "Remove from this playlist", group = Group.LAST) { model.takeOut(place.id, entry, gap.title) },
      ),
    )
  }
  Line(
    gap.title, listOf(state, gap.artist).filter { it != "" }.joinToString(" · "), { if (entry != null) seek(entry) },
    // Quieter than what plays: a list may have many.
    strong = if (state == "") colours.ink else colours.soft,
    onHold = menu,
    whole = true,
    lead = { Cover(null, gap.title, 46.dp) },
  ) { if (entry != null) Press(Glyph.MORE, "More about ${gap.title}", menu, size = 20.dp, tint = colours.soft) }
  if (entry != null && offers.isNotEmpty()) Column(Modifier.padding(start = 24.dp)) {
    for (o in offers) ListedLine(o, null) { model.then({ model.core.pickEntry(place.id, entry, o.play) }, ::play) }
  }
}

/** Playlists that were deleted: for 30 days they come back whole, after that an imported one by its next import. */
@Composable
fun DeletedScreen() {
  val model = LocalModel.current
  Column(Modifier.fillMaxSize()) {
    Top("Deleted playlists")
    Answered({ model.core.deletedPlaylists() }, "Reading them…") { deleted, again ->
      if (deleted.isEmpty()) Message("None", "A playlist you delete can come back for 30 days.", null) {}
      else LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        items(deleted, { it.key }) { d ->
          val back = if (d.whole) "${songs(d.songs.toInt())}. Tap to bring it back." else "Tap to let the next import bring it back."
          Line(d.name, "Deleted ${ago(System.currentTimeMillis() - d.atMs)}. $back", { model.then({ model.core.restorePlaylist(d.key, d.whole) }, again) }, whole = true)
        }
      }
    }
  }
}
