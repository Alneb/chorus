package org.chorus.android.ui

import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** chorus's own drawings on a 24-unit grid, the same as the web's (web/src/lib/ui/icons.ts). */
enum class Glyph(private val path: String) {
  PLAY("M7 4l13 8-13 8z"),
  PAUSE("M6 4h4v16H6zM14 4h4v16h-4z"),
  NEXT("M5 4l10 8-10 8zM16 4h3v16h-3z"),
  PREVIOUS("M19 4L9 12l10 8zM5 4h3v16H5z"),
  SHUFFLE("M3 6h4l9 12h5M3 18h4l3-4M13 10l3-4h5M18 3l3 3-3 3M18 15l3 3-3 3"),
  MIX("M12 11v2M8.8 15.2a4.5 4.5 0 0 1 0-6.4M15.2 8.8a4.5 4.5 0 0 1 0 6.4M5.6 18.4a9 9 0 0 1 0-12.8M18.4 5.6a9 9 0 0 1 0 12.8"),
  TUNE("M4 8h7M15 8h5M13 6v4M4 16h3M11 16h9M9 14v4"),
  REPEAT("M4 11V8a3 3 0 0 1 3-3h13M17 2l3 3-3 3M20 13v3a3 3 0 0 1-3 3H4M7 22l-3-3 3-3"),
  HEART("M12 20S4 15 4 9a4 4 0 0 1 8-1.5A4 4 0 0 1 20 9c0 6-8 11-8 11z"),
  HATE("M10.2 6A4 4 0 0 0 3.7 9c0 5 5.5 9.3 7.4 10.6L9.7 15l3-2.5-3.5-2.5zM14.4 5.6A4 4 0 0 1 20.4 9c0 4-3.4 7.6-5.8 9.6L13.8 16l3.2-3-3.6-3.2z"),
  ALBUMS("M4 4h4v16H4zM10 4h4v16h-4zM16 5l4-1 3 15-4 1z"),
  ARTISTS("M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM4.5 20c.8-4 3.8-6 7.5-6s6.7 2 7.5 6"),
  NO_ARTIST("M10 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM3 20c.7-4 3.5-6 7-6 1.2 0 2.3.2 3.3.7M16.5 15.5l5 5M21.5 15.5l-5 5"),
  SONGS("M9 17.5V5l10-2v12.5M9 17.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM19 15.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z"),
  SEARCH("M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM15.5 15.5L21 21"),
  VOLUME("M4 9v6h4l5 4V5L8 9zM16 8a5 5 0 0 1 0 8"),
  DOWN("M6 9l6 6 6-6"),
  UP("M6 15l6-6 6 6"),
  DISC("M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 8.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7z"),
  QUEUE("M4 6h16M4 11h16M4 16h8M16 14l5 3-5 3z"),
  LYRICS("M4 5h16v11H11l-4 4v-4H4zM8 9h8M8 12.5h5"),
  DEVICE("M4 5h16v11H4zM9 20h6M12 16v4"),
  PHONE("M8.5 3h7A1.5 1.5 0 0 1 17 4.5v15a1.5 1.5 0 0 1-1.5 1.5h-7A1.5 1.5 0 0 1 7 19.5v-15A1.5 1.5 0 0 1 8.5 3zM11 17.8h2"),
  MORE("M4.6 12a.7.7 0 1 0 1.4 0 .7.7 0 1 0-1.4 0M11.3 12a.7.7 0 1 0 1.4 0 .7.7 0 1 0-1.4 0M18 12a.7.7 0 1 0 1.4 0 .7.7 0 1 0-1.4 0"),
  GRIP("M5 9.5h14M5 14.5h14"),
  SETTINGS("M4 7h9M17 7h3M4 17h3M11 17h9M15 4.5v5M9 14.5v5"),
  CLOSE("M6 6l12 12M18 6L6 18"),
  BACK("M15 5l-7 7 7 7"),
  LIST("M4 6h16M4 12h16M4 18h10"),
  STAR("M12 4l2.2 5.3L20 10l-4.3 3.8L17 19.5 12 16.5 7 19.5l1.3-5.7L4 10l5.8-.7z"),
  MINUS("M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM8.5 12h7"),
  HOME("M4 11l8-7 8 7v9h-5v-6H9v6H4z"),
  HISTORY("M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM12 8v4.5l3 2"),
  MOON("M20 14.5A8.5 8.5 0 1 1 9.5 4a7.5 7.5 0 0 0 10.5 10.5z"),
  WANTED("M6 4h12v16l-6-4.5L6 20z"),
  PIN("M9 3h6l-1 7 4 4H6l4-4zM12 14v7"),
  FOLDER("M4 6h5l2 2h9v11H4z"),
  PLUS("M12 5v14M5 12h14"),
  LESS("M5 12h14"),
  EDIT("M4 20l1-4L16 5l3 3L8 19zM14 7l3 3"),
  CHECK("M5 12.5l4.5 4.5L19 7.5"),
  TRASH("M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13"),
  KEEP("M12 3v11M7 9l5 5 5-5M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"),
  KEPT("M7 9.5l4 4 7-8M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"),
  GOT("M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM8 12.3l2.8 2.8 5.2-5.8"),
  GET("M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7.5v8.5M8.5 12.5l3.5 3.5 3.5-3.5"),
  RING("M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z"),
  FORTH("M9 5l7 7-7 7"),
  KEY("M8 11a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM11 12.5L20 4M16 8l3 3"),
  GLOBE("M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3.2 3 3.2 15 0 18M12 3c-3.2 3-3.2 15 0 18"),
  STREAM("M5 10a10 10 0 0 1 14 0M8 13.5a6 6 0 0 1 8 0M12 17h.01"),
  SERVER("M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01"),
  LINK("M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"),
  SHARE("M12 15V4M8 7.5l4-4 4 4M6 11H5v9h14v-9h-1");

  private val lines by lazy { drawn(fill = false) }
  private val thick by lazy { drawn(fill = false, stroke = 2.6f) }
  private val solid by lazy { drawn(fill = true) }

  fun vector(fill: Boolean, bold: Boolean = false): ImageVector = if (fill) solid else if (bold) thick else lines

  private fun drawn(fill: Boolean, stroke: Float = 1.8f): ImageVector =
    ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
      .addPath(
        pathData = PathParser().parsePathString(path).toNodes(),
        fill = if (fill) SolidColor(Color.Black) else null,
        stroke = SolidColor(Color.Black),
        strokeLineWidth = stroke,
        strokeLineCap = StrokeCap.Round,
        strokeLineJoin = StrokeJoin.Round,
      )
      .build()
}

/** `says`: what it does, for a screen reader; nothing where words beside it say so. */
@Composable
fun Drawn(glyph: Glyph, says: String?, modifier: Modifier = Modifier, fill: Boolean = false, size: Dp = 24.dp, tint: Color = LocalContentColor.current, bold: Boolean = false) {
  Icon(remember(glyph, fill, bold) { glyph.vector(fill, bold) }, says, modifier.size(size), tint)
}
