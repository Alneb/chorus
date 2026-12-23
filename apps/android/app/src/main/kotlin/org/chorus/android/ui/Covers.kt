package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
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
import okio.FileSystem
import okio.Path.Companion.toPath
import org.chorus.android.ChorusApp

/** A cover as a list names it, at one of the sizes the server makes. */
data class CoverRef(val name: String, val edge: Int)

object CoverKeyer : Keyer<CoverRef> {
  override fun key(data: CoverRef, options: Options): String = "${data.name}@${data.edge}"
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

/** A cover, or the first letter of what it stands for until (or unless) there is one. */
@Composable
fun Cover(name: String?, of: String, size: Dp, modifier: Modifier = Modifier, round: Boolean = false) {
  val colours = LocalColours.current
  val pixels = with(LocalDensity.current) { size.roundToPx() }
  val ref = remember(name, pixels) { name?.let { CoverRef(it, edge(pixels)) } }
  val shape = if (round) CircleShape else corners(size)
  // One that couldn't be had is asked for again when the server is back.
  var missed by remember(ref) { mutableStateOf(false) }
  Box(modifier.size(size).clip(shape).background(colours.hover), Alignment.Center) {
    Text(of.take(1).uppercase(), style = Type.heading, color = colours.rest)
    if (ref != null) key(missed && LocalAway.current) {
      AsyncImage(ref, null, Modifier.fillMaxSize(), onSuccess = { missed = false }, onError = { missed = true }, contentScale = ContentScale.Crop)
    }
  }
}

/** A playlist's picture: its first four albums, or the first one alone. */
@Composable
fun Covers(names: List<String>, of: String, size: Dp, modifier: Modifier = Modifier) {
  if (names.size < 4) return Cover(names.firstOrNull(), of, size, modifier)
  Column(modifier.size(size).clip(corners(size))) {
    for (pair in names.take(4).chunked(2)) {
      Row {
        for (name in pair) {
          val pixels = with(LocalDensity.current) { (size / 2).roundToPx() }
          AsyncImage(CoverRef(name, edge(pixels)), null, Modifier.size(size / 2).background(LocalColours.current.hover), contentScale = ContentScale.Crop)
        }
      }
    }
  }
}
