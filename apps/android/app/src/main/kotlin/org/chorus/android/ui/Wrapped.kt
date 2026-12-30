package org.chorus.android.ui

import android.content.Context
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.edit
import java.time.LocalDate
import java.time.ZoneId
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin
import kotlin.math.sqrt
import kotlinx.coroutines.launch
import org.chorus.android.CoverFiles
import org.chorus.android.said
import uniffi.chorus.Place
import uniffi.chorus.Story
import uniffi.chorus.StoryPart
import uniffi.chorus.StoryRow
import uniffi.chorus.StoryScreen
import uniffi.chorus.Trouble

private val ROOM = Color(0xFF0D0817)
private val BUTTON = Color(0xFF2A1F44)

/** The newest year whose story is out: from 1 December on. */
fun latestStory(today: LocalDate): Int = if (today.monthValue == 12) today.year else today.year - 1

/** The clock's distance from UTC on a day, in minutes. */
private fun offsetOn(day: LocalDate): Int = day.atStartOfDay(ZoneId.systemDefault()).offset.totalSeconds / 60

/** A year of birth as somebody typed it; null for one that can't be. */
fun bornIn(typed: String, year: Int): Int? = typed.trim().toIntOrNull()?.takeIf { it > year - 120 && it < year }

/** The listening age beside the real one; the web says the same. */
fun besideReal(age: Int, born: Int, year: Int): String {
  val real = year - born
  val by = abs(age - real)
  if (by == 0) return "Just as old as you turned in $year."
  return "You turned $real: your ears are ${if (by == 1) "a year" else "$by years"} ${if (age > real) "older" else "younger"}."
}

/** The year of birth, for those who say it: kept on this phone only, and forgotten when signing out. */
object Born {
  private fun store(context: Context) = context.getSharedPreferences("born", Context.MODE_PRIVATE)

  fun read(context: Context): Int? = store(context).getInt("year", 0).takeIf { it != 0 }

  fun keep(context: Context, year: Int?) = store(context).edit { putInt("year", year ?: 0) }
}

private fun colour(rgb: UInt) = Color(0xFF000000L or rgb.toLong())

/** A year told as a story over the whole screen; the web's Wrapped page is the same. */
@Composable
fun WrappedStory(close: () -> Unit) {
  Dialog(close, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
    Column(Modifier.fillMaxSize().background(ROOM).systemBarsPadding().padding(10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) { Told(close) }
  }
}

@Composable
private fun ColumnScope.Told(close: () -> Unit) {
  val model = LocalModel.current
  val newest = remember { latestStory(LocalDate.now()) }
  var year by rememberSaveable { mutableIntStateOf(newest) }
  var first by rememberSaveable { mutableIntStateOf(newest) }
  var again by remember { mutableIntStateOf(0) }
  var says by remember(year) { mutableStateOf("Looking back at your year…") }
  var failed by remember(year) { mutableStateOf(false) }
  var story by remember(year) { mutableStateOf<Story?>(null) }
  LaunchedEffect(year, again) {
    try {
      failed = false
      story = model.core.wrapped(year.toUShort(), offsetOn(LocalDate.of(year, 1, 15)), offsetOn(LocalDate.of(year, 7, 15)))
      story?.let { first = minOf(first, it.firstYear.toInt()) } ?: run { says = "You played too little in $year for a story." }
    } catch (e: Trouble) {
      says = e.said()
      failed = true
    }
  }
  Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    Box(Modifier.weight(1f)) {
      val years = (newest downTo first).toList()
      // The app's own buttons wear the colours of its pages, which don't show in this dark room.
      if (years.size > 1) Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
        for (y in years) Pill("$y", on = y == year) { year = y }
      }
    }
    Pill("Close", act = close)
  }
  val told = story
  if (told != null) Screens(told, close) else Column(Modifier.weight(1f), Arrangement.Center, Alignment.CenterHorizontally) {
    Text(says, Modifier.padding(GUTTER), style = Type.text, color = Color.White, textAlign = TextAlign.Center)
    if (failed) Pill("Try again") { again++ }
  }
}

@Composable
private fun Pill(says: String, on: Boolean = false, act: () -> Unit) = Text(
  says,
  Modifier.clip(CircleShape).background(if (on) Color.White else BUTTON).semantics { selected = on }.clickable(onClick = act).padding(18.dp, 12.dp),
  style = Type.strong,
  color = if (on) ROOM else Color.White,
)

@Composable
private fun ColumnScope.Screens(story: Story, close: () -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val context = LocalContext.current
  val scope = rememberCoroutineScope()
  val picture = rememberGraphicsLayer()
  var at by rememberSaveable(story.year.toInt()) { mutableIntStateOf(0) }
  var guessed by rememberSaveable(story.year.toInt()) { mutableStateOf<Int?>(null) }
  var problem by remember { mutableStateOf<String?>(null) }
  var born by remember { mutableStateOf(Born.read(context)) }
  var asking by remember { mutableStateOf<Question?>(null) }
  asking?.let { Asked(it, { next -> asking = next }) { asking = null } }
  val screen = story.screens[at.coerceIn(story.screens.indices)]
  BoxWithConstraints(Modifier.weight(1f).fillMaxWidth(), Alignment.Center) {
    val wide = minOf(maxWidth, maxHeight * 9 / 16)
    key(story.year, at) {
      Box(
        Modifier.width(wide).aspectRatio(9f / 16).clip(RoundedCornerShape(wide * 0.05f)).drawWithContent {
          picture.record { this@drawWithContent.drawContent() }
          drawLayer(picture)
        }.background(colour(screen.ground)),
      ) {
        // Under the words, which let a tap through; what can be pressed itself lies above.
        Row(Modifier.fillMaxSize()) {
          Box(Modifier.weight(1f).fillMaxHeight().semantics { contentDescription = "Back" }.clickable(null, null, enabled = at > 0) { at-- })
          Box(Modifier.weight(2f).fillMaxHeight().semantics { contentDescription = "Next" }.clickable(null, null, enabled = at < story.screens.lastIndex) { at++ })
        }
        Drawn(story, screen, wide, guessed, born) { guessed = it }
        Row(Modifier.fillMaxWidth().padding(wide * 0.04f, wide * 0.03f), Arrangement.spacedBy(3.dp)) {
          repeat(story.screens.size) { Box(Modifier.weight(1f).height(3.dp).background(colour(screen.ink).copy(alpha = if (it <= at) 1f else 0.3f), CircleShape)) }
        }
      }
    }
  }
  problem?.let { Text(it, style = Type.small, color = Color.White) }
  // As high without a button, so that the card stays where it is.
  Row(Modifier.heightIn(min = 48.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    // The guess would tell the answer to whoever gets the picture.
    if (screen.part != StoryPart.GUESS) Pill("Share") {
      scope.launch { CoverFiles.share(context, "chorus ${story.year} ${at + 1}.png", picture.toImageBitmap().asAndroidBitmap()) }
    }
    if (screen.part == StoryPart.AGE) Pill(if (born == null) "Compare with my age" else "Change my age") {
      asking = Question.Name("When were you born?", "Compare", born?.toString().orEmpty(), label = "Year", empty = true, says = "It stays on this phone. Leave it empty to forget it.") {
        born = bornIn(it, story.year.toInt())
        Born.keep(context, born)
      }
    }
    if (screen.part == StoryPart.END) Pill("Playlist of your top ${story.mostPlayed.size}") {
      scope.launch {
        try {
          val made = model.core.keepTopSongs(story.year, story.mostPlayed)
          close()
          nav.go(Screen.Open(Place.Playlist(made)))
        } catch (e: Trouble) {
          problem = e.said()
        }
      }
    }
  }
}

/** Sizes are parts of the card's width, whatever size of letters the phone is set to: it is a picture. */
private class Sizes(val wide: Dp, private val toSp: (Dp) -> TextUnit) {
  fun of(part: Float): Dp = wide * (part / 100)
  fun loud(part: Float, line: Float = 0.94f) = TextStyle(fontFamily = LOUD, fontWeight = FontWeight.Black, fontSize = toSp(of(part)), lineHeight = line.em, letterSpacing = (-0.045f).em)
  fun text(part: Float, weight: FontWeight = FontWeight.Normal) = Type.text.copy(fontSize = toSp(of(part)), lineHeight = 1.3f.em, fontWeight = weight)
}

/** From 0 to 1, `after` some milliseconds: for what comes in from below. */
@Composable
private fun rise(after: Int): State<Float> {
  val come = remember { Animatable(0f) }
  LaunchedEffect(Unit) { come.animateTo(1f, tween(600, after)) }
  return come.asState()
}

private fun Modifier.rising(come: State<Float>, by: Dp): Modifier = graphicsLayer {
  alpha = come.value
  translationY = (1 - come.value) * by.toPx()
}

@Composable
private fun Drawn(story: Story, s: StoryScreen, wide: Dp, guessed: Int?, born: Int?, guess: (Int) -> Unit) {
  val density = LocalDensity.current
  val sizes = remember(wide, density) { Sizes(wide) { with(density) { it.toSp() } } }
  val ink = colour(s.ink)
  Behind(s, sizes)
  val top = if (s.part == StoryPart.SONG && s.picture != null) 94f else 11f
  Column(Modifier.fillMaxSize().padding(sizes.of(7f), sizes.of(top), sizes.of(7f), sizes.of(8f)), Arrangement.spacedBy(sizes.of(3f))) {
    val late = Modifier.rising(rise(200), sizes.of(9f))
    val later = Modifier.rising(rise(500), sizes.of(9f))
    if (s.over != "") Text(s.over, Modifier.rising(rise(0), sizes.of(9f)), style = sizes.text(4.5f), color = ink)
    if (s.part == StoryPart.AGE) Text(s.big, later.offset(x = -sizes.of(3f)), style = sizes.loud(70f, 0.86f), color = ink, maxLines = 1)
    Text(s.title, late, style = sizes.loud(if (s.part == StoryPart.AGE) 8.6f else if (s.title.length > 26) 10f else 14.5f), color = ink)
    when (s.part) {
      StoryPart.MINUTES -> DayRing(story, sizes, ink)
      StoryPart.GUESS -> Guesses(story, sizes, guessed, guess)
      StoryPart.RACE -> Race(story, sizes)
      StoryPart.AGE -> Spacer(Modifier.weight(1f))
      StoryPart.END -> Sums(story, sizes, ink)
      else -> if (s.big != "") Text(s.big, later.weight(1f).offset(x = -sizes.of(1f)), style = sizes.loud(38f, 1.2f), color = ink, maxLines = 1)
    }
    val age = story.age?.toIntOrNull()
    if (s.part == StoryPart.AGE && born != null && age != null) Text(besideReal(age, born, story.year.toInt()), later, style = sizes.text(4.5f, FontWeight.Bold), color = ink)
    if (s.text != "") Text(s.text, later, style = sizes.text(4.5f), color = ink)
    if (s.rows.isNotEmpty()) Column(later, Arrangement.spacedBy(sizes.of(if (s.rows.any { it.by != "" }) 5f else 1.6f))) { s.rows.forEach { Line(it, sizes, ink) } }
    if (s.part == StoryPart.PERSONALITY) {
      Spacer(Modifier.weight(1f))
      Habits(story, sizes, ink)
    }
    if (s.foot != "") {
      Spacer(Modifier.weight(1f))
      val right = story.guesses.find { it.right }
      val says = when {
        s.part != StoryPart.GUESS || guessed == null -> s.foot
        story.guesses[guessed].right -> "Right. You know yourself."
        else -> "It was ${right?.title}."
      }
      Text(says, style = sizes.text(4.5f), color = ink)
    }
  }
  story.morning?.takeIf { s.part == StoryPart.HOURS }?.let { Morning(it, sizes) }
}

/** The picture under the words. */
@Composable
private fun Behind(s: StoryScreen, sizes: Sizes) {
  val name = s.picture ?: return
  val wide = sizes.wide
  val turn by rememberInfiniteTransition(label = "disc").animateFloat(0f, 360f, infiniteRepeatable(tween(24_000, easing = LinearEasing)), label = "turn")
  Box(Modifier.fillMaxSize()) {
    when (s.part) {
      StoryPart.FIRST, StoryPart.GOT_AWAY -> Cover(name, s.title, sizes.of(86f), Modifier.offset(sizes.of(32f), sizes.of(81f)).graphicsLayer { rotationZ = turn }, round = true)
      // Square pictures, cut by the card's edge or by the next thing on it.
      StoryPart.SONG -> Box(Modifier.fillMaxWidth().height(sizes.of(88f)).clip(RoundedCornerShape(0.dp))) { Cover(name, s.title, wide) }
      StoryPart.ONE_ARTIST -> Box(Modifier.align(Alignment.BottomCenter)) { Cover(name, s.title, wide) }
      StoryPart.END -> Box(Modifier.offset(sizes.of(7f), sizes.of(29f)).width(sizes.of(86f)).height(sizes.of(54f)).clip(RoundedCornerShape(sizes.of(3f)))) { Cover(name, s.title, sizes.of(86f)) }
      else -> Unit
    }
  }
}

@Composable
private fun Line(r: StoryRow, sizes: Sizes, ink: Color) = Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(sizes.of(2.6f)), Alignment.CenterVertically) {
  r.dot?.let { Box(Modifier.size(sizes.of(3.2f)).background(colour(it), CircleShape)) }
  Column(Modifier.weight(1f)) {
    Text(r.name, style = if (r.strong) sizes.loud(if (r.count == "") 6.4f else 5f, 1.1f) else sizes.text(4.1f, FontWeight.Bold), color = ink)
    if (r.by != "") Text(r.by, style = sizes.text(4f), color = ink)
  }
  if (r.count != "") Text(r.count, style = sizes.text(4.1f).copy(fontFeatureSettings = "tnum"), color = ink)
}

@Composable
private fun DayRing(story: Story, sizes: Sizes, ink: Color) = Box(Modifier.fillMaxWidth().aspectRatio(1f), Alignment.Center) {
  Canvas(Modifier.fillMaxSize()) {
    val most = maxOf(1f, story.days.maxOfOrNull { it.toFloat() } ?: 1f)
    val unit = size.width / 200
    story.days.forEachIndexed { i, n ->
      val turn = i / 365f * 2 * PI.toFloat() - PI.toFloat() / 2
      val end = 52 + 46 * sqrt(n.toFloat() / most)
      val way = Offset(cos(turn), sin(turn)) * unit
      drawLine(ink, center + way * 52f, center + way * end, unit)
    }
  }
  Column(horizontalAlignment = Alignment.CenterHorizontally) {
    Text(story.minutes, style = sizes.loud(12f), color = ink)
    Text("minutes", style = sizes.text(3.8f), color = ink)
  }
}

@Composable
private fun Guesses(story: Story, sizes: Sizes, guessed: Int?, guess: (Int) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(sizes.of(2.4f))) {
  story.guesses.forEachIndexed { i, g ->
    val (ground, ink) = when {
      guessed == null -> Color(0xFF1A1030) to Color.White
      g.right -> Color.White to Color(0xFF1A1030)
      else -> Color(0xFF4A2BA8) to Color.White
    }
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(sizes.of(3.4f))).background(ground).clickable(enabled = guessed == null) { guess(i) }.padding(sizes.of(4.4f), sizes.of(3f))) {
      Text(g.title, style = sizes.text(4.5f, FontWeight.Bold), color = ink)
      Text(g.artist, style = sizes.text(3.5f), color = ink)
    }
  }
}

@Composable
private fun Race(story: Story, sizes: Sizes) {
  val drawn = remember { Animatable(0f) }
  LaunchedEffect(Unit) { drawn.animateTo(1f, tween(2400, 300)) }
  Canvas(Modifier.fillMaxWidth().aspectRatio(1.2f).padding(sizes.of(1.5f))) {
    val most = maxOf(1f, story.race.maxOfOrNull { it.months.lastOrNull()?.toFloat() ?: 0f } ?: 1f)
    for (line in listOf(0f, 0.5f, 1f)) drawLine(Color.White.copy(alpha = 0.14f), Offset(0f, size.height * line), Offset(size.width, size.height * line), 2f)
    val thick = sizes.of(1f).toPx()
    for (racer in story.race) {
      val path = Path()
      racer.months.forEachIndexed { m, n ->
        val point = Offset(size.width * m / maxOf(1, racer.months.lastIndex), size.height * (1 - n.toFloat() / most))
        if (m == 0) path.moveTo(point.x, point.y) else path.lineTo(point.x, point.y)
      }
      val measure = PathMeasure().apply { setPath(path, false) }
      val part = Path()
      measure.getSegment(0f, measure.length * drawn.value, part, true)
      drawPath(part, colour(racer.colour), style = Stroke(thick, cap = StrokeCap.Round, join = StrokeJoin.Round))
      if (measure.length > 0) drawCircle(colour(racer.colour), thick * 1.8f, measure.getPosition(measure.length * drawn.value))
    }
  }
}

@Composable
private fun Habits(story: Story, sizes: Sizes, ink: Color) = Column(verticalArrangement = Arrangement.spacedBy(sizes.of(3.6f))) {
  for (h in story.habits) Column(verticalArrangement = Arrangement.spacedBy(sizes.of(1f))) {
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
      Text(h.left, style = sizes.text(3.7f, FontWeight.Bold), color = ink)
      Text(h.right, style = sizes.text(3.7f, FontWeight.Bold), color = ink)
    }
    Canvas(Modifier.fillMaxWidth().height(sizes.of(5f))) {
      drawLine(ink.copy(alpha = 0.22f), Offset(0f, center.y), Offset(size.width, center.y), sizes.of(1.6f).toPx(), StrokeCap.Round)
      drawCircle(ink, size.height / 2, Offset(size.width * h.at.coerceIn(0f, 1f), center.y))
    }
  }
}

@Composable
private fun Morning(m: StoryScreen, sizes: Sizes) = Box(Modifier.fillMaxSize(), Alignment.BottomCenter) {
  val ink = colour(m.ink)
  Column(Modifier.fillMaxWidth().height(sizes.wide * 8 / 9).background(colour(m.ground)).padding(sizes.of(7f)), Arrangement.spacedBy(sizes.of(3f))) {
    Text(m.over, style = sizes.text(4.5f), color = ink)
    Text(m.title, Modifier.rising(rise(700), sizes.of(9f)), style = sizes.loud(if (m.title.length > 26) 10f else 14.5f), color = ink)
    Text(m.text, style = sizes.text(4.5f), color = ink)
  }
}

@Composable
private fun ColumnScope.Sums(story: Story, sizes: Sizes, ink: Color) {
  Spacer(Modifier.height(sizes.of(57f)))
  Row(Modifier.weight(1f), Arrangement.spacedBy(sizes.of(4f))) {
    for ((head, names) in listOf("Artists" to story.artists, "Songs" to story.songs)) Column(Modifier.weight(1f), Arrangement.spacedBy(sizes.of(1f))) {
      Text(head, style = sizes.text(4f, FontWeight.Bold), color = ink)
      for (n in names) Text(n, style = sizes.text(3.7f), color = ink, maxLines = 2)
    }
  }
  Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(sizes.of(4f)), Alignment.Bottom) {
    Column(Modifier.weight(1f)) {
      Text(story.minutes, style = sizes.loud(8f), color = ink)
      Text("minutes, by chorus", style = sizes.text(3.7f), color = ink)
    }
    story.personality?.let { name ->
      Column(Modifier.weight(1f)) {
        Text(name, style = sizes.loud(6.4f), color = ink)
        story.age?.let { Text("listening age $it", style = sizes.text(3.7f), color = ink) }
      }
    }
  }
}
