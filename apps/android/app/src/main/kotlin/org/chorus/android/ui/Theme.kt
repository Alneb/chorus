package org.chorus.android.ui

import android.content.Context
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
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

/**
 * One theme's colours by day or by night (docs/design/STYLE.md §3). The page is a `panel`; the player and
 * the tabs lie on the `wall` around it, which has an ink and an accent of its own.
 */
@Immutable
data class Colours(
  val wall: Color, val wallInk: Color, val wallAccent: Color, val wallOn: Color,
  val panel: Color, val ink: Color, val accent: Color, val onFill: Color, val fill: Color,
  private val softness: Float = 0.7f,
) {
  val soft: Color = lerp(panel, ink, softness)
  val line: Color = ink.copy(alpha = 0.13f)
  val hover: Color = ink.copy(alpha = 0.08f)
  /** The chosen one of several. */
  val chosen: Color = ink.copy(alpha = 0.16f)
  val rest: Color = ink.copy(alpha = 0.34f)

  /** For what lies on the wall: its colours under the page's names, so a part is written once. */
  fun ground(): Colours = copy(panel = wall, ink = wallInk, accent = wallAccent, onFill = wallOn, fill = wallAccent, softness = 0.78f)
}

internal fun solid(rgb: Long): Color = Color(0xFF000000 or rgb)

enum class Hours(val says: String) { SYSTEM("Like the system"), DARK("Dark"), LIGHT("Light") }

/** Sheet: the page has round corners. Lines: thin lines between the parts, and none round. */
enum class Frame(val says: String) { SHEET("Sheet: a rounded page"), LINES("Lines: thin lines between the parts") }

/** How the app looks on this phone. */
@Immutable
data class Looks(val theme: Theme = Theme.LAMPLIGHT, val hours: Hours = Hours.SYSTEM, val frame: Frame = Frame.SHEET, val coverColour: Boolean = true) {
  companion object {
    private const val STORE = "look"
    val chosen = MutableStateFlow(Looks())

    fun read(context: Context) {
      val kept = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)
      // Ink became Mono.
      val theme = kept.getString("theme", null).let { if (it == "INK") "MONO" else it }
      chosen.value = Looks(
        Theme.entries.find { it.name == theme } ?: Theme.LAMPLIGHT,
        Hours.entries.find { it.name == kept.getString("hours", null) } ?: Hours.SYSTEM,
        Frame.entries.find { it.name == kept.getString("frame", null) } ?: Frame.SHEET,
        kept.getBoolean("coverColour", true),
      )
    }

    fun choose(context: Context, looks: Looks) {
      chosen.value = looks
      context.getSharedPreferences(STORE, Context.MODE_PRIVATE).edit {
        putString("theme", looks.theme.name)
        putString("hours", looks.hours.name)
        putString("frame", looks.frame.name)
        putBoolean("coverColour", looks.coverColour)
      }
    }
  }
}

val LocalLooks = staticCompositionLocalOf { Looks() }

val LocalColours = staticCompositionLocalOf { Theme.LAMPLIGHT.night }

/** The theme's own, also under a page that takes a cover's. */
val LocalTheme = staticCompositionLocalOf { Theme.LAMPLIGHT.night }

@OptIn(ExperimentalTextApi::class)
private fun family(font: Int, vararg weights: Int) = FontFamily(
  weights.map { Font(font, FontWeight(it), variationSettings = FontVariation.Settings(FontVariation.weight(it))) },
)

private val TEXT = family(R.font.figtree, 400, 600, 700)
private val TITLE = family(R.font.hanken_grotesk, 800)
/** The heaviest there is: only for a year told as a story. */
internal val LOUD = family(R.font.hanken_grotesk, 900)

/** The sizes of STYLE.md §4. Times and counts use `tnum`. */
object Type {
  val text = TextStyle(fontFamily = TEXT, fontSize = 15.sp, lineHeight = 20.sp)
  val strong = text.copy(fontWeight = FontWeight.SemiBold)
  val small = text.copy(fontSize = 13.sp, lineHeight = 17.sp)
  val number = small.copy(fontFeatureSettings = "tnum")
  val heading = TextStyle(fontFamily = TITLE, fontWeight = FontWeight.ExtraBold, fontSize = 18.sp, lineHeight = 24.sp)
  val title = heading.copy(fontSize = 30.sp, lineHeight = 34.sp)
}

/** Material's own words (dialogs, fields, buttons) in the app's letters. */
private val WORDS by lazy {
  val plain = Typography()
  plain.copy(
    headlineSmall = Type.heading.copy(fontSize = 22.sp, lineHeight = 28.sp),
    titleLarge = Type.heading.copy(fontSize = 20.sp, lineHeight = 26.sp), titleMedium = plain.titleMedium.merge(Type.strong), titleSmall = plain.titleSmall.merge(Type.strong),
    bodyLarge = plain.bodyLarge.copy(fontFamily = TEXT), bodyMedium = plain.bodyMedium.copy(fontFamily = TEXT), bodySmall = plain.bodySmall.copy(fontFamily = TEXT),
    labelLarge = Type.strong, labelMedium = plain.labelMedium.copy(fontFamily = TEXT), labelSmall = plain.labelSmall.copy(fontFamily = TEXT),
  )
}

@Composable
fun Look(looks: Looks, tv: Boolean = false, content: @Composable () -> Unit) {
  // A television stands in a room of the evening, and rarely says which hour it is.
  val dark = when (looks.hours) { Hours.SYSTEM -> tv || isSystemInDarkTheme(); Hours.DARK -> true; Hours.LIGHT -> false }
  val colours = if (dark) looks.theme.night else looks.theme.day
  // Material's parts (sheets, ripples, fields) in our colours; its own look isn't used (STYLE.md §2).
  val base: ColorScheme = if (dark) darkColorScheme() else lightColorScheme()
  val scheme = base.copy(
    primary = colours.accent, onPrimary = colours.onFill, background = colours.panel, onBackground = colours.ink,
    surface = colours.panel, onSurface = colours.ink, surfaceVariant = colours.panel, onSurfaceVariant = colours.soft,
    surfaceContainer = colours.panel, surfaceContainerLow = colours.panel, surfaceContainerHigh = colours.panel,
    surfaceContainerHighest = colours.panel, outline = colours.rest, outlineVariant = colours.line,
    secondaryContainer = colours.hover, onSecondaryContainer = colours.ink, error = colours.accent, onError = colours.onFill,
  )
  MaterialTheme(colorScheme = scheme, typography = WORDS) {
    CompositionLocalProvider(
      LocalLooks provides looks,
      LocalColours provides colours,
      LocalTheme provides colours,
      LocalContentColor provides colours.ink,
      LocalTextStyle provides Type.text,
      content = content,
    )
  }
}
