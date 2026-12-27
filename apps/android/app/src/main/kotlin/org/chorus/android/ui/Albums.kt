package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.DEVICE
import uniffi.chorus.Album
import uniffi.chorus.Browsed
import uniffi.chorus.Place
import uniffi.chorus.Where

/** Albums as covers, two or more to a row whatever the screen, or as lines. */
@Composable
fun Albums(albums: List<Album>, part: Where) {
  val model = LocalModel.current
  val lines by model.asLines.collectAsStateWithLifecycle()
  val jumps = remember(albums) { jumps(albums.map { it.letter }) }
  val end = if (jumps.isEmpty()) 0.dp else RAIL
  val tools: @Composable (Modifier) -> Unit = { modifier ->
    Tools(Browsed.ALBUMS, modifier) {
      Press(if (lines) Glyph.ALBUMS else Glyph.LIST, if (lines) "Show covers" else "Show lines", { model.asLines(!lines) }, size = 20.dp, tint = LocalColours.current.soft)
    }
  }
  if (lines) {
    val at = rememberLazyListState()
    ToTop { at.animateScrollToItem(0) }
    Letters(jumps, { at.firstVisibleItemIndex - 1 }, { at.scrollToItem(it + 1) }) {
      LazyColumn(Modifier.fillMaxSize(), at, PaddingValues(end = end)) {
        item("tools") { tools(Modifier.padding(start = GUTTER, end = 4.dp)) }
        if (albums.isEmpty()) item("none") { NoHearts() }
        items(albums, { it.id }) { AlbumLine(it, part) }
      }
    }
  } else BoxWithConstraints(Modifier.fillMaxSize()) {
    val (columns, size) = tiles(maxWidth - (end - GUTTER).coerceAtLeast(0.dp))
    val at = rememberLazyGridState()
    ToTop { at.animateScrollToItem(0) }
    Letters(jumps, { at.firstVisibleItemIndex - 1 }, { at.scrollToItem(it + 1) }) {
      LazyVerticalGrid(
        GridCells.Fixed(columns),
        Modifier.fillMaxSize(),
        at,
        contentPadding = PaddingValues(GUTTER, 0.dp, maxOf(GUTTER, end), GUTTER),
        horizontalArrangement = Arrangement.spacedBy(GAP),
        verticalArrangement = Arrangement.spacedBy(18.dp),
      ) {
        item("tools", { GridItemSpan(maxLineSpan) }) { tools(Modifier) }
        if (albums.isEmpty()) item("none", { GridItemSpan(maxLineSpan) }) { NoHearts() }
        // All of it on this phone: the tile's mark says so.
        items(albums, { it.id }) { AlbumTile(it, size, under = it.artist + if (part != Where.SERVER && it.here == it.songs) "" else partOf(part, it.files, it.here, it.songs)) }
      }
    }
  }
}

@Composable
private fun AlbumLine(album: Album, part: Where) {
  val nav = LocalNav.current
  val place = Place.Album(album.id)
  val under = listOfNotNull(album.artist, album.year?.toString()).joinToString(" · ") + partOf(part, album.files, album.here, album.songs)
  Picked(place) { mark, tap, hold ->
    Line(album.title, under, tap { nav.open(place) }, mark.faint(album.here), onHold = hold, lead = { Cover(album.cover, album.title, 52.dp) }) { MoreOf(place, album.title) }
  }
}

internal val GAP = 14.dp

/** How many tiles fit a row of `width`, and how wide each is. */
fun tiles(width: Dp): Pair<Int, Dp> {
  val room = width - GUTTER * 2
  val columns = ((room + GAP) / (150.dp + GAP)).toInt().coerceAtLeast(2)
  return columns to (room - GAP * (columns - 1)) / columns
}

@Composable
fun AlbumTile(album: Album, size: Dp, modifier: Modifier = Modifier, under: String = album.artist) {
  val nav = LocalNav.current
  val bought by LocalModel.current.bought.collectAsStateWithLifecycle()
  val place = Place.Album(album.id)
  val edge = around()
  Picked(place) { mark, tap, hold -> Column(
    // As wide as its cover: in a row that scrolls, a long title would widen it.
    modifier.width(size).faint(album.here).then(mark).clip(RoundedCornerShape(8.dp)).combinedClickable(onLongClick = hold, onClick = tap { nav.open(place) }).padding(edge),
    Arrangement.spacedBy(2.dp),
  ) {
    Box {
      Cover(album.cover, album.title, size - edge * 2)
      if (album.id in bought) Text(
        "Bandcamp",
        Modifier.padding(8.dp).clip(RoundedCornerShape(50)).background(LocalColours.current.fill).padding(horizontal = 8.dp, vertical = 2.dp),
        style = Type.small, color = LocalColours.current.onFill,
      )
    }
    Text(withLatin(album.title), Modifier.padding(top = 6.dp), style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
      if (album.here > 0u && album.here == album.songs) Drawn(Glyph.KEPT, "On this $DEVICE", size = 13.dp, tint = LocalColours.current.soft)
      Text(withLatin(under), style = Type.small, color = LocalColours.current.soft, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
  } }
}
