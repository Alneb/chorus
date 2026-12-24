package org.chorus.android.ui

import android.annotation.SuppressLint
import android.webkit.CookieManager
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewFeature
import io.github.alneb.authelia.Authelia
import io.github.alneb.authelia.AutheliaTrouble
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import org.chorus.android.said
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
  SettingsPage("Login page") {
    Subject("Sign in at it", "For a login page such as Authelia’s in front of your server. This phone passes it for as long as the page remembers you.") {
      Fill("Open the login page", Modifier.padding(vertical = 8.dp), Glyph.GLOBE) { page = true }
    }
    Subject("Custom headers", "Sent with every request, for a login page that lets apps through by a token.") {
      if (now.isNotEmpty()) {
        Text(if (now == listOf("cookie")) "Now: signed in at the login page" else "Now: ${now.joinToString()}", Modifier.padding(vertical = 8.dp), style = Type.small)
      }
      Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        HeaderFields(headers) { save(gateOf(headers), "Headers saved.") }
        Problem(problem)
        Quiet(if (headers.isEmpty()) "New headers" else "Another header", glyph = Glyph.PLUS) { headers.add(Header()) }
        if (headers.isNotEmpty()) {
          Fill(if (busy) "Trying them…" else "Save", enabled = !busy && gateOf(headers) != null) { save(gateOf(headers), "Headers saved.") }
        } else if (now.isNotEmpty()) {
          Quiet("Send none", glyph = Glyph.CLOSE) { save(null, "Nothing is sent for a login page any more.") }
        }
      }
    }
  }
}

@Composable
internal fun HeaderFields(headers: MutableList<Header>, go: () -> Unit) = headers.forEachIndexed { i, header ->
  Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
    Field("Header", header.name, { header.name = it }, "X-Token", KeyboardType.Ascii, ImeAction.Next, {}, Modifier.weight(1f))
    Field("Value", header.value, { header.value = it }, "", KeyboardType.Password, ImeAction.Go, go, Modifier.weight(1.2f), secret = true)
    Press(Glyph.CLOSE, "Remove header ${i + 1}", { headers.remove(header) }, size = 18.dp)
  }
}
