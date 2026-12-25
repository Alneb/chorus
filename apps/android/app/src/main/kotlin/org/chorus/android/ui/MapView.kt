package org.chorus.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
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
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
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
  // After the last year come all of them together.
  var step by rememberSaveable(years.size) { mutableIntStateOf(years.size) }
  val year = years.getOrNull(step)
  val parts = remember(map) { map.areas.mapIndexed { i, name -> name to map.spots.filter { it.area?.toInt() == i } } + ("New to you" to map.spots.filter { it.area == null }) }
  LazyColumn(Modifier.fillMaxSize()) {
    item("map") {
      Column {
        Drawing(map, year, chosen) { chosen = it }
        map.spots.find { it.id == chosen }?.let { Chosen(it, year) }
        if (years.size > 1) {
          Row(Modifier.fillMaxWidth().padding(horizontal = GUTTER), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            val says = year?.toString() ?: "All years"
            Text(says, style = Type.strong)
            Slide(step * 100f / years.size, "Year", says, Modifier.weight(1f), { step = Math.round(it * years.size / 100f) }) {}
          }
        }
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

/** The place that was touched, and what one can do from it. */
@Composable
private fun Chosen(spot: MapSpot, year: Int?) {
  val model = LocalModel.current
  val nav = LocalNav.current
  Column(Modifier.padding(GUTTER, 10.dp)) {
    Text(spot.name, style = Type.heading)
    Text(spot.says(year), style = Type.small, color = LocalColours.current.soft)
    Row(Modifier.padding(top = 6.dp), Arrangement.spacedBy(8.dp)) {
      spot.place?.let { Fill("Start radio", glyph = Glyph.MIX) { model.radio(it) } }
      Quiet("Go to the artist", glyph = Glyph.ARTISTS) { nav.go(spot.screen()) }
    }
  }
}

@Composable
private fun Drawing(map: TasteMap, year: Int?, chosen: String?, choose: (String?) -> Unit) {
  val colours = LocalColours.current
  val letters = rememberTextMeasurer(400)
  val style = Type.small.copy(color = colours.ink)
  val titles = remember(map) { areaMiddles(map.spots, map.areas.size) }
  var size by remember { mutableStateOf(IntSize.Zero) }
  var moved by remember(map) { mutableStateOf<Sight?>(null) }
  val (width, height) = size.width.toFloat() to size.height.toFloat()
  val whole = remember(map, size) { wholeMap(map.spots, width, height) }
  val sight = moved ?: whole
  val sizes = remember(map, year) { mapSizes(map.spots, year) }
  val light = if (colours.panel.luminance() > 0.5f) 0.48f else 0.62f
  val now by rememberUpdatedState(Triple(sight, whole, sizes))
  Box(Modifier.padding(horizontal = 10.dp).fillMaxWidth().height(420.dp).clip(RoundedCornerShape(14.dp)).background(colours.hover)) {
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
      map.spots.forEachIndexed { i, s ->
        val at = Offset(sight.across(s.x, width), sight.down(s.y, height))
        val r = sizes[i] * sight.scale
        val area = s.area
        if (area == null) drawCircle(colours.soft, r, at, style = Stroke(1.5.dp.toPx()))
        else drawCircle(Color.hsl(mapHue(area.toInt()), 0.5f, light), r, at)
        if (s.id == chosen) drawCircle(colours.ink, r + 2.dp.toPx(), at, style = Stroke(2.dp.toPx()))
      }
      val below = 2.dp.toPx()
      // The areas' names first, then the artists'.
      fun name(text: String, style: TextStyle, x: Float, y: Float, down: Float): Pair<TextLayoutResult, Offset>? {
        val (across, at) = sight.across(x, width) to sight.down(y, height)
        if (across !in 0f..width || at !in 0f..height) return null
        val drawn = letters.measure(text, style, maxLines = 1)
        return drawn to Offset(moveIn(across, drawn.size.width / 2f, width), at + down)
      }
      val bright = if (light < 0.5f) 0.3f else 0.8f
      val areas = titles.map { (a, at) -> name(map.areas[a], Type.strong.copy(color = Color.hsl(mapHue(a), 0.6f, bright)), at.first, at.second, 0f) }
      val names = areas + map.spots.mapIndexed { i, s -> name(s.name, style, s.x, s.y, sizes[i] * sight.scale + below) }
      val rooms = names.map { n -> n?.let { (text, at) -> Room(at.x - text.size.width / 2f - 4, at.y, at.x + text.size.width / 2f + 4, at.y + text.size.height) } }
      for ((i, down) in readable(rooms, areas.size)) names[i]?.let { (text, at) -> drawText(text, topLeft = Offset(at.x - text.size.width / 2f, at.y + down)) }
    }
    if (moved != null) Quiet("Whole map", Modifier.align(Alignment.TopEnd).padding(6.dp)) { moved = null }
  }
}
