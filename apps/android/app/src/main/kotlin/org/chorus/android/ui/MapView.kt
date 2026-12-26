package org.chorus.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.max
import kotlin.math.roundToInt
import org.chorus.android.said
import uniffi.chorus.MapSpot
import uniffi.chorus.Place
import uniffi.chorus.TasteMap
import uniffi.chorus.Trouble

private const val KEPT = "taste map"

/** "12 plays in 2020", or near whom a suggested one stands. */
internal fun MapSpot.says(year: Int?): String = when {
  area == null -> "New to you, $why"
  else -> plays(year).let { n -> (if (n == 1L) "1 play" else "$n plays") + if (year == null) "" else " in $year" }
}

/** One's music as a map (docs/design/TASTE-MAP.md): artists as places, areas, time, and plays from any place. */
@Composable
fun MapView() {
  val model = LocalModel.current
  var again by remember { mutableIntStateOf(0) }
  var map by remember { mutableStateOf(model.answers.of<TasteMap>(KEPT)) }
  var problem by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(again) {
    try {
      problem = null
      map = model.core.tasteMap().also { model.answers.keep(KEPT, it) }
    } catch (e: Trouble) {
      problem = e.said()
    }
  }
  val why = problem
  val here = map ?: return if (why == null) Soft("Getting your map…") else Message("Your map isn’t here", why, "Try again") { again++ }
  if (here.spots.isEmpty()) return Message("There is no map yet", "It is made once a day from the artists you play.", null) {}
  Column(Modifier.fillMaxSize()) {
    if (why != null) Earlier(why) { again++ }
    Mapped(here)
  }
}

@Composable
private fun Mapped(map: TasteMap) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val years = remember(map) { mapYears(map.spots) }
  var chosen by rememberSaveable { mutableStateOf<String?>(null) }
  // `null`: every year together.
  var year by rememberSaveable { mutableStateOf<Int?>(null) }
  val parts = remember(map) { map.areas.mapIndexed { i, name -> name to map.spots.filter { it.area?.toInt() == i } } + ("New to you" to map.spots.filter { it.area == null }) }
  LazyColumn(Modifier.fillMaxSize()) {
    item("map") {
      Column {
        Drawing(map, year, chosen) { chosen = it }
        map.spots.find { it.id == chosen }?.let { Chosen(it, year) }
        if (years.size > 1) Years(map, years, year) { year = it }
      }
    }
    for ((name, its) in parts) {
      if (its.isEmpty()) continue
      item("area $name") {
        val ours = its.mapNotNull { (it.place as? Place.Artist)?.id }
        Column {
          Section(name)
          if (its[0].area != null && ours.isNotEmpty()) Quiet("Start radio", Modifier.padding(horizontal = GUTTER), glyph = Glyph.MIX) { model.radioAmong(ours) }
        }
      }
      items(its, { it.id }) { s -> Line(s.name, s.says(year), { nav.go(s.screen()) }) }
    }
  }
}

private fun MapSpot.screen(): Screen = place?.let { Screen.Open(it) } ?: Screen.Far(false, at)

/** A bar to a year, as high as it was full of music. */
@Composable
private fun Years(map: TasteMap, years: List<Int>, year: Int?, choose: (Int?) -> Unit) {
  val colours = LocalColours.current
  val plays = remember(map) { years.map { y -> map.spots.sumOf { it.plays(y) } } }
  val most = max(1L, plays.max())
  LazyRow(Modifier.fillMaxWidth().padding(top = 8.dp), contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.Bottom) {
    item("all") { Quiet("All years", on = year == null) { choose(null) } }
    itemsIndexed(years, { _, y -> y }) { i, y ->
      Column(
        Modifier.width(48.dp).clip(RoundedCornerShape(10.dp)).background(if (year == y) colours.chosen else Color.Transparent)
          .clickable(role = Role.Button) { choose(if (year == y) null else y) }
          .semantics(mergeDescendants = true) { selected = year == y; stateDescription = if (plays[i] == 1L) "1 play" else "${plays[i]} plays" }
          .padding(5.dp, 6.dp),
        Arrangement.spacedBy(4.dp, Alignment.Bottom), Alignment.CenterHorizontally,
      ) {
        Box(Modifier.fillMaxWidth().height((4 + 30f * plays[i] / most).dp).clip(RoundedCornerShape(4.dp)).background(if (year == y) colours.accent else colours.rest))
        Text("$y", style = Type.small, color = if (year == y) colours.ink else colours.soft, maxLines = 1)
      }
    }
  }
}

/** The place that was touched, and what one can do from it. */
@Composable
private fun Chosen(spot: MapSpot, year: Int?) {
  val model = LocalModel.current
  val nav = LocalNav.current
  Column(Modifier.padding(GUTTER, 10.dp)) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
      Cover(spot.cover, spot.name, 56.dp, round = true)
      Column {
        Text(spot.name, style = Type.heading)
        Text(spot.says(year), style = Type.small, color = LocalColours.current.soft)
      }
    }
    Row(Modifier.padding(top = 6.dp), Arrangement.spacedBy(8.dp)) {
      spot.place?.let { Fill("Start radio", glyph = Glyph.MIX) { model.radio(it) } }
      Quiet("Go to the artist", glyph = Glyph.ARTISTS) { nav.go(spot.screen()) }
    }
  }
}

/** Who is drawn at least so large has their picture. */
private val FACE = 20.dp

@Composable
private fun Drawing(map: TasteMap, year: Int?, chosen: String?, choose: (String?) -> Unit) {
  val colours = LocalColours.current
  val letters = rememberTextMeasurer(400)
  val style = Type.small.copy(color = colours.ink)
  val areas = remember(map) { map.areas.indices.map { a -> map.spots.filter { it.area?.toInt() == a } } }
  val lands = remember(map) { areas.map { its -> Path().apply { for ((a, b) in land(its)) { moveTo(a.x, a.y); lineTo(b.x + 0.01f, b.y) } } } }
  // The most played of each area goes before the others.
  val firsts = remember(map) { areas.mapNotNull { its -> its.firstOrNull()?.let(map.spots::indexOf) } }
  var size by remember { mutableStateOf(IntSize.Zero) }
  var moved by remember(map) { mutableStateOf<Sight?>(null) }
  val (width, height) = size.width.toFloat() to size.height.toFloat()
  val whole = remember(map, size) { wholeMap(map.spots, width, height) }
  val sight = moved ?: whole
  val sizes = remember(map, year) { mapSizes(map.spots, year) }
  val bright = colours.panel.luminance() > 0.5f
  val now by rememberUpdatedState(Triple(sight, whole, sizes))
  val face = with(LocalDensity.current) { FACE.toPx() }
  Box(Modifier.padding(horizontal = 10.dp).fillMaxWidth().aspectRatio(0.82f).clip(RoundedCornerShape(16.dp)).background(if (bright) Color(0xFFDFE8EC) else Color(0xFF0C1216))) {
    Canvas(
      Modifier.fillMaxSize()
        .semantics { contentDescription = "A map of the artists you play; the same is listed below" }
        .onSizeChanged { size = it }
        .pointerInput(map) {
          detectTransformGestures { at, pan, zoom, _ ->
            val (from, all, _) = now
            moved = from.moved(pan.x, pan.y, zoom, at.x, at.y, this.size.width.toFloat(), this.size.height.toFloat(), all.scale)
          }
        }
        .pointerInput(map) {
          detectTapGestures { at ->
            val (from, _, drawn) = now
            val x = (at.x - this.size.width / 2f) / from.scale + from.x
            val y = (at.y - this.size.height / 2f) / from.scale + from.y
            choose(underFinger(map.spots, drawn, x, y, 22.dp.toPx() / from.scale)?.let { map.spots[it].id })
          }
        },
    ) {
      withTransform({
        translate(width / 2 - sight.x * sight.scale, height / 2 - sight.y * sight.scale)
        scale(sight.scale, sight.scale, Offset.Zero)
      }) {
        fun drawn(wide: Float) = Stroke(wide, cap = StrokeCap.Round, join = StrokeJoin.Round)
        lands.forEachIndexed { a, path -> drawPath(path, Color.hsl(mapHue(a), 0.32f, if (bright) 0.68f else 0.36f), style = drawn(2 * SHORE + 2.dp.toPx() / sight.scale)) }
        lands.forEachIndexed { a, path -> drawPath(path, Color.hsl(mapHue(a), 0.36f, if (bright) 0.86f else 0.17f), style = drawn(2 * SHORE)) }
      }
      map.spots.forEachIndexed { i, s ->
        val at = Offset(sight.across(s.x, width), sight.down(s.y, height))
        val r = sizes[i] * sight.scale
        val area = s.area
        if (area == null) {
          drawCircle(colours.panel, r, at)
          drawCircle(colours.ink, r, at, style = Stroke(1.5.dp.toPx()))
        } else drawCircle(Color.hsl(mapHue(area.toInt()), 0.5f, if (bright) 0.48f else 0.62f), r, at)
        if (s.id == chosen) drawCircle(colours.ink, r + 2.dp.toPx(), at, style = Stroke(2.dp.toPx()))
      }
    }
    // From near, their faces.
    map.spots.forEachIndexed { i, s ->
      val wide = 2 * sizes[i] * sight.scale
      val (x, y) = sight.across(s.x, width) to sight.down(s.y, height)
      if (s.cover == null || wide < face || x + wide < 0 || x - wide > width || y + wide < 0 || y - wide > height) return@forEachIndexed
      key(s.id) { Cover(s.cover, s.name, with(LocalDensity.current) { wide.toDp() }, Modifier.offset { IntOffset((x - wide / 2).roundToInt(), (y - wide / 2).roundToInt()) }, round = true) }
    }
    Canvas(Modifier.fillMaxSize()) {
      val gap = 2.dp.toPx()
      fun room(text: TextLayoutResult, x: Float, top: Float): Room? {
        val (w, h) = text.size.width.toFloat() to text.size.height.toFloat()
        if (x !in 0f..width || top < 0f || top + h > height) return null
        val middle = moveIn(x, w / 2 + 4, width)
        return Room(middle - w / 2 - 4, top, middle + w / 2 + 4, top + h)
      }
      val titles = areas.mapIndexed { a, its ->
        val text = letters.measure(map.areas[a], Type.strong.copy(color = Color.hsl(mapHue(a), 0.6f, if (bright) 0.27f else 0.82f)), maxLines = 1)
        text to areaPlaces(its).mapNotNull { (x, y, over) ->
          val at = sight.down(y, height)
          room(text, sight.across(x, width), when (over) { null -> at - text.size.height / 2f; true -> at - text.size.height - gap; false -> at + gap })
        }
      }
      val names = map.spots.mapIndexed { i, s ->
        val (x, y) = sight.across(s.x, width) to sight.down(s.y, height)
        val r = sizes[i] * sight.scale
        if (x !in 0f..width || y !in 0f..height) null
        else letters.measure(s.name, style, maxLines = 1).let { text -> text to listOfNotNull(room(text, x, y + r + gap), room(text, x, y - r - gap - text.size.height)) }
      }
      val order = firsts + map.spots.indices.filter { it !in firsts }
      val all = titles + order.mapNotNull(names::get)
      val seen = map.spots.mapIndexedNotNull { i, s ->
        val r = sizes[i] * sight.scale * 0.8f
        val (x, y) = sight.across(s.x, width) to sight.down(s.y, height)
        Room(x - r, y - r, x + r, y + r).takeIf { r > 4.dp.toPx() }
      }
      val halo = Shadow(if (bright) Color.White else Color.Black, blurRadius = 3.dp.toPx())
      for ((i, at) in readable(all.map { it.second }, seen)) drawText(all[i].first, topLeft = Offset(at.left + 4, at.top), shadow = halo)
    }
    if (moved != null) Quiet("Whole map", Modifier.align(Alignment.TopEnd).padding(6.dp)) { moved = null }
  }
}
