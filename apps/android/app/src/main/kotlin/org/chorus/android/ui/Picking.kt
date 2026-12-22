package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import uniffi.chorus.Place
import uniffi.chorus.Song

/** The songs picked to do one thing with all of them. They stay picked from page to page. */
class Picking {
  private val songs = mutableStateListOf<Song>()
  val on get() = songs.isNotEmpty()
  val count get() = songs.size
  val place get() = Place.Picked(songs.map { it.id })
  val ids get() = songs.map { it.id }

  fun has(song: Song): Boolean = songs.any { it.id == song.id }

  fun toggle(song: Song) {
    if (!songs.removeAll { it.id == song.id }) songs.add(song)
  }

  fun clear() = songs.clear()
}

val LocalPicking = staticCompositionLocalOf<Picking> { error("no Picking") }

/** What can be done with the picked songs, above the player. */
@Composable
fun PickedBar() {
  val picking = LocalPicking.current
  if (!picking.on) return
  val model = LocalModel.current
  val menus = LocalMenus.current
  val count = songs(picking.count)
  // Read when pressed: what is picked may change while a menu is open.
  fun done(act: (Place) -> Unit): () -> Unit = {
    act(picking.place)
    picking.clear()
  }
  Row(
    Modifier.fillMaxWidth().background(LocalColours.current.panel).padding(horizontal = 6.dp, vertical = 2.dp),
    Arrangement.spacedBy(2.dp),
    Alignment.CenterVertically,
  ) {
    Press(Glyph.CLOSE, "Pick none", { picking.clear() })
    Text("$count picked", Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, style = Type.strong, maxLines = 1)
    Press(Glyph.PLAY, "Play the picked songs", done { model.core.play(it, null, false) }, fill = true)
    Press(Glyph.PLUS, "Add the picked songs to a playlist", { menus.ask(Question.Which(count, picking.place)) })
    Press(Glyph.MORE, "More about the picked songs", {
      val ids = picking.ids
      menus.open(
        count, "", null,
        listOf(
          Choice(Glyph.NEXT, "Play next", act = done { model.core.enqueue(it, true) }),
          Choice(Glyph.QUEUE, "Add to queue", act = done { model.core.enqueue(it, false) }),
          Choice(Glyph.HEART, "Love them", act = done { model.loveAll(ids) }),
          Choice(Glyph.DISC, "Download to the server", act = done { model.own(it) }),
        ),
      )
    })
  }
}
