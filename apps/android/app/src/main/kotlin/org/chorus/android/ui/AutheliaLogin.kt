package org.chorus.android.ui

import android.webkit.CookieManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import io.github.alneb.authelia.Authelia
import io.github.alneb.authelia.AutheliaTrouble
import io.github.alneb.authelia.Next
import io.github.alneb.authelia.SecurityKeys
import io.github.alneb.authelia.Ways
import kotlinx.coroutines.launch

/** What went wrong at Authelia, for a person; `refused` is what it says to a proof it turned down. */
internal fun AutheliaTrouble.said(host: String, refused: String): String = when (this) {
  is AutheliaTrouble.Refused -> refused
  is AutheliaTrouble.TooMany -> "Too many tries. Wait ${seconds?.let { "${(it + 59) / 60} min" } ?: "a little"} and try again."
  is AutheliaTrouble.Unreachable -> "$host doesn’t answer."
  is AutheliaTrouble.NeedsPage -> "Your password must be changed first. The web page does that."
  is AutheliaTrouble.NoKeys -> "No app on this phone could ask for your key. Try the web page."
  is AutheliaTrouble.Unexpected -> "This app doesn’t understand what $host answered. Try the web page."
}

/** The login at an Authelia in front of the server, without its web page. `pass` as in [GatePage]; `web` opens the page. */
@Composable
internal fun AutheliaLogin(authelia: Authelia, close: () -> Unit, web: () -> Unit, pass: suspend (String?) -> String?) {
  val scope = rememberCoroutineScope()
  val activity = LocalActivity.current
  var user by rememberSaveable { mutableStateOf("") }
  var password by remember { mutableStateOf("") }
  var code by remember { mutableStateOf("") }
  var remembers by rememberSaveable { mutableStateOf(true) }
  // What can be the second proof, once one is asked for.
  var ways by remember { mutableStateOf<Ways?>(null) }
  var busy by remember { mutableStateOf(false) }
  var problem by remember { mutableStateOf<String?>(null) }
  val passkeys by produceState(false) {
    value = SecurityKeys.here && try {
      authelia.passkeyOptions() != null
    } catch (_: AutheliaTrouble) {
      false
    }
  }

  suspend fun done() {
    val cookie = authelia.cookie()
    if (cookie == null) {
      problem = "This login isn’t for your server’s address."
      return
    }
    // The server's own pages open in this app too, and may send to Authelia again.
    for (url in listOf(authelia.target, authelia.address)) {
      authelia.cookie(url)?.split("; ")?.forEach { CookieManager.getInstance().setCookie(url, "$it; Path=/; HttpOnly" + if (url.startsWith("https:")) "; Secure" else "") }
    }
    // Where it is right, this is closed by now.
    problem = pass("Cookie: $cookie") ?: "${authelia.host} let you in, but a login page still answers."
  }

  suspend fun key() {
    val answer = SecurityKeys.ask(activity ?: return, authelia, authelia.keyOptions()) ?: return
    if (authelia.key(answer) == Next.DONE) done()
  }

  fun go(refused: String, step: suspend () -> Unit) {
    if (busy) return
    busy = true
    problem = null
    scope.launch {
      try {
        step()
      } catch (e: AutheliaTrouble) {
        problem = e.said(authelia.host, refused)
      }
      busy = false
    }
  }

  suspend fun after(next: Next) {
    if (next == Next.DONE) return done()
    val can = authelia.ways()
    ways = can
    if (can.key && SecurityKeys.here && (can.prefersKey || !can.code)) key()
  }

  fun enter() {
    if (user.isNotBlank() && password.isNotEmpty()) go("That name and password weren’t accepted.") { after(authelia.password(user.trim(), password, remembers)) }
  }

  fun back() {
    if (ways == null) return close()
    ways = null
    code = ""
    problem = null
  }

  BackHandler { if (!busy) back() }
  Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = GUTTER), horizontalAlignment = Alignment.CenterHorizontally) {
    Column(Modifier.widthIn(max = 440.dp).fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(14.dp)) {
      Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        if (ways == null) Press(Glyph.CLOSE, "Close the login", close) else Press(Glyph.BACK, "Back", ::back, enabled = !busy)
        Column(Modifier.weight(1f)) {
          Text(if (ways == null) "Sign in to reach your server" else "One more step", style = Type.heading)
          Text(authelia.host, style = Type.small, color = LocalColours.current.soft)
        }
      }
      val can = ways
      if (can == null) {
        Field("User name", user, { user = it }, "", KeyboardType.Ascii, ImeAction.Next, {})
        Field("Password", password, { password = it }, "", KeyboardType.Password, ImeAction.Go, ::enter, secret = true)
        Toggle("Stay signed in", "For as long as ${authelia.host} allows", remembers) { remembers = it }
        Problem(problem)
        Fill(if (busy) "Signing in…" else "Sign in", Modifier.fillMaxWidth(), enabled = !busy && user.isNotBlank() && password.isNotEmpty(), onClick = ::enter)
        if (passkeys) {
          Quiet("Use a passkey", glyph = Glyph.KEY) {
            go("That passkey wasn’t accepted.") {
              val asked = authelia.passkeyOptions()
              val answer = if (asked == null || activity == null) null else SecurityKeys.ask(activity, authelia, asked)
              if (answer != null) after(authelia.passkey(answer, remembers))
            }
          }
        }
      } else {
        val key = can.key && SecurityKeys.here
        if (key) Fill(if (busy) "Waiting…" else "Use your security key", Modifier.fillMaxWidth(), Glyph.KEY, enabled = !busy) { go("That key wasn’t accepted.") { key() } }
        if (can.code) {
          val send = { if (code.isNotBlank()) go("That code wasn’t accepted.") { if (authelia.code(code) == Next.DONE) done() } }
          Field("One-time code", code, { code = it }, "123456", KeyboardType.Number, ImeAction.Go, send)
          Fill("Send the code", Modifier.fillMaxWidth(), enabled = !busy && code.isNotBlank(), onClick = send)
        }
        if (can.password) {
          val send = { if (password.isNotEmpty()) go("That password wasn’t accepted.") { if (authelia.secondPassword(password) == Next.DONE) done() } }
          Field("Password", password, { password = it }, "", KeyboardType.Password, ImeAction.Go, send, secret = true)
          Fill("Send the password", Modifier.fillMaxWidth(), enabled = !busy && password.isNotEmpty(), onClick = send)
        }
        if (!key && !can.code && !can.password) Text("Your second step only works on the web page.")
        Problem(problem)
      }
      Quiet("Use the web page", glyph = Glyph.GLOBE) { if (!busy) web() }
    }
  }
}
