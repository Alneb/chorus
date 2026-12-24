package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.unit.dp
import org.chorus.android.Model
import uniffi.chorus.Follows
import uniffi.chorus.ThereNow

/** One's playlist at ListenBrainz: putting it there, who sees it, and taking it off again. */
@Composable
fun OnListenBrainzScreen(playlist: String) {
  val model = LocalModel.current
  Column(Modifier.fillMaxSize()) {
    Top("On ListenBrainz")
    Answered({ model.core.onListenbrainz(playlist) }, "Reading how it stands…") { there, again ->
      Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = GUTTER), Arrangement.spacedBy(12.dp)) {
        if (there.on) IsThere(playlist, there, again) else NotThere(playlist, there, again)
      }
    }
  }
}

@Composable
private fun NotThere(playlist: String, there: ThereNow, again: () -> Unit) {
  val model = LocalModel.current
  var open by remember { mutableStateOf(false) }
  Text(if (there.gone) "It was deleted at ListenBrainz." else "Your ListenBrainz account gets a copy that follows this playlist.")
  Text("Songs without a MusicBrainz id can’t go there.", color = LocalColours.current.soft)
  Toggle("Anyone may see it there", "", open) { open = it }
  Fill(if (there.gone) "Put it there again" else "Put it there") { model.putThere(playlist, open, again) }
}

@Composable
private fun IsThere(playlist: String, there: ThereNow, again: () -> Unit) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val nav = LocalNav.current
  val pages = LocalUriHandler.current
  val left = there.leftOut.toInt()
  Text("${songs(there.songs.toInt())} there${if (left == 0) "" else ", ${songs(left)} left out: no MusicBrainz id"}.")
  there.failure?.let { Text("The last change isn’t there yet. $it", color = LocalColours.current.soft) }
  Toggle("Anyone may see it there", "", there.public) { model.then({ model.core.putOnListenbrainz(playlist, it) }, again) }
  Quiet("Open it there", glyph = Glyph.GLOBE) { model.openPage(pages, there.address) }
  Quiet("Take it off", glyph = Glyph.CLOSE) {
    menus.open(
      "Take it off ListenBrainz", "", null,
      listOf(
        Choice(Glyph.GLOBE, "Leave the copy there") { model.takeOff(playlist, false, nav::back) },
        Choice(Glyph.TRASH, "Delete the copy there too") { model.takeOff(playlist, true, nav::back) },
      ),
    )
  }
}

/** Over the songs of a playlist that follows one at ListenBrainz. */
@Composable
fun FollowedFrom(from: Follows) {
  val model = LocalModel.current
  val pages = LocalUriHandler.current
  val by = from.by?.let { " by $it" }.orEmpty()
  val (title, under) = if (from.gone) "No longer public at ListenBrainz" to "Its songs stay here as they were."
  else "Follows a ListenBrainz playlist$by" to "To change its songs, save a copy."
  Line(title, under, { model.openPage(pages, from.address) }, whole = true, lead = { Sign(Glyph.GLOBE, 46.dp) })
}

private fun Model.putThere(playlist: String, open: Boolean, done: () -> Unit) = then(
  {
    val now = core.putOnListenbrainz(playlist, open)
    said.value = if (now.leftOut == 0u) "It is on ListenBrainz now." else "It is on ListenBrainz now, without ${songs(now.leftOut.toInt())}."
  },
  done,
)

private fun Model.takeOff(playlist: String, copyToo: Boolean, done: () -> Unit) = then(
  {
    core.takeOffListenbrainz(playlist, copyToo)
    said.value = if (copyToo) "Deleted from ListenBrainz." else "The copy on ListenBrainz stays as it is now."
  },
  done,
)

private fun Model.openPage(pages: UriHandler, address: String) {
  runCatching { pages.openUri(address) }.onFailure { said.value = "No browser opened." }
}
