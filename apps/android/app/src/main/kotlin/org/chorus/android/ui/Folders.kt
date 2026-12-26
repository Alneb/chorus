package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.Lists
import org.chorus.android.Model
import uniffi.chorus.Browsed
import uniffi.chorus.Folder
import uniffi.chorus.Place
import uniffi.chorus.Playlist

/** Every playlist, those made for the person behind one line; or in their folders. */
@Composable
fun Playlists(lists: Lists) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  // Folders open one in another; back goes up, as the first line does.
  var inside by rememberSaveable { mutableStateOf<String?>(null) }
  val foldered by model.inFolders.collectAsState()
  val here = lists.folders.find { foldered && it.id == inside }
  var made by rememberSaveable { mutableStateOf(false) }
  BackHandler((here != null || made) && !LocalPicking.current.on) { if (here != null) inside = here.within else made = false }
  var words by rememberSaveable { mutableStateOf("") }
  val named = remember(lists, words) { if (words.isBlank()) null else lists.playlists.filter { hasWords(words, it.name) } }
  val at = rememberLazyListState()
  ToTop {
    inside = null
    made = false
    at.animateScrollToItem(0)
  }
  val folders = if (foldered) lists.folders.filter { it.within == here?.id } else emptyList()
  val forMe = remember(lists, foldered) { if (foldered) emptyList() else lists.playlists.filter { it.made && !it.pinned } }
  // Also while there are none: the weekly ones are turned on there.
  val madeToo = forMe.isNotEmpty() || !foldered
  val rows = remember(lists, here, foldered, made) { if (!foldered) lists.playlists.filter { (it.made && !it.pinned) == made } else lists.playlists.filter { p -> (here == null && p.pinned) || p.folder.takeIf { f -> lists.folders.any { it.id == f } } == here?.id } }
  val jumps = remember(rows, named == null) { if (named == null || here != null) jumps(rows.map { it.letter }) else emptyList() }
  // How many playlists stand in folders an import made for no good reason; null: none does.
  val untidy = remember(lists, foldered) { if (foldered) model.core.foldersToTidy()?.toInt() else null }
  // The lines over the first playlist: at the top the field, the count, the order and the loved songs; in a folder the way up.
  val before = folders.size + if (made) 2 else if (here != null) 1 else 2 + listOf(lists.playlists.size >= MANY_PLAYLISTS, lists.playlists.size > 1, madeToo, untidy != null).count { it }
  Letters(jumps, { at.firstVisibleItemIndex - before }, { at.scrollToItem(it + before) }) { LazyColumn(Modifier.fillMaxSize().keyboardAway(), at, PaddingValues(end = if (jumps.isEmpty()) 0.dp else RAIL)) {
    if (here == null && !made && lists.playlists.size >= MANY_PLAYLISTS) item("find") { Find(words, "Find a playlist", Modifier.padding(vertical = 6.dp)) { words = it } }
    // By name they are found in every folder.
    if (named != null && here == null && !made) {
      if (named.isEmpty()) item("no words") { Soft("No playlist is called that.") }
      items(named, { it.id }) { p -> Picked(Place.Playlist(p.id)) { mark, tap, hold -> PlaylistLine(p, mark, hold, tap { nav.open(Place.Playlist(p.id)) }) } }
      return@LazyColumn
    }
    if (made) {
      item("up") { Line("Made for you", "Back to your playlists", { made = false }, lead = { Sign(Glyph.BACK, 52.dp) }) }
      item("weeklies") { Column(Modifier.padding(horizontal = GUTTER)) { ServerSettings { s, set -> Weeklies(s, set) } } }
    } else if (here == null) {
      item("acts") {
        Row(Modifier.fillMaxWidth().padding(horizontal = GUTTER, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
          Text(if (lists.playlists.size == 1) "1 playlist" else "${lists.playlists.size} playlists", Modifier.weight(1f), style = Type.small, color = LocalColours.current.soft)
          if (lists.folders.isNotEmpty()) Quiet("Folders", Modifier.padding(end = 8.dp), on = foldered) { model.inFolders(!foldered) }
          Quiet("New", glyph = Glyph.PLUS) { menus.open("New", "", null, model.newPlaylists(nav, menus, null)) }
        }
      }
      if (untidy != null) item("tidy") {
        Quiet("Tidy folders", Modifier.padding(horizontal = GUTTER, vertical = 4.dp), glyph = Glyph.FOLDER) {
          val moved = when (untidy) {
            0 -> ""
            1 -> ", and the playlist in them moves to one folder for each place they came from"
            else -> ", and the $untidy playlists in them move to one folder for each place they came from"
          }
          menus.ask(Question.Sure("Tidy the folders?", "The folders imports made for every year and week go$moved. No playlist is lost.", "Tidy") { model.slowly { model.core.tidyFolders() } })
        }
      }
      if (lists.playlists.size > 1) item("tools") { Tools(Browsed.PLAYLISTS, Modifier.padding(start = GUTTER, end = 4.dp), hearts = false) }
      item("loved") {
        val picking = LocalPicking.current
        Line("Loved songs", "Every song with a heart", { nav.open(Place.Loved) }, onHold = { menus.place(Place.Loved, model, nav, picking) }, lead = { Sign(Glyph.HEART, 52.dp, fill = true, tint = LocalColours.current.accent) }) { MoreOf(Place.Loved, "Loved songs") }
      }
      if (madeToo) item("made") { Line("Made for you", if (forMe.size == 1) "1 playlist" else if (forMe.isEmpty()) "Nothing yet" else "${forMe.size} playlists", { made = true }, lead = { Sign(Glyph.STAR, 52.dp) }) }
    } else item("up") { Line(here.name, "Back to where it is", { inside = here.within }, lead = { Sign(Glyph.BACK, 52.dp) }) { Quiet("New", Modifier.padding(end = 12.dp), glyph = Glyph.PLUS) { menus.open("New", "In ${here.name}", null, model.newPlaylists(nav, menus, here)) } } }
    items(folders, { "folder ${it.id}" }) { f ->
      val n = lists.playlists.count { it.folder == f.id }
      val more = { menus.open(f.name, "", null, model.folderChoices(f, menus)) }
      Line(f.name, if (n == 1) "1 playlist" else "$n playlists", { inside = f.id }, onHold = more, lead = { Sign(Glyph.FOLDER, 52.dp) }) {
        Press(Glyph.MORE, "More about ${f.name}", more, size = 20.dp, tint = LocalColours.current.soft)
      }
    }
    items(rows, { it.id }) { p -> Picked(Place.Playlist(p.id)) { mark, tap, hold -> PlaylistLine(p, mark, hold, tap { nav.open(Place.Playlist(p.id)) }) } }
    if (here == null && !made) item("deleted") {
      Quiet("Deleted playlists", Modifier.padding(GUTTER)) { nav.go(Screen.Aside(Side.DELETED)) }
    }
  } }
}

/** What the “New” button offers. */
private fun Model.newPlaylists(nav: Nav, menus: MenuHost, within: Folder?) = listOfNotNull(
  Choice(Glyph.PLUS, "New playlist") { menus.ask(naming { name -> makePlaylist(name, null, within) { nav.open(Place.Playlist(it)) } }) },
  Choice(Glyph.SETTINGS, "New smart playlist, filled by rules") {
    menus.ask(Question.Name("New smart playlist", "Make it", "") { name ->
      makeSmartPlaylist(name, within) {
        nav.open(Place.Playlist(it))
        nav.go(Screen.Aside(Side.RULES, it))
      }
    })
  },
  Choice(Glyph.GET, "Import playlists from Spotify, YouTube…") { nav.go(Screen.Aside(Side.BRING)) }.takeUnless { within != null },
  // The server puts it in a folder of its own.
  Choice(Glyph.GLOBE, "Follow a ListenBrainz playlist") {
    menus.ask(Question.Name("Follow a ListenBrainz playlist", "Follow", "", "Address of a public playlist") { followPlaylist(it) { id -> nav.open(Place.Playlist(id)) } })
  }.takeUnless { within != null },
  Choice(Glyph.FOLDER, "New folder") {
    menus.ask(Question.Name("New folder", "Make it", "") {
      attempt {
        core.makeFolder(it, within?.id)
        // In one list it would not be seen.
        withContext(Dispatchers.Main) { inFolders(true) }
      }
    })
  },
)

private fun Model.folderChoices(f: Folder, menus: MenuHost) = listOf(
  Choice(Glyph.EDIT, "Rename") { menus.ask(Question.Name("Rename the folder", "Rename", f.name) { attempt { core.renameFolder(f.id, it) } }) },
  Choice(Glyph.TRASH, "Delete the folder") {
    menus.ask(Question.Sure("Delete ${f.name}?", "The playlists in it are kept.", "Delete") { attempt { core.deleteFolder(f.id) } })
  },
)

/** Which folder a playlist goes into. */
fun MenuHost.folder(model: Model, playlist: String, name: String) {
  fun put(folder: String?) = model.slowly { model.core.putInFolder(playlist, folder) }
  open(
    "Put in a folder", name, null,
    listOf(
      Choice(Glyph.PLUS, "New folder") { ask(Question.Name("New folder", "Make it", "") { model.slowly { model.core.putInFolder(playlist, model.core.makeFolder(it, null)) } }) },
      Choice(Glyph.LIST, "In no folder") { put(null) },
    ) + model.core.folders().map { f -> Choice(Glyph.FOLDER, f.name) { put(f.id) } },
  )
}

@Composable
fun PlaylistLine(playlist: Playlist, modifier: Modifier = Modifier, onHold: (() -> Unit)? = null, onClick: () -> Unit) {
  Line(playlist.name, "${if (playlist.pinned) "Pinned · " else ""}${songs(playlist.songs.toInt())} · ${playlist.owner}${hereOf(playlist.here, playlist.songs)}", onClick, modifier.faint(playlist.here), onHold = onHold, lead = { Covers(playlist.covers, playlist.name, 52.dp) }) { if (onHold != null) MoreOf(Place.Playlist(playlist.id), playlist.name) }
}
