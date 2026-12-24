package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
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

/** A way to ask for the header at the login page: in the browser, where passkeys and security keys work. What is returned
 *  opens it, and `came` gets the header the page there gave. */
@Composable
internal fun askAtGate(server: String, came: (String) -> Unit): () -> Unit {
  val model = LocalModel.current
  val context = LocalContext.current
  val pass by model.pass.collectAsStateWithLifecycle()
  val take by rememberUpdatedState(came)
  LaunchedEffect(pass) {
    val header = pass ?: return@LaunchedEffect
    model.pass.value = null
    take(header)
  }
  return {
    val page = model.askPass(server)
    if (page == null || !open(context, page)) model.said.value = "No browser opened."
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

  val ask = askAtGate(server) { save(it, "Your server answers again.") }
  SettingsPage("Login page") {
    Subject("Sign in at it", "In your browser, where your security key works. Your server then gives this phone a header of its own to pass with.") {
      Fill("Open the browser", Modifier.padding(vertical = 8.dp), Glyph.GLOBE, onClick = ask)
    }
    Subject("Custom headers", "Sent with every request, for a login page that lets apps through by a token.") {
      if (now.isNotEmpty()) {
        Text("Now: ${now.joinToString()}", Modifier.padding(vertical = 8.dp), style = Type.small)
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
