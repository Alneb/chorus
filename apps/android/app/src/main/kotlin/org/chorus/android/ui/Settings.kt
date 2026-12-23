package org.chorus.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.BuildConfig
import org.chorus.android.Model
import org.chorus.android.PlaybackService
import org.chorus.android.Widget
import uniffi.chorus.Told

@Composable
fun SettingsScreen() {
  val model = LocalModel.current
  val context = LocalContext.current
  val soft = LocalColours.current.soft
  val status by model.status.collectAsStateWithLifecycle()
  val looks = LocalLooks.current
  val nav = LocalNav.current
  val pages = LocalUriHandler.current
  val account = remember { model.core.account() }
  val menus = LocalMenus.current
  // What a guest has no part in isn't offered.
  val guest = LocalGuest.current
  Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
    Row(Modifier.padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically) {
      Press(Glyph.BACK, "Back", LocalNav.current::back)
      Text("Settings", style = Type.title)
    }
    if (!guest) Column(Modifier.padding(horizontal = GUTTER)) {
      Goes("Downloads", status.kept.replaceFirstChar { it.uppercase() }) { nav.go(Screen.Aside(Side.DOWNLOADS)) }
    }
    LookSettings(looks) { Looks.choose(context, it); Widget.show(context, PlaybackService.latest) }
    SoundSettings()
    ServerSettings()
    Column(Modifier.padding(horizontal = GUTTER)) {
      if (account != null) {
        Text("Account", Modifier.padding(top = 18.dp), style = Type.heading)
        if (!guest) {
          Goes("Scrobbling", "Where your listens are sent") { nav.go(Screen.Aside(Side.SCROBBLERS)) }
          Goes("Bring in your listens", "From ListenBrainz, Last.fm, Spotify, YouTube Music or Maloja") { nav.go(Screen.Aside(Side.IMPORTS)) }
          Goes("What you marked", "Hearts, stars and hidden things, each with a way back") { nav.go(Screen.Aside(Side.MARKS)) }
        }
        Goes("Your devices", "Opens in the browser") { model.webPage(pages, "settings/apps") }
        Goes("Sign out", "${account.user} on ${account.server}, this phone being “${account.device}”") {
          menus.ask(Question.Sure("Sign out?", "The server forgets this phone, and you sign in again the next time.", "Sign out") { model.signOut() })
        }
      }
      if (!guest) {
        Text("In your library", Modifier.padding(top = 18.dp, bottom = 8.dp), style = Type.heading)
        Facts(asked<List<Told>>(Unit, emptyList(), "totals") { model.core.totals() }, 0.dp)
      }
      Text("chorus ${BuildConfig.VERSION_NAME}", Modifier.padding(top = 18.dp), style = Type.small, color = soft)
    }
  }
}

@Composable
private fun LookSettings(looks: Looks, choose: (Looks) -> Unit) {
  val menus = LocalMenus.current
  val nav = LocalNav.current
  val dark = LocalTheme.current == looks.theme.night
  Column(Modifier.padding(horizontal = GUTTER)) {
    Text("Look", Modifier.padding(top = 18.dp), style = Type.heading)
    Goes("Theme", looks.theme.says) { menus.themes(looks.theme, dark) { choose(looks.copy(theme = it)) } }
    Choose("Light or dark", Hours.entries.map { it.says }, looks.hours.ordinal) { choose(looks.copy(hours = Hours.entries[it])) }
    Choose("Layout", Frame.entries.map { it.says }, looks.frame.ordinal) { choose(looks.copy(frame = Frame.entries[it])) }
    Toggle("Colours from covers", "The player and an album’s page take a little of the cover’s colour", looks.coverColour) { choose(looks.copy(coverColour = it)) }
    if (!LocalGuest.current) Goes("Home page", "Which shelves it has, and in what order") { nav.go(Screen.Aside(Side.HOME)) }
  }
}

/** A page of the server itself: only a signed-in browser may change devices and passwords, never an app. */
private fun Model.webPage(pages: UriHandler, path: String) {
  val server = core.account()?.server ?: return
  runCatching { pages.openUri("${server.trimEnd('/')}/$path") }.onFailure { said.value = "No browser opened." }
}
