package org.chorus.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.DEVICE
import org.chorus.android.BuildConfig
import org.chorus.android.Model
import org.chorus.android.PlaybackService
import org.chorus.android.Widget
import uniffi.chorus.CopyRules
import uniffi.chorus.Reached
import uniffi.chorus.Setting
import uniffi.chorus.Settings
import uniffi.chorus.SoundChoice
import uniffi.chorus.Told

/** What is changed now and then, by subject; the rest is on the pages it leads to. */
@Composable
fun SettingsScreen() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val status by model.status.collectAsStateWithLifecycle()
  val pages = LocalUriHandler.current
  val account = remember { model.core.account() }
  val menus = LocalMenus.current
  val newer by model.updates.newer.collectAsStateWithLifecycle()
  val getting by model.updates.here.collectAsStateWithLifecycle()
  // Never for a guest.
  val corrects by model.corrects.collectAsStateWithLifecycle()
  SettingsPage("Settings") {
    if (account != null) Subject("Something wrong?") { Does("Report a problem") { menus.ask(reportOf("", model)) } }
    Subject("This $DEVICE") {
      newer?.version?.let { v -> Goes("Update chorus", getting?.let { "Getting $v… $it %" } ?: "$v is out. This is ${BuildConfig.VERSION_NAME}.") { model.update() } }
      Goes("Downloads", status.kept.replaceFirstChar { it.uppercase() }) { nav.go(Screen.Aside(Side.DOWNLOADS)) }
      Goes("Local files", "Play the music in a folder of this $DEVICE") { nav.go(Screen.Aside(Side.OWN_MUSIC)) }
      if (account != null) Toggle("Offline mode", "Uses no network. Downloaded and cached songs play", status.reached == Reached.CHOSEN) { model.offlineMode(it) }
      Goes("Sound", "Loudness, equalizer, speed") { nav.go(Screen.Aside(Side.SOUND)) }
    }
    LookSettings()
    ServerSettings { s, set ->
      Subject("Streaming quality", "Lower quality uses less data.") {
        Choose("On Wi-Fi", s.qualities, s.wifi.toInt()) { set(Setting.Wifi(it.toUInt())) }
        Choose("On mobile data", s.qualities, s.mobile.toInt()) { set(Setting.Mobile(it.toUInt())) }
      }
      Subject("Playing") {
        Choose("Shuffle", s.shufflers, s.shuffler.toInt()) { set(Setting.Shuffler(it.toUInt())) }
        Toggle("Go on as a radio when the queue ends", "With songs near the last ones", s.goOn) { set(Setting.GoOn(it)) }
        Choose("Songs to try", s.whoseSongs, s.songsToTry.toInt()) { set(Setting.SongsToTry(it.toUInt())) }
      }
    }
    if (account != null) {
      Subject("Your listening") {
        Goes("Scrobbling", "Send your listens to ListenBrainz or Last.fm") { nav.go(Screen.Aside(Side.SCROBBLERS)) }
        Goes("Import playlists", "From Spotify, YouTube and others") { nav.go(Screen.Aside(Side.BRING)) }
        Goes("Bring in your listens", "From Spotify, Last.fm and others") { nav.go(Screen.Aside(Side.IMPORTS)) }
        OwnData()
        ToBandcamp()
        ToYoutube()
        Goes("Loved and rated", "Hearts, stars and hidden things, with undo") { nav.go(Screen.Aside(Side.MARKS)) }
        Goes("Never played again", "Songs and artists you turned away") {
          nav.past = LEARNED
          nav.first(Screen.History)
        }
      }
      Subject("Account", "${account.user} on ${account.server}") {
        Goes("Your devices", "This one is ${account.device}. Opens in the browser.") { model.webPage(pages, "settings/apps") }
        Goes("Server access", "Login page and custom headers") { nav.go(Screen.Aside(Side.GATE)) }
        Does("Sign out") {
          menus.ask(Question.Sure("Sign out?", "The server forgets this $DEVICE. ${if (downloadsFolder() == null) "Music you downloaded stays in the app" else "Music you downloaded stays in the phone’s music folder"}, and is here again when you sign in as ${account.user}.", "Sign out") { model.signOut() })
        }
      }
    }
    Subject("Everything else") {
      if (corrects) Goes("Server", "What needs looking at, and a scan for new music") { nav.go(Screen.Aside(Side.SERVER)) }
      WhatIsNew()
      if (account != null) Goes("Outside services", "Whether YouTube, MusicBrainz and the others answer") { nav.go(Screen.Aside(Side.SERVICES)) }
      Goes("More settings", "Hidden music, weekly playlists, about chorus") { nav.go(Screen.Aside(Side.MORE)) }
    }
  }
}

/** "Report a problem"; `about`: what failed, which they may send as it is. */
internal fun reportOf(about: String, model: Model) =
  Question.Name("Report a problem", "Send", about, "What went wrong", long = true, says = "What the app did just before goes along. It is sent to your chorus server only.") { model.report(it) }

/** The window of the last update again, or what chorus is. */
@Composable
private fun WhatIsNew() {
  val model = LocalModel.current
  val who by model.who.collectAsStateWithLifecycle()
  var open by remember { mutableStateOf(false) }
  val news = remember(who) { model.core.whatsNew(null, who?.adds == true) } ?: return
  Goes("What makes chorus different", "The welcome, to read again") { open = true }
  if (open) NewsSheet(news) { open = false }
}

/** A page of settings: its name, and its subjects one under the other. */
@Composable
internal fun SettingsPage(title: String, content: @Composable ColumnScope.() -> Unit) =
  Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
    Top(title)
    content()
  }

@Composable
private fun LookSettings() {
  val context = LocalContext.current
  val looks = LocalLooks.current
  val menus = LocalMenus.current
  val nav = LocalNav.current
  val dark = LocalTheme.current == looks.theme.night
  fun choose(to: Looks) {
    Looks.choose(context, to)
    Widget.tell(context, PlaybackService.latest)
  }
  Subject("Look") {
    Goes("Theme", now = looks.theme.says) { menus.themes(looks.theme, dark) { choose(looks.copy(theme = it)) } }
    Choose("Light or dark", Hours.entries.map { it.says }, looks.hours.ordinal) { choose(looks.copy(hours = Hours.entries[it])) }
    Choose("Layout", Frame.entries.map { it.says }, looks.frame.ordinal) { choose(looks.copy(frame = Frame.entries[it])) }
    Toggle("Colours from covers", "On the player and on an album’s page", looks.coverColour) { choose(looks.copy(coverColour = it)) }
    Goes("Home page", "Which shelves it has, and their order") { nav.go(Screen.Aside(Side.HOME)) }
  }
}

/** The settings the server keeps, the same on every device but for this phone's own quality. */
@Composable
fun ServerSettings(rows: @Composable (Settings, set: (Setting) -> Unit) -> Unit) {
  val model = LocalModel.current
  Answered({ model.core.settings() }, "Reading your settings…", "settings") { read, _ ->
    var now by remember(read) { mutableStateOf(read) }
    Column { rows(now) { to -> model.slowly { now = model.core.changeSetting(to).also { model.answers.keep("settings", it) } } } }
  }
}

/** Here and on the page of the playlists made for the person. */
@Composable
fun Weeklies(s: Settings, set: (Setting) -> Unit) =
  Toggle("ListenBrainz’s weekly playlists", "They appear among your playlists.", s.weeklies) { set(Setting.Weeklies(it)) }

/** How this phone sounds; it needs no server. */
@Composable
fun SoundScreen() = SettingsPage("Sound") {
  val model = LocalModel.current
  var now by remember { mutableStateOf(model.core.sound()) }
  fun choose(to: SoundChoice) = model.slowly { now = model.core.changeSound(to) }
  now?.let { s ->
    Subject("What plays on this $DEVICE") {
      Choose("Loudness", s.levels, s.level.toInt()) { choose(SoundChoice.Level(it.toUInt())) }
      Choose("Equalizer", s.equalisers, s.equaliser.toInt()) { choose(SoundChoice.Equaliser(it.toUInt())) }
      Choose("Songs run into each other", s.crossfades, s.crossfade.toInt()) { choose(SoundChoice.Crossfade(it.toUInt())) }
      Choose("Speed", s.speeds, s.speed.toInt()) { choose(SoundChoice.Speed(it.toUInt())) }
    }
  }
}

/** What is rarely changed, and what there is to know of the library and the app. */
@Composable
fun MoreSettingsScreen() = SettingsPage("More settings") {
  val model = LocalModel.current
  ServerSettings { s, set ->
    Subject("Your library") {
      Toggle("Show what I hid", "Hidden songs, albums and artists stay in the lists.", s.showHidden) { set(Setting.ShowHidden(it)) }
      Weeklies(s, set)
      if (model.core.adds()) Toggle("Download what I love", "The server gets the file of a streamed song you love.", s.loveOwns) { set(Setting.LoveOwns(it)) }
    }
    Subject("Magazines you trust", "The albums they praise that fit what you play appear under Search. They hear nothing of you.") {
      s.magazines.forEachIndexed { i, m -> Toggle(m.name, m.about, m.on) { set(Setting.Magazine(i.toUInt(), it)) } }
    }
    Subject("Streaming quality") {
      Choose("On this $DEVICE only", listOf("Like your other devices") + s.qualities, s.here?.let { it.toInt() + 1 } ?: 0) { set(Setting.Here(if (it == 0) null else (it - 1).toUInt())) }
    }
    if (model.core.adds()) Files()
  }
  Subject("Your library in numbers") {
    Facts(asked<List<Told>>(Unit, emptyList(), "totals") { model.core.totals() }, 0.dp)
  }
  Text("chorus ${BuildConfig.VERSION_NAME}", Modifier.padding(GUTTER, 24.dp, GUTTER, 0.dp), style = Type.small, color = LocalColours.current.soft)
}

/** Which file plays when a song has several. */
@Composable
private fun Files() {
  val model = LocalModel.current
  Answered({ model.core.copyRules(null) }, "Reading your rules…", "copy rules") { read, _ ->
    var now by remember(read) { mutableStateOf(read) }
    fun change(work: suspend () -> CopyRules) = model.slowly { now = work().also { model.answers.keep("copy rules", it) } }
    Subject("When a song has several files") {
      Choose("Play", now.choices, now.now.toInt()) { change { model.core.setCopyRule(null, it.toUInt()) } }
      now.narrower.forEach { r ->
        Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
          Column(Modifier.weight(1f)) {
            Text(r.name, style = Type.strong)
            Text(r.note, style = Type.small, color = LocalColours.current.soft)
          }
          Text("Remove", Modifier.presses { change { model.core.dropCopyRule(r.id) } }.padding(horizontal = 12.dp), style = Type.strong, color = LocalColours.current.accent)
        }
      }
    }
  }
}

/** A page of the server itself: only a signed-in browser may change devices and passwords, never an app. */
internal fun Model.webPage(pages: UriHandler, path: String) {
  val server = core.account()?.server ?: return
  runCatching { pages.openUri("${server.trimEnd('/')}/$path") }.onFailure { said.value = "No browser opened." }
}
