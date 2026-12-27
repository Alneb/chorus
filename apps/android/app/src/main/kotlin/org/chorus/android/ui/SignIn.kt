package org.chorus.android.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.webkit.CookieManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import org.chorus.android.DEVICE
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.chorus.android.MainActivity
import org.chorus.android.said
import uniffi.chorus.Code
import uniffi.chorus.Prompt
import uniffi.chorus.Trouble
import uniffi.chorus.Way
import uniffi.chorus.Ways

/** The ways in, in the order and words of the web UI's screen (web/src/lib/signing.ts). */
private enum class Kind(val glyph: Glyph, val says: String) {
  PASSWORD(Glyph.ARTISTS, "Name and password"),
  BROWSER(Glyph.GLOBE, "Sign in with the browser"),
  CODE(Glyph.DEVICE, "With a code"),
  KEY(Glyph.KEY, "Device key"),
}

private fun kinds(ways: Ways): List<Pair<Kind, String>> = buildList {
  if (ways.password) add(Kind.PASSWORD to "Of your account on this server")
  if (ways.pairing || ways.idp != null) add(Kind.BROWSER to (ways.idp?.let { "At $it, as usual" } ?: "On the server’s own page"))
  if (ways.pairing) add(Kind.CODE to "Approve it on a device already signed in")
  add(Kind.KEY to "One made on the web for this device")
}

/** The page in a tab of the browser over this app, so the way back is short. */
private fun open(context: Context, url: String): Boolean = runCatching {
  val tab = Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) }
  context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri()).putExtras(tab))
}.isSuccess

/** Signed in while the browser's tab lies over this app: the tab goes. */
private fun comeBack(context: Context) {
  if (context !is Activity || context.hasWindowFocus()) return
  val here = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
  runCatching { context.startActivity(here) }
}

/** The server's address, then the ways in it has, then the wait for a yes elsewhere (docs/design/APP.md §5). */
@Composable
fun SignIn() {
  val model = LocalModel.current
  val context = LocalContext.current
  val scope = rememberCoroutineScope()
  var server by rememberSaveable { mutableStateOf("") }
  // Secrets aren't written down with the rest of the screen.
  val headers = remember { mutableStateListOf<Header>() }
  var gated by remember { mutableStateOf(false) }
  // What the login page in front of the server gave, and whether it is open.
  var pass by remember { mutableStateOf<String?>(null) }
  var atGate by remember { mutableStateOf(false) }
  var device by rememberSaveable { mutableStateOf("chorus on ${Build.MODEL}") }
  var user by rememberSaveable { mutableStateOf("") }
  var password by remember { mutableStateOf("") }
  var key by remember { mutableStateOf("") }
  var ways by remember { mutableStateOf<Ways?>(null) }
  var kind by remember { mutableStateOf<Kind?>(null) }
  var approve by remember { mutableStateOf<Code?>(null) }
  var busy by remember { mutableStateOf(false) }
  var problem by remember { mutableStateOf<String?>(null) }
  fun gate(): String? = gateOf(headers, pass)

  fun look() {
    if (busy || server.isBlank()) return
    busy = true
    problem = null
    scope.launch {
      try {
        ways = model.core.ways(server, gate())
        kind = null
      } catch (_: Trouble.Gated) {
        problem = if (gate() == null) null else "A web page still answers instead of chorus. Check the address, the header and its token."
        gated = true
        pass = null
      } catch (e: Trouble) {
        problem = e.said()
      } finally {
        busy = false
      }
    }
  }

  fun enter(by: Kind) {
    if (busy) return
    busy = true
    kind = by
    problem = null
    val way = when (by) {
      // Signed in at the login page here: that is enough, or the core asks at the server's own page.
      Kind.BROWSER -> if (pass != null) Way.Here else if (ways?.idp != null) Way.Idp else Way.Pair
      Kind.CODE -> Way.Pair
      Kind.PASSWORD -> Way.Password(user.trim(), password)
      Kind.KEY -> Way.Key(key)
    }
    val prompt = object : Prompt {
      // From the core's thread; Compose's state may be set from any.
      override fun show(code: Code) {
        approve = code
      }

      // Kept there by the login page, in the app's own login too (AutheliaLogin.kt).
      override fun cookies(url: String): String? = CookieManager.getInstance().getCookie(url)
    }
    scope.launch {
      try {
        model.core.logIn(server, gate(), way, device.trim().ifEmpty { Build.MODEL }, prompt)
        if (by == Kind.BROWSER) comeBack(context)
        model.signedIn()
      } catch (e: Trouble) {
        // Cancelled by the person: nothing to say.
        if ((e as? Trouble.Failed)?.why != "cancelled") problem = e.said()
        if (by == Kind.BROWSER || by == Kind.CODE) kind = null
      } finally {
        busy = false
        approve = null
      }
    }
  }

  val waits = approve
  if (atGate) {
    Column(Modifier.fillMaxSize().systemBarsPadding().imePadding()) {
      GatePage(model.core.webAddress(server), { atGate = false }) { given ->
        try {
          ways = model.core.ways(server, gateOf(headers, given))
          pass = given
          kind = null
          problem = null
          atGate = false
          if (ways?.pairing == true && ways?.password == false) enter(Kind.BROWSER)
          null
        } catch (_: Trouble.Gated) {
          null
        } catch (e: Trouble) {
          e.said()
        }
      }
    }
    return
  }
  // Signed in at the login page here, and not in the phone's own browser: the server's page opens here too.
  if (waits != null && pass != null && kind == Kind.BROWSER) {
    Column(Modifier.fillMaxSize().systemBarsPadding().imePadding()) {
      WebPage("Let this $DEVICE in", "Sign in if it asks, then press Approve. The page shows ${waits.code}.", waits.complete ?: waits.page, { model.core.logInCancel() })
    }
    return
  }
  Column(
    Modifier.fillMaxSize().systemBarsPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
    Arrangement.Center,
    Alignment.CenterHorizontally,
  ) {
    Column(Modifier.widthIn(max = 440.dp).fillMaxWidth(), Arrangement.spacedBy(14.dp)) {
      val shown = waits
      val offered = ways
      val asks = kind
      Mark(76.dp)
      when {
        shown != null -> Approve(shown, asks == Kind.BROWSER) { model.core.logInCancel() }
        offered == null -> {
          Text("Your music", style = Type.title)
          Text("Which chorus server is it on?", color = LocalColours.current.soft)
          Field("Server address", server, { server = it; gated = false; pass = null }, "music.example.org", KeyboardType.Uri, if (headers.isEmpty()) ImeAction.Go else ImeAction.Next, ::look)
          if (gated || headers.isNotEmpty()) {
            Text(
              if (gated) "A web page answers here, not chorus. Sign in there, or add its token as a custom header."
              else "Sent with every request, for a login page that takes a token.",
              style = Type.small,
              color = LocalColours.current.soft,
            )
          }
          HeaderFields(headers, ::look)
          Problem(problem)
          if (gated && headers.isEmpty()) {
            Fill("Open the login page", Modifier.fillMaxWidth(), Glyph.KEY, enabled = !busy) { atGate = true }
          } else {
            Fill(if (busy) "Looking…" else "Continue", Modifier.fillMaxWidth(), enabled = !busy && server.isNotBlank(), onClick = ::look)
          }
          Quiet(if (headers.isEmpty()) "Custom headers" else "Another header", glyph = Glyph.PLUS) { headers.add(Header()) }
        }
        asks == Kind.PASSWORD || asks == Kind.KEY -> {
          Back(asks.says, !busy) { kind = null; problem = null }
          if (asks == Kind.PASSWORD) {
            Field("User name", user, { user = it }, "", KeyboardType.Ascii, ImeAction.Next, {})
            Field("Password", password, { password = it }, "", KeyboardType.Password, ImeAction.Go, { enter(asks) }, secret = true)
          } else {
            Field("Device key", key, { key = it }, "chk_…", KeyboardType.Password, ImeAction.Go, { enter(asks) }, secret = true)
            Text("Made on the web under Settings → Apps and devices.", style = Type.small, color = LocalColours.current.soft)
          }
          Problem(problem)
          val filled = if (asks == Kind.KEY) key.isNotBlank() else user.isNotBlank() && password.isNotEmpty()
          Fill(if (busy) "Signing in…" else "Sign in", Modifier.fillMaxWidth(), enabled = !busy && filled) { enter(asks) }
        }
        else -> {
          Back(server.trim().substringAfter("://").trimEnd('/'), !busy) { ways = null; problem = null }
          Problem(problem)
          kinds(offered).forEachIndexed { i, (k, note) ->
            WayIn(k, note, first = i == 0, enabled = !busy) {
              problem = null
              if (k == Kind.BROWSER || k == Kind.CODE) enter(k) else kind = k
            }
          }
          Field("This $DEVICE’s name in your devices", device, { device = it }, "", KeyboardType.Text, ImeAction.Done, {})
        }
      }
    }
  }
}

@Composable
private fun WayIn(kind: Kind, note: String, first: Boolean, enabled: Boolean, onClick: () -> Unit) {
  val colours = LocalColours.current
  val ink = if (first) colours.onFill else colours.ink
  Row(
    Modifier
      .fillMaxWidth()
      .heightIn(min = 66.dp)
      .clip(RoundedCornerShape(14.dp))
      .background(if (first) colours.fill else colours.hover)
      .clickable(enabled, role = Role.Button, onClick = onClick)
      .padding(horizontal = 16.dp, vertical = 10.dp),
    Arrangement.spacedBy(14.dp),
    Alignment.CenterVertically,
  ) {
    Drawn(kind.glyph, null, tint = ink)
    Column(Modifier.weight(1f)) {
      Text(kind.says, style = Type.strong, color = ink)
      Text(note, style = Type.small, color = if (first) ink else colours.soft)
    }
    Drawn(Glyph.FORTH, null, size = 18.dp, tint = ink)
  }
}

@Composable
private fun Back(title: String, enabled: Boolean, back: () -> Unit) {
  BackHandler(enabled, back)
  // The arrow itself stands in line with the fields under it, not the round it is pressed on.
  Row(Modifier.offset(x = (-12).dp), Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
    Press(Glyph.BACK, "Back", back, enabled = enabled)
    Text(title, style = Type.heading.copy(fontSize = 22.sp, lineHeight = 28.sp))
  }
}

@Composable
private fun ColumnScope.Approve(code: Code, inBrowser: Boolean, cancel: () -> Unit) {
  val context = LocalContext.current
  val colours = LocalColours.current
  val page = code.complete ?: code.page
  var closed by remember { mutableStateOf(false) }
  var left by remember(code) { mutableIntStateOf(code.expiresIn.toInt()) }
  LaunchedEffect(code) {
    if (inBrowser) closed = !open(context, page)
    while (left > 0) {
      delay(1000)
      left--
    }
  }
  Back(if (inBrowser) "Go on in the browser" else "Enter this code", true, cancel)
  Text(
    if (inBrowser) "Sign in there if it asks, then press Approve. There is nothing to type: the page shows this code."
    else "On a phone or computer where you are signed in, open ${code.page}",
    color = colours.soft,
  )
  SelectionContainer {
    Text(
      code.code,
      Modifier.fillMaxWidth().background(colours.hover, RoundedCornerShape(14.dp)).padding(vertical = 18.dp),
      style = Type.title.copy(fontSize = 34.sp, lineHeight = 40.sp, letterSpacing = 3.sp, textAlign = TextAlign.Center),
    )
  }
  if (closed) Problem("No browser opened. Open ${code.page} on another device.")
  if (inBrowser) Fill("Open the browser again", Modifier.fillMaxWidth(), Glyph.GLOBE) { closed = !open(context, page) }
  Text(
    if (left > 0) "Waiting for your approval… ${clock(left * 1000L)}" else "The code ran out.",
    style = Type.small,
    color = colours.soft,
  )
}

@Composable
internal fun Problem(text: String?) {
  if (text != null) Text(text, Modifier.semantics { liveRegion = LiveRegionMode.Assertive }, color = LocalColours.current.accent)
}

/** `wrong`: what is wrong with it, said under it. `peek`: a secret can be looked at. */
@Composable
internal fun Field(
  label: String, value: String, change: (String) -> Unit, hint: String, type: KeyboardType, ime: ImeAction, go: () -> Unit,
  modifier: Modifier = Modifier, secret: Boolean = false, peek: Boolean = secret, wrong: String? = null,
) {
  var shown by remember { mutableStateOf(false) }
  OutlinedTextField(
    value, change,
    modifier.fillMaxWidth().leaves(),
    label = { Text(label, maxLines = 1) },
    placeholder = { Text(hint, color = LocalColours.current.soft) },
    trailingIcon = if (!peek) null else ({
      Text(if (shown) "Hide" else "Show", Modifier.presses(if (shown) "Hide what is typed" else "Show what is typed") { shown = !shown }.padding(horizontal = 14.dp), style = Type.small, color = LocalColours.current.soft)
    }),
    supportingText = if (wrong == null) null else ({ Problem(wrong) }),
    isError = wrong != null,
    singleLine = true,
    shape = RoundedCornerShape(10.dp),
    visualTransformation = if (secret && !shown) PasswordVisualTransformation() else VisualTransformation.None,
    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = type, imeAction = ime),
    keyboardActions = KeyboardActions(onGo = { go() }, onDone = { defaultKeyboardAction(ImeAction.Done); go() }),
  )
}
