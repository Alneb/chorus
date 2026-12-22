package org.chorus.android.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import uniffi.chorus.Tint

private data class Tinting(val cover: String, val panel: Int, val ink: Int)

/** The colours of the covers seen, so that a page opened again has them with its first frame. */
private val seen = object : LinkedHashMap<Tinting, Tint?>(64, 0.75f, true) {
  override fun removeEldestEntry(eldest: Map.Entry<Tinting, Tint?>): Boolean = size > 200
}

private fun Colours.with(tint: Tint?): Colours {
  if (tint == null) return this
  val panel = Color(0xFF000000 or tint.panel.toLong())
  // The panel's own colour reads on the accent as well as the accent on it.
  return Colours(wall, panel, ink, Color(0xFF000000 or tint.accent.toLong()), onFill = panel)
}

/** The theme's colours with some of `cover`'s in them; the theme's own for a grey cover, or none. */
@Composable
private fun coloursOf(cover: String?): Colours {
  val base = LocalTheme.current
  if (cover == null) return base
  val core = LocalModel.current.core
  val key = Tinting(cover, base.panel.toArgb(), base.ink.toArgb())
  var tint by remember(key) { mutableStateOf(seen[key]) }
  LaunchedEffect(key) {
    if (key !in seen) {
      tint = core.tint(cover, (key.panel and 0xFFFFFF).toUInt(), (key.ink and 0xFFFFFF).toUInt())
      // One that couldn't be had now is asked for again.
      tint?.let { seen[key] = it }
    }
  }
  return base.with(tint)
}

/** `content` in the colours of `cover`, on a panel that fades into them. */
@Composable
fun Tinted(cover: String?, content: @Composable () -> Unit) {
  val colours = coloursOf(cover)
  val panel = animateColorAsState(colours.panel, tween(260), label = "panel")
  CompositionLocalProvider(LocalColours provides colours) {
    // Read while drawing: the fade draws again and composes nothing.
    Box(Modifier.fillMaxSize().drawBehind { drawRect(panel.value) }) { content() }
  }
}

/** The cover the whole screen takes its colours from. */
val LocalPageCover = staticCompositionLocalOf<MutableState<String?>> { error("no page cover") }

/** While it is shown, the page gives the screen the colours of `cover`. */
@Composable
fun PageColours(cover: String?) {
  val shown = LocalPageCover.current
  DisposableEffect(cover) {
    shown.value = cover
    // The next page may have set its own already.
    onDispose { if (shown.value == cover) shown.value = null }
  }
}
