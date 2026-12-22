package org.chorus.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.Dp

private const val OUTER = "M37 321a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0ZM397 341a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0Z"
private const val INNER = "M127 257a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0ZM217 257a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0ZM307 277a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0Z"
private const val BIRD = "M294 112L344 90L308 138ZM308 142L336 160L304 166ZM222 150L158 170L242 192Z"
private const val LEGS = "M239 195V219M269 195V219"
private val MOUTHS = listOf(76f to 330f, 166f to 266f, 256f to 266f, 346f to 286f, 436f to 350f)

private fun path(of: String) = PathParser().parsePathString(of).toPath()

/** The logo, a choir and its soloist, in the theme's colours (docs/design/ICON.md; web/src/lib/ui/Mark.svelte). */
@Composable
fun Mark(height: Dp) {
  val colours = LocalColours.current
  val (outer, inner) = remember { path(OUTER) to path(INNER) }
  val (bird, legs) = remember { path(BIRD) to path(LEGS) }
  Canvas(Modifier.size(height * (448f / 360f), height)) {
    val scale = size.height / 360f
    withTransform({ scale(scale, scale, Offset.Zero); translate(-32f, -78f) }) {
      val line = Stroke(10f, cap = StrokeCap.Round, join = StrokeJoin.Round)
      drawPath(outer, lerp(colours.panel, colours.accent, 0.68f))
      drawPath(inner, colours.accent)
      for ((x, y) in MOUTHS) drawOval(colours.panel, Offset(x - 15f, y - 21f), Size(30f, 42f))
      drawPath(bird, colours.ink)
      drawPath(bird, colours.ink, style = line)
      drawCircle(colours.ink, 54f, Offset(256f, 146f))
      drawPath(legs, colours.ink, style = line)
      drawCircle(colours.panel, 8f, Offset(276f, 126f))
    }
  }
}
