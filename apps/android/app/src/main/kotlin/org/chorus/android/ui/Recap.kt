package org.chorus.android.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.Month
import java.time.format.TextStyle
import java.util.Locale
import kotlinx.coroutines.launch
import org.chorus.android.CoverFiles
import org.chorus.android.said
import uniffi.chorus.Recap
import uniffi.chorus.Trouble

/** The years there are to tell, the latest first. */
fun recapYears(first: Int?, now: Int): List<Int> = (now downTo minOf(first ?: now, now)).toList()

/** The months of a year that have begun. */
fun recapMonths(year: Int, today: LocalDate): IntRange = 1..(if (year == today.year) today.monthValue else 12)

/** A year or a month of listening told back; the web's Recap page says the same. */
@Composable
fun RecapView() {
  val model = LocalModel.current
  val context = LocalContext.current
  val scope = rememberCoroutineScope()
  val picture = rememberGraphicsLayer()
  val today = remember { LocalDate.now() }
  var year by rememberSaveable { mutableIntStateOf(today.year) }
  // 0: the whole year.
  var month by rememberSaveable { mutableIntStateOf(0) }
  var first by rememberSaveable { mutableIntStateOf(today.year) }
  var again by remember { mutableIntStateOf(0) }
  var recap by remember { mutableStateOf<Recap?>(null) }
  var problem by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(year, month, again) {
    try {
      problem = null
      val told = model.core.recap(year.toUShort(), month.takeIf { it > 0 }?.toUByte(), utcOffset())
      recap = told
      told.firstYear?.let { first = it.toInt() }
    } catch (e: Trouble) {
      recap = null
      problem = e.said()
    }
  }
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = GUTTER), Arrangement.spacedBy(8.dp)) {
      for (y in recapYears(first, today.year)) Quiet("$y", on = y == year) { year = y; month = 0 }
    }
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = GUTTER, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
      Quiet("Whole year", on = month == 0) { month = 0 }
      for (m in recapMonths(year, today)) Quiet(Month.of(m).getDisplayName(TextStyle.SHORT, Locale.ENGLISH), on = m == month) { month = m }
    }
    problem?.let { return@Column Message("Your year isn't here", it, "Try again") { again++ } }
    val r = recap ?: return@Column
    if (r.says.isEmpty()) return@Column Message("Nothing was played then", "Choose another year or month.", null) {}
    val ground = LocalColours.current.panel
    // The whole page as it is drawn, also what is scrolled out of sight.
    val drawn = Modifier.drawWithContent {
      picture.record {
        drawRect(ground)
        this@drawWithContent.drawContent()
      }
      drawLayer(picture)
    }
    Quiet("Share as a picture", Modifier.padding(horizontal = GUTTER), glyph = Glyph.SHARE) {
      scope.launch {
        val name = if (month == 0) "chorus $year" else "chorus $year-${"%02d".format(Locale.ROOT, month)}"
        CoverFiles.share(context, "$name.png", picture.toImageBitmap().asAndroidBitmap())
      }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).then(drawn).padding(bottom = 20.dp)) {
      Text(r.says.joinToString(" "), Modifier.padding(GUTTER), style = Type.heading)
      Top("Artists", r.artists, round = true)
      Top("Albums", r.albums)
      Top("Songs", r.songs)
      if (r.met.isNotEmpty()) Top("New to you", r.met, round = true)
    }
  }
}
