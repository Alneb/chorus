package org.chorus.android.ui

import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import org.chorus.android.said
import uniffi.chorus.Code
import uniffi.chorus.Prompt
import uniffi.chorus.Trouble
import uniffi.chorus.Way
import uniffi.chorus.Ways

private enum class Kind { IDP, PASSWORD, PAIR, KEY }

private fun kinds(ways: Ways): List<Pair<Kind, String>> = listOfNotNull(
  ways.idp?.let { Kind.IDP to "Sign in at $it" },
  if (ways.password) Kind.PASSWORD to "Password" else null,
  if (ways.pairing) Kind.PAIR to "Approve from a signed-in device" else null,
  Kind.KEY to "Device key",
)

/** The server's address, then the ways in it has, then the code to approve (docs/design/APP.md §5). */
@Composable
fun SignIn() {
  val model = LocalModel.current
  val scope = rememberCoroutineScope()
  var server by rememberSaveable { mutableStateOf("") }
  var gate by rememberSaveable { mutableStateOf("") }
  var gated by rememberSaveable { mutableStateOf(false) }
  var device by rememberSaveable { mutableStateOf("chorus on ${Build.MODEL}") }
  var user by rememberSaveable { mutableStateOf("") }
  // Secrets aren't written down with the rest of the screen.
  var password by remember { mutableStateOf("") }
  var key by remember { mutableStateOf("") }
  var ways by remember { mutableStateOf<Ways?>(null) }
  var kind by remember { mutableStateOf(Kind.PAIR) }
  var approve by remember { mutableStateOf<Code?>(null) }
  var busy by remember { mutableStateOf(false) }
  var problem by remember { mutableStateOf<String?>(null) }
  val token = { gate.takeIf { gated && it.isNotBlank() } }

  fun look() {
    if (busy || server.isBlank()) return
    busy = true
    problem = null
    scope.launch {
      try {
        ways = model.core.ways(server, token()).also { kind = kinds(it).first().first }
      } catch (_: Trouble.Gated) {
        problem = if (gated) "The login page still answers: check the token header."
        else "A login page answers in front of this server. Apps get through it with a token; paste its header below."
        gated = true
      } catch (e: Trouble) {
        problem = e.said()
      } finally {
        busy = false
      }
    }
  }

  fun enter() {
    if (busy) return
    busy = true
    problem = null
    val way = when (kind) {
      Kind.IDP -> Way.Idp
      Kind.PAIR -> Way.Pair
      Kind.PASSWORD -> Way.Password(user.trim(), password)
      Kind.KEY -> Way.Key(key)
    }
    val prompt = object : Prompt {
      // From the core's thread; Compose's state may be set from any.
      override fun show(code: Code) {
        approve = code
      }
    }
    scope.launch {
      try {
        model.core.logIn(server, token(), way, device.trim().ifEmpty { Build.MODEL }, prompt)
        model.signedIn()
      } catch (e: Trouble) {
        // Cancelled by the person: nothing to say.
        if (approve == null || (e as? Trouble.Failed)?.why != "cancelled") problem = e.said()
      } finally {
        busy = false
        approve = null
      }
    }
  }

  Column(
    Modifier.fillMaxSize().systemBarsPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
    Arrangement.Center,
    Alignment.CenterHorizontally,
  ) {
    Column(Modifier.widthIn(max = 440.dp).fillMaxWidth(), Arrangement.spacedBy(14.dp)) {
      val shown = approve
      val offered = ways
      Mark(76.dp)
      when {
        shown != null -> Approve(shown) { model.core.logInCancel() }
        offered == null -> {
          Text("Your music", style = Type.title)
          Text("Which chorus server is it on?", color = LocalColours.current.soft)
          Field("Server address", server, { server = it }, "music.example.org", KeyboardType.Uri, if (gated) ImeAction.Next else ImeAction.Go, ::look)
          if (gated) Field("Token header", gate, { gate = it }, "X-Latchkey-Token: …", KeyboardType.Password, ImeAction.Go, ::look, secret = true)
          Problem(problem)
          Fill(if (busy) "Looking…" else "Continue", enabled = !busy && server.isNotBlank(), onClick = ::look)
        }
        else -> {
          BackHandler(!busy) { ways = null; problem = null }
          Text("Sign in", style = Type.title)
          Text(server.trim(), color = LocalColours.current.soft)
          Column(Modifier.selectableGroup()) {
            for ((k, says) in kinds(offered)) {
              Row(Modifier.fillMaxWidth().selectable(k == kind, role = Role.RadioButton) { kind = k }.padding(vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                RadioButton(k == kind, null)
                Text(says)
              }
            }
          }
          if (kind == Kind.PASSWORD) {
            Field("User name", user, { user = it }, "", KeyboardType.Ascii, ImeAction.Next, {})
            Field("Password", password, { password = it }, "", KeyboardType.Password, ImeAction.Go, ::enter, secret = true)
          }
          if (kind == Kind.KEY) Field("Device key", key, { key = it }, "chk_…", KeyboardType.Password, ImeAction.Go, ::enter, secret = true)
          if (kind != Kind.KEY) Field("This phone's name there", device, { device = it }, "", KeyboardType.Text, ImeAction.Go, ::enter)
          Problem(problem)
          Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Fill(if (busy) "Signing in…" else "Sign in", enabled = !busy, onClick = ::enter)
            if (!busy) Quiet("Another server") { ways = null; problem = null }
          }
        }
      }
    }
  }
}

@Composable
private fun ColumnScope.Approve(code: Code, cancel: () -> Unit) {
  val browser = LocalUriHandler.current
  BackHandler(onBack = cancel)
  Text("Approve this phone", style = Type.title)
  Text("Open the page where you are signed in, and enter this code.", color = LocalColours.current.soft)
  SelectionContainer { Text(code.code, style = Type.title.copy(fontSize = 40.sp, lineHeight = 48.sp, letterSpacing = 2.sp)) }
  Text(code.page, style = Type.small, color = LocalColours.current.soft)
  Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
    Fill("Open the page") { browser.openUri(code.complete ?: code.page) }
    Quiet("Cancel", onClick = cancel)
  }
  Text("The code is good for ${code.expiresIn.toLong() / 60} minutes.", style = Type.small, color = LocalColours.current.soft)
}

@Composable
private fun Problem(text: String?) {
  if (text != null) Text(text, Modifier.semantics { liveRegion = LiveRegionMode.Assertive }, color = LocalColours.current.accent)
}

@Composable
private fun Field(label: String, value: String, change: (String) -> Unit, hint: String, type: KeyboardType, ime: ImeAction, go: () -> Unit, secret: Boolean = false) {
  OutlinedTextField(
    value, change,
    Modifier.fillMaxWidth(),
    label = { Text(label) },
    placeholder = { Text(hint, color = LocalColours.current.rest) },
    singleLine = true,
    shape = RoundedCornerShape(10.dp),
    visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = type, imeAction = ime),
    keyboardActions = KeyboardActions(onGo = { go() }),
  )
}
