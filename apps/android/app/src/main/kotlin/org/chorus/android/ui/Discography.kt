package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.Album
import uniffi.chorus.AlbumKind
import uniffi.chorus.Browsed
import uniffi.chorus.KnownAlbum
import uniffi.chorus.OneAlbum
import uniffi.chorus.Page

// An artist's albums as one list, here or not, a kind at a time (the web's Discography.svelte).

/** Rows of covers seen before the rest is asked for. */
private const val ROWS = 3

/** `ours`: some of them are in the library. `onlyOurs`: the others are left out. */
internal class Discography(val kinds: List<AlbumKind>, val now: Int, val whole: Boolean, val ours: Boolean, val onlyOurs: Boolean, val choose: (Int) -> Unit, val more: () -> Unit)

/** `artist`: of the library, with its `page`. `known`: what the server says of all their albums. */
@Composable
internal fun rememberDiscography(artist: String?, page: Page?, known: List<KnownAlbum>): Discography {
  val model = LocalModel.current
  val sorting by model.sorting.collectAsStateWithLifecycle()
  val onlyOurs by model.onlyOurs.collectAsStateWithLifecycle()
  val how = sorting.getValue(Browsed.DISCOGRAPHY)
  val kinds = remember(artist, page, known, how, onlyOurs) { model.core.discography(artist, known, how, onlyOurs) }
  // By its name: a kind may come or go when the server has said more.
  var kind by rememberSaveable { mutableStateOf("") }
  var whole by rememberSaveable { mutableStateOf(false) }
  val ours = page != null && page.albums.isNotEmpty()
  return Discography(kinds, kinds.indexOfFirst { it.title == kind }.coerceAtLeast(0), whole, ours, ours && onlyOurs, { kind = kinds[it].title; whole = false }) { whole = !whole }
}

/** `name`: the artist's, left out under their own albums. */
internal fun LazyListScope.discography(of: Discography, name: String, columns: Int, tile: Dp) {
  val albums = of.kinds.getOrNull(of.now)?.albums ?: return
  item("discography") { Head(of) }
  val few = columns * ROWS
  itemsIndexed((if (of.whole) albums else albums.take(few)).chunked(columns), { i, _ -> "albums $i" }, { _, _ -> "albums" }) { _, row ->
    Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, bottom = 18.dp), Arrangement.spacedBy(GAP)) {
      for (one in row) when (one) {
        is OneAlbum.Ours -> AlbumTile(one.album, tile, under = underAlbum(one.album, name))
        is OneAlbum.Elsewhere -> OneCard(one.card, tile, false)
      }
    }
  }
  if (albums.size > few) item("more albums") { Quiet(if (of.whole) "Show less" else "Show all ${albums.size}", Modifier.padding(horizontal = GUTTER), onClick = of.more) }
}

/** Its year, and who it is by when that is more than the artist. */
fun underAlbum(album: Album, name: String): String =
  listOfNotNull(album.year?.toString(), album.artist.takeIf { it != name }).joinToString(" · ").ifEmpty { songs(album.songs.toInt()) }

@Composable
private fun Head(of: Discography) {
  val model = LocalModel.current
  val sorting by model.sorting.collectAsStateWithLifecycle()
  Section("Discography")
  if (of.kinds.size > 1) Chips(of.kinds.map { "${it.title} ${it.albums.size}" }, of.now, choose = of.choose)
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, bottom = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    Sorted(model.ways.getValue(Browsed.DISCOGRAPHY), sorting.getValue(Browsed.DISCOGRAPHY), Modifier.weight(1f, fill = false)) { model.sort(Browsed.DISCOGRAPHY, it) }
    if (of.ours) Quiet("Only yours", on = of.onlyOurs) { model.onlyOurs(!of.onlyOurs) }
  }
}
