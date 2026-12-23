package org.chorus.android.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch

/** So much of the screen is enough to pull a sheet open or shut. */
private const val ENOUGH = 0.15f

/** Less than this is a slip of the finger, however fast. */
private const val SLIP = 0.02f

/** Dp a second past which a short pull is enough. */
private const val FLICK = 300f

/** Whether a sheet let go of at `at` (0 out of sight, 1 open) is open then. `was`: it was before the pull;
 *  `velocity`: dp a second, downwards. */
fun opens(at: Float, was: Boolean, velocity: Float): Boolean {
  val moved = if (was) 1f - at else at
  return when {
    moved < SLIP -> was
    velocity > FLICK -> false
    velocity < -FLICK -> true
    else -> if (moved > ENOUGH) !was else was
  }
}

/** Whether a sheet pushed sideways by this part of its width goes. A flick back keeps it. */
fun leaves(aside: Float, velocity: Float): Boolean =
  abs(aside) >= SLIP && (if (abs(velocity) > FLICK) velocity * aside > 0 else abs(aside) > ENOUGH)

/** How fast something is pulled, in pixels a second, by how far it went. */
class Pace {
  private val speed = VelocityTracker()
  private var gone = 0f

  fun moved(pixels: Float, at: Long) {
    gone += pixels
    speed.addPosition(at, Offset(0f, gone))
  }

  /** A finger that rested before it let go has no speed. */
  fun letGo(at: Long): Float {
    speed.addPosition(at, Offset(0f, gone))
    val fast = speed.calculateVelocity().y
    speed.resetTracking()
    gone = 0f
    return fast
  }
}

/** A sheet over the whole screen that follows the finger: 0 below the edge, 1 open. */
@Stable
class Sheet(private val scope: CoroutineScope, private val density: Float) {
  val at = Animatable(0f)
  /** Pixels to the side, while it is pushed out that way. */
  val aside = Animatable(0f)
  private var size = IntSize(1, 1)
  /** Pixels a second, downwards, of the finger that has just let go (`paced`). */
  internal var flick = 0f
  val shown: Boolean get() = at.value > 0f
  /** Where it stands, or goes once it is let go of; a pull alone doesn't change it. */
  var open by mutableStateOf(false)
    private set

  fun fits(size: IntSize) {
    this.size = IntSize(size.width.coerceAtLeast(1), size.height.coerceAtLeast(1))
  }

  fun place() = IntOffset(aside.value.roundToInt(), ((1f - at.value) * size.height).roundToInt())

  /** At once, so that what scrolls in it knows how much was taken. */
  fun drag(pixels: Float) {
    scope.launch(start = CoroutineStart.UNDISPATCHED) { at.snapTo((at.value - pixels / size.height).coerceIn(0f, 1f)) }
  }

  /** Let go of. What reads touches says the finger's speed over the sheet, which moves along with it: so next to none. */
  fun settle(velocity: Float) {
    val own = flick
    flick = 0f
    go(opens(at.value, open, (if (abs(own) > abs(velocity)) own else velocity) / density))
  }

  fun push(pixels: Float) {
    scope.launch(start = CoroutineStart.UNDISPATCHED) { aside.snapTo(aside.value + pixels) }
  }

  fun settleAside(velocity: Float) {
    if (!leaves(aside.value / size.width, velocity / density)) return go(open)
    open = false
    scope.launch {
      aside.animateTo(if (aside.value > 0) size.width.toFloat() else -size.width.toFloat(), spring(stiffness = Spring.StiffnessMediumLow))
      at.snapTo(0f)
      aside.snapTo(0f)
    }
  }

  fun go(open: Boolean) {
    this.open = open
    scope.launch { at.animateTo(if (open) 1f else 0f, spring(stiffness = Spring.StiffnessMediumLow)) }
    if (aside.value != 0f) scope.launch { aside.animateTo(0f, spring(stiffness = Spring.StiffnessMediumLow)) }
  }
}

@Stable
class PlayerSheets(val player: Sheet, val queue: Sheet, val words: Sheet)

@Composable
fun rememberPlayerSheet(): PlayerSheets {
  val scope = rememberCoroutineScope()
  val density = LocalDensity.current.density
  return remember { PlayerSheets(Sheet(scope, density), Sheet(scope, density), Sheet(scope, density)) }
}

/** Under an open sheet nothing is there for a screen reader either. */
fun Modifier.unread(below: Sheet): Modifier = if (below.open) clearAndSetSemantics {} else this

/** It stands where its sheet is. */
fun Modifier.follows(sheet: Sheet): Modifier = offset { sheet.place() }

/** Tells the sheet how fast the finger went, by when it was where: a phone busy drawing hears of it late, and all at
 *  once. Takes nothing from whoever scrolls or presses. */
private fun Modifier.paced(sheet: Sheet): Modifier = pointerInput(sheet) {
  awaitEachGesture {
    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
    val pace = Pace()
    sheet.flick = 0f
    pace.moved(0f, down.uptimeMillis)
    while (true) {
      val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
      if (!change.pressed) {
        sheet.flick = pace.letGo(change.uptimeMillis)
        break
      }
      var from = change.previousPosition.y
      for (before in change.historical) {
        pace.moved(before.position.y - from, before.uptimeMillis)
        from = before.position.y
      }
      pace.moved(change.position.y - from, change.uptimeMillis)
    }
  }
}

/** Pulled down, or up, from anywhere on it. A list in it scrolls first: only a pull that begins with the list at its
 *  top takes the sheet along. */
@Composable
fun Modifier.pulls(sheet: Sheet): Modifier =
  paced(sheet)
    .nestedScroll(remember(sheet) { PulledList(sheet) })
    .draggable(rememberDraggableState(sheet::drag), Orientation.Vertical, onDragStopped = { sheet.settle(it) })

/** Pulled down by its sides, wherever a list in it stands: for one that is seldom at its top. Up, or anywhere else, a
 *  finger scrolls the list as ever, and a tap stays a tap. */
fun Modifier.pullsAtSides(sheet: Sheet): Modifier = pointerInput(sheet) {
  awaitEachGesture {
    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
    val side = SIDE.toPx()
    if (down.position.x > side && down.position.x < size.width - side) return@awaitEachGesture
    val speed = VelocityTracker()
    // Added up: the sheet moves under the finger, so its place on the sheet says little.
    var gone = Offset.Zero
    var pulling = false
    while (true) {
      val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
      if (change.isConsumed || !change.pressed) break
      val by = change.positionChange()
      gone += by
      speed.addPosition(change.uptimeMillis, gone)
      if (!pulling) {
        if (gone.getDistance() <= viewConfiguration.touchSlop) continue
        if (gone.y <= abs(gone.x)) break
        pulling = true
      }
      sheet.drag(by.y)
      change.consume()
    }
    if (pulling) sheet.settle(speed.calculateVelocity().y)
  }
}

/** How far in from an edge a finger still takes the sheet: a finger's width. */
private val SIDE = 48.dp

/** Pushed to either side, it goes. */
@Composable
fun Modifier.pushes(sheet: Sheet): Modifier =
  draggable(rememberDraggableState(sheet::push), Orientation.Horizontal, onDragStopped = { sheet.settleAside(it) })

/** What a list in a sheet doesn't scroll itself, for one touch after the other. */
private class PulledList(private val sheet: Sheet) : NestedScrollConnection {
  private var scrolled = false
  private var pulled = false

  override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
    if (!pulled || source != NestedScrollSource.UserInput || available.y >= 0f) return Offset.Zero
    // Back up: the sheet first, then the list.
    val room = sheet.place().y.toFloat()
    val back = available.y.coerceAtLeast(-room)
    sheet.drag(back)
    return Offset(0f, back)
  }

  override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
    if (source != NestedScrollSource.UserInput) return Offset.Zero
    if (consumed.y != 0f && !pulled) scrolled = true
    if (scrolled || available.y <= 0f) return Offset.Zero
    pulled = true
    sheet.drag(available.y)
    return Offset(0f, available.y)
  }

  override suspend fun onPreFling(available: Velocity): Velocity {
    val taken = pulled && sheet.at.value < 1f
    pulled = false
    scrolled = false
    if (!taken) return Velocity.Zero
    sheet.settle(available.y)
    return available
  }
}
