package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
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
import org.chorus.android.BuildConfig
import org.chorus.android.Model
import uniffi.chorus.Told

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SettingsScreen() {
  val model = LocalModel.current
  val context = LocalContext.current
  val soft = LocalColours.current.soft
  val status by model.status.collectAsStateWithLifecycle()
  val theme by Theme.chosen.collectAsStateWithLifecycle()
  val nav = LocalNav.current
  val pages = LocalUriHandler.current
  val account = remember { model.core.account() }
  var sure by remember { mutableStateOf(false) }
  Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
    Row(Modifier.padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically) {
      Press(Glyph.BACK, "Back", LocalNav.current::back)
      Text("Settings", style = Type.title)
    }
    Column(Modifier.padding(GUTTER), Arrangement.spacedBy(8.dp)) {
      Text("Theme", style = Type.heading)
      Text("Light or dark follows your phone.", style = Type.small, color = soft)
      FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (t in Theme.entries) Quiet(t.says, on = t == theme) { Theme.choose(context, t) }
      }
    }
    SoundSettings()
    ServerSettings()
    Column(Modifier.padding(GUTTER), Arrangement.spacedBy(8.dp)) {
      Text("On this phone", Modifier.padding(top = 18.dp), style = Type.heading)
      Text(status.kept.replaceFirstChar { it.uppercase() }, color = soft)
      Text("Songs you play and the next ones are kept for a while, up to 2 GB.", style = Type.small, color = soft)
      Text("In your library", Modifier.padding(top = 18.dp), style = Type.heading)
      Facts(asked<List<Told>>(Unit, emptyList()) { model.core.totals() }, 0.dp)
      if (account != null) {
        Text("Account", Modifier.padding(top = 18.dp), style = Type.heading)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
          Quiet("Scrobbling") { nav.go(Screen.Aside(Side.SCROBBLERS)) }
          Quiet("Bring in your listens") { nav.go(Screen.Aside(Side.IMPORTS)) }
          Quiet("What you marked") { nav.go(Screen.Aside(Side.MARKS)) }
          Quiet("Your devices") { model.webPage(pages, "settings/apps") }
        }
        Text("${account.user} on ${account.server}", color = soft)
        Text("This phone is “${account.device}” there.", style = Type.small, color = soft)
        if (sure) {
          Text("The server forgets this phone, and you sign in again the next time.")
          Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Fill("Sign out") { model.signOut() }
            Quiet("Stay") { sure = false }
          }
        } else {
          Quiet("Sign out") { sure = true }
        }
      }
      Text("chorus ${BuildConfig.VERSION_NAME}", Modifier.padding(top = 18.dp), style = Type.small, color = soft)
    }
  }
}

/** A page of the server itself: only a signed-in browser may change devices and passwords, never an app. */
private fun Model.webPage(pages: UriHandler, path: String) {
  val server = core.account()?.server ?: return
  runCatching { pages.openUri("${server.trimEnd('/')}/$path") }.onFailure { said.value = "No browser opened." }
}
