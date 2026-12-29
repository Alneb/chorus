package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.DEVICE
import kotlinx.coroutines.delay
import org.chorus.android.Entry
import org.chorus.android.Heard
import org.chorus.android.Model
import org.chorus.android.said
import uniffi.chorus.Copying
import uniffi.chorus.Reached
import uniffi.chorus.Status
import uniffi.chorus.Trouble

val LocalModel = staticCompositionLocalOf<Model> { error("no Model") }
/** The server has been out of reach for a while: what isn't on this phone is dimmed. */
val LocalAway = staticCompositionLocalOf { false }

@Composable
fun App(model: Model) {
  val looks by Looks.chosen.collectAsStateWithLifecycle()
  val context = LocalContext.current
  val tv = remember(context) { onTv(context) }
  Look(looks, tv) {
    CompositionLocalProvider(LocalModel provides model) {
      ForRemote(tv) {
        Box(Modifier.fillMaxSize().background(LocalColours.current.panel)) {
          val entry by model.entry.collectAsStateWithLifecycle()
          if (entry !is Entry.In) LocalColours.current.panel.let { SystemBars(it, it) }
          when (val e = entry) {
            // A moment at most; a word only when it takes longer.
            Entry.Starting -> Starting()
            Entry.SignedOut -> SignIn()
            is Entry.In -> Shell()
            is Entry.Failed -> Message("chorus couldn’t start", e.why, "Try again") { model.resume() }
          }
        }
      }
    }
  }
}

@Composable
private fun Starting() {
  var long by remember { mutableStateOf(false) }
  LaunchedEffect(Unit) {
    delay(800)
    long = true
  }
  if (long) Opening("Opening your library…")
}

@Composable
fun Message(title: String, text: String, does: String?, act: () -> Unit) {
  Middle(12.dp) {
    Text(title, style = Type.heading, textAlign = TextAlign.Center)
    Text(text, color = LocalColours.current.soft, textAlign = TextAlign.Center)
    if (does != null) Fill(does, onClick = act)
  }
}

/** A page that couldn't be opened: asked for again, unless the server would refuse it again. */
@Composable
fun Unopened(title: String, why: Trouble, again: () -> Unit) {
  val nav = LocalNav.current
  if (why is Trouble.Refused) Message(title, why.said(), "Go back", nav::back) else Message(title, why.said(), "Try again", again)
}

@Composable
private fun Shell() {
  val model = LocalModel.current
  val nav = rememberNav()
  val sheet = rememberPlayerSheet()
  val shared by model.shared.collectAsStateWithLifecycle()
  LaunchedEffect(shared) {
    if (shared == null) return@LaunchedEffect
    for (s in listOf(sheet.words, sheet.queue, sheet.player)) if (s.open) s.go(false)
    nav.first(Screen.Search)
  }
  val heard by model.player.collectAsStateWithLifecycle()
  val status by model.status.collectAsStateWithLifecycle()
  val away = status.reached != Reached.HERE
  val picking = remember { Picking() }
  val cover = remember { mutableStateOf<String?>(null) }
  LaunchedEffect(nav.here) { model.core.step("page: ${nav.here}") }
  CompositionLocalProvider(LocalNav provides nav, LocalAway provides away, LocalPicking provides picking, LocalPageCover provides cover) {
    BackHandler(nav.deep) { nav.back() }
    AskToNotify(status.left > 0u)
    // Asked before the page's: the one added last is.
    BackHandler(picking.on) { picking.clear() }
    Menus {
      AskToReport()
      Box(Modifier.fillMaxSize()) {
        if (LocalTv.current) Box(Modifier.fillMaxSize().ground(fading(coloursOf(heard.player.song?.cover, LocalTheme.current.ground()).panel))) {
          TvFrame(nav, sheet.player.open) {
            Column(Modifier.weight(1f).clip(RoundedCornerShape(20.dp)).background(LocalTheme.current.panel)) {
              CompositionLocalProvider(LocalTop provides fading(coloursOf(cover.value, LocalTheme.current).panel)) {
                Word(status, atGate = (nav.here as? Screen.Aside)?.what == Side.GATE) { nav.go(Screen.Aside(Side.GATE)) }
                Pages(nav)
              }
            }
            PickedBar()
            MiniPlayer(heard, sheet)
          }
        } else Parts(cover.value, heard, sheet, status, nav)
        PlayerSheet(heard, sheet)
        Said(Modifier.align(Alignment.BottomCenter))
        NewsOnce()
      }
    }
  }
}

/** The page, and under it the player and the tabs, on the ground (docs/design/STYLE.md §7). */
@Composable
private fun Parts(cover: String?, heard: Heard, sheets: PlayerSheets, status: Status, nav: Nav) {
  val theme = LocalTheme.current
  val lines = LocalLooks.current.frame == Frame.LINES
  val playing = heard.player.song?.cover
  val top = coloursOf(cover, theme)
  val low = coloursOf(playing, theme.ground())
  val tabs = if (lines) theme.ground() else low
  val (above, below) = fading(top.panel) to fading(low.panel)
  // Under the full player, its colours.
  if (sheets.player.open) coloursOf(playing, theme).panel.let { SystemBars(it, it) } else SystemBars(top.panel, tabs.panel)
  // Over the keyboard, so the last row of a search can be reached; the tabs make room for it.
  val keyboard = WindowInsets.ime
  val density = LocalDensity.current
  val typing by remember(keyboard, density) { derivedStateOf { keyboard.getBottom(density) > with(density) { KEYBOARD.roundToPx() } } }
  Column(Modifier.fillMaxSize().ground(below).unread(sheets.player).imePadding()) {
    val shape = if (lines) RectangleShape else RoundedCornerShape(bottomStart = 20.dp, bottomEnd = 20.dp)
    Column(Modifier.weight(1f).clip(shape).background(theme.panel)) {
      Box(Modifier.fillMaxWidth().ground(above).statusBarsPadding())
      CompositionLocalProvider(LocalTop provides above) {
        Word(status, atGate = (nav.here as? Screen.Aside)?.what == Side.GATE) { nav.go(Screen.Aside(Side.GATE)) }
        Pages(nav)
      }
    }
    In(low) {
      PickedBar()
      MiniPlayer(heard, sheets)
    }
    if (!typing) In(tabs) { Tabs(nav, if (lines) Modifier.background(tabs.panel) else Modifier) }
  }
}

/** What stands in the way, above every page. */
@Composable
private fun Word(status: Status, atGate: Boolean, gate: () -> Unit) {
  val colours = LocalColours.current
  val text = when {
    status.copying == Copying.REFUSED -> "The server no longer knows this $DEVICE. Sign out and in again under Settings."
    status.reached == Reached.CHOSEN -> "Offline mode. Songs on this $DEVICE play; changes are sent later. Tap to go online."
    status.reached == Reached.NO_NETWORK -> "No network. Songs on this $DEVICE play; changes are sent later."
    status.reached == Reached.NO_ANSWER -> "Your server doesn’t answer. Songs on this $DEVICE play; changes are sent later."
    // The page it leads to says it itself.
    status.reached == Reached.LOGIN_PAGE && atGate -> null
    status.reached == Reached.LOGIN_PAGE -> "A login page is in the way. Tap to sign in."
    else -> null
  }
  val model = LocalModel.current
  val stands = Modifier.padding(horizontal = 12.dp, vertical = 6.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(colours.hover)
  if (text != null) Row(
    stands
      .then(
        when (status.reached) {
          Reached.LOGIN_PAGE -> Modifier.presses("Sign in", gate)
          Reached.CHOSEN -> Modifier.presses("Go online") { model.offlineMode(false) }
          else -> Modifier
        },
      )
      .padding(horizontal = 14.dp, vertical = 10.dp)
      .semantics { liveRegion = LiveRegionMode.Polite },
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
  ) {
    Drawn(if (status.reached == Reached.LOGIN_PAGE || status.copying == Copying.REFUSED) Glyph.KEY else Glyph.SERVER, null, size = 20.dp, tint = colours.accent)
    Text(text, Modifier.weight(1f), style = Type.small)
  }
  // A library that isn't here yet says it on its own page.
  val lists by LocalModel.current.lists.collectAsStateWithLifecycle()
  if (status.total > 0u && !lists.empty) Column(stands.padding(horizontal = 14.dp, vertical = 10.dp), Arrangement.spacedBy(8.dp)) {
    Text("Copying your library: ${status.done} of ${status.total}", style = Type.small)
    HowFar(status.done.toFloat() / status.total.toFloat())
  }
}

@Composable
private fun Pages(nav: Nav) {
  val states = rememberSaveableStateHolder()
  // One that was closed begins at its top when it is opened again.
  var open by remember { mutableStateOf(nav.pages) }
  LaunchedEffect(nav.pages) {
    (open - nav.pages).forEach(states::removeState)
    open = nav.pages
  }
  AnimatedContent(
    targetState = nav.tab to nav.stack,
    transitionSpec = { fadeIn(tween(140)) togetherWith fadeOut(tween(90)) },
    contentKey = { (tab, stack) -> pageName(tab, stack.size, stack.last()) },
    label = "page",
  ) { (tab, stack) ->
    val here = stack.last()
    // Each page keeps its place in its list while others are open over it.
    states.SaveableStateProvider(pageName(tab, stack.size, here)) {
      TvPage(nav) {
        when (here) {
          Screen.Home -> HomeScreen()
          Screen.Library -> LibraryScreen()
          Screen.Search -> SearchScreen()
          Screen.Settings -> SettingsScreen()
          Screen.History -> HistoryScreen()
          is Screen.Far -> FarScreen(here)
          is Screen.Discogs -> DiscogsScreen(here.at)
          is Screen.Open -> PageScreen(here.place)
          is Screen.Aside -> when (here.what) {
            Side.DETAILS -> DetailsScreen(here.id)
            Side.SHARING -> SharingScreen(here.id)
            Side.LISTENBRAINZ -> OnListenBrainzScreen(here.id)
            Side.RULES -> RulesScreen(here.id)
            Side.CHANGES -> PlaylistChangesScreen(here.id)
            Side.UNKNOWN -> UnknownScreen(here.id)
            Side.DELETED -> DeletedScreen()
            Side.SCROBBLERS -> ScrobblersScreen()
            Side.MARKS -> MyChangesScreen()
            Side.HOME -> ShelvesScreen()
            Side.IMPORTS -> ImportsScreen()
            Side.BRING -> BringScreen()
            Side.DOWNLOADS -> DownloadsScreen()
            Side.OWN_MUSIC -> OwnMusicScreen()
            Side.HOLES -> MissingSongsScreen()
            Side.WANTED -> WantedScreen()
            Side.BANDCAMP -> BandcampScreen()
            Side.YOUTUBE -> YoutubeScreen()
            Side.WISHES -> WishesScreen()
            Side.SOUND -> SoundScreen()
            Side.GATE -> GateScreen()
            Side.MORE -> MoreSettingsScreen()
            Side.CORRECT -> CorrectScreen(here.id)
            Side.SERVER -> ServerScreen()
            Side.SERVICES -> ServicesScreen()
          }
        }
      }
    }
  }
}

/** Lower than this it is only the bar of a keyboard that is plugged in. */
private val KEYBOARD = 120.dp

val TABS = listOf(
  Triple(Screen.Home, Glyph.HOME, "Home"),
  Triple(Screen.Search, Glyph.SEARCH, "Search"),
  Triple(Screen.Library, Glyph.ALBUMS, "Library"),
  Triple(Screen.History, Glyph.HISTORY, "History"),
)

@Composable
private fun Tabs(nav: Nav, modifier: Modifier) {
  val colours = LocalColours.current
  Row(
    modifier.fillMaxWidth().navigationBarsPadding().padding(top = 4.dp, bottom = 6.dp).selectableGroup(),
    Arrangement.SpaceEvenly,
  ) {
    for ((tab, glyph, says) in TABS) {
      val on = nav.tab == tab
      Column(
        Modifier
          .weight(1f)
          .selectable(on, remember { MutableInteractionSource() }, null, role = Role.Tab) { nav.tab(tab) }
          .padding(6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
      ) {
        // Marked quietly: the accent is for what plays.
        Drawn(glyph, null, tint = if (on) colours.ink else colours.soft, bold = on)
        Text(says, style = Type.small.copy(fontWeight = if (on) FontWeight.Bold else null), color = if (on) colours.ink else colours.soft)
      }
    }
  }
}

/** "Report it" was pressed beside what failed. */
@Composable
private fun AskToReport() {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val about by model.reporting.collectAsStateWithLifecycle()
  LaunchedEffect(about) {
    about?.let { menus.ask(reportOf(it, model)) }
    model.reporting.value = null
  }
}

/** One line at the bottom, for a few seconds. */
@Composable
private fun Said(modifier: Modifier) {
  val model = LocalModel.current
  val said by model.said.collectAsStateWithLifecycle()
  var last by remember { mutableStateOf("") }
  LaunchedEffect(said) {
    // Longer when there is something to press.
    said?.let { last = it; delay(if (model.remedy.value?.about == it) 7_000 else 4_000); model.said.compareAndSet(it, null) }
  }
  val remedy by model.remedy.collectAsStateWithLifecycle()
  AnimatedVisibility(said != null, modifier.navigationBarsPadding().padding(16.dp, 16.dp, 16.dp, 132.dp), fadeIn(), fadeOut()) {
    val colours = LocalColours.current
    Row(Modifier.shadow(8.dp, RoundedCornerShape(16.dp)).background(colours.ink).clickable { model.said.value = null }, verticalAlignment = Alignment.CenterVertically) {
      Text(
        last,
        Modifier.weight(1f, fill = false).padding(horizontal = 18.dp, vertical = 14.dp).semantics { liveRegion = LiveRegionMode.Polite },
        color = colours.panel,
      )
      remedy?.takeIf { it.about == last }?.let { o ->
        Text(
          o.does,
          Modifier.presses { model.said.value = null; o.act() }.padding(horizontal = 16.dp),
          style = Type.strong.copy(textDecoration = TextDecoration.Underline),
          color = colours.panel,
        )
      }
    }
  }
}
