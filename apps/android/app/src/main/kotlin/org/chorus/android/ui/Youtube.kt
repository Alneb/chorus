package org.chorus.android.ui

import android.webkit.CookieManager
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.channels.Channel
import org.chorus.android.DEVICE
import org.chorus.android.said
import uniffi.chorus.Trouble
import uniffi.chorus.YoutubeAccount
import uniffi.chorus.signedInAtYoutube

private const val YOUTUBE = "https://www.youtube.com"
private const val LOGIN = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F"

/** The app's own browser forgets the account, without signing it out: from then on only the server uses the sign-in. */
private fun forgetYoutube() {
  val all = CookieManager.getInstance()
  for ((site, domain) in listOf(YOUTUBE to "youtube.com", "https://accounts.google.com" to "google.com")) {
    val host = site.removePrefix("https://")
    for (one in all.getCookie(site).orEmpty().split(';')) {
      val name = one.substringBefore('=').trim()
      if (name == "") continue
      // A cookie is of the site's whole domain or of this host alone, and nothing says which.
      all.setCookie(site, "$name=; Max-Age=0; Path=/; Secure")
      all.setCookie(site, "$name=; Max-Age=0; Path=/; Secure; Domain=$host")
      all.setCookie(site, "$name=; Max-Age=0; Path=/; Secure; Domain=.$domain")
    }
  }
  all.flush()
}

/** The way to the account the server asks YouTube with; only for an administrator. */
@Composable
fun ToYoutube() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val mine = asked<YoutubeAccount?>(Unit, null) { model.core.youtubeAccount() } ?: return
  Goes("YouTube sign-in", if (mine.works || mine.ended || !mine.allowed) mine.says else "For when YouTube refuses your server") { nav.go(Screen.Aside(Side.YOUTUBE)) }
}

private class Stands(val mine: YoutubeAccount?)

@Composable
fun YoutubeScreen() {
  val model = LocalModel.current
  val menus = LocalMenus.current
  var signIn by remember { mutableStateOf(false) }
  if (signIn) return SignIn { signIn = false }
  Column(Modifier.fillMaxSize()) {
    Top("YouTube sign-in")
    Answered({ Stands(model.core.youtubeAccount()) }, "Asking the server…") { stands, again ->
      val mine = stands.mine ?: return@Answered Message("Only for administrators", "Who runs the server signs it in.", null) {}
      if (!mine.allowed) return@Answered LetIt(again)
      Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(12.dp)) {
        Text(mine.says, style = Type.strong)
        Text("YouTube sometimes refuses your server. It then asks with this account, and the song plays.", color = LocalColours.current.soft)
        Text("Use a spare account: YouTube can restrict it.", color = LocalColours.current.soft)
        Fill(if (mine.works || mine.ended) "Sign in again" else "Sign in at YouTube") { signIn = true }
        if (mine.works || mine.ended) Quiet("Remove") {
          menus.ask(Question.Sure("Remove the YouTube sign-in?", "Songs YouTube refuses your server won’t play from there until you sign in again.", "Remove") {
            model.then({ model.core.disconnectYoutube() }, again)
          })
        }
      }
    }
  }
}

/** An administrator's phone gets the right to manage the server in the browser only: its key can't raise itself. */
@Composable
private fun LetIt(again: () -> Unit) {
  val model = LocalModel.current
  val pages = LocalUriHandler.current
  Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(12.dp)) {
    Text("This $DEVICE may not manage the server yet", style = Type.strong)
    Text("In the browser, under “Your apps and devices”, open the menu of ${model.core.account()?.device ?: "this $DEVICE"} and choose “Let it manage the server”. Then come back here.", color = LocalColours.current.soft)
    Fill("Open in the browser") { model.webPage(pages, "settings/apps") }
    Quiet("I have done that", onClick = again)
  }
}

/** Google's own login page; it closes by itself once YouTube knows who came. */
@Composable
private fun SignIn(done: () -> Unit) {
  val model = LocalModel.current
  val arrived = remember { Channel<Unit>(Channel.CONFLATED) }
  var problem by remember { mutableStateOf<String?>(null) }
  // Another account may have been left there by a sign-in that broke off.
  val ready = remember { forgetYoutube(); true }
  LaunchedEffect(ready) {
    for (one in arrived) {
      val cookies = CookieManager.getInstance().getCookie(YOUTUBE).orEmpty()
      if (!signedInAtYoutube(cookies)) continue
      try {
        val now = model.core.connectYoutube(cookies)
        forgetYoutube()
        model.said.value = if (now.ended) "YouTube didn’t accept that sign-in. Try again." else now.says
        return@LaunchedEffect done()
      } catch (e: Trouble) {
        problem = e.said()
      }
    }
  }
  WebPage("Sign in at YouTube", problem ?: "On Google’s own page. This closes by itself.", LOGIN, done) { arrived.trySend(Unit) }
}
