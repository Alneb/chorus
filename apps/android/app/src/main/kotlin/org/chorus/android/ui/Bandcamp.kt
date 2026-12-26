package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.chorus.Bandcamp

/** While something is on its way the page asks again so often. */
private const val AGAIN_MS = 5000L

private const val HOW = "Music you bought on Bandcamp comes into your library in full quality.\n\n" +
  "It is connected once, on a computer: open chorus there in the browser, go to Settings, Scrobbling & history, Bandcamp, and follow the steps. " +
  "What you bought is here then."

/** The way to what was bought, and whether an account is connected. */
@Composable
fun ToBandcamp() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val says = asked(Unit, "", "bandcamp says") { stands(model.core.bandcamp()) }
  Goes("Bandcamp purchases", says) { nav.go(Screen.Aside(Side.BANDCAMP)) }
}

fun stands(mine: Bandcamp?): String = when {
  mine == null -> "Not connected"
  mine.trouble != null -> "Connected as ${mine.name}, but nothing comes now"
  mine.left > 0u -> "Connected as ${mine.name}, ${mine.left} to get"
  else -> "Connected as ${mine.name}"
}

/** The answer, also when none is connected. */
private class Account(val mine: Bandcamp?)

/** What was bought on Bandcamp, and bringing it into the library. */
@Composable
fun BandcampScreen() {
  val model = LocalModel.current
  val pages = LocalUriHandler.current
  Column(Modifier.fillMaxSize()) {
    Top("Bandcamp purchases")
    Answered({ Account(model.core.bandcamp()) }, "Asking the server…") { account, again ->
      val mine = account.mine ?: return@Answered Message("Bandcamp isn’t connected", HOW, "Open it in the browser") { model.webPage(pages, "bandcamp") }
      LaunchedEffect(mine.busy) {
        while (mine.busy) {
          delay(AGAIN_MS)
          again()
        }
      }
      fun get(these: List<String>?) = model.then({ model.core.fetchPurchases(these) }, again)
      LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item("account") {
          Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(8.dp)) {
            val looked = mine.lookedAt?.let { "looked at ${ago(System.currentTimeMillis() - it)}" } ?: "reading your purchases…"
            Text("Connected as ${mine.name}, $looked", color = LocalColours.current.soft)
            mine.trouble?.let { Text(it) }
            Toggle("What I buy comes by itself", "From now on", mine.automatic) { on -> model.then({ model.core.setBandcamp(on) }, again) }
            if (mine.left > 0u) Fill(if (mine.left == 1u) "Get 1 purchase" else "Get ${mine.left} purchases", glyph = Glyph.GET) { get(null) }
          }
        }
        items(mine.purchases, { it.id }) { p ->
          Line(p.title, listOf(p.artist, p.says).filter { it != "" }.joinToString(" · "), null, whole = true) {
            p.act?.let { Quiet(it) { get(listOf(p.id)) } }
          }
        }
        if (mine.purchases.isEmpty() && !mine.busy) item("none") { Soft("Nothing was bought with this account.") }
      }
    }
  }
}
