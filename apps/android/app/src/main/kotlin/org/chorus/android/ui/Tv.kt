package org.chorus.android.ui

import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.provider.Settings
import androidx.compose.foundation.Indication
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import org.chorus.android.BuildConfig
import uniffi.chorus.Place

/** On a television (Android TV, Fire TV): everything is reached with a remote, nothing by a finger
 *  (docs/design/ANDROID.md §12). */
val LocalTv = staticCompositionLocalOf { false }

/** Seen from a sofa, not from a hand. */
private const val LARGER = 1.15f
private val OKAY = setOf(Key.DirectionCenter, Key.Enter, Key.NumPadEnter)

fun onTv(context: Context): Boolean =
  // The walk's emulator has no television to offer (apps/android/walk/tv.py).
  BuildConfig.DEBUG && Settings.Global.getInt(context.contentResolver, "chorus_tv", 0) == 1 ||
  context.resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK == Configuration.UI_MODE_TYPE_TELEVISION ||
    context.packageManager.run { hasSystemFeature(PackageManager.FEATURE_LEANBACK) || hasSystemFeature("amazon.hardware.fire_tv") }

/** What a remote needs on every page: a frame around what it is on, and all of it larger. */
@Composable
fun ForRemote(tv: Boolean, content: @Composable () -> Unit) {
  if (!tv) return content()
  val ink = LocalColours.current.ink
  val near = LocalDensity.current
  CompositionLocalProvider(
    LocalTv provides true,
    LocalIndication provides remember(ink) { FocusFrame(ink) },
    LocalDensity provides Density(near.density * LARGER, near.fontScale),
    content = content,
  )
}

/** A frame around what has the focus, inside its edge, so that nothing cuts it. */
private data class FocusFrame(private val ink: Color, private val pill: Boolean = false, private val out: Dp = 0.dp) : IndicationNodeFactory {
  override fun create(interactionSource: InteractionSource): DelegatableNode = FrameNode(interactionSource, ink, pill, out)
}

private class FrameNode(private val from: InteractionSource, private val ink: Color, private val pill: Boolean, private val out: Dp) : Modifier.Node(), DrawModifierNode {
  private var focused = false
  private var pressed = false

  override fun onAttach() {
    coroutineScope.launch {
      from.interactions.collect {
        when (it) {
          is FocusInteraction.Focus -> focused = true
          is FocusInteraction.Unfocus -> focused = false
          is PressInteraction.Press -> pressed = true
          is PressInteraction.Release, is PressInteraction.Cancel -> pressed = false
        }
        invalidateDraw()
      }
    }
  }

  override fun ContentDrawScope.draw() {
    drawContent()
    if (!focused && !pressed) return
    // What is small and square here is a round button.
    val whole = pill || size.width == size.height && size.width <= 80.dp.toPx()
    val round = CornerRadius(if (whole) size.minDimension / 2 else minOf(size.minDimension / 2, 10.dp.toPx()))
    val wide = out.toPx()
    if (pressed) drawRoundRect(ink.copy(alpha = 0.14f), Offset(-wide, 0f), Size(size.width + wide * 2, size.height), round)
    val thick = 3.dp.toPx()
    drawRoundRect(ink, Offset(thick / 2 - wide, thick / 2), Size(size.width - thick + wide * 2, size.height - thick), round, Stroke(thick))
  }
}

/** Between a card and the frame a remote draws around it. */
@Composable
fun around(): Dp = if (LocalTv.current) 7.dp else 0.dp

/** The look of a press on a button with round ends. */
@Composable
fun pillLook(): Indication = if (LocalTv.current) FocusFrame(LocalColours.current.ink, pill = true) else LocalIndication.current

/** The look of a press on words without a ground of their own: the frame stands clear of them. */
@Composable
fun wordsLook(): Indication = if (LocalTv.current) FocusFrame(LocalColours.current.ink, out = 8.dp) else LocalIndication.current

/** Where the remote begins on a page that says so; else at what is nearest to its corner. `back`: after Back. */
private class Begins {
  var at: FocusRequester? = null
  var back: FocusRequester? = null
}

private val LocalBegins = staticCompositionLocalOf { Begins() }

/** The top of a page: its cover, and beside it what it is and what can be done with it. The remote begins at `play`. */
@Composable
fun TvHead(cover: @Composable () -> Unit, words: @Composable () -> Unit, play: @Composable () -> Unit, acts: @Composable RowScope.() -> Unit) {
  val first = remember { FocusRequester() }
  val begins = LocalBegins.current
  DisposableEffect(begins) {
    begins.at = first
    onDispose { if (begins.at === first) begins.at = null }
  }
  Row(
    Modifier.focusGroup().fillMaxWidth().padding(start = GUTTER, end = GUTTER, bottom = 16.dp),
    Arrangement.spacedBy(24.dp),
    Alignment.Bottom,
  ) {
    cover()
    Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
      words()
      Row(Modifier.padding(top = 6.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Box(Modifier.focusRequester(first)) { play() }
        acts()
      }
    }
  }
}

/** The way back at the top of a page. A remote has a button for it. */
@Composable
fun BackRow(back: () -> Unit) {
  val top = Modifier.fillMaxWidth().ground(LocalTop.current)
  if (LocalTv.current) Spacer(top.height(18.dp)) else Row(top.padding(start = 4.dp)) { Press(Glyph.BACK, "Back", back) }
}

/** Up and down move `text`, which has nothing to stand on, while the remote is on what this is of. */
@Composable
fun Modifier.moves(text: ScrollState): Modifier {
  if (!LocalTv.current) return this
  val scope = rememberCoroutineScope()
  return onPreviewKeyEvent { press ->
    val way = when (press.key) {
      Key.DirectionUp -> -1
      Key.DirectionDown -> 1
      else -> return@onPreviewKeyEvent false
    }
    if (press.type == KeyEventType.KeyDown) scope.launch { text.animateScrollBy(way * text.viewportSize * 0.6f) }
    true
  }
}

/** The look of a press here; a phone's own `otherwise`. */
@Composable
fun pressLook(otherwise: Indication?): Indication? = if (LocalTv.current) LocalIndication.current else otherwise

/** The parts of the app at the left, and `content` beside them. While `covered` something lies over both, and the remote
 *  stays there. Televisions cut the edges of the picture: nothing stands in them. */
@Composable
fun TvFrame(nav: Nav, covered: Boolean, content: @Composable ColumnScope.() -> Unit) {
  val rail = remember { FocusRequester() }
  LaunchedEffect(Unit) { rail.enter() }
  Row(
    Modifier
      .focusProperties { onEnter = { if (covered) cancelFocusChange() } }
      // Held, OK would also go on to a button inside what it is held on.
      .onKeyEvent { it.key in OKAY && it.type == KeyEventType.KeyDown && it.nativeKeyEvent.repeatCount > 0 }
      .focusGroup()
      .padding(vertical = 20.dp),
  ) {
    Column(
      Modifier.width(146.dp).fillMaxHeight().padding(start = 28.dp, end = 8.dp).focusRequester(rail).focusGroup().selectableGroup(),
      Arrangement.spacedBy(6.dp, Alignment.CenterVertically),
    ) {
      val settings = Screen.Settings in nav.stack
      for ((tab, glyph, says) in TABS) Part(glyph, says, nav.tab == tab && !settings) { nav.tab(tab) }
      Part(Glyph.SETTINGS, "Settings", settings) { nav.go(Screen.Settings) }
    }
    Column(Modifier.weight(1f).padding(end = 28.dp).focusGroup()) { content() }
  }
}

/** A page: what was pressed is gone with the page it was on, so the remote goes on in this one, and after Back where it
 *  was on it. */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
fun TvPage(nav: Nav, content: @Composable () -> Unit) {
  if (!LocalTv.current) return content()
  val here = remember { FocusRequester() }
  val begins = remember { Begins() }
  DisposableEffect(here) {
    val leaves = { runCatching { here.saveFocusedChild() }; Unit }
    nav.leaves = leaves
    onDispose { if (nav.leaves === leaves) nav.leaves = {} }
  }
  LaunchedEffect(Unit) {
    if (!nav.walked) return@LaunchedEffect
    if (nav.left != null) repeat(8) {
      if (runCatching { begins.back?.requestFocus(FocusDirection.Enter) }.getOrNull() == true) return@LaunchedEffect
      delay(50)
    }
    repeat(8) {
      if (runCatching { here.restoreFocusedChild() }.getOrDefault(false)) return@LaunchedEffect
      delay(50)
    }
    here.enter { begins.at }
  }
  CompositionLocalProvider(LocalBegins provides begins) { Box(Modifier.fillMaxSize().focusRequester(here).focusGroup()) { content() } }
}

@Composable
private fun Part(glyph: Glyph, says: String, on: Boolean, go: () -> Unit) {
  val colours = LocalColours.current
  Row(
    Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).selectable(on, role = Role.Tab, onClick = go).padding(horizontal = 10.dp, vertical = 10.dp),
    Arrangement.spacedBy(8.dp),
    Alignment.CenterVertically,
  ) {
    Drawn(glyph, null, size = 20.dp, tint = if (on) colours.ink else colours.soft, bold = on)
    Text(says, style = Type.small.copy(fontWeight = if (on) FontWeight.Bold else null), color = if (on) colours.ink else colours.soft, maxLines = 1)
  }
}

/** While it is `open` over the rest the remote goes into it and stays there. `enters`: it finds its own first place. */
@Composable
fun Modifier.holds(open: Boolean, enters: Boolean = true): Modifier {
  if (!LocalTv.current) return this
  val here = remember { FocusRequester() }
  LaunchedEffect(open) { if (open && enters) here.enter() }
  return focusRequester(here).focusProperties { onExit = { if (open) cancelFocusChange() } }.focusGroup()
}

/** The remote begins here, or at the first thing in it, in a window that has just opened. What is below its edge comes
 *  into sight. */
@Composable
fun Modifier.begins(): Modifier {
  if (!LocalTv.current) return this
  val here = remember { FocusRequester() }
  val sight = remember { BringIntoViewRequester() }
  val window = LocalWindowInfo.current
  var inside by remember { mutableStateOf(false) }
  LaunchedEffect(Unit) {
    snapshotFlow { window.isWindowFocused }.first { it }
    // A window that still slides in loses it again, and doesn't scroll: only what lasts counts.
    var lasts = 0
    repeat(30) {
      if (inside) lasts++ else {
        lasts = 0
        runCatching { here.requestFocus(FocusDirection.Enter) }
      }
      if (lasts == 4) {
        sight.bringIntoView()
        return@LaunchedEffect
      }
      delay(100)
    }
  }
  return bringIntoViewRequester(sight).onFocusChanged { inside = it.hasFocus }.focusRequester(here).focusGroup()
}

/** Of a field to write in: up and down leave it, and OK opens the keyboard. Android does this for some remotes only. */
@Composable
fun Modifier.leaves(): Modifier {
  if (!LocalTv.current) return this
  val focus = LocalFocusManager.current
  val keyboard = LocalSoftwareKeyboardController.current
  // Not on a button that stands in the field.
  var writes by remember { mutableStateOf(false) }
  return onFocusChanged { writes = it.isFocused }.onPreviewKeyEvent { press ->
    when {
      press.type != KeyEventType.KeyDown -> false
      press.key == Key.DirectionUp -> focus.moveFocus(FocusDirection.Up)
      press.key == Key.DirectionDown -> focus.moveFocus(FocusDirection.Down)
      press.key == Key.DirectionCenter && writes -> {
        keyboard?.show()
        true
      }
      else -> false
    }
  }
}

/** What leads to `place` in a list: the remote returns to it when one goes back from there. */
@Composable
fun Modifier.returns(place: Place): Modifier {
  if (!LocalTv.current || LocalNav.current.left != place) return this
  val begins = LocalBegins.current
  val here = remember { FocusRequester() }
  DisposableEffect(begins) {
    if (begins.back == null) begins.back = here
    onDispose { if (begins.back === here) begins.back = null }
  }
  return focusRequester(here)
}

/** Go into it, at `first` if it can be stood on, as soon as there is something to stand on: a page may still be read. */
suspend fun FocusRequester.enter(first: () -> FocusRequester? = { null }) {
  repeat(30) {
    for (to in listOfNotNull(first(), this)) if (runCatching { to.requestFocus(FocusDirection.Enter) }.getOrDefault(false)) return
    delay(100)
  }
}
