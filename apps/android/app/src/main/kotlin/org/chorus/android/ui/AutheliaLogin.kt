package org.chorus.android.ui

import android.app.Activity
import android.webkit.CookieManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.alneb.authelia.Authelia
import io.github.alneb.authelia.AutheliaTrouble
import io.github.alneb.authelia.Next
import io.github.alneb.authelia.SecurityKeys
import io.github.alneb.authelia.Ways
import org.chorus.android.DEVICE
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** What went wrong at Authelia, in a few words; `refused` is what it says to a proof it turned down. */
internal fun AutheliaTrouble.said(host: String, refused: String): String = when (this) {
  is AutheliaTrouble.Refused -> refused
  is AutheliaTrouble.TooMany -> "Too many tries. Wait ${seconds?.let { "${(it + 59) / 60} min" } ?: "a little"}."
  is AutheliaTrouble.Unreachable -> "$host doesn’t answer."
  is AutheliaTrouble.NeedsPage -> "Your password must be changed first, on the web page."
  is AutheliaTrouble.NoKeys -> "No app on this $DEVICE could ask for your key. Try the web page."
  is AutheliaTrouble.Unexpected -> "This app doesn’t understand $host. Try the web page."
}

/** What was asked for when something went wrong: the words stand there. */
private enum class Spot { PASSWORD, CODE, KEY }

/** One login, step by step. Of the secrets nothing is written down. */
private class Login(val authelia: Authelia, private val scope: CoroutineScope, private val activity: Activity?, private val pass: suspend (String?) -> String?) {
  var password by mutableStateOf("")
  var code by mutableStateOf("")

  /** What can be the second proof, once one is asked for. */
  var ways by mutableStateOf<Ways?>(null)
  var busy by mutableStateOf(false)

  /** The key is waited for. */
  var touch by mutableStateOf(false)
  private var wrong by mutableStateOf<Pair<Spot?, String>?>(null)

  /** What is wrong at `field`; what belongs to none of them for `null`. */
  fun wrong(field: Spot?): String? = wrong?.takeIf { it.first == field }?.second

  fun mended() {
    wrong = null
  }

  private fun go(asked: Spot, refused: String, step: suspend () -> Unit) {
    if (busy) return
    busy = true
    wrong = null
    scope.launch {
      try {
        step()
      } catch (e: AutheliaTrouble) {
        val here = e is AutheliaTrouble.Refused || e is AutheliaTrouble.TooMany
        wrong = asked.takeIf { here && it != Spot.KEY } to e.said(authelia.host, refused)
      }
      busy = false
    }
  }

  private suspend fun done() {
    val cookie = authelia.cookie()
    if (cookie == null) {
      wrong = null to "This login isn’t for your server’s address."
      return
    }
    // The server's own pages open in this app too, and may send to Authelia again.
    for (url in listOf(authelia.target, authelia.address)) {
      authelia.cookie(url)?.split("; ")?.forEach { CookieManager.getInstance().setCookie(url, "$it; Path=/; HttpOnly" + if (url.startsWith("https:")) "; Secure" else "") }
    }
    // Where it is right, this is closed by now.
    wrong = null to (pass("Cookie: $cookie") ?: "${authelia.host} let you in, but a login page still answers.")
  }

  private suspend fun touched(options: String): String? {
    touch = true
    return try {
      SecurityKeys.ask(activity ?: return null, authelia, options)
    } finally {
      touch = false
    }
  }

  private suspend fun byKey() {
    val answer = touched(authelia.keyOptions()) ?: return
    if (authelia.key(answer) == Next.DONE) done()
  }

  private suspend fun after(next: Next) {
    if (next == Next.DONE) return done()
    val can = authelia.ways()
    ways = can
    if (can.key && SecurityKeys.here && (can.prefersKey || !can.code)) byKey()
  }

  fun enter(user: String, remembers: Boolean) {
    if (user.isNotBlank() && password.isNotEmpty()) go(Spot.PASSWORD, "Wrong name or password") { after(authelia.password(user.trim(), password, remembers)) }
  }

  fun passkey(remembers: Boolean) = go(Spot.KEY, "Passkey not accepted") {
    val answer = authelia.passkeyOptions()?.let { touched(it) }
    if (answer != null) after(authelia.passkey(answer, remembers))
  }

  fun key() = go(Spot.KEY, "Key not accepted") { byKey() }

  fun sendCode() {
    if (code.isNotBlank()) go(Spot.CODE, "Wrong code") { if (authelia.code(code) == Next.DONE) done() }
  }

  fun sendPassword() {
    if (password.isNotEmpty()) go(Spot.PASSWORD, "Wrong password") { if (authelia.secondPassword(password) == Next.DONE) done() }
  }

  /** To the first step again. */
  fun back() {
    ways = null
    code = ""
    wrong = null
  }
}

/** The login at an Authelia in front of the server, without its web page. `pass` as in [GatePage]; `web` opens the page. */
@Composable
internal fun AutheliaLogin(authelia: Authelia, close: () -> Unit, web: () -> Unit, pass: suspend (String?) -> String?) {
  val scope = rememberCoroutineScope()
  val activity = LocalActivity.current
  val asks by rememberUpdatedState(pass)
  val login = remember(authelia, activity) { Login(authelia, scope, activity) { asks(it) } }
  var user by rememberSaveable { mutableStateOf("") }
  var remembers by rememberSaveable { mutableStateOf(true) }
  val ways = login.ways
  BackHandler { if (!login.busy) if (ways == null) close() else login.back() }
  Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally) {
    Row(Modifier.fillMaxWidth().padding(start = 4.dp)) {
      if (ways == null) Press(Glyph.CLOSE, "Close the login", close) else Press(Glyph.BACK, "Back", login::back, enabled = !login.busy)
    }
    Column(Modifier.widthIn(max = 440.dp).fillMaxWidth().padding(start = 24.dp, end = 24.dp, bottom = 24.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
      Mark(64.dp)
      Column(Modifier.padding(bottom = 12.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) {
        Text(if (ways == null) "Sign in" else "One more step", Modifier.semantics { heading() }, style = Type.title)
        Text(authelia.host, color = LocalColours.current.soft)
        if (ways == null) Text("The app needs a sign-in of its own here. Your browser’s doesn’t reach it.", style = Type.small, color = LocalColours.current.soft, textAlign = TextAlign.Center)
      }
      if (ways == null) First(login, user, { user = it }, remembers) { remembers = it } else Second(login, ways)
      Quiet("Use the web page", Modifier.padding(top = 8.dp), glyph = Glyph.GLOBE) { if (!login.busy) web() }
    }
  }
}

/** Name and password, or a passkey for both. */
@Composable
private fun First(login: Login, user: String, name: (String) -> Unit, remembers: Boolean, stay: (Boolean) -> Unit) {
  val passkeys by produceState(false, login) {
    value = SecurityKeys.here && try {
      login.authelia.passkeyOptions() != null
    } catch (_: AutheliaTrouble) {
      false
    }
  }
  val enter = { login.enter(user, remembers) }
  Field("User name", user, { name(it); login.mended() }, "", KeyboardType.Ascii, ImeAction.Next, {})
  Field("Password", login.password, { login.password = it; login.mended() }, "", KeyboardType.Password, ImeAction.Done, enter, secret = true, wrong = login.wrong(Spot.PASSWORD))
  Toggle("Stay signed in", "", remembers, stay)
  Problem(login.wrong(null))
  Fill(if (login.touch) TOUCH else if (login.busy) "Signing in…" else "Sign in", Modifier.fillMaxWidth(), enabled = !login.busy && user.isNotBlank() && login.password.isNotEmpty(), onClick = enter)
  if (passkeys) Quiet("Use a passkey", glyph = Glyph.KEY) { login.passkey(remembers) }
}

/** The second proof: the key where there is one, and what is typed only when asked for. */
@Composable
private fun Second(login: Login, can: Ways) {
  val key = can.key && SecurityKeys.here
  val typed = can.code || can.password
  var types by remember { mutableStateOf(!key) }
  when {
    !key && !typed -> Text("Your second step only works on the web page.", color = LocalColours.current.soft)
    types -> {
      if (can.code) {
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Field("One-time code", login.code, { login.code = it; login.mended() }, "123456", KeyboardType.Number, ImeAction.Done, login::sendCode, Modifier.focusRequester(focus), wrong = login.wrong(Spot.CODE))
        Fill(if (login.busy) "Checking…" else "Send the code", Modifier.fillMaxWidth(), enabled = !login.busy && login.code.isNotBlank(), onClick = login::sendCode)
      }
      if (can.password) {
        Field("Password", login.password, { login.password = it; login.mended() }, "", KeyboardType.Password, ImeAction.Done, login::sendPassword, secret = true, wrong = login.wrong(Spot.PASSWORD))
        Fill(if (login.busy) "Checking…" else "Send the password", Modifier.fillMaxWidth(), enabled = !login.busy && login.password.isNotEmpty(), onClick = login::sendPassword)
      }
    }
    else -> Fill(if (login.touch) TOUCH else if (login.busy) "Checking…" else "Use your security key", Modifier.fillMaxWidth().heightIn(min = 64.dp), Glyph.KEY, enabled = !login.busy, onClick = login::key)
  }
  Problem(login.wrong(null))
  if (key && typed) {
    Quiet(if (types) "Use your security key" else if (can.code) "Use a code" else "Use your password", glyph = if (types) Glyph.KEY else null) {
      if (!login.busy) {
        login.mended()
        types = !types
      }
    }
  }
}

private const val TOUCH = "Touch your key"
