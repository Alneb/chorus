package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import org.chorus.android.Model
import uniffi.chorus.Place
import uniffi.chorus.Song

/** From here on, downloading is asked about first. */
const val MANY = 40

/** The songs, albums, artists and playlists picked to do one thing with all of them. They stay picked from page to page. */
class Picking {
  private val picked = mutableStateListOf<Place>()
  val on get() = picked.isNotEmpty()
  val places: List<Place> get() = picked.toList()

  /** "3 albums", "2 songs", "2 albums, 1 song". */
  val says: String
    get() = listOf<Pair<(Place) -> Boolean, String>>(
      { p: Place -> p is Place.Artist } to "artist",
      { p: Place -> p is Place.Album } to "album",
      { p: Place -> p is Place.Playlist } to "playlist",
      { p: Place -> p is Place.Song } to "song",
    ).mapNotNull { (of, name) -> picked.count(of).takeIf { it > 0 }?.let { "$it $name" + if (it == 1) "" else "s" } }.joinToString(", ")

  fun has(place: Place): Boolean = place in picked

  fun toggle(place: Place) {
    if (!picked.remove(place)) picked.add(place)
  }

  fun toggle(song: Song) = toggle(Place.Song(song.id))

  /** What was picked of songs the library doesn't hold: their place in it, by what plays them. */
  val placed = mutableStateMapOf<String, Song>()

  fun clear() {
    picked.clear()
    placed.clear()
  }
}

/** Whether it can be picked with others, or only opened. */
fun Place.pickable(): Boolean = this is Place.Song || this is Place.Album || this is Place.Artist || this is Place.Playlist

val LocalPicking = staticCompositionLocalOf<Picking> { error("no Picking") }

/** What can be done with everything picked, above the player. */
@Composable
fun PickedBar() {
  val picking = LocalPicking.current
  if (!picking.on) return
  val model = LocalModel.current
  val menus = LocalMenus.current
  val says = picking.says
  // Read when pressed: what is picked may change while a menu is open.
  fun songs(): Place = Place.Picked(model.core.songsOf(picking.places))
  fun done(act: (Place) -> Unit): () -> Unit = {
    act(songs())
    picking.clear()
  }
  Row(
    Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 2.dp),
    Arrangement.spacedBy(2.dp),
    Alignment.CenterVertically,
  ) {
    Press(Glyph.CLOSE, "Pick none", { picking.clear() })
    Text("$says picked", Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, style = Type.strong, maxLines = 2)
    Press(Glyph.PLAY, "Play what is picked", done { model.play(it, null, false) }, fill = true)
    if (!LocalGuest.current) Press(Glyph.KEEP, "Download what is picked", { menus.downloads(model, picking) })
    val one = picking.places.singleOrNull()?.takeIf { it !is Place.Song }
    if (one != null) MoreOf(one, says) else Press(Glyph.MORE, "More about what is picked", {
      menus.open(
        says, "", null,
        listOf(
          Choice(Glyph.QUEUE, "Play next", group = Group.QUICK, act = done { model.enqueue(it, true, says) }),
          Choice(Glyph.LIST, "Add to queue", group = Group.QUICK, act = done { model.enqueue(it, false, says) }),
          Choice(Glyph.PLUS, "Add to a playlist", group = Group.QUICK) { menus.ask(Question.Which(says, songs())) },
          Choice(Glyph.SHUFFLE, "Shuffle", group = Group.PLAY, act = done { model.play(it, null, true) }),
          Choice(Glyph.HEART, "Love every song", group = Group.LIBRARY) {
            model.loveAll(model.core.songsOf(picking.places))
            picking.clear()
          },
        ),
      )
    })
  }
}

/** Where to, and how many songs that really is; a large one is asked about once more. */
private fun MenuHost.downloads(model: Model, picking: Picking) {
  val places = picking.places
  val all = model.core.weigh(places)
  val albums = places.count { it is Place.Album }
  fun go(n: Int, to: String, note: String, act: () -> Unit) {
    val start = { act(); picking.clear() }
    if (n < MANY && albums < 5) start()
    else ask(Question.Sure("Download ${songs(n)} to $to?", note, "Download", start))
  }
  val server = all.toServer.toInt()
  val phone = all.toPhone.toInt()
  open(
    "Download ${picking.says}", songs(all.songs.toInt()), null,
    listOfNotNull(
      if (server > 0 || albums > 0) Choice(Glyph.GET, if (server == 0) "To the server: the songs still missing" else "To the server: ${songs(server)}") {
        go(server, "the server", if (albums > 0) "The server also looks for the songs of these albums that nobody has played yet. It downloads one after another, so this can take a while." else "It downloads one after another, so this can take a while.") { model.ownAll(places) }
      } else Choice(Glyph.DISC, "All of them are on the server", on = false) {},
      if (phone > 0) Choice(Glyph.KEEP, "To this phone: ${songs(phone)}") {
        go(phone, "this phone", "They are downloaded on any network, also mobile data.") { model.keepAll(places, phone) }
      } else Choice(Glyph.KEEP, "All of them are on this phone: keep them here") { model.keepAll(places, 0); picking.clear() },
    ),
  )
}
