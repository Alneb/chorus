package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import coil3.ImageLoader
import coil3.compose.AsyncImage
import coil3.decode.DataSource
import coil3.decode.ImageSource
import coil3.fetch.FetchResult
import coil3.fetch.Fetcher
import coil3.fetch.SourceFetchResult
import coil3.key.Keyer
import coil3.request.Options
import kotlinx.coroutines.delay
import okio.FileSystem
import okio.Path.Companion.toPath
import org.chorus.android.ChorusApp

/** Counts how often somebody chose another picture here: what is drawn is asked for again. */
object Pictures {
  var turn by mutableIntStateOf(0)
}

/** A cover as a list names it, at one of the sizes the server makes. */
data class CoverRef(val name: String, val edge: Int, val turn: Int)

object CoverKeyer : Keyer<CoverRef> {
  override fun key(data: CoverRef, options: Options): String = "${data.name}@${data.edge} ${data.turn}"
}

/** The core has the file, or gets it and keeps it. */
class CoverFetcher(private val ref: CoverRef) : Fetcher {
  override suspend fun fetch(): FetchResult? {
    val path = ChorusApp.model.core.cover(ref.name, ref.edge.toUInt()) ?: return null
    return SourceFetchResult(ImageSource(path.toPath(), FileSystem.SYSTEM), null, DataSource.DISK)
  }

  object Factory : Fetcher.Factory<CoverRef> {
    override fun create(data: CoverRef, options: Options, imageLoader: ImageLoader): Fetcher = CoverFetcher(data)
  }
}

/** The server's sizes (web/src/lib/view.ts), so phone and web share its cache. */
private val EDGES = listOf(64, 128, 256, 512, 1024)

fun edge(pixels: Int): Int = EDGES.firstOrNull { it >= pixels } ?: EDGES.last()

private fun corners(size: Dp) = RoundedCornerShape(if (size < 64.dp) 7.dp else if (size < 200.dp) 8.dp else 16.dp)

/** How much of a picture's side its letter takes, as on the web. */
private const val LETTER = 0.42f
private val SIGN = Regex("[\\p{L}\\p{N}]")

/** What stands in a picture's place: the name's first letter or digit, whatever signs come before it. */
private fun initial(name: String): String = SIGN.find(name)?.value?.uppercase() ?: "♪"

/** A cover, or the first letter of what it stands for until (or unless) there is one. Never spoken: the name stands
 *  beside it. */
@Composable
fun Cover(name: String?, of: String, size: Dp, modifier: Modifier = Modifier, round: Boolean = false) {
  val colours = LocalColours.current
  val shape = if (round) CircleShape else corners(size)
  Box(modifier.clearAndSetSemantics { }.size(size).clip(shape).background(colours.hover), Alignment.Center) {
    Text(initial(of), style = Type.heading.copy(fontSize = with(LocalDensity.current) { (size * LETTER).toSp() }, lineHeight = TextUnit.Unspecified), color = colours.rest)
    if (name != null) Picture(name, size)
  }
}

/** In a cover's place, for a line that stands for no music of its own: a folder, the way up, a new playlist. */
@Composable
fun Sign(glyph: Glyph, size: Dp, fill: Boolean = false, tint: Color = LocalColours.current.soft) =
  Box(Modifier.size(size).clip(corners(size)).background(LocalColours.current.hover), Alignment.Center) { Drawn(glyph, null, fill = fill, tint = tint) }

/** After how many seconds a picture that couldn't be had is asked for again, while it is shown: a new song's comes a little after the song. */
private val ASK_AGAIN = listOf(5, 30, 120, 600)

/** The picture itself; nothing until (or unless) it is there. */
@Composable
private fun Picture(name: String, size: Dp) {
  val pixels = with(LocalDensity.current) { size.roundToPx() }
  val turn = Pictures.turn
  val ref = remember(name, pixels, turn) { CoverRef(name, edge(pixels), turn) }
  val away = LocalAway.current
  var tries by remember(ref) { mutableIntStateOf(0) }
  var missing by remember(ref) { mutableStateOf(false) }
  if (missing) {
    // Missed for want of the server: asked for as soon as it is back.
    val without = remember(ref, tries) { away }
    LaunchedEffect(ref, tries, away) {
      if (away) return@LaunchedEffect
      if (!without) delay(ASK_AGAIN[minOf(tries, ASK_AGAIN.lastIndex)] * 1000L)
      missing = false
      tries++
    }
  }
  key(tries) {
    AsyncImage(ref, null, Modifier.size(size), onError = { missing = true }, contentScale = ContentScale.Crop)
  }
}

/** How big the picture on top of a page is: the first songs under it are in sight, on a small phone too. */
fun headCover(width: Dp): Dp = (width * 0.62f).coerceAtMost(280.dp)

/** A playlist's picture: its first four albums, or the first one alone. */
@Composable
fun Covers(names: List<String>, of: String, size: Dp, modifier: Modifier = Modifier) {
  if (names.size < 4) return Cover(names.firstOrNull(), of, size, modifier)
  Column(modifier.size(size).clip(corners(size))) {
    for (pair in names.take(4).chunked(2)) {
      Row {
        for (name in pair) Box(Modifier.size(size / 2).background(LocalColours.current.hover)) { Picture(name, size / 2) }
      }
    }
  }
}
