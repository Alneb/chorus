package org.chorus.android.ui

import android.content.Context
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableStateFlow
import org.chorus.android.R

/** One theme's colours by day or by night (docs/design/STYLE.md §3; web/src/styles/tokens.css). */
@Immutable
data class Colours(val wall: Color, val panel: Color, val ink: Color, val accent: Color, val onFill: Color, val fill: Color = accent) {
  val soft: Color = lerp(panel, ink, 0.7f)
  val line: Color = ink.copy(alpha = 0.13f)
  val hover: Color = ink.copy(alpha = 0.08f)
  val rest: Color = ink.copy(alpha = 0.34f)
}

enum class Theme(val says: String, val day: Colours, val night: Colours) {
  LAMPLIGHT(
    "Lamplight",
    Colours(Color(0xFFCFAE89), Color(0xFFF3E3CC), Color(0xFF33231A), Color(0xFF8F3A12), Color(0xFFFFF3E2)),
    Colours(Color(0xFF0C0704), Color(0xFF1A100A), Color(0xFFF6E9D8), Color(0xFFFF9D4D), Color(0xFF241003)),
  ),
  ROSEWOOD(
    "Rosewood",
    Colours(Color(0xFFC99A98), Color(0xFFF4DFDB), Color(0xFF3A161C), Color(0xFF861A35), Color(0xFFFFF1EF)),
    Colours(Color(0xFF0D0406), Color(0xFF1D0B0F), Color(0xFFFAE6E4), Color(0xFFFF7F90), Color(0xFF330A14)),
  ),
  MOSS(
    "Moss",
    Colours(Color(0xFFA9B897), Color(0xFFE8EEDA), Color(0xFF1D2C1C), Color(0xFF335A22), Color(0xFFF6FBE9)),
    Colours(Color(0xFF050A06), Color(0xFF0D170F), Color(0xFFEBF3E0), Color(0xFFB6E07F), Color(0xFF142008)),
  ),
  CITRUS(
    "Citrus",
    Colours(Color(0xFFF2C500), Color(0xFFFFF3BF), Color(0xFF241F08), Color(0xFF7A5C00), Color(0xFF1D1802), fill = Color(0xFFFFD91A)),
    Colours(Color(0xFF0A0903), Color(0xFF16130A), Color(0xFFFDF6D8), Color(0xFFFFD91A), Color(0xFF1D1802)),
  ),
  INK(
    "Ink",
    Colours(Color(0xFFB9B9B7), Color(0xFFEFEFED), Color(0xFF1A1A1B), Color(0xFF1A1A1B), Color(0xFFFFFFFF)),
    Colours(Color(0xFF040405), Color(0xFF101012), Color(0xFFF2F1EE), Color(0xFFF2F1EE), Color(0xFF161616)),
  );

  companion object {
    private const val STORE = "look"
    private const val KEY = "theme"
    val chosen = MutableStateFlow(LAMPLIGHT)

    fun read(context: Context) {
      val name = context.getSharedPreferences(STORE, Context.MODE_PRIVATE).getString(KEY, null)
      chosen.value = entries.firstOrNull { it.name == name } ?: LAMPLIGHT
    }

    fun choose(context: Context, theme: Theme) {
      chosen.value = theme
      context.getSharedPreferences(STORE, Context.MODE_PRIVATE).edit { putString(KEY, theme.name) }
    }
  }
}

val LocalColours = staticCompositionLocalOf { Theme.LAMPLIGHT.night }

/** The theme's own, also under a page that takes a cover's. */
val LocalTheme = staticCompositionLocalOf { Theme.LAMPLIGHT.night }

@OptIn(ExperimentalTextApi::class)
private fun family(font: Int, vararg weights: Int) = FontFamily(
  weights.map { Font(font, FontWeight(it), variationSettings = FontVariation.Settings(FontVariation.weight(it))) },
)

private val TEXT = family(R.font.figtree, 400, 600, 700)
private val TITLE = family(R.font.hanken_grotesk, 800)

/** The sizes of STYLE.md §4. Times and counts use `tnum`. */
object Type {
  val text = TextStyle(fontFamily = TEXT, fontSize = 15.sp, lineHeight = 20.sp)
  val strong = text.copy(fontWeight = FontWeight.SemiBold)
  val small = text.copy(fontSize = 13.sp, lineHeight = 17.sp)
  val number = small.copy(fontFeatureSettings = "tnum")
  val heading = TextStyle(fontFamily = TITLE, fontWeight = FontWeight.ExtraBold, fontSize = 18.sp, lineHeight = 24.sp)
  val title = heading.copy(fontSize = 30.sp, lineHeight = 34.sp)
}

@Composable
fun Look(theme: Theme, content: @Composable () -> Unit) {
  val dark = isSystemInDarkTheme()
  val colours = if (dark) theme.night else theme.day
  // Material's parts (sheets, ripples, fields) in our colours; its own look isn't used (STYLE.md §2).
  val base: ColorScheme = if (dark) darkColorScheme() else lightColorScheme()
  val scheme = base.copy(
    primary = colours.accent, onPrimary = colours.onFill, background = colours.panel, onBackground = colours.ink,
    surface = colours.panel, onSurface = colours.ink, surfaceVariant = colours.panel, onSurfaceVariant = colours.soft,
    surfaceContainer = colours.panel, surfaceContainerLow = colours.panel, surfaceContainerHigh = colours.panel,
    surfaceContainerHighest = colours.panel, outline = colours.rest, outlineVariant = colours.line,
    secondaryContainer = colours.hover, onSecondaryContainer = colours.ink, error = colours.accent, onError = colours.onFill,
  )
  MaterialTheme(colorScheme = scheme) {
    CompositionLocalProvider(
      LocalColours provides colours,
      LocalTheme provides colours,
      LocalContentColor provides colours.ink,
      LocalTextStyle provides Type.text,
      content = content,
    )
  }
}
