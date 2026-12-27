package org.chorus.android.ui

import android.annotation.SuppressLint
import android.webkit.CookieManager
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewFeature
import io.github.alneb.authelia.Authelia
import io.github.alneb.authelia.AutheliaTrouble
import org.chorus.android.DEVICE
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import org.chorus.android.said
import uniffi.chorus.Reached
import uniffi.chorus.Trouble

/** A header sent with every request, for a login page in front of the server that lets apps through by a token. */
internal class Header {
  var name by mutableStateOf("")
  var value by mutableStateOf("")

  /** As the core reads it; the whole line pasted into one field is as good. */
  fun line(): String {
    val (n, v) = name.trim() to value.trim()
    return if (n.isEmpty()) v else if (v.isEmpty()) n else "${n.removeSuffix(":")}: $v"
  }
}

/** The lines the core takes: the headers typed, and what a login page gave; `null` for none. */
internal fun gateOf(headers: List<Header>, pass: String? = null): String? =
  (headers.map { it.line() } + listOfNotNull(pass)).filter { it.isNotEmpty() }.joinToString("\n").ifEmpty { null }

/** What a login page left in this app's browser, as a header. chorus's own session isn't part of it: the app has a key. */
internal fun passOf(cookies: String?): String? =
  cookies.orEmpty().split(';').map { it.trim() }
    .filter { it.isNotEmpty() && !it.substringBefore('=').endsWith("chorus_session") }
    .joinToString("; ").ifEmpty { null }?.let { "Cookie: $it" }

/** A web page inside the app; `loaded` hears the address of each one that came. */
@SuppressLint("SetJavaScriptEnabled") // Login pages are made of it, and nothing of this app is within its reach.
@Composable
fun WebPage(title: String, note: String, url: String, close: () -> Unit, loaded: (String) -> Unit = {}) {
  val hear by rememberUpdatedState(loaded)
  var page by remember { mutableStateOf<WebView?>(null) }
  BackHandler { page?.takeIf { it.canGoBack() }?.goBack() ?: close() }
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.padding(start = 4.dp, end = GUTTER), verticalAlignment = Alignment.CenterVertically) {
      Press(Glyph.CLOSE, "Close the page", close)
      Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
        Text(title, style = Type.strong)
        Text(note, style = Type.small, color = LocalColours.current.soft)
      }
    }
    AndroidView(
      { context ->
        WebView(context).apply {
          settings.javaScriptEnabled = true
          settings.domStorageEnabled = true
          // Passkeys and security keys, as in a browser: the page's own address is what they are asked for.
          if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_AUTHENTICATION)) {
            WebSettingsCompat.setWebAuthenticationSupport(settings, WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_FOR_BROWSER)
          }
          webViewClient = object : WebViewClient() {
            override fun onPageFinished(view: WebView, url: String) = hear(url)
          }
          loadUrl(url)
          page = this
        }
      },
      Modifier.weight(1f).fillMaxWidth().background(LocalColours.current.panel),
      onRelease = { it.destroy() },
    )
  }
}

/** The login page in front of `server` (its address with the slash after it): the app's own for an Authelia, its web page for
 *  any other. Once chorus itself answers behind it, `pass` gets the header that says so and answers what is wrong with it,
 *  if anything. */
@Composable
fun GatePage(server: String, close: () -> Unit, pass: suspend (String?) -> String?) {
  var authelia by remember(server) { mutableStateOf<Authelia?>(null) }
  var web by remember(server) { mutableStateOf<Boolean?>(null) }
  LaunchedEffect(server) {
    authelia = try {
      Authelia.inFrontOf(probe(server))
    } catch (_: AutheliaTrouble) {
      null
    }
    if (web == null) web = authelia == null
  }
  val found = authelia
  when {
    web == true -> GateWebPage(server, close, pass)
    found != null -> AutheliaLogin(found, close, { web = true }, pass)
    else -> {
      BackHandler(onBack = close)
      Soft("Looking for the login page…")
    }
  }
}

/** What chorus answers to anyone, and a login page doesn't let by. */
private fun probe(server: String) = "${server}api/auth/methods"

@Composable
private fun GateWebPage(server: String, close: () -> Unit, pass: suspend (String?) -> String?) {
  // The last of them is enough, but it must be looked at.
  val arrived = remember { Channel<Unit>(Channel.CONFLATED) }
  val ask by rememberUpdatedState(pass)
  var problem by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(server) {
    for (one in arrived) problem = ask(passOf(CookieManager.getInstance().getCookie(server)))
  }
  WebPage("Sign in to reach your server", problem ?: "At the login page in front of it. This closes by itself.", probe(server), close) { url ->
    if (url.startsWith(server)) arrived.trySend(Unit)
  }
}

/** For a phone that is signed in: past the login page in front of the server, or to send it other headers. */
@Composable
fun GateScreen() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val scope = rememberCoroutineScope()
  val server = model.core.account()?.server ?: return
  val headers = remember { mutableStateListOf<Header>() }
  var now by remember { mutableStateOf(model.core.gate()) }
  var page by remember { mutableStateOf(false) }
  var busy by remember { mutableStateOf(false) }
  var problem by remember { mutableStateOf<String?>(null) }

  suspend fun use(gate: String?): String? = try {
    model.core.passGate(gate)
    now = model.core.gate()
    null
  } catch (_: Trouble.Gated) {
    "A login page still answers instead of chorus."
  } catch (e: Trouble) {
    e.said()
  }

  fun save(gate: String?, says: String) {
    if (busy) return
    busy = true
    scope.launch {
      problem = use(gate)
      if (problem == null) {
        headers.clear()
        model.said.value = says
      }
      busy = false
    }
  }

  /** Nothing is sent any more, whether the server can still be reached or not. */
  fun drop(says: String) = scope.launch {
    try {
      model.core.dropGate()
      // Else its web page would let this phone in again without a question.
      if ("cookie" in now) CookieManager.getInstance().removeAllCookies(null)
      now = model.core.gate()
      problem = null
      model.said.value = says
      model.core.awake()
    } catch (e: Trouble) {
      problem = e.said()
    }
  }

  if (page) {
    GatePage(server, { page = false }) { pass ->
      // No cookie yet: either nobody asks for one here, or this is the login page itself, waiting to be filled in.
      if (pass == null) {
        return@GatePage try {
          model.core.ways(server, null)
          model.core.awake()
          page = false
          null
        } catch (_: Trouble.Gated) {
          null
        } catch (e: Trouble) {
          e.said()
        }
      }
      use(pass).also {
        if (it == null) {
          page = false
          model.said.value = "Your server answers again."
          nav.back()
        }
      }
    }
    return
  }
  val status by model.status.collectAsStateWithLifecycle()
  val access = accessOf(now, status.reached)
  val others = now.filter { it != "cookie" }
  var open by remember { mutableStateOf(false) }
  SettingsPage("Server access") {
    Subject(server.substringAfter("://").trimEnd('/')) {
      Row(Modifier.padding(vertical = 14.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Drawn(if (access.open) Glyph.GOT else Glyph.KEY, null, tint = if (access.open) LocalColours.current.soft else LocalColours.current.accent)
        Column(Modifier.weight(1f)) {
          Text(access.says, style = Type.strong)
          if (access.note != "") Text(access.note, style = Type.small, color = LocalColours.current.soft)
        }
      }
      if (access.signIn != null) {
        if (access.open) Quiet(access.signIn, glyph = Glyph.KEY) { page = true }
        else Fill(access.signIn, Modifier.fillMaxWidth(), Glyph.KEY) { page = true }
      }
      if ("cookie" in now && status.reached != Reached.LOGIN_PAGE) {
        Quiet("Sign out") {
          menus.ask(Question.Sure("Sign out at the login page?", "Your server can’t be reached until you sign in there again. Songs on this $DEVICE still play.", "Sign out") { drop("Signed out at the login page.") })
        }
      }
      if (headers.isEmpty()) Problem(problem)
      Spacer(Modifier.height(10.dp))
    }
    Folded("Custom headers", "For a login page that takes a token", open || others.isNotEmpty() || headers.isNotEmpty(), if (others.isEmpty() && headers.isEmpty()) ({ open = !open }) else null) {
      if (others.isNotEmpty() && headers.isEmpty()) {
        Text("Sent with every request: ${others.joinToString()}")
        Quiet("Remove", glyph = Glyph.CLOSE) {
          menus.ask(Question.Sure("Send no headers?", "If your server needs them, it can’t be reached until you add them again.", "Remove") { drop("The headers are gone.") })
        }
      }
      if (headers.isNotEmpty() && now.isNotEmpty()) Text(if (others.isEmpty()) "They take the place of the login." else "They take the place of the ones sent now.", style = Type.small, color = LocalColours.current.soft)
      HeaderFields(headers) { save(gateOf(headers), "Headers saved.") }
      if (headers.isNotEmpty()) Problem(problem)
      Quiet(if (headers.isNotEmpty()) "Another header" else if (others.isEmpty()) "Add a header" else "New headers", glyph = Glyph.PLUS) { headers.add(Header()) }
      if (headers.isNotEmpty()) {
        Fill(if (busy) "Trying them…" else "Save", enabled = !busy && gateOf(headers) != null) { save(gateOf(headers), "Headers saved.") }
      }
    }
  }
}

/** How this phone gets to its server. `open`: it does; `signIn`: what the way to the login page says, where there is one. */
internal data class Access(val says: String, val note: String, val open: Boolean, val signIn: String?)

/** `sent`: the names of the headers that let this phone in; a cookie is what a login page gave. */
internal fun accessOf(sent: List<String>, reached: Reached): Access {
  val login = "cookie" in sent
  return when (reached) {
    Reached.LOGIN_PAGE -> Access("Sign in to reach it", if (sent.isEmpty() || login) "Its login page, or this Wi-Fi’s, is in the way." else "The headers sent aren’t accepted.", false, "Sign in")
    Reached.CHOSEN -> Access("Offline mode is on", "", false, null)
    Reached.NO_NETWORK -> Access("No network", "", false, null)
    Reached.NO_ANSWER -> Access("It doesn’t answer", "Is it on? You may need your home Wi-Fi or VPN.", false, if (login) "Sign in again" else null)
    Reached.HERE -> when {
      login -> Access("Signed in at its login page", "", true, "Sign in again")
      sent.isNotEmpty() -> Access("Let in by a custom header", "", true, null)
      else -> Access("Reached directly", "No login page is in the way.", true, null)
    }
  }
}

/** A part of a page under its name, open or not; `flip`: `null` where it has to stay as it is. */
@Composable
private fun Folded(title: String, note: String, open: Boolean, flip: (() -> Unit)?, content: @Composable ColumnScope.() -> Unit) {
  val colours = LocalColours.current
  Column(Modifier.padding(start = GUTTER, end = GUTTER, top = 24.dp)) {
    Row(
      Modifier.fillMaxWidth().then(if (flip != null) Modifier.presses(if (open) "Close" else "Open", flip) else Modifier),
      Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
      Column(Modifier.weight(1f)) {
        Text(title, Modifier.semantics { heading() }, style = Type.heading)
        Text(note, style = Type.small, color = colours.soft)
      }
      if (flip != null) Drawn(if (open) Glyph.UP else Glyph.DOWN, null, size = 18.dp, tint = colours.soft)
    }
    if (open) Column(Modifier.padding(top = 12.dp), Arrangement.spacedBy(8.dp), content = content)
  }
}

@Composable
internal fun HeaderFields(headers: MutableList<Header>, go: () -> Unit) = headers.forEachIndexed { i, header ->
  Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
    Field("Header", header.name, { header.name = it }, "X-Token", KeyboardType.Ascii, ImeAction.Next, {}, Modifier.weight(1f))
    Field("Value", header.value, { header.value = it }, "", KeyboardType.Password, ImeAction.Go, go, Modifier.weight(1.2f), secret = true, peek = false)
    Press(Glyph.CLOSE, "Remove header ${i + 1}", { headers.remove(header) }, size = 18.dp)
  }
}
