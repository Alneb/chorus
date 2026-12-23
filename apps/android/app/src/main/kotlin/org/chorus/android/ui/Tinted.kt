package org.chorus.android.ui

import androidx.activity.compose.LocalActivity
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.core.view.WindowCompat
import kotlinx.coroutines.delay

private data class Tinting(val cover: String, val ground: Int, val ink: Int, val accent: Int)

/** The colours of the covers seen, so that a page opened again has them with its first frame. */
private val seen = object : LinkedHashMap<Tinting, UInt?>(64, 0.75f, true) {
  override fun removeEldestEntry(eldest: Map.Entry<Tinting, UInt?>): Boolean = size > 200
}

private fun Color.rgb(): UInt = (toArgb() and 0xFFFFFF).toUInt()

/** `base` with a little of `cover`'s colour in its panel; as it is for a grey cover, or none. */
@Composable
fun coloursOf(cover: String?, base: Colours): Colours {
  if (cover == null || !LocalLooks.current.coverColour) return base
  val core = LocalModel.current.core
  val key = Tinting(cover, base.panel.toArgb(), base.ink.toArgb(), base.accent.toArgb())
  var panel by remember(key) { mutableStateOf(seen[key]) }
  LaunchedEffect(key) {
    if (key !in seen) {
      // A new song's cover comes a little after the song. A grey one never has a colour.
      for (wait in listOf(0L, 6_000L, 30_000L)) {
        delay(wait)
        panel = core.tint(cover, base.panel.rgb(), base.ink.rgb(), base.accent.rgb()) ?: continue
        seen[key] = panel
        break
      }
    }
  }
  return panel?.let { base.copy(panel = solid(it.toLong())) } ?: base
}

/** Read while drawing: the fade draws again and composes nothing. */
@Composable
fun fading(colour: Color): State<Color> = animateColorAsState(colour, tween(260), label = "ground")

fun Modifier.ground(colour: State<Color>): Modifier = drawBehind { drawRect(colour.value) }

/** `content` in the colours of `cover`, on a panel that fades into them. */
@Composable
fun Tinted(cover: String?, modifier: Modifier, content: @Composable BoxScope.() -> Unit) {
  val colours = coloursOf(cover, LocalTheme.current)
  val panel = fading(colours.panel)
  In(colours) { Box(modifier.ground(panel)) { content() } }
}

/** `content` written in these colours. */
@Composable
fun In(colours: Colours, content: @Composable () -> Unit) =
  CompositionLocalProvider(LocalColours provides colours, LocalContentColor provides colours.ink, content = content)

/** The cover whose colour the top of the page has. */
val LocalPageCover = staticCompositionLocalOf<MutableState<String?>> { error("no page cover") }

/** The colour of the top of the page, behind the status bar too. */
val LocalTop = staticCompositionLocalOf<State<Color>> { error("no top") }

/** While it is shown, the page gives its top the colour of `cover`. */
@Composable
fun PageColours(cover: String?) {
  val shown = LocalPageCover.current
  DisposableEffect(cover) {
    shown.value = cover
    // The next page may have set its own already.
    onDispose { if (shown.value == cover) shown.value = null }
  }
}

/** The system's own signs, dark or light as what lies under them asks. */
@Composable
fun SystemBars(top: Color, bottom: Color) {
  val window = LocalActivity.current?.window ?: return
  SideEffect {
    WindowCompat.getInsetsController(window, window.decorView).run {
      isAppearanceLightStatusBars = top.luminance() > 0.4f
      isAppearanceLightNavigationBars = bottom.luminance() > 0.4f
    }
  }
}
