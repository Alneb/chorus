package org.chorus.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import org.chorus.android.Model
import uniffi.chorus.To
import uniffi.chorus.WantedAlbum

/** How the list works; the web says the same (Wanted.svelte). */
/** A guest has no files on the server, so nothing is ticked off for them. */
private fun how(adds: Boolean) = "Albums you would like to have. " +
  (if (adds) "An album is ticked off by itself once its songs are on your server. " else "Take one off once you have it. ") +
  "Follow an artist and their new albums come here too. Nothing is bought or downloaded by itself: each album has links to shops."

/** The music to get: what is missing of each album, where to buy it, and whose new albums come by themselves. */
@Composable
fun WantedScreen() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val how = how(model.core.adds())
  Column(Modifier.fillMaxSize()) {
    Top("Wanted")
    Answered({ model.core.wanted(LocalDate.now().toString()) }, "Asking the server…", keep = "wanted") { all, again ->
      if (all.albums.isEmpty() && all.artists.isEmpty()) return@Answered Message(
        "Nothing wanted yet", "$how\n\nOpen an album or an artist, tap ⋯ and choose “Add to Wanted” or “Want their new albums”.", "Search for music",
      ) { nav.tab(Screen.Search) }
      val (got, open) = all.albums.partition { it.got }
      fun remove(albums: List<WantedAlbum>) = model.then({ model.core.forgetWanted(albums.map { it.id }) }, again)
      LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item("how") { Text(how, Modifier.padding(GUTTER, 4.dp, GUTTER, 12.dp), style = Type.small, color = LocalColours.current.soft) }
        items(open, { it.id }) { a -> Wants(a) { remove(listOf(a)) } }
        if (got.isNotEmpty()) item("got") { Headed("Here now", "Clear") { remove(got) } }
        items(got, { it.id }) { a -> Wants(a) { remove(listOf(a)) } }
        if (all.artists.isNotEmpty()) item("artists") { Section("New albums by") }
        items(all.artists, { "artist ${it.id}" }) { who ->
          Line(who.name, "", { nav.follow(who.to) }) {
            Press(Glyph.CLOSE, "No longer follow ${who.name}", { model.then({ model.core.unfollowArtist(who.id) }, again) }, size = 20.dp)
          }
        }
      }
    }
  }
}

@Composable
private fun Wants(a: WantedAlbum, remove: () -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val pages = LocalUriHandler.current
  fun more() = menus.open(
    a.title, a.by, a.cover,
    a.shops.filter { !a.got }.map { shop ->
      Choice(Glyph.GLOBE, "Buy: ${shop.name}") { runCatching { pages.openUri(shop.address) }.onFailure { model.said.value = "No browser opened." } }
    } + Choice(Glyph.CLOSE, "Take off the list", act = remove),
  )
  Line(a.title, listOf(a.by, a.says).filter { it != "" }.joinToString(" · "), { nav.follow(a.to) }, onHold = ::more, lead = { Cover(a.cover, a.title, 52.dp) }) {
    Press(Glyph.MORE, "Buy ${a.title}, or take it off", ::more, size = 20.dp)
  }
}

/** In the menu of an album, or of an artist: their new albums. */
fun wantChoice(what: To, name: String, artist: Boolean, model: Model) =
  Choice(Glyph.WANTED, if (artist) "Want their new albums" else "Add to Wanted", group = Group.MAIN) {
    model.attempt { model.said.value = model.core.want(what, name) }
  }
